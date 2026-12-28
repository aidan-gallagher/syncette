import { randomBytes, randomUUID } from "node:crypto";
import { readdirSync, statSync } from "node:fs";
import { createServer as createHttpServer } from "node:http";
import { connect, createServer } from "node:net";
import type { AddressInfo, Server, Socket } from "node:net";
import { afterAll, beforeAll, describe, expect, inject, it } from "vitest";

import { API } from "../src/protocol.ts";
import type { FileInfo, Version } from "../src/protocol.ts";
import { hashOf, newKey, openContent, openPath, prove, sealContent, sealPath } from "./crypt.ts";
import { cleanUp, Folder, json, notetide } from "./notetide.ts";
import { SERVER_KEY } from "./server.ts";
import { ask, call, link, newVault, save, sleep, until, upload } from "./vault.ts";
import type { Connection } from "./vault.ts";

afterAll(cleanUp);

const values = (address: string) => new URLSearchParams(new URL(address).hash.slice(1));

/** The same link with one of its values changed, or left out. */
function changed(address: string, name: string, value: string | null): string {
	const url = new URL(address);
	const all = values(address);
	if (value === null) all.delete(name);
	else all.set(name, value);
	url.hash = all.toString();
	return url.href;
}

/** Changes the first letter, so that it still looks like what it was. */
const spoiled = (text: string) => (text.startsWith("A") ? "B" : "A") + text.slice(1);

const connectOnce = (folder: Folder, address: string) => json(["connect", folder.path, address, "--no-background"]);
const list = async (vault: Connection) => (await call(vault, { type: "list" })).reply as { result: FileInfo[] };

it("has the format that the docs describe", () => {
	const key = Buffer.from(Array.from({ length: 32 }, (_, index) => index));
	// The engine's own tests have the same values, and so has `docs/encryption.md`.
	expect(hashOf(key, "hello")).toBe("05f734d40e09af5923981a828dc65862c492f1330277bd4aa8abc3c44671925d");
	expect(sealContent(key, "hello").toString("hex")).toBe("c49af572f9914fd905033af51d008924e98498baca");
	const file = { id: "file", version: 1, path: sealPath(key, "a.md"), hash: hashOf(key, "hello") };
	expect(prove(key, file)).toBe("veJ4qql587KFgLvTiD5zKzeX2Y1_XaCXIpm4yBrHL7E");
	expect(prove(key, { ...file, version: 2, hash: null })).toBe("G842znwKXgQSaB2I9vJt5K3ODkKKONENSIbKAGNWx0A");
	expect(file.path).toBe("deW-fFI6LuxDTfOXciEG8aMPlUEvVRUgYVZwMXc0TFbpZmT0CjOiwj32sKAQO4HFTrSPp-MEgybPYKw8");
});

describe.concurrent("what somebody else sees on this computer", () => {
	it("is nothing of the key, or of copies of notes", async () => {
		const folder = await Folder.paired(await newVault());
		expect(statSync(folder.full(".notetide")).mode & 0o777).toBe(0o700);
	});

	it("shows no text from other devices that a terminal would obey", async () => {
		const vault = await newVault();
		const folder = await Folder.paired(vault, {}, "\x1b]52;c;ZXZpbA==\x07\n  Fake line\x9b2J");
		await save(vault, "\x1b[2Jevil\nname.md", "text");
		const output = [
			(await notetide("sync", folder.path)).stdout,
			(await notetide("remove-device", "nobody", folder.path).catch((error: { stderr: string }) => ({ stdout: error.stderr }))).stdout,
		];
		expect(output[0]).toContain("evil");
		expect(output[1]).toContain("Fake line");
		for (const text of output) {
			expect(text).not.toMatch(/[\x00-\x09\x0b-\x1f\x7f-\x9f]/);
			expect(text).not.toMatch(/^(name\.md|  Fake)/m);
		}
	});
});

