import { DurableObject } from "cloudflare:workers";

import { KINDS, REMOVED } from "./protocol.ts";
import type { Call, CallReply, Calls, Change, Device, FileInfo, Kind, ServerMessage, SetReply, Version } from "./protocol.ts";
import type { Invite } from "./auth.ts";
import { serverAuth, theServer } from "./server.ts";

const DAY_MS = 24 * 60 * 60 * 1000;
/** How long old versions and deleted files are kept. */
const KEEP_MS = 30 * DAY_MS;
/** How long content stays that no file or version has. A device may be about to fetch it, or to save the file it uploaded it for. */
const UNUSED_MS = DAY_MS;
/** How long an unfinished upload stays after its last chunk, so that the device can go on with it. */
const UNFINISHED_MS = 7 * DAY_MS;
/** While one device keeps saving a file, a version is kept only this often. */
const VERSION_EVERY_MS = 10 * 60_000;
/** The bucket deletes at most this many files at once. */
const MAX_REMOVED = 1000;
/** Files over 50 MB would fill the bucket with old versions, so those go this soon after the next version came. */
const KEEP_LARGE_MS = DAY_MS;
const SEEN_EVERY_MS = 60_000;
/** Devices ping every 20 seconds. One that lost its network without saying so goes quiet, but its socket can stay open for minutes. */
const ONLINE_MS = 45_000;

type FileRow = { id: string; path: string; version: number; hash: string | null; proof: string };
type VersionRow = { version: number; device: string; time: number; hash: string | null };

export interface DeviceSummary {
	id: string;
	name: string;
	/** Null if it has not synced yet. */
	kind: Kind | null;
	online: boolean;
	/** Whether it has everything, by its own account. Null if it never said, as devices with an older version do not. */
	complete: boolean | null;
	/** Some of its files cannot sync. */
	stuck: boolean;
	/** When it last had everything. Null if it never said so. */
	synced: number | null;
	/** Null if it has not synced yet. */
	seen: number | null;
}

/** What the server's owner gets to see of a vault. */
export interface VaultSummary {
	id: string;
	name: string | null;
	devices: DeviceSummary[];
	/** How much the bucket holds, with old versions. */
	bytes: number;
}

export interface NewDevice {
	id: string;
	/** What it is called from now on. */
	device: string;
}

/** One vault: the list of its files, and the devices that may open it. Callers have to check a device's token first. */
export class FileVault extends DurableObject<Cloudflare.Env> {
	/** Resolves once the bucket has removed what it was last asked to. */
	private removal: Promise<unknown> = Promise.resolve();

	constructor(ctx: DurableObjectState, env: Cloudflare.Env) {
		super(ctx, env);
		this.createTables();
		ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
	}

	private createTables(): void {
		// `deleted` is when that happened, or 0 for a file that exists. A file that was deleted long ago has no path.
		// `replaced` is when the next version came, or 0 for the present one.
		// `large` has the contents that came in chunks. Until all of them are there, a content is not in `contents`, and `chunks` has the numbers of those that are.
		// `synced.total` is what `total` was when the device last had everything, or null if it says that it does not. `synced.time` is when it last did.
		this.ctx.storage.sql.exec(`
			CREATE TABLE IF NOT EXISTS files (
				id TEXT PRIMARY KEY, path TEXT NOT NULL, version INTEGER NOT NULL, hash TEXT, proof TEXT NOT NULL, deleted INTEGER NOT NULL DEFAULT 0
			);
			CREATE UNIQUE INDEX IF NOT EXISTS paths ON files (path) WHERE deleted = 0;
			CREATE INDEX IF NOT EXISTS hashes ON files (hash);
			CREATE TABLE IF NOT EXISTS versions (
				id TEXT, version INTEGER, path TEXT NOT NULL, hash TEXT, proof TEXT NOT NULL, device TEXT NOT NULL, time INTEGER NOT NULL, replaced INTEGER NOT NULL DEFAULT 0,
				PRIMARY KEY (id, version)
			) WITHOUT ROWID;
			CREATE INDEX IF NOT EXISTS version_hashes ON versions (hash);
			CREATE TABLE IF NOT EXISTS contents (hash TEXT PRIMARY KEY, used INTEGER NOT NULL);
			CREATE TABLE IF NOT EXISTS large (hash TEXT PRIMARY KEY, count INTEGER NOT NULL, stored INTEGER NOT NULL, used INTEGER NOT NULL);
			CREATE TABLE IF NOT EXISTS chunks (hash TEXT, number INTEGER, PRIMARY KEY (hash, number)) WITHOUT ROWID;
			CREATE TABLE IF NOT EXISTS devices (id TEXT PRIMARY KEY, name TEXT NOT NULL, added INTEGER NOT NULL, seen INTEGER NOT NULL);
			CREATE TABLE IF NOT EXISTS synced (device TEXT PRIMARY KEY, total INTEGER, stuck INTEGER NOT NULL, time INTEGER);
			CREATE TABLE IF NOT EXISTS kinds (device TEXT PRIMARY KEY, kind TEXT NOT NULL);
			CREATE TABLE IF NOT EXISTS used_invites (id TEXT PRIMARY KEY, expires INTEGER NOT NULL);
			CREATE TABLE IF NOT EXISTS locked_keys (invite TEXT PRIMARY KEY, locked TEXT NOT NULL, expires INTEGER NOT NULL);
		`);
	}

