import { randomUUID } from "node:crypto";
import { mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join as joinPath } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { describe, expect, inject, it } from "vitest";
import { WebSocket } from "ws";

import { API, REMOVED } from "../src/protocol.ts";
import type { FileInfo } from "../src/protocol.ts";
import { startServer, withSetting } from "./server.ts";
import { add, ask, call, create, invite, join, newVault, paths, readable, save, startInvite, until, UNTIL_CLOSED_MS, values } from "./vault.ts";
import type { Connection } from "./vault.ts";

const list = { type: "list" } as const;

/** Listens for changes, as a connected device does. */
function listen(connection: Connection) {
	const { server, vault, token } = connection;
	const socket = new WebSocket(`${server.replace("http", "ws")}${API}/${vault}/live`, { headers: { Authorization: `Bearer ${token}` } });
	const state = { open: false, code: 0, refused: 0, heard: [] as (FileInfo | "pong")[], socket };
	socket.on("open", () => (state.open = true));
	socket.on("close", (code) => (state.code = code));
	socket.on("unexpected-response", (_, response) => (state.refused = response.statusCode!));
	socket.on("error", () => {});
	socket.on("message", (data) => {
		const text = String(data);
		state.heard.push(text === "pong" ? text : readable(connection, (JSON.parse(text) as { file: FileInfo }).file));
	});
	return state;
}

describe("starting a vault", () => {
	it("needs an invite, which works once", async () => {
		const server = inject("server");
		const code = values(await startInvite()).start!;
		const [id, expires, signature] = code.split(".");
		const longer = `${id}.${Number(expires) + 1000}.${signature}`;
		// A device's invite is for its own vault only.
		const { code: other } = await invite(await newVault());
		for (const wrong of [undefined, "", "a.b.c", longer, other]) await expect(create(server, wrong, "Thief")).rejects.toThrow("401: This invite was already used, or has expired");
		await expect(join(server, randomUUID(), code, "Thief")).rejects.toThrow("already used, or has expired");
		expect(await create(server, code, "Laptop")).toHaveProperty("token");
		await expect(create(server, code, "Thief")).rejects.toThrow("already used, or has expired");
	});

	it("lets only one device in when many use one invite at once", async () => {
		const code = values(await startInvite()).start;
		const tries = await Promise.allSettled(Array.from({ length: 10 }, (_, i) => create(inject("server"), code, `Device ${i}`)));
		expect(tries.filter(({ status }) => status === "fulfilled")).toHaveLength(1);
	});

	it("keeps it separate from others", async () => {
		const [personal, work] = [await newVault(), await newVault()];
		await save(personal, "personal.md", "p");
		expect(await paths(work)).toEqual([]);
		expect((await call({ ...personal, token: work.token }, list)).status).toBe(401);
		expect((await call({ ...work, token: personal.token }, list)).status).toBe(401);
	});
});

describe("adding a device", () => {
	it("refuses codes that are made up, changed, expired, used or for another vault", async () => {
		const [one, two] = [await newVault(), await newVault()];
		const { code, secret } = await invite(one);
		const [id, expires, signature] = code.split(".");
		const longer = `${id}.${Number(expires) + 1000}.${signature}`;
		for (const [vault, wrong] of [[one, "a.b.c"], [one, ""], [one, longer], [two, code]] as const) {
			await expect(join(vault.server, vault.vault, wrong, "Thief")).rejects.toThrow("already used, or has expired");
		}
		expect((await join(one.server, one.vault, code, "Phone", secret)).key).toEqual(one.key);
		await expect(join(one.server, one.vault, code, "Thief")).rejects.toThrow("already used, or has expired");
		expect((await ask(one, "devices")).map(({ name }) => name)).toEqual(["First device", "Phone"]);
	});
});

describe("the locked key of an invite", () => {
	it("leaves the server's database when the invite is used, or runs out", { timeout: 30_000 }, async () => {
		const folder = mkdtempSync(joinPath(tmpdir(), "syncette-server-"));
		const server = await startServer({}, [withSetting("INVITE_MS", "3000", "auth")], folder);
		/** How many locked keys are in all of the server's databases, or undefined if none has a table for them. */
		const count = () => {
			let total: number | undefined;
			for (const path of readdirSync(folder, { recursive: true, encoding: "utf8" }).filter((path) => path.endsWith(".sqlite"))) {
				const database = new DatabaseSync(joinPath(folder, path), { readOnly: true });
				if (database.prepare("SELECT 1 FROM sqlite_master WHERE name = 'locked_keys'").get()) {
					total = (total ?? 0) + (database.prepare("SELECT COUNT(*) AS keys FROM locked_keys").get() as { keys: number }).keys;
				}
				database.close();
			}
			return total;
		};
		try {
			const vault = await newVault(server.origin);
			const { code, secret } = await invite(vault);
			await until(() => count() === 1);
			await join(vault.server, vault.vault, code, "Phone", secret);
			await until(() => count() === 0);
			// Nobody uses these, and nobody asks the server for anything meanwhile.
			await Promise.all([invite(vault), invite(vault)]);
			await until(() => count() === 2);
			await until(() => count() === 0);
		} finally {
			await server.close();
			rmSync(folder, { recursive: true, force: true });
		}
	});
});