describe("what the server gets to see", () => {
	const words = ["Xylophonetext", "Marzipanfile", "Quokkafolder", "Platypusbinary", "Wombatedit", "Narwhalmoved", "Axolotlfolder", "Capybaradeleted", "Ocelotsecond"];
	/** Sent as it is, on purpose, to show that the search finds what is there. */
	const control = "Pangolindevice";
	/** Everything that went either way, one buffer for each direction of each connection. */
	const recorded: { fromDevice: boolean; chunks: Buffer[] }[] = [];
	const sockets = new Set<Socket>();
	const secrets: string[] = [];
	const stored: Buffer[] = [];
	const opened: string[] = [];
	let proxy: Server;
	let origin: string;
	let vault: Connection;
	let recovery: string;

	const sent = () => recorded.filter((stream) => stream.fromDevice).map((stream) => Buffer.concat(stream.chunks));
	const everything = () => [...recorded.map((stream) => Buffer.concat(stream.chunks)), ...stored];
	const found = (needle: string | Buffer, where: Buffer[]) => where.some((bytes) => bytes.includes(needle));

	/** Every way in which a key could be written. */
	const forms = (text: string) => {
		const bytes = Buffer.from(text, "base64url");
		const hex = bytes.toString("hex");
		return [text, bytes.toString("base64").replace(/=+$/, ""), hex, hex.toUpperCase(), bytes];
	};

	beforeAll(async () => {
		const { hostname, port } = new URL(inject("server"));
		proxy = createServer((near) => {
			const far = connect(Number(port), hostname);
			for (const [from, to, fromDevice] of [[near, far, true], [far, near, false]] as const) {
				const stream = { fromDevice, chunks: [] as Buffer[] };
				recorded.push(stream);
				sockets.add(from);
				from.on("error", () => {});
				from.on("data", (chunk) => stream.chunks.push(chunk));
				from.pipe(to);
			}
		});
		await new Promise<void>((resolve) => proxy.listen(0, "127.0.0.1", resolve));
		origin = `http://127.0.0.1:${(proxy.address() as AddressInfo).port}`;
		const through = async () => {
			const first = await newVault();
			return (await link(first)).replace(first.server, origin);
		};

		const a = new Folder();
		a.write("Quokkafolder/Marzipanfile.md", "Xylophonetext\n");
		a.write("Quokkafolder/picture.bin", Buffer.concat([Buffer.from([0, 255, 128]), Buffer.from("Platypusbinary"), randomBytes(2_000_000)]));
		a.write("Capybaradeleted.md", "Capybaradeleted\n");
		await notetide("connect", a.path, await through(), "--name", control, "--no-background");

		// A second device, with a pairing link that the program made itself.
		const b = new Folder();
		const pairing = (await json(["add-device", a.path])).link as string;
		secrets.push(values(pairing).get("secret")!);
		await notetide("connect", b.path, pairing, "--no-background");
		b.watch();
		await until(() => b.log.includes("Connected"));

		a.write("Quokkafolder/Marzipanfile.md", "Xylophonetext\nWombatedit\n");
		await a.sync();
		a.move("Quokkafolder/Marzipanfile.md", "Axolotlfolder/Narwhalmoved.md");
		a.delete("Capybaradeleted.md");
		await a.sync();
		await until(() => b.has("Axolotlfolder/Narwhalmoved.md") && !b.has("Capybaradeleted.md"));
		b.write("Axolotlfolder/Narwhalmoved.md", "Xylophonetext\nWombatedit\nOcelotsecond\n");
		await until(async () => (await a.sync(), a.read("Axolotlfolder/Narwhalmoved.md").includes("Ocelotsecond")));
		b.kill();

		// A third one, with the recovery code.
		recovery = (await json(["recovery-code", a.path])).recoveryCode;
		const c = new Folder();
		await notetide("connect", c.path, recovery, "--no-background");
		expect(c.files()).toEqual(a.files());

		// What the server has, asked directly.
		vault = a.access();
		const files = (await list(vault)).result;
		const versions: Version[] = [];
		for (const file of files) versions.push(...((await call(vault, { type: "versions", request: file.id })).reply as { result: Version[] }).result);
		stored.push(Buffer.from(JSON.stringify([files, versions])));
		for (const { path } of [...files, ...versions]) stored.push(Buffer.from(path, "base64url"));
		for (const hash of new Set([...files, ...versions].map((file) => file.hash).filter((hash) => hash !== null))) {
			const response = await fetch(`${vault.server}${API}/${vault.vault}/files/${hash}`, { headers: { Authorization: `Bearer ${vault.token}` } });
			const sealed = Buffer.from(await response.arrayBuffer());
			stored.push(sealed);
			opened.push(openContent(vault.key, hash, sealed).toString("latin1"));
		}
		opened.push(...versions.map((version) => openPath(vault.key, version.path)));
	}, 60_000);

	afterAll(() => {
		for (const socket of sockets) socket.destroy();
		proxy.close();
	});

	it("never gets a word of the notes or of their names", () => {
		// The search works, and looks at the right things.
		expect(found(control, sent())).toBe(true);
		expect(found(control, stored)).toBe(true);
		expect(found("PUT /v4/vaults/", sent())).toBe(true);
		expect(found(`Bearer ${vault.token}`, sent())).toBe(true);
		for (const word of words) expect(opened.some((text) => text.includes(word)), word).toBe(true);

		expect(words.filter((word) => found(word, everything()) || found(Buffer.from(word).toString("base64url"), everything()))).toEqual([]);
	});

	it("never gets the vault's key, a pairing link's secret, or the recovery code's key", () => {
		const key = vault.key.toString("base64url");
		const inCode = values(recovery).get("key")!;
		expect(Buffer.from(inCode, "base64url").subarray(0, 32)).toEqual(vault.key);
		// The other part of the recovery code is for the server, so it has to be in the recording.
		expect(found(values(recovery).get("code")!, sent())).toBe(true);
		expect(secrets).toHaveLength(1);
		for (const secret of [key, inCode, ...secrets]) {
			expect(secret.length).toBeGreaterThan(20);
			for (const form of forms(secret)) expect(found(form, everything())).toBe(false);
		}
	});
});

