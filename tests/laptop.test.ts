import { execFileSync } from "node:child_process";
import { chmodSync, renameSync, statSync, symlinkSync, utimesSync } from "node:fs";
import { connect, createServer } from "node:net";
import type { AddressInfo, Socket } from "node:net";
import { DatabaseSync } from "node:sqlite";
import { afterAll, describe, expect, inject, it } from "vitest";

import { cleanUp, connectFolder, Folder, syncette } from "./syncette.ts";
import { ask, link, newVault, paths, save, signIn, sleep, statusOnPage, until, UNTIL_CLOSED_MS } from "./vault.ts";

afterAll(cleanUp);

/** Several folders of one vault, each with the same files. */
async function shared(count: number, files: Record<string, string | Buffer> = {}): Promise<Folder[]> {
	const vault = await newVault();
	const folders = [await Folder.paired(vault, files)];
	while (folders.length < count) folders.push(await Folder.paired(vault));
	return folders;
}

async function syncAll(...folders: Folder[]): Promise<void> {
	for (const folder of folders) await folder.sync();
}

const isCopy = (path: string) => path.includes("(conflict ");

describe.concurrent("what the server's page says", () => {
	it("says that a device is in sync only once it has everything", async () => {
		const vault = await newVault(inject("server"), "Watched vault");
		const [a, b] = [await Folder.paired(vault, { "a.md": "a", "b.md": "b", "c.md": "c" }, "Folder a"), await Folder.paired(vault, {}, "Folder b")];
		const cookie = await signIn(inject("server"));
		const status = (name: string) => statusOnPage(inject("server"), cookie, "Watched vault", name);
		expect([await status("Folder a"), await status("Folder b")]).toEqual(["Last synced just now", "Last synced just now"]);

		a.watch();
		b.watch();
		await until(async () => (await status("Folder a")) === "Fully synced" && (await status("Folder b")) === "Fully synced");
		a.write("a.md", "changed");
		a.move("b.md", "moved.md");
		a.delete("c.md");
		await until(() => b.read("a.md") === "changed" && b.has("moved.md") && !b.has("c.md"));
		await until(async () => (await status("Folder a")) === "Fully synced" && (await status("Folder b")) === "Fully synced");

		await save(vault, "new.md", "from elsewhere");
		await until(async () => b.has("new.md") && (await status("Folder b")) === "Fully synced");
		await b.kill();
		await until(async () => (await status("Folder b")) === "Last synced just now");
	});
});

