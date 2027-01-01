import { createHash, randomBytes } from "node:crypto";
import { createReadStream, existsSync, readdirSync, statSync } from "node:fs";
import { createServer } from "node:http";
import type { Server } from "node:http";
import { connect } from "node:net";
import type { AddressInfo } from "node:net";
import { afterAll, describe, expect, inject, it } from "vitest";

import { openContent } from "./crypt.ts";
import { cleanUp, connectFolder, Folder, json } from "./syncette.ts";
import { ask, fetchContent, link, newVault, paths, signIn, sleep, statusOnPage, until, uploadChunk } from "./vault.ts";
import type { Connection } from "./vault.ts";

const CHUNK = 16 * 1024 * 1024;
const relays: Server[] = [];
afterAll(() => {
	cleanUp();
	for (const relay of relays) relay.close().closeAllConnections();
});

/** A little more than three chunks. */
const film = () => randomBytes(3 * CHUNK + 1_234_567);

async function digest(folder: Folder, path: string): Promise<string> {
	const hash = createHash("sha256");
	for await (const bytes of createReadStream(folder.full(path))) hash.update(bytes as Buffer);
	return hash.digest("hex");
}
const digestOf = (bytes: Buffer) => createHash("sha256").update(bytes).digest("hex");
const holds = async (folder: Folder, path: string, content: Buffer) => folder.has(path) && statSync(folder.full(path)).size === content.length && (await digest(folder, path)) === digestOf(content);

const partials = (folder: Folder) => (existsSync(folder.full(".syncette/partial")) ? readdirSync(folder.full(".syncette/partial")) : []);

/** What a request for a chunk gets: the server's answer now, no answer until the gate opens, or a failure. */
type Gate = (method: string, chunk: number) => "pass" | "hold" | "fail";

/** Stands between a folder and the server, and notes which chunks go through. */
class Relay {
	/** The numbers of the chunks that arrived, for each way. */
	readonly chunks: Record<"PUT" | "GET", number[]> = { PUT: [], GET: [] };
	/** The kinds of the other requests. */
	readonly calls: string[] = [];
	gate: Gate = () => "pass";
	/** Answers instead of the server. */
	answer: ((type: string) => object | undefined) | undefined;
	address = "";

	static async to(vault: Connection): Promise<Relay> {
		const relay = new Relay();
		const { hostname, port } = new URL(vault.server);
		const server = createServer(async (request, response) => {
			const parts: Buffer[] = [];
			try {
				for await (const part of request) parts.push(part as Buffer);
			} catch {
				return;
			}
			const body = Buffer.concat(parts);
			const [method, chunk] = [request.method as "PUT" | "GET", request.url!.match(/\/files\/\w+\/(\d+)/)?.[1]];
			if (chunk !== undefined) {
				while (relay.gate(method, Number(chunk)) === "hold" && !response.destroyed) await sleep(20);
				if (response.destroyed) return;
				if (relay.gate(method, Number(chunk)) === "fail") return void response.writeHead(502).end();
			}
			if (request.url!.endsWith("/call")) {
				const { type } = JSON.parse(String(body)) as { type: string };
				relay.calls.push(type);
				const own = relay.answer?.(type);
				if (own) return void response.end(JSON.stringify(own));
			}
			const headers = Object.fromEntries(["authorization", "checksum"].flatMap((name) => (request.headers[name] ? [[name, String(request.headers[name])]] : [])));
			const answer = await fetch(vault.server + request.url, { method, headers, ...(method !== "GET" && { body: new Uint8Array(body) }) });
			const bytes = Buffer.from(await answer.arrayBuffer());
			response.writeHead(answer.status, { "Content-Length": bytes.length }).end(bytes, () => chunk !== undefined && answer.ok && relay.chunks[method].push(Number(chunk)));
		});
		server.on("upgrade", (request, near, head) => {
			const far = connect(Number(port), hostname);
			for (const socket of [near, far]) socket.on("error", () => {}).on("close", () => (near.destroy(), far.destroy()));
			const headers = request.rawHeaders.flatMap((name, index, all) => (index % 2 ? [] : [`${name}: ${all[index + 1]}`]));
			far.write([`GET ${request.url} HTTP/1.1`, ...headers, "", ""].join("\r\n"));
			far.write(head);
			near.pipe(far).pipe(near);
		});
		relays.push(server);
		await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
		relay.address = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
		return relay;
	}