describe.concurrent("damaged content on the server", () => {
	const lines = (word: string) => Array.from({ length: 6000 }, (_, index) => `${word} line ${index}\n`).join("");
	const before = lines("old");
	const after = `${before}added on the first device\n`;

	it.each<[string, (key: Buffer) => Buffer]>([
		["is garbage", () => randomBytes(1000)],
		["is empty", () => Buffer.alloc(0)],
		["is cut off within a part", (key) => sealContent(key, after).subarray(0, 70_000)],
		["is cut off between parts", (key) => sealContent(key, after).subarray(0, 64 * 1024 + 16)],
		["is that of another file", (key) => sealContent(key, "another\n")],
	])("is refused when it %s", async (_, damage) => {
		const vault = await newVault();
		const a = await Folder.paired(vault, { "note.md": before, "other.md": "other\n" });
		const b = await Folder.paired(vault);
		a.write("note.md", after);
		a.write("other.md", "other\nchanged\n");
		await a.sync();
		expect(await upload(vault, after, hashOf(vault.key, after), damage(vault.key))).toBe(200);
		const server = await list(vault);
		b.write("note.md", `edited on the second device\n${before}`);
		const own = b.files();

		for (let round = 0; round < 2; round++) {
			expect(await json(["sync", b.path])).toMatchObject({ code: 1, error: "not_synced", message: "Some files are not in sync: note.md" });
			expect(b.files()).toEqual({ ...own, "other.md": "other\nchanged\n" });
			expect(b.trash()).toEqual([]);
			// Otherwise each try would fill the disk a little more.
			expect(readdirSync(b.full(".notetide/tmp"))).toEqual([]);
			expect(await list(vault)).toEqual(server);
		}
		const c = new Folder();
		expect(await connectOnce(c, await link(vault))).toMatchObject({ code: 0, state: "problems", problems: [{ path: "note.md" }] });
		expect(c.files()).toEqual({ "other.md": "other\nchanged\n" });
		expect(await list(vault)).toEqual(server);

		expect(await upload(vault, after)).toBe(200);
		await b.sync();
		await a.sync();
		await c.sync();
		const merged = `edited on the second device\n${after}`;
		for (const folder of [a, b, c]) expect(folder.files()).toEqual({ "note.md": merged, "other.md": "other\nchanged\n" });
	});
});

