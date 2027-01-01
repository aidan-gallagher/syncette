import { DurableObject } from "cloudflare:workers";

import { Auth, encode } from "./auth.ts";
import type { Invite } from "./auth.ts";
import type { VaultSummary } from "./vault.ts";

/** What the server knows about itself: the key it made, and which vaults it has. There is only one of these. */
export class Owner extends DurableObject<Cloudflare.Env> {
	constructor(ctx: DurableObjectState, env: Cloudflare.Env) {
		super(ctx, env);
		ctx.storage.sql.exec(`
			CREATE TABLE IF NOT EXISTS vaults (id TEXT PRIMARY KEY, added INTEGER NOT NULL);
			CREATE TABLE IF NOT EXISTS used_invites (id TEXT PRIMARY KEY, expires INTEGER NOT NULL);
		`);
	}

	key(): string {
		const { kv } = this.ctx.storage;
		let key = kv.get<string>("key");
		if (key === undefined) {
			key = encode(crypto.getRandomValues(new Uint8Array(32)));
			kv.put("key", key);
		}
		return key;
	}

	/** Starts a vault by invitation, with its first device. Returns undefined if the invitation was used before. */
	async start(invite: Invite, name: string | null, device: string): Promise<{ vault: string; id: string } | undefined> {
		const { sql } = this.ctx.storage;
		sql.exec("DELETE FROM used_invites WHERE expires < ?", Date.now());
		const { rowsWritten } = sql.exec("INSERT OR IGNORE INTO used_invites VALUES (?, ?)", invite.id, invite.expires);
		if (rowsWritten === 0) return undefined;
		const vault = crypto.randomUUID();
		this.addVault(vault);
		return { vault, id: await this.ctx.exports.FileVault.getByName(vault).start(name, device) };
	}

	/** Puts a vault on the list, unless it is there already. */
	addVault(id: string): void {
		this.ctx.storage.sql.exec("INSERT OR IGNORE INTO vaults VALUES (?, ?)", id, Date.now());
	}

	async vaults(): Promise<VaultSummary[]> {
		const ids = [...this.ctx.storage.sql.exec<{ id: string }>("SELECT id FROM vaults ORDER BY added, id")];
		return await Promise.all(ids.map(({ id }) => this.ctx.exports.FileVault.getByName(id).summary()));
	}

	hasVault(id: string): boolean {
		return [...this.ctx.storage.sql.exec("SELECT id FROM vaults WHERE id = ?", id)].length > 0;
	}

	/** It stays on the list until all of it is gone, so that its owner can try again. */
	async deleteVault(id: string): Promise<void> {
		await this.ctx.exports.FileVault.getByName(id).erase();
		this.ctx.storage.sql.exec("DELETE FROM vaults WHERE id = ?", id);
	}
}

export const theServer = (exports: Cloudflare.Exports) => exports.Owner.getByName("server");

/** The key never changes once it is made, so it is only fetched once. */
let made: string | undefined;

/** Signs with the key the server's owner gave it, or else with the one it made itself. */
export async function serverAuth(env: Cloudflare.Env, exports: Cloudflare.Exports): Promise<Auth> {
	return new Auth(env.SERVER_KEY || (made ??= await theServer(exports).key()));
}