	/** Connects a folder that reaches the server only through this. */
	async folder(vault: Connection, name?: string): Promise<Folder> {
		const folder = new Folder();
		await connectFolder(folder, (await link(vault)).replace(vault.server, this.address), name);
		return folder;
	}
}

const watching = async (...folders: Folder[]) => {
	for (const folder of folders) folder.watch();
	await until(() => folders.every((folder) => folder.log.includes("Connected")));
};

describe.concurrent("a large file", { timeout: 90_000 }, () => {
	it("arrives as it was, also when it ends with a whole chunk", async () => {
		const vault = await newVault();
		const files = { "film.mp4": film(), "whole.bin": randomBytes(4 * CHUNK), "a.md": "a" };
		const a = new Folder();
		for (const [path, content] of Object.entries(files)) a.write(path, content);
		expect(await connectFolder(a, await link(vault))).toContain("Sending film.mp4");
		expect(await paths(vault)).toEqual(["a.md", "film.mp4", "whole.bin"]);

		// The other implementation can read it, so the format is what the docs say.
		const { hash } = (await ask(vault, "list")).find(({ path }) => path === "film.mp4")!;
		const chunks = await Promise.all([0, 1, 2, 3].map(async (number) => Buffer.from(await (await fetchContent(vault, hash!, number)).arrayBuffer())));
		expect(digestOf(openContent(vault.key, hash!, Buffer.concat(chunks)))).toBe(digestOf(files["film.mp4"]));

		const b = await Folder.paired(vault);
		for (const path of ["film.mp4", "whole.bin"] as const) expect(await holds(b, path, files[path])).toBe(true);
		expect(partials(b)).toEqual([]);

		// Moving it sends nothing, and an edit arrives.
		a.move("film.mp4", "films/film.mp4");
		const edited = Buffer.concat([files["whole.bin"], Buffer.from("more")]);
		a.write("whole.bin", edited);
		await a.sync();
		await b.sync();
		expect(b.has("film.mp4")).toBe(false);
		expect(await holds(b, "films/film.mp4", files["film.mp4"])).toBe(true);
		expect(await holds(b, "whole.bin", edited)).toBe(true);
		expect(await json(["status"], { cwd: b.path })).toMatchObject({ folders: [{ waiting: 0, problems: [] }] });
	});

	it("goes on where it was when the program is stopped, both ways", async () => {
		const vault = await newVault();
		const content = film();
		const [up, down] = [await Relay.to(vault), await Relay.to(vault)];
		const [a, b] = [await up.folder(vault), await down.folder(vault)];
		down.gate = (_, chunk) => (chunk < 2 ? "pass" : "hold");
		up.gate = (_, chunk) => (chunk < 2 ? "pass" : "hold");
		a.write("film.mp4", content);
		a.watch();
		await until(() => up.chunks.PUT.length === 2);
		await sleep(200);
		await a.kill();
		expect(await paths(vault)).toEqual([]);
		up.gate = () => "pass";
		await a.sync();
		expect(up.chunks.PUT).toEqual([0, 1, 2, 3]);
		expect(await paths(vault)).toEqual(["film.mp4"]);

		b.watch();
		await until(() => down.chunks.GET.length === 2 && partials(b).length === 1 && statSync(b.full(`.syncette/partial/${partials(b)[0]}`)).size === 2 * CHUNK);
		// Only half of it is here, so nothing shows in the folder.
		expect(b.files()).toEqual({});
		await b.kill();
		down.gate = () => "pass";
		await b.sync();
		expect(down.chunks.GET).toEqual([0, 1, 2, 3]);
		expect(await holds(b, "film.mp4", content)).toBe(true);
	});

	it("does not hold up notes, either way", async () => {
		const vault = await newVault();
		const content = film();
		const [up, down] = [await Relay.to(vault), await Relay.to(vault)];
		const [a, b] = [await up.folder(vault), await down.folder(vault)];
		await watching(a, b);
		up.gate = down.gate = (_, chunk) => (chunk < 1 ? "pass" : "hold");
		a.write("film.mp4", content);
		await until(() => up.chunks.PUT.length === 1);
		a.write("from a.md", "a");
		b.write("from b.md", "b");
		await until(() => b.has("from a.md") && a.has("from b.md"), 5000);
		expect((await json(["status"], { cwd: a.path })).folders[0]).toMatchObject({ state: "syncing", waiting: 1, problems: [] });

		up.gate = () => "pass";
		await until(() => down.chunks.GET.length === 1);
		a.write("from a.md", "a again");
		b.write("from b.md", "b again");
		await until(() => b.read("from a.md") === "a again" && a.read("from b.md") === "b again", 5000);
		expect(b.has("film.mp4")).toBe(false);
		down.gate = () => "pass";
		await until(() => holds(b, "film.mp4", content));
		await until(async () => (await json(["status"], { cwd: b.path })).folders[0].state === "synced");
	});

	it("keeps a device from counting as in sync while it is on its way", async () => {
		const vault = await newVault(inject("server"), "Film vault");
		const [up, down] = [await Relay.to(vault), await Relay.to(vault)];
		const [a, b] = [await up.folder(vault, "Sender"), await down.folder(vault, "Receiver")];
		const cookie = await signIn(vault.server);
		const says = async (sender: string, receiver: string) =>
			(await statusOnPage(vault.server, cookie, "Film vault", "Sender")) === sender && (await statusOnPage(vault.server, cookie, "Film vault", "Receiver")) === receiver;
		await watching(a, b);
		await until(() => says("Fully synced", "Fully synced"));
		up.gate = down.gate = (_, chunk) => (chunk < 1 ? "pass" : "hold");
		a.write("film.mp4", film());
		await until(() => up.chunks.PUT.length === 1);
		await until(() => says("Syncing", "Fully synced"));
		up.gate = () => "pass";
		await until(() => down.chunks.GET.length === 1);
		await until(() => says("Fully synced", "Syncing"));
		down.gate = () => "pass";
		await until(() => says("Fully synced", "Fully synced"));
	});

	it("is sent as it is in the end when it changes on the way", async () => {
		const vault = await newVault();
		const relay = await Relay.to(vault);
		const a = await relay.folder(vault);
		await watching(a);
		relay.gate = (_, chunk) => (chunk < 1 ? "pass" : "hold");
		a.write("film.mp4", film());
		await until(() => relay.chunks.PUT.length === 1);
		const last = film();
		a.write("film.mp4", last);
		await sleep(500);
		relay.gate = () => "pass";
		await until(async () => (await paths(vault)).length === 1);
		const b = await Folder.paired(vault);
		expect(await holds(b, "film.mp4", last)).toBe(true);
		expect((await ask(vault, "versions", (await ask(vault, "list"))[0]!.id))).toHaveLength(1);
	});

	it("is not fetched any further once it is deleted elsewhere", async () => {
		const vault = await newVault();
		const relay = await Relay.to(vault);
		const [a, b] = [await Folder.paired(vault), await relay.folder(vault)];
		relay.gate = (_, chunk) => (chunk < 1 ? "pass" : "hold");
		await watching(b);
		a.write("film.mp4", film());
		await a.sync();
		await until(() => relay.chunks.GET.length === 1);
		a.delete("film.mp4");
		await a.sync();
		relay.gate = () => "pass";
		await until(() => partials(b).length === 0);
		await until(async () => (await json(["status"], { cwd: b.path })).folders[0].state === "synced");
		expect(b.files()).toEqual({});
		expect(relay.chunks.GET.length).toBeLessThan(4);
	});

	it("survives a connection that fails now and then", async () => {
		const vault = await newVault();
		const content = film();
		const relay = await Relay.to(vault);
		const a = await relay.folder(vault);
		let failures = 0;
		relay.gate = (_, chunk) => (chunk === 1 && failures++ < 2 ? "fail" : "pass");
		a.write("film.mp4", content);
		await a.sync();
		expect(relay.chunks.PUT).toEqual([0, 1, 2, 3]);
		failures = 0;
		const b = await relay.folder(vault);
		expect(relay.chunks.GET).toEqual([0, 1, 2, 3]);
		expect(await holds(b, "film.mp4", content)).toBe(true);
	});

	it("keeps both versions when two folders changed it, or made one each", async () => {
		const vault = await newVault();
		const [a, b] = [await Folder.paired(vault, { "log.txt": Buffer.alloc(3 * CHUNK + 5, "line\n") }), await Folder.paired(vault)];
		const [fromA, fromB, own] = [Buffer.alloc(3 * CHUNK + 10, "from a\n"), Buffer.alloc(3 * CHUNK + 15, "from b\n"), film()];
		a.write("log.txt", fromA);
		a.write("film.mp4", own);
		await a.sync();
		b.write("log.txt", fromB);
		b.write("film.mp4", "a small one");
		await b.sync();
		await a.sync();
		for (const folder of [a, b]) {
			const found = readdirSync(folder.path).filter((name) => name !== ".syncette").sort();
			expect(found).toEqual([expect.stringMatching(/^film \(conflict .*\.mp4$/), "film.mp4", expect.stringMatching(/^log \(conflict .*\.txt$/), "log.txt"]);
			expect(folder.read(found[0]!)).toBe("a small one");
			expect(await holds(folder, "film.mp4", own)).toBe(true);
			expect(await holds(folder, found[2]!, fromB)).toBe(true);
			expect(await holds(folder, "log.txt", fromA)).toBe(true);
		}
	});

	it("leaves a file alone that is where it will go, and does not keep asking the server", async () => {
		const vault = await newVault();
		const relay = await Relay.to(vault);
		const [a, b] = [await Folder.paired(vault), await relay.folder(vault)];
		relay.gate = (_, chunk) => (chunk < 1 ? "pass" : "hold");
		const content = film();
		a.write("film.mp4", content);
		await a.sync();
		b.write("film.mp4", "a small one");
		b.watch();
		await until(() => relay.chunks.GET.length === 1);
		await sleep(1000);
		expect(b.files()).toEqual({ "film.mp4": "a small one" });
		expect(relay.calls.filter((type) => type === "set")).toEqual([]);
		relay.gate = () => "pass";
		await until(() => holds(b, "film.mp4", content));
		await until(async () => (await paths(vault)).length === 2);
	});

	it("is refused when a chunk on the server is damaged, and goes on from there once it is not", async () => {
		const vault = await newVault();
		const content = film();
		const relay = await Relay.to(vault);
		const [a, b] = [await Folder.paired(vault), await relay.folder(vault)];
		a.write("film.mp4", content);
		a.write("a.md", "a");
		await a.sync();
		const { hash } = (await ask(vault, "list")).find(({ path }) => path === "film.mp4")!;
		const good = Buffer.from(await (await fetchContent(vault, hash!, 2)).arrayBuffer());
		const other = Buffer.from(await (await fetchContent(vault, hash!, 1)).arrayBuffer());
		for (const bad of [randomBytes(good.length), good.subarray(0, 65_552), other]) {
			expect(await uploadChunk(vault, hash!, 2, 4, bad)).toBe(200);
			expect(await json(["sync", b.path])).toMatchObject({ code: 1, error: "not_synced", message: "Some files are not in sync: film.mp4" });
			expect(b.files()).toEqual({ "a.md": "a" });
		}
		expect(relay.chunks.GET).toEqual([0, 1, 2, 2, 2]);
		expect(await uploadChunk(vault, hash!, 2, 4, good)).toBe(200);
		await b.sync();
		expect(relay.chunks.GET).toEqual([0, 1, 2, 2, 2, 2, 3]);
		expect(await holds(b, "film.mp4", content)).toBe(true);
	});

	it("is the only one that does not sync with a server from before there were chunks", async () => {
		const vault = await newVault();
		const relay = await Relay.to(vault);
		const a = await relay.folder(vault);
		relay.answer = (type) => (type === "chunks" ? { error: "The server does not know this request. Update the server" } : undefined);
		a.write("film.mp4", film());
		a.write("a.md", "a");
		expect(await json(["sync", a.path])).toMatchObject({ code: 1, error: "not_synced" });
		expect(await paths(vault)).toEqual(["a.md"]);
		expect(relay.chunks.PUT).toEqual([]);
		relay.answer = undefined;
		await a.sync();
		expect(await paths(vault)).toEqual(["a.md", "film.mp4"]);
	});
});
