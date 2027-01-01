import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, it } from "vitest";

import { OWNER_API } from "../src/protocol.ts";
import { PASSWORD, startServer } from "./server.ts";
import { add, ask, call, newVault, post, read, signIn } from "./vault.ts";

const list = { type: "list" } as const;

let server: Awaited<ReturnType<typeof startServer>> | undefined;
let folder: string;
beforeEach(() => {
	folder = mkdtempSync(join(tmpdir(), "syncette-server-"));
});
afterEach(async () => {
	await server?.close();
	server = undefined;
	rmSync(folder, { recursive: true, force: true });
});

/** Starts the server again, with other secrets and what it stored before. */
async function start(secrets?: Parameters<typeof startServer>[0]): Promise<string> {
	await server?.close();
	server = await startServer(secrets, [], folder);
	return server.origin;
}

it("starts no vaults without a password, but keeps syncing", { timeout: 60_000 }, async () => {
	const vault = await newVault(await start());
	for (const password of ["", "  "]) {
		vault.server = await start({ password });
		for (const answer of [await fetch(vault.server), await post(vault.server, { password }), await post(`${vault.server}/new-vault`)]) {
			expect(answer.status).toBe(503);
			expect(await answer.text()).toContain("no password yet");
		}
		expect((await call(vault, list)).status).toBe(200);
		expect((await call(await add(vault, "Phone"), list)).status).toBe(200);
	}
});

it("leaves the choice of password to the owner", async () => {
	const origin = await start({ password: "a" });
	await expect(signIn(origin, "b")).rejects.toThrow("401");
	expect(await read(origin, await signIn(origin, "a"))).toContain("New vault");
});

it("signs everybody out when the password changes", { timeout: 60_000 }, async () => {
	let origin = await start();
	const cookie = await signIn(origin);
	const { token } = (await (await fetch(`${origin}${OWNER_API}/login`, { method: "POST", body: JSON.stringify({ password: PASSWORD }) })).json()) as { token: string };
	const vaults = async () => (await fetch(`${origin}${OWNER_API}/vaults`, { headers: { Authorization: `Bearer ${token}` } })).status;
	origin = await start();
	expect(await read(origin, cookie)).toContain("New vault");
	expect(await vaults()).toBe(200);
	origin = await start({ password: "another password" });
	expect(await vaults()).toBe(401);
	expect(await read(origin, cookie)).toContain("Sign in");
	await expect(signIn(origin)).rejects.toThrow("401");
	await signIn(origin, "another password");
});

it("keeps devices from before, on a server with a key too", { timeout: 60_000 }, async () => {
	const key = "only-for-tests-0123456789-0123456789";
	const vault = await newVault(await start({ key }));
	vault.server = await start({ key, password: "" });
	expect((await call(vault, list)).status).toBe(200);
	vault.server = await start({ key: "short" });
	await expect(ask(vault, "list")).rejects.toThrow("at least 32 characters");
});