	/** Notes the name of a new vault, and adds its first device. */
	start(name: string | null, device: string): NewDevice {
		this.ctx.storage.kv.put("name", name);
		return this.addDevice(device);
	}

	vaultName(): string | null {
		return this.ctx.storage.kv.get<string | null>("name") ?? null;
	}

	/** For the server's owner, who can see this much without the vault's key. */
	async summary(): Promise<VaultSummary> {
		let bytes = 0;
		let cursor: string | undefined;
		do {
			const page = await this.env.FILES.list({ prefix: contentKey(this.ctx.id.name!, ""), cursor });
			for (const { size } of page.objects) bytes += size;
			cursor = page.truncated ? page.cursor : undefined;
		} while (cursor);
		return { id: this.ctx.id.name!, name: this.vaultName(), devices: this.devices().map((device) => this.summarize(device)), bytes };
	}

	private summarize({ id, name, added, seen, online }: Device): DeviceSummary {
		const [said] = this.ctx.storage.sql.exec<{ total: number | null; stuck: number; time: number | null }>("SELECT total, stuck, time FROM synced WHERE device = ?", id);
		const [row] = this.ctx.storage.sql.exec<{ kind: Kind }>("SELECT kind FROM kinds WHERE device = ?", id);
		const complete = said ? said.total === this.total() : null;
		return { id, name, kind: row?.kind ?? null, online, complete, stuck: said?.stuck === 1, synced: complete ? seen : (said?.time ?? null), seen: seen === added ? null : seen };
	}

	/** All versions of all files added up. Kept, because adding them up reads every file. */
	private total(): number {
		const { kv, sql } = this.ctx.storage;
		let total = kv.get<number>("total");
		if (total === undefined) {
			total = sql.exec<{ total: number }>("SELECT COALESCE(SUM(version), 0) AS total FROM files").one().total;
			kv.put("total", total);
		}
		return total;
	}

	private noteSynced({ total, stuck, kind }: Calls["synced"]["request"], device: string): void {
		if (total !== null && !(Number.isSafeInteger(total) && total >= 0)) throw new Error("Invalid number of versions");
		if (!KINDS.includes(kind)) throw new Error("Invalid kind of device");
		this.ctx.storage.sql.exec("INSERT OR REPLACE INTO kinds VALUES (?, ?)", device, kind);
		this.ctx.storage.sql.exec(
			"INSERT INTO synced VALUES (?, ?, ?, ?) ON CONFLICT (device) DO UPDATE SET total = excluded.total, stuck = excluded.stuck, time = COALESCE(excluded.time, time)",
			device,
			total,
			stuck ? 1 : 0,
			total === null ? null : Date.now(),
		);
	}

	/** Vaults from before the server had a list of them are not on it yet. */
	private async putOnList(): Promise<void> {
		const { kv } = this.ctx.storage;
		if (kv.get("listed")) return;
		await theServer(this.ctx.exports).addVault(this.ctx.id.name!);
		kv.put("listed", true);
	}

	private addDevice(wanted: string): NewDevice {
		const id = crypto.randomUUID();
		const now = Date.now();
		const name = freeName(wanted, this.devices().map(({ name }) => name));
		this.ctx.storage.sql.exec("INSERT INTO devices VALUES (?, ?, ?, ?)", id, name, now, now);
		return { id, device: name };
	}

