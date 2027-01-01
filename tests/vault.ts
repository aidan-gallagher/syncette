import { randomUUID } from "node:crypto";
import { inject } from "vitest";

import { API, CHECKSUM } from "../src/protocol.ts";
import type { Call, CallReply, Calls, Change, FileInfo, SetReply } from "../src/protocol.ts";
import { hashOf, lock, newKey, openContent, openPath, prove, sealContent, sealPath, sha256, unlock } from "./crypt.ts";
import { PASSWORD } from "./server.ts";

/** What a device needs to reach its vault. */
export interface Connection {
	server: string;
	vault: string;
	token: string;
	key: Buffer;
}

async function connect(server: string, path: string, body: object): Promise<Omit<Connection, "key"> & { locked?: string }> {
	const response = await fetch(`${server}${API}${path}`, { method: "POST", body: JSON.stringify(body) });
	const reply = (await response.json()) as { vault: string; token: string; locked?: string; error?: string };
	if (reply.error) throw new Error(`${response.status}: ${reply.error}`);
	return { server, vault: reply.vault, token: reply.token, ...(reply.locked && { locked: reply.locked }) };
}

/** Sends a form as a browser does, but does not follow where that leads. */
export const post = (address: string, form: Record<string, string> = {}, headers: Record<string, string> = {}) =>
	fetch(address, { method: "POST", body: new URLSearchParams(form), headers: { "Sec-Fetch-Site": "same-origin", ...headers }, redirect: "manual" });

/** Signs in as the server's owner. Returns the cookie. */
export async function signIn(server: string, password = PASSWORD): Promise<string> {
	const response = await post(server, { password });
	if (response.status !== 303) throw new Error(`Cannot sign in: ${response.status}`);
	return response.headers.get("Set-Cookie")!.split(";")[0]!;
}

/** Returns a page of the server, as somebody with this cookie sees it. */
export const read = async (server: string, Cookie = "", path = "/") => (await fetch(server + path, { headers: { Cookie } })).text();

/** Returns what the server's page says about a device. Both names have to be the only ones like them on the page. */
export async function statusOnPage(server: string, cookie: string, vault: string, device: string): Promise<string | undefined> {
	const tile = (await read(server, cookie)).split(vault)[1]!.split("<h2>")[0]!;
	return tile.match(new RegExp(`<b>${device}</b><span class="status [a-z]*">([^<]+)<`))?.[1];
}

const sessions = new Map<string, Promise<string>>();

/** Returns the invite for a new vault that the server's page shows. */
export async function startInvite(server = inject("server")): Promise<string> {
	const ask = async () => {
		// Kept, because a server lets nobody sign in too often.
		if (!sessions.has(server)) sessions.set(server, signIn(server));
		const page = await (await post(`${server}/new-vault`, {}, { Cookie: await sessions.get(server)! })).text();
		return page.match(/syncette connect ~\/my-folder ([^<]+)</)?.[1];
	};
	const invite = await ask();
	if (invite) return invite;
	// Another server can have the same address by now.
	sessions.delete(server);
	return (await ask())!;
}

/** What is in an invite. Its code has dots of its own. */
export function values(invite: string): { start?: string; vault?: string; code?: string; secret?: string } {
	const { start, join } = Object.fromEntries(new URLSearchParams(new URL(invite).hash.slice(1)));
	if (!join) return { start };
	const parts = join.split(".");
	return { vault: parts[0], code: parts.slice(1, -1).join("."), secret: parts.at(-1) };
}

/** Starts a vault with the code of an invite. */
export const create = async (server: string, code: string | null | undefined, device: string, name?: string): Promise<Connection> => ({
	...(await connect(server, "", { code, device, name })),
	key: newKey(),
});

/** Joins with a code, and with the secret that came with it. */
export async function join(server: string, vault: string, code: string, device: string, secret = ""): Promise<Connection> {
	const { locked, ...connection } = await connect(server, `/${vault}/join`, { code, device });
	return { ...connection, key: unlock(vault, secret, locked!) };
}

export const newVault = async (server = inject("server"), name?: string) => create(server, values(await startInvite(server)).start, "First device", name);

export async function call(connection: Connection, call: Call): Promise<{ status: number; reply: CallReply }> {
	const response = await fetch(`${connection.server}${API}/${connection.vault}/call`, {
		method: "POST",
		headers: { Authorization: `Bearer ${connection.token}` },
		body: JSON.stringify(call),
	});
	return { status: response.status, reply: (await response.json()) as CallReply };
}