describe.concurrent("syncing once", () => {
	it("merges what two folders changed in one note", async () => {
		const [a, b] = await shared(2, { "note.md": "first\n\nsecond\n" });
		a!.write("note.md", "first from a\n\nsecond\n");
		b!.write("note.md", "first\n\nsecond from b\n");
		await syncAll(a!, b!, a!);
		for (const folder of [a!, b!]) expect(folder.files()).toEqual({ "note.md": "first from a\n\nsecond from b\n" });
	});

	it("merges from its last edit even if it never heard that the server got it", async () => {
		const [a, b] = await shared(2, { "a.md": "one\n" });
		const state = () => new DatabaseSync(a!.full(".syncette/state.db"));
		let database = state();
		const { version, hash } = database.prepare("SELECT version, hash FROM files").get() as { version: number; hash: string };
		database.close();
		a!.write("a.md", "one\nmine\n");
		await a!.sync();
		// As if it had stopped before the answer came.
		database = state();
		database.prepare("UPDATE files SET version = ?, sent = hash, hash = ?").run(version, hash);
		database.close();
		await b!.sync();
		b!.write("a.md", "one\nfrom b\n");
		await b!.sync();
		a!.write("a.md", "one\nmine\nmore\n");
		await syncAll(a!, b!);
		for (const folder of [a!, b!]) expect(folder.files()).toEqual({ "a.md": "one\nfrom b\nmore\n" });
	});

	it("keeps both versions of a file that cannot be merged", async () => {
		const [a, b] = await shared(2, { "a.json": "{}", "old.txt": Buffer.from("caf\xe9", "latin1") });
		a!.write("a.json", "[1]");
		b!.write("a.json", "[2]");
		b!.write("old.txt", "utf8");
		a!.write("old.txt", Buffer.from("caf\xe9s", "latin1"));
		await syncAll(a!, b!, a!);
		expect(a!.files()).toEqual(b!.files());
		const files = Object.entries(a!.files());
		expect(files.filter(([path]) => !isCopy(path)).map(([, text]) => text)[0]).toBe("[1]");
		expect(files.filter(([path]) => isCopy(path)).map(([, text]) => text).sort()).toEqual(["[2]", "utf8"]);
	});

	it("never takes the name of a file that is there for a second version", async () => {
		const [a, b] = await shared(2, { "a.png": "old" });
		// Another device can have needed the same name in the same second.
		const names = Array.from({ length: 60 }, (_, second) => {
			const time = new Date(Date.now() + second * 1000).toISOString();
			return `a (conflict ${time.slice(0, 10)} ${time.slice(11, 19).replaceAll(":", "")}).png`;
		});
		for (const name of names) a!.write(name, name);
		await syncAll(a!, b!);
		a!.write("a.png", "from a");
		b!.write("a.png", "from b");
		await syncAll(a!, b!, a!);
		expect(a!.files()).toEqual(b!.files());
		expect(names.map((name) => a!.read(name))).toEqual(names);
		expect(Object.values(a!.files())).toEqual(expect.arrayContaining(["from a", "from b"]));
		expect(Object.keys(a!.files())).toHaveLength(names.length + 2);
	});

	it("moves, deletes and changes files of any kind", async () => {
		const picture = (name: string) => Buffer.concat([Buffer.from([0x89, 0x50, 0, 255, 128]), Buffer.from(name)]);
		const [a, b] = await shared(2, { "a.png": picture("a"), "deep/er/b.png": picture("b"), "gone.pdf": picture("c"), "empty.md": "" });
		const vault = a!;
		expect(b!.files()).toEqual(vault.files());
		b!.move("deep/er/b.png", "b.png");
		b!.delete("deep");
		b!.delete("gone.pdf");
		// Found even though neither its size nor its time tells.
		b!.write("a.png", picture("x"));
		const { atime, mtime } = statSync(a!.full("a.png"));
		utimesSync(b!.full("a.png"), atime, mtime);
		await b!.sync();
		expect(await a!.sync()).toContain("Moved deep/er/b.png to b.png here");
		expect(a!.files()).toEqual(b!.files());
		expect(Object.keys(a!.files())).toEqual(["a.png", "b.png", "empty.md"]);
		expect(a!.has("deep")).toBe(false);
		expect(a!.trash()).toEqual([picture("c").toString("utf8")]);
	});

	it("lets files swap their paths, and move on in a row", async () => {
		const [a, b] = await shared(2, { "a.md": "a", "b.md": "b", "1.md": "1", "2.md": "2" });
		a!.move("a.md", "c.md");
		a!.move("b.md", "a.md");
		a!.move("c.md", "b.md");
		a!.move("2.md", "3.md");
		a!.move("1.md", "2.md");
		await syncAll(a!, b!);
		for (const folder of [a!, b!]) expect(folder.files()).toEqual({ "a.md": "b", "b.md": "a", "2.md": "1", "3.md": "2" });
	});

	it("keeps an edit when another folder deleted or moved the file", async () => {
		const [a, b] = await shared(2, { "a.md": "a\n", "b.md": "b\n", "c.md": "c\n" });
		a!.delete("a.md");
		a!.write("b.md", "b\nedited\n");
		a!.move("c.md", "d.md");
		b!.write("a.md", "a\nedited\n");
		b!.delete("b.md");
		b!.write("c.md", "c\nedited\n");
		await syncAll(a!, b!, a!);
		for (const folder of [a!, b!]) expect(folder.files()).toEqual({ "a.md": "a\nedited\n", "b.md": "b\nedited\n", "d.md": "c\nedited\n" });
	});

	it.each([
		["a.md", undefined, {}],
		["a.png", undefined, {}],
		// An edit counts for more than a deletion.
		["a.md", "old, edited\n", { "b.md": "old, edited\n" }],
		["a.png", "old, edited\n", { "b.png": "old, edited\n" }],
	])("does not mix up a deleted %s with another one that took its path (edited: %s)", async (name, edit, kept) => {
		const [a, b] = await shared(2, { [name]: "old\n" });
		const moved = name.replace("a", "b");
		a!.delete(name);
		b!.move(name, moved);
		await b!.sync();
		if (edit) b!.write(moved, edit);
		b!.write(name, "new\n");
		await syncAll(b!, a!, b!);
		for (const folder of [a!, b!]) expect(folder.files()).toEqual({ [name]: "new\n", ...kept });
	});

	it("deletes a file that it moved and deleted, although another one is there now", async () => {
		const [a, b] = await shared(2, { "a.png": "old" });
		// As if it had stopped after it noticed the move, and before it told the server.
		const database = new DatabaseSync(a!.full(".syncette/state.db"));
		database.exec("UPDATE files SET path = 'b.png'");
		database.close();
		a!.delete("a.png");
		b!.write("b.png", "new");
		await syncAll(b!, a!, b!);
		for (const folder of [a!, b!]) expect(folder.files()).toEqual({ "b.png": "new" });
	});

	it("moves a file aside that is where another one has to go", async () => {
		const [a, b] = await shared(2, { "a.md": "a" });
		a!.move("a.md", "b.md");
		a!.write("new", "file");
		b!.write("b.md", "mine");
		b!.write("new/x.md", "folder");
		await syncAll(a!, b!, a!).catch(() => {});
		const texts = Object.values(b!.files());
		for (const text of ["a", "mine", "folder"]) expect(texts).toContain(text);
		expect(b!.read("b.md")).toBe("a");
	});

	it("joins two folders that have files already", async () => {
		const vault = await newVault();
		const a = await Folder.paired(vault, { "same.md": "same", "different.md": "a" });
		const b = await Folder.paired(vault, { "same.md": "same", "different.md": "b", "only b.md": "" });
		await a.sync();
		expect(a.files()).toEqual(b.files());
		expect(a.files()).toMatchObject({ "same.md": "same", "different.md": "a", "only b.md": "" });
		expect(Object.keys(a.files())).toHaveLength(4);
	});

	it("never sends what the ignore file covers, also from a folder that only just joined", async () => {
		const vault = await newVault();
		const a = await Folder.paired(vault, { ".syncetteignore": "Secret*\n", "secret.md": "a", "note.md": "shared" });
		const b = await Folder.paired(vault, { ".syncetteignore": "private/\n", "secret plan.md": "b", "private/x.md": "b" });
		await a.sync();
		expect(await paths(vault)).toEqual([".syncetteignore", "note.md"]);
		for (const folder of [a, b]) expect(folder.read(".syncetteignore")).toBe("Secret*\nprivate/\n");
		expect(Object.keys(b.files())).toEqual(["note.md", "private/x.md", "secret plan.md"]);

		// A file that moves to where it is ignored stays only here.
		a.move("note.md", "private/note.md");
		await syncAll(a, b);
		expect(await paths(vault)).toEqual([".syncetteignore"]);
		expect([a.has("private/note.md"), b.has("note.md")]).toEqual([true, false]);
	});

	it("syncs hidden files like any others, except its own and those that the ignore file covers", async () => {
		const files = { ".env": "a", ".git/config": "b", ".obsidian/app.json": "{}", "sub/.x/.y": "c" };
		const vault = await newVault();
		const a = await Folder.paired(vault, { ...files, ".syncetteignore": ".cache/\n", ".cache/x": "x", "sub/.syncette/state.db": "a key" });
		const b = await Folder.paired(vault);
		expect(b.files()).toEqual(files);
		expect(await paths(vault)).toEqual([...Object.keys(files), ".syncetteignore"].sort());

		b.write(".env", "changed");
		b.move(".obsidian/app.json", ".obsidian/other.json");
		b.delete(".git");
		await syncAll(b, a);
		const { ".cache/x": _, ...rest } = a.files();
		expect(rest).toEqual({ ".env": "changed", ".obsidian/other.json": "{}", "sub/.x/.y": "c" });
		expect(a.has("sub/.syncette/state.db")).toBe(true);
	});

	it("refuses a path in its own folder, however it is written", async () => {
		const vault = await newVault();
		const folder = await Folder.paired(vault);
		for (const path of [".syncette/bad", ".SYNCETTE/bad", "a/.syncette/bad", ".SyncetteIgnore", "a/../bad"]) await save(vault, path, "bad");
		await save(vault, ".good", "good");
		await folder.sync();
		expect(folder.files()).toEqual({ ".good": "good" });
		for (const path of [".syncette/bad", ".SYNCETTE", "a", ".SyncetteIgnore", "bad"]) expect(folder.has(path)).toBe(false);
	});

	it("leaves links alone", async () => {
		const vault = await newVault();
		const folder = new Folder();
		folder.write("a.md", "a");
		symlinkSync("/etc/hostname", folder.full("link.md"));
		const stdout = await connectFolder(folder, await link(vault));
		expect(stdout).toContain("Cannot sync link.md: links do not sync");
		expect(await paths(vault)).toEqual(["a.md"]);
	});

	it("syncs a file of 20 MB, and keeps the permissions of one that it changes", async () => {
		const large = Buffer.alloc(20_000_000, "0123456789abcdef-");
		const [a, b] = await shared(2, { "large.bin": large, "run.sh": "echo 1\n" });
		expect(b!.read("large.bin") === large.toString()).toBe(true);
		chmodSync(b!.full("run.sh"), 0o755);
		a!.write("run.sh", "echo 2\n");
		await syncAll(a!, b!);
		expect(b!.read("run.sh")).toBe("echo 2\n");
		expect(statSync(b!.full("run.sh")).mode & 0o777).toBe(0o755);
	});

	it("fetches files again when most of them are suddenly gone", async () => {
		const files = Object.fromEntries(Array.from({ length: 15 }, (_, index) => [`${index}.md`, `note ${index}`]));
		const [a, b] = await shared(2, files);
		for (const path of Object.keys(files).slice(0, 12)) a!.delete(path);
		expect(await a!.sync()).toContain("12 files were suddenly gone");
		await b!.sync();
		for (const folder of [a!, b!]) expect(folder.files()).toEqual(files);
	});

	it("does not follow a path that leads out of the folder", async () => {
		const vault = await newVault();
		const outside = new Folder();
		const folder = await Folder.paired(vault);
		symlinkSync(outside.path, folder.full("out"));
		await save(vault, "out/a.md", "bad");
		await folder.sync().catch(() => {});
		expect(outside.files()).toEqual({});
	});
});