	/** Adds a device by invitation, and hands it the locked key that came with that. Returns undefined if the invitation was used before. */
	join(invite: Invite, device: string): (NewDevice & { name: string | null; locked: string | null }) | undefined {
		if (this.isErased()) return undefined;
		const { sql } = this.ctx.storage;
		sql.exec("DELETE FROM used_invites WHERE expires < ?", Date.now());
		const { rowsWritten } = sql.exec("INSERT OR IGNORE INTO used_invites VALUES (?, ?)", invite.id, invite.expires);
		if (rowsWritten === 0) return undefined;
		// Gone from here on, so an old link opens nothing.
		const [key] = [...sql.exec<{ locked: string }>("DELETE FROM locked_keys WHERE invite = ? RETURNING locked", invite.id)];
		return { ...this.addDevice(device), name: this.vaultName(), locked: key?.locked ?? null };
	}

	/** Forgets the locked keys of invitations that nobody used in time. */
	override async alarm(): Promise<void> {
		const { sql } = this.ctx.storage;
		sql.exec("DELETE FROM locked_keys WHERE expires <= ?", Date.now());
		const [next] = sql.exec<{ expires: number }>("SELECT expires FROM locked_keys ORDER BY expires LIMIT 1");
		if (next) await this.ctx.storage.setAlarm(next.expires);
	}

	/** Returns false if the device was removed. Call before the device stores content or asks for it. */
	async hasDevice(device: string): Promise<boolean> {
		// Content that is uploaded again must not be caught by a removal that is still running.
		await this.removal;
		return this.see(device);
	}

	/** Notes that the bucket has this content. */
	async addContent(hash: string): Promise<void> {
		if (this.isErased()) return await this.env.FILES.delete(contentKey(this.ctx.id.name!, hash));
		this.touch(hash, Date.now());
	}

	/** Notes that the bucket has one chunk of a large content. With the last one, the content is complete. */
	async addChunk(hash: string, number: number, count: number): Promise<void> {
		if (this.isErased()) return await this.env.FILES.delete(contentKey(this.ctx.id.name!, hash, number));
		const { sql } = this.ctx.storage;
		const now = Date.now();
		if (this.touchExisting(hash, now)) return;
		this.ctx.storage.transactionSync(() => {
			sql.exec("INSERT INTO large VALUES (?, ?, 0, ?) ON CONFLICT (hash) DO UPDATE SET used = excluded.used", hash, count, now);
			const isNew = sql.exec("INSERT OR IGNORE INTO chunks VALUES (?, ?)", hash, number).rowsWritten > 0;
			const [large] = sql.exec<{ count: number; stored: number }>("UPDATE large SET stored = stored + ? WHERE hash = ? RETURNING count, stored", isNew ? 1 : 0, hash);
			if (large!.count !== count) throw new Error("The number of chunks changed");
			if (large!.stored < count) return;
			sql.exec("DELETE FROM chunks WHERE hash = ?", hash);
			this.touch(hash, now);
		});
		// Devices can stay connected for weeks without asking for the list, and large files are what fills the bucket.
		if (this.touchExisting(hash, now)) this.clearOut();
	}

	/** In how many chunks this content is, or null if it is complete in one, or not here. */
	chunksOf(hash: string): number | null {
		const [large] = this.ctx.storage.sql.exec<{ count: number }>("SELECT count FROM large JOIN contents USING (hash) WHERE hash = ?", hash);
		return large?.count ?? null;
	}

	/** Returns undefined if the device was removed. */
	async call(device: string, call: Call): Promise<CallReply | undefined> {
		return this.see(device) ? await this.answer(call, device) : undefined;
	}

	/** Opens a live connection for the device in the `Device` header. */
	override fetch(request: Request): Response {
		const device = request.headers.get("Device") ?? "";
		if (!this.see(device, 0)) return new Response("This device was removed", { status: 401 });
		const pair = new WebSocketPair();
		this.ctx.acceptWebSocket(pair[1], [device]);
		return new Response(null, { status: 101, webSocket: pair[0] });
	}

	/** Devices only listen. Their pings are answered without waking this object. */
	override webSocketMessage(): void {}

	override webSocketClose(socket: WebSocket): void {
		this.see(this.ctx.getTags(socket)[0]!, 0);
	}