/** What a device does to a change before it sends it. */
export function seal(key: Buffer, change: Unproven): Change {
	const sealed = { ...change, path: sealPath(key, change.path) };
	return { ...sealed, proof: prove(key, { ...sealed, version: change.version + 1 }) };
}

type Unproven = Omit<Change, "proof">;

/** Encrypts and decrypts as a device does. */
export async function ask<Type extends keyof Calls>(connection: Connection, type: Type, request?: Type extends "set" ? Unproven : Calls[Type]["request"]): Promise<Calls[Type]["result"]> {
	const sealed = type === "set" ? seal(connection.key, request as Unproven) : request;
	const { reply } = await call(connection, { type, request: sealed } as Call);
	if ("error" in reply) throw new Error(reply.error);
	return readable(connection, reply.result) as Calls[Type]["result"];
}

/** Checks and decrypts every file in what the server says. */
export function readable<T>({ key }: Connection, value: T): T {
	return JSON.parse(JSON.stringify(value), (_, inner: FileInfo | null) => {
		if (typeof inner?.proof !== "string") return inner;
		const { proof, ...file } = inner;
		if (proof !== prove(key, file)) throw new Error("No device made this version");
		return { ...file, path: openPath(key, file.path) };
	}) as T;
}

/** Returns what goes in an invite. */
export async function invite(vault: Connection): Promise<{ code: string; secret: string }> {
	const { secret, locked } = lock(vault.key, vault.vault);
	return { code: await ask(vault, "invite", locked), secret };
}

/** Adds a device to a vault. */
export async function add(vault: Connection, device: string): Promise<Connection> {
	const { code, secret } = await invite(vault);
	return join(vault.server, vault.vault, code, device, secret);
}

/** The invite for one more device in a vault. */
export async function link(vault: Connection): Promise<string> {
	const { code, secret } = await invite(vault);
	return `${vault.server}/invite#join=${vault.vault}.${code}.${secret}`;
}

const address = ({ server, vault }: Connection, hash: string) => `${server}${API}/${vault}/files/${hash}`;

export async function upload(connection: Connection, text: string, hash = hashOf(connection.key, text), sealed = sealContent(connection.key, text), checksum = sha256(sealed)): Promise<number> {
	const headers = { Authorization: `Bearer ${connection.token}`, [CHECKSUM]: checksum };
	return (await fetch(address(connection, hash), { method: "PUT", headers, body: new Uint8Array(sealed) })).status;
}

/** Sends one chunk of a large content, encrypted before. */
export async function uploadChunk(connection: Connection, hash: string, number: number | string, count: number | string, sealed: Buffer, checksum = sha256(sealed)): Promise<number> {
	const headers = { Authorization: `Bearer ${connection.token}`, [CHECKSUM]: checksum };
	return (await fetch(`${address(connection, hash)}/${number}?of=${count}`, { method: "PUT", headers, body: new Uint8Array(sealed) })).status;
}

/** Asks for content, or for one chunk of it. */
export const fetchContent = (connection: Connection, hash: string, chunk?: number) =>
	fetch(address(connection, hash) + (chunk === undefined ? "" : `/${chunk}`), { headers: { Authorization: `Bearer ${connection.token}` } });

/** Returns undefined if the server does not have it. */
export async function download(connection: Connection, text: string): Promise<string | undefined> {
	const response = await fetchContent(connection, hashOf(connection.key, text));
	return response.ok ? openContent(connection.key, hashOf(connection.key, text), Buffer.from(await response.arrayBuffer())).toString() : undefined;
}

/** Saves a file as a device would. Leave out `before` for a new one, and `text` for a deletion. */
export async function save(connection: Connection, path: string, text: string | null, before?: FileInfo): Promise<SetReply> {
	if (text !== null) await upload(connection, text);
	return await ask(connection, "set", { id: before?.id ?? randomUUID(), version: before?.version ?? 0, path, hash: text === null ? null : hashOf(connection.key, text) });
}

export async function paths(connection: Connection): Promise<string[]> {
	return (await ask(connection, "list")).filter(({ hash }) => hash !== null).map(({ path }) => path).sort();
}

export async function until(check: () => boolean | Promise<boolean>, timeoutMs = 15_000): Promise<void> {
	const end = Date.now() + timeoutMs;
	while (!(await check())) {
		if (Date.now() > end) throw new Error("Timed out waiting");
		await sleep(20);
	}
}

/** How long to wait for the end of a live connection. The test server has a relay in front of it that passes that on ten seconds late. Without the relay, it takes a moment. */
export const UNTIL_CLOSED_MS = 40_000;

export const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