describe("a live connection", () => {
	it("hears what other devices change, but not its own changes", async () => {
		const laptop = await newVault();
		const [first, second] = [listen(laptop), listen(await add(laptop, "Phone"))];
		await until(() => first.open && second.open);
		const { file } = await save(laptop, "a.md", "text");
		await until(() => second.heard.length > 0);
		for (const { socket } of [first, second]) socket.send("ping");
		await until(() => first.heard.length > 0 && second.heard.length > 1);
		expect(first.heard).toEqual(["pong"]);
		expect(second.heard).toEqual([file, "pong"]);
		for (const { socket } of [first, second]) socket.close();
	});

	it("shows its device as online, until it ends", async () => {
		const laptop = await newVault();
		const phone = await add(laptop, "Phone");
		const listed = async () => (await ask(laptop, "devices")).find(({ name }) => name === "Phone")!;
		let { added, seen, online } = await listed();
		expect({ online, synced: seen > added }).toEqual({ online: false, synced: false });
		const connected = listen(phone);
		await until(() => connected.open);
		({ added, seen, online } = await listed());
		expect({ online, synced: seen > added }).toEqual({ online: true, synced: true });
		connected.socket.close();
		await until(async () => !(await listed()).online);
	});

	it("ends at once for a device that is removed", { timeout: 60_000 }, async () => {
		const laptop = await newVault();
		const phone = await add(laptop, "Phone");
		const connected = listen(phone);
		await until(() => connected.open);
		await ask(laptop, "removeDevice", (await ask(laptop, "devices")).find(({ name }) => name === "Phone")!.id);
		await until(() => connected.code === REMOVED, UNTIL_CLOSED_MS);
		expect((await call(phone, list)).status).toBe(401);
		const again = listen(phone);
		await until(() => again.refused === 401);
	});
});

describe("access", () => {
	it("is refused without a valid token for that vault", async () => {
		const [one, two] = [await newVault(), await newVault()];
		for (const token of ["", "a.b", two.token, `${one.token}x`, one.token.replace(/^./, (c) => (c === "a" ? "b" : "a"))]) {
			expect((await call({ ...one, token }, list)).status).toBe(401);
			const connection = listen({ ...one, token });
			await until(() => connection.refused === 401);
			const file = await fetch(`${one.server}${API}/${one.vault}/files/${"0".repeat(64)}`, { headers: { Authorization: `Bearer ${token}` } });
			expect(file.status).toBe(401);
		}
	});

	it("is refused for input that makes no sense", async () => {
		const vault = await newVault();
		const send = async (path: string, body: string) =>
			(await fetch(`${vault.server}${API}${path}`, { method: "POST", headers: { Authorization: `Bearer ${vault.token}` }, body })).json();
		for (const body of ["", "not json", "null", "[]", "3"]) {
			expect(await send("", body)).toEqual({ error: expect.stringContaining("already used, or has expired") });
			expect(await send(`/${vault.vault}/join`, body)).toEqual({ error: expect.stringContaining("already used, or has expired") });
			expect(await send(`/${vault.vault}/call`, body)).toEqual({ error: expect.stringContaining("does not know this request") });
		}
		for (const path of ["", "/live", "/call", "/list"]) expect((await fetch(`${vault.server}${API}/${vault.vault}${path}`)).status).toBeGreaterThanOrEqual(400);
	});

	it("gives every device a sensible name", async () => {
		for (const [given, name] of [["  Work laptop ", "Work laptop"], [" ", "Unnamed device"], [7, "Unnamed device"], ["x".repeat(100), "x".repeat(60)]]) {
			const laptop = await create(inject("server"), values(await startInvite()).start, given as string);
			expect((await ask(laptop, "devices")).map((device) => device.name)).toEqual([name]);
		}
	});
});