describe.concurrent("a server that was taken over", () => {
	type Alter = (type: string, result: any) => unknown;
	const servers: ReturnType<typeof createHttpServer>[] = [];
	afterAll(() => servers.forEach((server) => server.close()));

	/** A folder that reaches the server only through something that can change the answers. */
	async function behind(vault: Connection): Promise<{ folder: Folder; attack: (alter?: Alter) => void }> {
		let alter: Alter | undefined;
		const relay = createHttpServer(async (request, response) => {
			const chunks: Buffer[] = [];
			for await (const chunk of request) chunks.push(chunk as Buffer);
			const body = Buffer.concat(chunks);
			const headers = Object.fromEntries(["authorization", "checksum"].flatMap((name) => (request.headers[name] ? [[name, String(request.headers[name])]] : [])));
			const answer = await fetch(vault.server + request.url, { method: request.method!, headers, ...(request.method !== "GET" && { body: new Uint8Array(body) }) });
			let bytes = Buffer.from(await answer.arrayBuffer());
			if (alter && request.url!.endsWith("/call")) {
				bytes = Buffer.from(JSON.stringify({ result: alter((JSON.parse(String(body)) as { type: string }).type, (JSON.parse(String(bytes)) as { result: unknown }).result) }));
			}
			response.writeHead(answer.status, { "Content-Type": "application/json", "Content-Length": bytes.length }).end(bytes);
		});
		servers.push(relay);
		await new Promise<void>((resolve) => relay.listen(0, "127.0.0.1", resolve));
		const folder = new Folder();
		await notetide("connect", folder.path, (await link(vault)).replace(vault.server, `http://127.0.0.1:${(relay.address() as AddressInfo).port}`), "--no-background");
		return { folder, attack: (next) => (alter = next) };
	}

	const files = { "bank.md": "the real number\n", "other.md": "something else\n" };
	/** Changes the entry for `bank.md`, which is the first or second in the list. */
	const inList = (vault: Connection, change: (bank: FileInfo, other: FileInfo) => object): Alter => (type, result) => {
		if (type !== "list") return result;
		const find = (path: string) => (result as FileInfo[]).find((file) => openPath(vault.key, file.path) === path)!;
		const [bank, other] = [find("bank.md"), find("other.md")];
		return [{ ...bank, ...change(bank, other) }, other];
	};

	it.each<[string, (bank: FileInfo, other: FileInfo) => object]>([
		["puts one note's content in place of another's", (bank, other) => ({ version: bank.version + 1, hash: other.hash })],
		["does that with the other note's proof", (bank, other) => ({ version: other.version, hash: other.hash, proof: other.proof })],
		["says that a note was deleted", (bank) => ({ version: bank.version + 1, hash: null })],
		["renames a note", (bank, other) => ({ version: bank.version + 1, path: other.path })],
		["gives a note a newer version", (bank) => ({ version: bank.version + 1 })],
		["leaves out the proof", () => ({ proof: "" })],
	])("changes nothing here when it %s", async (_, change) => {
		const vault = await newVault();
		await Folder.paired(vault, files);
		const { folder, attack } = await behind(vault);
		attack(inList(vault, change));
		expect(await json(["sync", folder.path])).toMatchObject({ code: 1, error: "failed", message: expect.stringContaining("not what your devices sent") });
		expect(folder.files()).toEqual(files);
		expect(folder.trash()).toEqual([]);
		attack();
		expect(await json(["sync", folder.path])).toMatchObject({ code: 0, state: "synced" });
	});

	it("cannot bring back an old version of a note that is here", async () => {
		const vault = await newVault();
		const a = await Folder.paired(vault, files);
		const old = (await list(vault)).result;
		const { folder, attack } = await behind(vault);
		a.write("bank.md", "the new number\n");
		await a.sync();
		await folder.sync();
		expect(folder.files()).toEqual({ ...files, "bank.md": "the new number\n" });

		attack((type, result) => (type === "list" ? old : result));
		// It has a proof, because it was true once.
		expect(await json(["sync", folder.path])).toMatchObject({ code: 1, message: expect.stringContaining("bank.md") });
		expect(folder.files()["bank.md"]).toBe("the new number\n");
		folder.write("bank.md", "an edit here\n");
		expect(await json(["sync", folder.path])).toMatchObject({ code: 1, message: expect.stringContaining("bank.md") });
		expect(folder.files()["bank.md"]).toBe("an edit here\n");
		attack();
		folder.write("bank.md", "an edit here\n");
		await folder.sync();
		await a.sync();
		expect(a.read("bank.md")).toBe("an edit here\n");
	});

	it("cannot say that it saved something else than what was sent", async () => {
		const vault = await newVault();
		await Folder.paired(vault, files);
		const old = (await list(vault)).result;
		const { folder, attack } = await behind(vault);
		for (const file of [...old, null]) {
			attack((type, result) => (type === "set" ? { saved: true, file } : result));
			folder.write("bank.md", `an edit here ${file?.id}\n`);
			expect(await json(["sync", folder.path])).toMatchObject({ code: 1, message: expect.stringContaining("bank.md") });
			expect(folder.files()).toEqual({ ...files, "bank.md": `an edit here ${file?.id}\n` });
		}
		attack();
		expect(await json(["sync", folder.path])).toMatchObject({ code: 0 });
	});
});

