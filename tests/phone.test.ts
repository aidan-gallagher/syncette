import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { afterAll, beforeAll, describe, expect, inject, it } from "vitest";

import { cleanUp, Folder } from "./syncette.ts";
import { link, newVault, paths, save } from "./vault.ts";
import type { Connection } from "./vault.ts";

// The shared storage of phones has its own rules for names. This runs the command on a connected phone or emulator:
// PHONE=1 npx vitest run phone. CONTRIBUTING.md explains how to build it.
const ADB = `${process.env.ANDROID_HOME}/platform-tools/adb`;
const PROGRAM = "/data/local/tmp/syncette";
const ROOT = "/sdcard/Download/syncette-tests";
const quote = (text: string) => `'${text.replaceAll("'", "'\\''")}'`;
const shell = (...words: string[]) => execFileSync(ADB, ["shell", words.map(quote).join(" ")], { encoding: "utf8" });

class Phone {
	readonly path = `${ROOT}/${randomUUID()}`;

	async pair(vault: Connection): Promise<string> {
		return shell(PROGRAM, "connect", this.path, await link(vault), "--name", "Phone", "--no-background");
	}

	/** Syncs. Fails if a file could not sync. */
	sync = () => shell(PROGRAM, "sync", this.path);
	run = (command: string) => execFileSync(ADB, ["shell", `cd ${this.path} && ${command}`], { encoding: "utf8" });
	files = () => this.run("find . -type f -not -path './.syncette*'").trim().split("\n").filter(Boolean).map((path) => path.slice(2)).sort();
}

describe.runIf(process.env.PHONE)("on a phone's shared storage", () => {
	beforeAll(() => {
		const abi = shell("getprop", "ro.product.cpu.abi").trim() === "arm64-v8a" ? "aarch64" : "x86_64";
		const built = `target/${abi}-linux-android/debug/syncette`;
		if (!existsSync(built)) throw new Error(`Build ${built} first`);
		execFileSync(ADB, ["push", built, PROGRAM]);
		const { port } = new URL(inject("server"));
		execFileSync(ADB, ["reverse", `tcp:${port}`, `tcp:${port}`]);
		shell("mkdir", "-p", ROOT);
	});

	afterAll(() => {
		shell("rm", "-r", ROOT);
		cleanUp();
	});

	it("syncs both ways", async () => {
		const vault = await newVault();
		const laptop = await Folder.paired(vault, { "a.md": "one\ntwo\n", "folder/b.md": "b", "é.md": "é" });
		const phone = new Phone();
		await phone.pair(vault);
		expect(phone.files()).toEqual(["a.md", "folder/b.md", "é.md"]);
		phone.run("echo three >> a.md; mv folder/b.md c.md; rm é.md");
		laptop.write("a.md", "ONE\ntwo\n");
		await laptop.sync();
		phone.sync();
		await laptop.sync();
		expect(laptop.files()).toEqual({ "a.md": "ONE\ntwo\nthree\n", "c.md": "b" });
		expect(phone.run("cat a.md")).toBe("ONE\ntwo\nthree\n");
	});

	it("syncs hidden files, but never into the program's own", async () => {
		const vault = await newVault();
		const laptop = await Folder.paired(vault, { ".env": "a", ".obsidian/app.json": "{}", ".git/config": "b" });
		for (const path of [".SyncEtte/bad", ".SYNCETTEIGNORE"]) await save(vault, path, "*");
		const phone = new Phone();
		await phone.pair(vault);
		expect(phone.files()).toEqual([".env", ".git/config", ".obsidian/app.json"]);
		expect(phone.run("ls .syncette .syncetteignore 2>&1 || true")).not.toMatch(/bad|^.syncetteignore$/m);
		phone.run("echo new > .obsidian/app.json; mkdir .x; echo y > .x/.y; rm .env");
		phone.sync();
		await laptop.sync();
		expect(laptop.files()).toEqual({ ".git/config": "b", ".obsidian/app.json": "new\n", ".x/.y": "y\n" });
	});

	it("passes on a change of capitals, both ways", async () => {
		const vault = await newVault();
		const laptop = await Folder.paired(vault, { "one.md": "1", "two.md": "2", "three.md": "3" });
		const phone = new Phone();
		await phone.pair(vault);
		laptop.move("one.md", "One.md");
		await laptop.sync();
		phone.sync();
		expect(phone.files()).toEqual(["One.md", "three.md", "two.md"]);
		phone.run("mv two.md x && mv x Two.md; mv three.md x && mv x Three.md && echo more >> Three.md");
		phone.sync();
		await laptop.sync();
		expect(laptop.files()).toEqual({ "One.md": "1", "Two.md": "2", "Three.md": "3more\n" });
	});

	it("leaves out files that it cannot hold, and never deletes them elsewhere", async () => {
		const vault = await newVault();
		const files = { "what?.md": "1", "a:b.md": "2", "Same.md": "3", "same.md": "4", "Notes/a.md": "5", "notes/b.md": "6", "fine.md": "7" };
		const laptop = await Folder.paired(vault, files);
		const phone = new Phone();
		const output = await phone.pair(vault);
		expect(output).toContain("Cannot sync what?.md: this device does not allow");
		expect(output).toMatch(/Cannot sync [Ss]ame.md: this device takes its name for the same as/);
		expect(phone.files().map((path) => path.toLowerCase()).sort()).toEqual(["fine.md", "notes/a.md", "notes/b.md", "same.md"]);
		phone.run("echo new > Notes/c.md; echo edited > notes/b.md");
		// These fail, because of the files that the phone cannot hold.
		for (let round = 0; round < 2; round++) expect(() => phone.sync()).toThrow("not in sync");
		await laptop.sync();
		const now = laptop.files();
		const added = Object.keys(now).find((path) => path.toLowerCase() === "notes/c.md")!;
		expect(now).toEqual({ ...files, "notes/b.md": "edited\n", [added]: "new\n" });
		expect((await paths(vault)).length).toBe(8);

		// Once the name is possible, the file arrives.
		laptop.move("what?.md", "what.md");
		laptop.move("fine.md", "fine?.md");
		await laptop.sync();
		expect(() => phone.sync()).toThrow("not in sync");
		expect(phone.files()).toContain("what.md");
		await laptop.sync();
		expect(Object.keys(laptop.files())).toContain("fine?.md");
	});
});