describe.concurrent("watching", () => {
	async function watching(count: number, files: Record<string, string> = {}): Promise<Folder[]> {
		const folders = await shared(count, files);
		for (const folder of folders) folder.watch();
		await until(() => folders.every((folder) => folder.log.includes("Connected")));
		await sleep(500);
		return folders;
	}

	it("passes on every kind of change within a moment", async () => {
		const [a, b] = await watching(2, { "a.md": "a\n" });
		const start = Date.now();
		a!.write("a.md", "a\nb\n");
		await until(() => b!.read("a.md") === "a\nb\n");
		expect(Date.now() - start).toBeLessThan(3000);
		b!.write("new/folder/x.md", "x");
		await until(() => a!.has("new/folder/x.md"));
		renameSync(a!.full("new"), a!.full("other"));
		await until(() => b!.has("other/folder/x.md") && !b!.has("new"));
		b!.delete("other");
		await until(() => !a!.has("other"));
		b!.write(".hidden/x.json", "x");
		await until(() => a!.has(".hidden/x.json"));
		b!.write(".hidden/x.json", "y");
		await until(() => a!.read(".hidden/x.json") === "y");
		a!.write(".syncetteignore", "ignored.md\n");
		await until(() => b!.has(".syncetteignore"));
		b!.write("ignored.md", "x");
		b!.write("last.md", "x");
		await until(() => a!.has("last.md"));
		expect(a!.has("ignored.md")).toBe(false);
	});

	it("merges what was changed while one of them was off", async () => {
		const [a, b] = await watching(2, { "a.md": "one\ntwo\nthree\n" });
		await b!.kill();
		a!.write("a.md", "ONE\ntwo\nthree\n");
		b!.write("a.md", "one\ntwo\nTHREE\n");
		await until(() => a!.log.includes("Sent a.md"));
		b!.watch();
		await until(() => [a!, b!].every((folder) => folder.read("a.md") === "ONE\ntwo\nTHREE\n"));
	});

	it("keeps a version whose new lines an editor wrote over", async () => {
		const [a, b] = await watching(2, { "a.md": "one\n" });
		a!.write("a.md", "one\nfrom a\n");
		await until(() => b!.read("a.md").includes("from a"));
		await sleep(300);
		b!.write("a.md", "one\nfrom b\n");
		await until(() => a!.read("a.md") === "one\nfrom b\n");
		expect(b!.trash()).toEqual(["one\nfrom a\n"]);
	});

	it("lets nothing else sync the folder, and stops for good when the device is removed", { timeout: 60_000 }, async () => {
		const vault = await newVault();
		const folder = await Folder.paired(vault, {}, "Laptop");
		folder.watch();
		await until(() => folder.log.includes("Connected"));
		await expect(folder.sync()).rejects.toThrow(/Another syncette/);
		await ask(vault, "removeDevice", (await ask(vault, "devices")).find(({ name }) => name === "Laptop")!.id);
		await until(() => folder.exitCode === 3, UNTIL_CLOSED_MS);
	});

	it("notices when the connection died without a word", { timeout: 75_000 }, async () => {
		// Stands between a folder and the server, and can stop passing things on, as a router does that forgot a connection.
		const open = new Set<Socket>();
		const { hostname, port } = new URL(inject("server"));
		const router = createServer((near) => {
			const far = connect(Number(port), hostname);
			for (const socket of [near, far]) {
				open.add(socket);
				socket.on("error", () => {});
			}
			near.pipe(far).pipe(near);
		});
		await new Promise<void>((resolve) => router.listen(0, "127.0.0.1", resolve));
		const vault = await newVault();
		const folder = new Folder();
		const address = `http://127.0.0.1:${(router.address() as AddressInfo).port}`;
		await connectFolder(folder, (await link(vault)).replace(vault.server, address));
		folder.watch();
		await until(() => folder.log.includes("Connected"));
		await sleep(1000);
		for (const socket of open) socket.unpipe().pause();
		await save(vault, "a.md", "from another device");
		await until(() => folder.has("a.md"), 60_000);
		expect(folder.log).toContain("It stopped answering");
		await folder.kill();
		for (const socket of open) socket.destroy();
		router.close();
	});

	it("does nothing while nothing changes", async () => {
		const files = Object.fromEntries(Array.from({ length: 60 }, (_, index) => [`${index % 10}/${index}.md`, `note ${index}\n`]));
		const [a, b] = await watching(2, files);
		await sleep(2000);
		const ticks = () => execFileSync("cat", [`/proc/${a!.pid}/stat`]).toString().split(") ")[1]!.split(" ").slice(11, 13).map(Number).reduce((sum, value) => sum + value);
		const before = ticks();
		// Reading files must not count as a change.
		for (let count = 0; count < 5; count++) {
			a!.files();
			await sleep(1000);
		}
		expect(ticks() - before).toBeLessThanOrEqual(3);
		expect(b!.files()).toEqual(files);
	});
});