describe.concurrent("an entry in the list that cannot be read", () => {
	const files = { "a.md": "a", "b.md": "b", "sub/c.md": "c" };

	/** Adds or renames a file with a path that was sealed with another key, as only a broken or hostile server would have. */
	async function spoil(vault: Connection, existing?: string): Promise<void> {
		const before = existing ? (await ask(vault, "list")).find((file) => file.path === existing)! : undefined;
		const change = { id: before?.id ?? randomUUID(), version: before?.version ?? 0, path: sealPath(newKey(), "evil.md"), hash: before?.hash ?? hashOf(vault.key, "a") };
		const proof = prove(vault.key, { ...change, version: change.version + 1 });
		expect((await call(vault, { type: "set", request: { ...change, proof } })).reply).toMatchObject({ result: { saved: true } });
	}

	function changeHere(folder: Folder): Record<string, string> {
		folder.write("a.md", "a changed");
		folder.delete("b.md");
		folder.write("d.md", "new");
		folder.move("sub/c.md", "c.md");
		return folder.files();
	}

	it.each([["a new file", undefined], ["a file that is here", "a.md"]])("stops syncing when it is %s", async (_, existing) => {
		const vault = await newVault();
		const folder = await Folder.paired(vault, files);
		await spoil(vault, existing);
		const server = await list(vault);
		// First as it is, then with changes that are waiting to be sent.
		for (const change of [() => folder.files(), () => changeHere(folder)]) {
			const own = change();
			expect(await json(["sync", folder.path])).toMatchObject({ code: 1, error: "failed", message: expect.stringContaining("Cannot decrypt") });
			expect(folder.files()).toEqual(own);
			expect(folder.trash()).toEqual([]);
			expect(await list(vault)).toEqual(server);
		}
	});

	it("stops a folder that is watching", async () => {
		const vault = await newVault();
		const folder = await Folder.paired(vault, files);
		folder.watch();
		await until(() => folder.log.includes("Connected"));
		await sleep(500);
		await spoil(vault);
		const server = await list(vault);
		await until(() => folder.exitCode !== null);
		expect(folder.exitCode).toBe(1);
		expect(folder.log).toContain("Cannot decrypt");
		expect(folder.files()).toEqual(files);
		expect(await list(vault)).toEqual(server);
	});
});