	private async answer(call: Call, device: string): Promise<CallReply> {
		try {
			switch (call.type) {
				case "list":
					await this.putOnList();
					return { result: this.list() };
				case "set":
					return { result: this.set(call.request!, device) };
				case "versions":
					return { result: this.versions(String(call.request)) };
				case "invite":
					return { result: await this.invite(call.request) };
				case "synced":
					this.noteSynced(call.request!, device);
					return { result: null };
				case "name":
					return { result: this.vaultName() };
				case "devices":
					return { result: this.devices() };
				case "removeDevice":
					this.removeDevice(String(call.request));
					return { result: null };
				case "chunks":
					return { result: this.chunks(String(call.request)) };
				default:
					return { error: "The server does not know this request. Update the server" };
			}
		} catch (error) {
			return { error: error instanceof Error ? error.message : String(error) };
		}
	}

	private async invite(locked: unknown): Promise<string> {
		if (typeof locked !== "string" || !/^[\w-]{1,200}$/.test(locked)) throw new Error("Invalid locked key");
		const { id, expires, code } = await (await serverAuth(this.env, this.ctx.exports)).invite(this.ctx.id.name!);
		this.ctx.storage.sql.exec("INSERT INTO locked_keys VALUES (?, ?, ?)", id, locked, expires);
		if ((await this.ctx.storage.getAlarm()) === null) await this.ctx.storage.setAlarm(expires);
		return code;
	}

	/** Notes that a device is in use. Returns false if it was removed. */
	private see(device: string, everyMs = SEEN_EVERY_MS): boolean {
		const { sql } = this.ctx.storage;
		const [found] = sql.exec<{ added: number; seen: number }>("SELECT added, seen FROM devices WHERE id = ?", device);
		if (!found) return false;
		const now = Math.max(Date.now(), found.added + 1);
		if (found.seen === found.added || now - found.seen >= everyMs) {
			sql.exec("UPDATE devices SET seen = ? WHERE id = ?", now, device);
			// It still has everything, if nothing changed since it said so.
			sql.exec("UPDATE synced SET time = ? WHERE device = ? AND total = ?", now, device, this.total());
		}
		return true;
	}

	private devices(): Device[] {
		type Row = { id: string; name: string; added: number; seen: number };
		return [...this.ctx.storage.sql.exec<Row>("SELECT id, name, added, seen FROM devices ORDER BY added")].map((row) => {
			const sockets = this.ctx.getWebSockets(row.id).filter((socket) => socket.readyState === WebSocket.OPEN);
			const pings = sockets.map((socket) => this.ctx.getWebSocketAutoResponseTimestamp(socket)?.getTime() ?? 0);
			const seen = Math.max(row.seen, ...pings);
			return { ...row, seen, online: sockets.length > 0 && Date.now() - seen < ONLINE_MS };
		});
	}

	/** It keeps the files that it has, but hears of nothing new. */
	removeDevice(id: string): void {
		this.ctx.storage.sql.exec("DELETE FROM devices WHERE id = ?", id);
		this.ctx.storage.sql.exec("DELETE FROM synced WHERE device = ?", id);
		this.ctx.storage.sql.exec("DELETE FROM kinds WHERE device = ?", id);
		for (const socket of this.ctx.getWebSockets(id)) socket.close(REMOVED, "This device was removed");
	}

	/** Deletes all that the server has of this vault, for good. If this is interrupted, it can be done again. */
	async erase(): Promise<void> {
		const { kv } = this.ctx.storage;
		// First, so that nothing is added meanwhile. An upload that is under way removes itself when it is done, and invites open nothing.
		kv.put("erased", true);
		for (const { id } of this.devices()) this.removeDevice(id);
		await this.removal;
		const prefix = contentKey(this.ctx.id.name!, "");
		for (let isMore = true; isMore; ) {
			const { objects, truncated } = await this.env.FILES.list({ prefix, limit: MAX_REMOVED });
			if (objects.length > 0) await this.env.FILES.delete(objects.map(({ key }) => key));
			isMore = truncated;
		}
		await this.ctx.storage.deleteAll();
		this.createTables();
		kv.put("erased", true);
	}

	private isErased(): boolean {
		return this.ctx.storage.kv.get("erased") === true;
	}

	/** Includes deleted files. Also clears out what is old, because this reads every file anyway. */
	private list(): FileInfo[] {
		this.clearOut();
		return [...this.ctx.storage.sql.exec<FileRow>("SELECT id, path, version, hash, proof FROM files")];
	}