describe.concurrent("pairing", () => {
	it("refuses a link without a proper secret before using it up", async () => {
		const vault = await newVault();
		await save(vault, "a.md", "a");
		const good = await link(vault);
		const secret = values(good).get("secret")!;
		const folder = new Folder();
		for (const wrong of [null, "", "short", secret.slice(1), `${secret}AAAA`, "!".repeat(22), randomBytes(32).toString("base64url")]) {
			expect(await connectOnce(folder, changed(good, "secret", wrong)), String(wrong)).toMatchObject({ code: 1, message: expect.stringContaining("not a complete pairing link") });
		}
		expect(await ask(vault, "devices")).toHaveLength(1);
		expect(await connectOnce(folder, good)).toMatchObject({ code: 0, state: "synced" });
		expect(folder.files()).toEqual({ "a.md": "a" });
	});

	it("does not connect with the wrong secret", async () => {
		const vault = await newVault();
		await save(vault, "a.md", "a");
		const good = await link(vault);
		const folder = new Folder();
		folder.write("own.md", "own");
		expect(await connectOnce(folder, changed(good, "secret", randomBytes(16).toString("base64url")))).toMatchObject({ code: 1, error: "refused", message: expect.stringContaining("does not fit") });
		expect(() => folder.access()).toThrow("not connected");
		expect(await json(["sync", folder.path])).toMatchObject({ code: 1, error: "not_connected" });
		expect(folder.files()).toEqual({ "own.md": "own" });
		expect((await list(vault)).result).toHaveLength(1);
		// A new link still works.
		expect(await connectOnce(folder, await link(vault))).toMatchObject({ code: 0, state: "synced" });
	});

	it("hands out the locked key only once", async () => {
		const vault = await newVault();
		const good = await link(vault);
		const join = async () => (await fetch(`${vault.server}${API}/${vault.vault}/join`, { method: "POST", body: JSON.stringify({ code: values(good).get("code"), device: "x" }) })).json();
		expect(await join()).toMatchObject({ locked: expect.any(String) });
		const second = await join();
		expect(second).toMatchObject({ error: expect.stringContaining("already used") });
		expect(second).not.toHaveProperty("locked");
		expect(await connectOnce(new Folder(), good)).toMatchObject({ code: 1, error: "refused", message: expect.stringContaining("already used") });
	});
});

describe.concurrent("the recovery code", () => {
	const files = { "a.md": "a", "sub/b.md": "b" };

	/** Starts a vault with the program, and returns its recovery code after every device has left it. */
	async function abandoned(): Promise<string> {
		const { server } = await newVault();
		const [a, b] = [new Folder(), new Folder()];
		for (const [path, content] of Object.entries(files)) a.write(path, content);
		process.env.NOTETIDE_KEY = SERVER_KEY;
		const answer = json(["connect", a.path, server, "--name", "One", "--no-background"]);
		delete process.env.NOTETIDE_KEY;
		const connected = await answer;
		expect(connected).toMatchObject({ code: 0, state: "synced", recoveryCommand: `notetide recovery-code ${a.path}` });

		const recovery = (await json(["recovery-code", a.path])).recoveryCode as string;
		expect(recovery).toContain("/recover#");
		for (const secret of [values(recovery).get("code")!, values(recovery).get("key")!, a.access().key.toString("hex")]) expect(JSON.stringify(connected)).not.toContain(secret);

		const pairing = (await json(["add-device", a.path])).link as string;
		const joined = await json(["connect", b.path, pairing, "--name", "Two", "--no-background"]);
		expect(joined).toMatchObject({ code: 0 });
		expect(joined).not.toHaveProperty("recoveryCommand");
		expect(await json(["remove-device", "Two", a.path])).toMatchObject({ code: 0 });
		const last = a.access();
		expect(await json(["disconnect", a.path])).toMatchObject({ code: 0 });
		expect((await call(last, { type: "devices" })).status).toBe(401);
		return recovery;
	}

	it("brings all notes back after every device is gone", async () => {
		const recovery = await abandoned();
		const folder = new Folder();
		const answer = await connectOnce(folder, recovery);
		expect(answer).toMatchObject({ code: 0, state: "synced" });
		expect(answer).not.toHaveProperty("recoveryCommand");
		expect(folder.files()).toEqual(files);
		expect((await ask(folder.access(), "devices")).length).toBe(1);
	});

	it("is refused if the server's part of it was changed", async () => {
		const recovery = await abandoned();
		const folder = new Folder();
		expect(await connectOnce(folder, changed(recovery, "code", spoiled(values(recovery).get("code")!)))).toMatchObject({ code: 1, error: "refused" });
		expect(() => folder.access()).toThrow("not connected");
		expect(await connectOnce(folder, recovery)).toMatchObject({ code: 0, state: "synced" });
		expect(folder.files()).toEqual(files);
	});

	it("is refused if the key in it was changed, and the right one then works", async () => {
		const recovery = await abandoned();
		const folder = new Folder();
		expect(await connectOnce(folder, changed(recovery, "key", spoiled(values(recovery).get("key")!)))).toMatchObject({ code: 1, message: expect.stringContaining("mistake") });
		expect(folder.files()).toEqual({});
		// The same folder, now with no mistake in the code.
		expect(await connectOnce(folder, recovery)).toMatchObject({ code: 0, state: "synced" });
		expect(folder.files()).toEqual(files);
	});

	it("is refused if the key in it was changed, also when there are no notes yet", async () => {
		const vault = await newVault();
		const a = await Folder.paired(vault);
		const recovery = (await json(["recovery-code", a.path])).recoveryCode as string;
		const folder = new Folder();
		folder.write("mine.md", "mine");
		const answer = await connectOnce(folder, changed(recovery, "key", spoiled(values(recovery).get("key")!)));
		// Whatever the answer, nothing that the first device cannot read may get into the vault.
		expect(await json(["sync", a.path])).toMatchObject({ code: 0 });
		expect(answer).toMatchObject({ code: 1 });
	});
});

describe.concurrent("two devices that put different files at one path", () => {
	const paths = Array.from({ length: 8 }, (_, index) => `${index}.md`);

	async function two(files: Record<string, string>): Promise<[Folder, Folder]> {
		const vault = await newVault();
		const a = await Folder.paired(vault, files);
		return [a, await Folder.paired(vault)];
	}

	/** Both have the same files, every text is in one of them, and nothing else is. */
	async function expectBoth(a: Folder, b: Folder, texts: string[]): Promise<void> {
		for (const folder of [a, b, a]) await folder.sync();
		expect(a.files()).toEqual(b.files());
		expect(Object.values(a.files()).sort()).toEqual([...texts].sort());
	}

	const first: Record<string, (folder: Folder) => void> = {
		creates: (folder) => folder.write("z.md", "from a"),
		moves: (folder) => folder.move("x.md", "z.md"),
	};
	const second: Record<string, (folder: Folder) => void> = {
		creates: (folder) => folder.write("z.md", "from b"),
		moves: (folder) => folder.move("y.md", "z.md"),
	};

	it.each([["creates", "creates"], ["creates", "moves"], ["moves", "creates"], ["moves", "moves"]])("keeps both when one %s and the other %s", async (one, other) => {
		const [a, b] = await two({ "x.md": "was x", "y.md": "was y" });
		first[one]!(a);
		second[other]!(b);
		await a.sync();
		await b.sync();
		const texts = [one === "moves" ? "was x" : "from a", other === "moves" ? "was y" : "from b"];
		// A file that was not moved away is still there.
		if (one === "creates") texts.push("was x");
		if (other === "creates") texts.push("was y");
		await expectBoth(a, b, texts);
		expect(a.read("z.md")).toBe(texts[0]);
		expect(Object.keys(a.files()).filter((path) => path.startsWith("z (conflict "))).toHaveLength(1);
	});

	it("keeps both when they sync at the same moment", async () => {
		const [a, b] = await two({});
		for (const path of paths) {
			a.write(path, `a ${path}`);
			b.write(path, `b ${path}`);
		}
		await Promise.all([a.sync(), b.sync()]);
		for (const folder of [a, b, a]) await folder.sync();
		await expectBoth(a, b, paths.flatMap((path) => [`a ${path}`, `b ${path}`]));
	});
});