	/** The numbers of the chunks that are here of an unfinished content, or null if it is complete. */
	private chunks(hash: string): number[] | null {
		const { sql } = this.ctx.storage;
		if (this.touchExisting(hash, Date.now())) return null;
		return [...sql.exec<{ number: number }>("SELECT number FROM chunks WHERE hash = ? ORDER BY number", hash)].map(({ number }) => number);
	}

	private clearOut(): void {
		const { sql } = this.ctx.storage;
		const now = Date.now();
		const old = now - KEEP_MS;
		sql.exec("UPDATE files SET path = '' WHERE deleted BETWEEN 1 AND ? AND path != ''", old);
		sql.exec("DELETE FROM versions WHERE (replaced BETWEEN 1 AND ?) OR (hash IS NULL AND time <= ?)", old, old);
		sql.exec("DELETE FROM versions WHERE replaced BETWEEN 1 AND ? AND hash IN (SELECT hash FROM large)", now - KEEP_LARGE_MS);
		this.removeUnusedContents(now);
	}

	private removeUnusedContents(now: number): void {
		const { sql } = this.ctx.storage;
		const unused = sql.exec<{ hash: string; count: number | null }>(
			`SELECT hash, count FROM contents LEFT JOIN large USING (hash) WHERE contents.used <= ?
				AND NOT EXISTS (SELECT 1 FROM files WHERE files.hash = contents.hash)
				AND NOT EXISTS (SELECT 1 FROM versions WHERE versions.hash = contents.hash)
			UNION ALL
			SELECT hash, count FROM large WHERE used <= ? AND NOT EXISTS (SELECT 1 FROM contents WHERE contents.hash = large.hash)
			LIMIT ?`,
			now - UNUSED_MS,
			now - UNFINISHED_MS,
			MAX_REMOVED,
		);
		const keys: string[] = [];
		// Forgotten first. If this is interrupted, some content stays in the bucket for good, but none is missing that should be there.
		for (const { hash, count } of [...unused]) {
			// The rest goes the next time. One content can have more chunks than this by itself.
			if (keys.length >= MAX_REMOVED) break;
			for (const table of ["contents", "large", "chunks"]) sql.exec(`DELETE FROM ${table} WHERE hash = ?`, hash);
			if (count === null) keys.push(contentKey(this.ctx.id.name!, hash));
			for (let number = 0; number < (count ?? 0); number++) keys.push(contentKey(this.ctx.id.name!, hash, number));
		}
		if (keys.length === 0) return;
		const remove = async () => {
			for (let start = 0; start < keys.length; start += MAX_REMOVED) await this.env.FILES.delete(keys.slice(start, start + MAX_REMOVED));
		};
		this.removal = Promise.all([this.removal, remove()]).catch((error: unknown) => console.error(error));
	}

	private set(change: Change, device: string): SetReply {
		const { sql } = this.ctx.storage;
		const { id, hash, path: wanted, version, proof } = change;
		if (typeof id !== "string" || !/^[\w-]{1,64}$/.test(id)) throw new Error("Invalid file ID");
		if (!isPath(wanted)) throw new Error("Invalid path");
		if (hash !== null && !isHash(hash)) throw new Error("Invalid hash");
		if (typeof proof !== "string" || !/^[\w-]{43}$/.test(proof)) throw new Error("Invalid proof");

		const [current] = sql.exec<FileRow>("SELECT id, path, version, hash, proof FROM files WHERE id = ?", id);
		if (version !== (current?.version ?? 0)) return { saved: false, file: current ?? null };
		if (hash === null && !current) return { saved: true, file: null };
		const other = hash === null ? undefined : this.fileAt(wanted);
		if (other && other.id !== id) return { saved: false, file: current ?? null, taken: other };

		const now = Date.now();
		// Noting its use also keeps the content from being removed as unused while this is saved.
		if (hash !== null && !this.touchExisting(hash, now)) return { saved: false, file: current ?? null, needsContent: true };
		const path = hash === null ? current!.path : wanted;
		if (current && path === current.path && hash === current.hash) return { saved: true, file: current };

		const file: FileInfo = { id, path, version: version + 1, hash, proof };
		this.ctx.storage.transactionSync(() => {
			this.ctx.storage.kv.put("total", this.total() + 1);
			sql.exec(
				`INSERT INTO files (id, path, version, hash, proof, deleted) VALUES (?, ?, ?, ?, ?, ?)
				ON CONFLICT (id) DO UPDATE SET path = excluded.path, version = excluded.version, hash = excluded.hash, proof = excluded.proof, deleted = excluded.deleted`,
				id,
				path,
				file.version,
				hash,
				proof,
				hash === null ? now : 0,
			);
			this.addVersion(file, device, now);
		});
		this.broadcast({ type: "file", file }, device);
		return { saved: true, file };
	}

	/** Adds a version, and drops the one before it if the same device made both, and an earlier one, within a short time. */
	private addVersion({ id, path, version, hash, proof }: FileInfo, device: string, now: number): void {
		const { sql } = this.ctx.storage;
		const [last, earlier] = [...sql.exec<VersionRow>("SELECT version, device, time, hash FROM versions WHERE id = ? ORDER BY version DESC LIMIT 2", id)];
		const isSoon = (before: VersionRow | undefined, time: number) => before?.device === device && time - before.time < VERSION_EVERY_MS;
		if (last && hash !== null && isSoon(last, now) && isSoon(earlier, last.time)) {
			sql.exec("DELETE FROM versions WHERE id = ? AND version = ?", id, last.version);
			if (last.hash !== null) this.touchExisting(last.hash, now);
		} else if (last) {
			sql.exec("UPDATE versions SET replaced = ? WHERE id = ? AND version = ?", now, id, last.version);
		}
		sql.exec("INSERT INTO versions (id, version, path, hash, proof, device, time) VALUES (?, ?, ?, ?, ?, ?, ?)", id, version, path, hash, proof, device, now);
	}

	private versions(id: string): Version[] {
		return [
			...this.ctx.storage.sql.exec<Version & Record<string, SqlStorageValue>>(
				`SELECT versions.id, path, version, hash, proof, COALESCE(devices.name, 'A removed device') AS device, time
				FROM versions LEFT JOIN devices ON devices.id = versions.device WHERE versions.id = ? ORDER BY version DESC`,
				id,
			),
		];
	}

	private fileAt(path: string): FileInfo | undefined {
		return [...this.ctx.storage.sql.exec<FileRow>("SELECT id, path, version, hash, proof FROM files WHERE path = ? AND deleted = 0", path)][0];
	}

	private touch(hash: string, now: number): void {
		this.ctx.storage.sql.exec("INSERT INTO contents VALUES (?, ?) ON CONFLICT (hash) DO UPDATE SET used = excluded.used", hash, now);
	}

	/** Returns false if the bucket does not have this content. */
	private touchExisting(hash: string, now: number): boolean {
		return this.ctx.storage.sql.exec("UPDATE contents SET used = ? WHERE hash = ?", now, hash).rowsWritten > 0;
	}

	/** Tells every device but the one that made the change. */
	private broadcast(message: ServerMessage, device: string): void {
		const data = JSON.stringify(message);
		for (const socket of this.ctx.getWebSockets()) {
			if (socket.readyState === WebSocket.OPEN && this.ctx.getTags(socket)[0] !== device) socket.send(data);
		}
	}
}

/** Where the bucket keeps a file's content, or one chunk of it. */
export const contentKey = (vault: string, hash: string, chunk?: number | string): string => `${vault}/files/${hash}${chunk === undefined ? "" : `/${chunk}`}`;

export const isHash = (hash: unknown): hash is string => typeof hash === "string" && /^[0-9a-f]{64}$/.test(hash);

/** Encrypted paths look like this. The server cannot check what is in them, so devices have to. */
const isPath = (path: unknown): path is string => typeof path === "string" && /^[\w-]{80,4100}$/.test(path);

/** Takes a name that a device sent. Returns null if there is none in it. */
/** People and programs point at vaults and devices by name, so each has one of its own: a second `notes` becomes `notes 2`. */
export function freeName(wanted: string, taken: (string | null)[]): string {
	const used = new Set(taken.map((name) => name?.toLowerCase()));
	let name = wanted;
	for (let number = 2; used.has(name.toLowerCase()); number++) name = `${wanted} ${number}`;
	return name;
}

export const cleanName = (name: unknown): string | null => (typeof name === "string" && name.trim().slice(0, 60)) || null;
