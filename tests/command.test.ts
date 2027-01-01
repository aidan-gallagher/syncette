import { execFile } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { afterAll, afterEach, beforeEach, describe, expect, it } from "vitest";

import { cleanUp, connectFolder, Folder, json, syncette, syncetteAt, tab } from "./syncette.ts";
import { PASSWORD, startServer } from "./server.ts";
import { ask, link, newVault, startInvite, until } from "./vault.ts";

afterAll(cleanUp);

/** A computer with background services of its own. */
class Computer {
	readonly config = mkdtempSync(join(tmpdir(), "syncette-config-"));
	run = (...args: (string | { input: string })[]) => {
		const last = args.at(-1);
		const input = typeof last === "object" ? last.input : undefined;
		return json(args.filter((arg) => typeof arg === "string"), { config: this.config, input });
	};
	/** What people see. */
	say = (...args: string[]) => syncetteAt({ config: this.config }, ...args);
	/** What the Tab key offers for the last of these words. */
	tab = (...words: string[]) => tab(words, { config: this.config });
	connect = (folder: string, invite = "", ...args: string[]) => json(["connect", folder, ...(invite ? [invite] : []), ...args], { config: this.config });
	status = async () => (await this.run("status")).folders as Record<string, any>[];

	switchOff(): void {
		for (const file of readdirSync(this.config).filter((name) => name.endsWith(".pid"))) {
			try {
				process.kill(Number(readFileSync(join(this.config, file), "utf8")), "SIGKILL");
			} catch {}
		}
		rmSync(this.config, { recursive: true, force: true });
	}
}

describe("from the first computer to the last", () => {
	let server: Awaited<ReturnType<typeof startServer>>;
	let one: Computer;
	let two: Computer;
	beforeEach(async () => {
		server = await startServer();
		[one, two] = [new Computer(), new Computer()];
	});
	afterEach(async () => {
		one.switchOff();
		two.switchOff();
		await server.close();
	});

	it("connects, adds a computer, removes it, and disconnects", { timeout: 60_000 }, async () => {
		const [a, b] = [new Folder(), new Folder()];
		a.write("a.md", "a");
		expect(await one.connect(a.path, await startInvite(server.origin), "--name", "One")).toMatchObject({ code: 0, state: "synced", alreadyConnected: false, newVault: true, background: true, whenLoggedOut: true, problems: [] });
		expect(statSync(a.full(".syncette/state.db")).mode & 0o777).toBe(0o600);

		const notes = basename(a.path);
		const { invite, command } = await one.run("invite", notes);
		expect(command).toBe(`syncette connect ~/my-folder ${invite}`);
		// Nothing in it that a shell would take apart.
		expect(invite).toMatch(/^[\w:/.#=-]+$/);
		expect(await two.connect(b.path, invite, "--name", "Two")).toMatchObject({ code: 0, alreadyConnected: false, newVault: false });
		expect(b.files()).toEqual({ "a.md": "a" });
		expect(await two.connect(new Folder().path, invite)).toMatchObject({ code: 1, error: "refused", message: expect.stringMatching(/already used/) });

		// Both now sync by themselves.
		b.write("b.md", "b");
		await until(() => a.has("b.md"));
		await until(async () => (await one.status())[0]!.state === "synced");
		const [status] = await one.status();
		expect(status).toMatchObject({ path: a.path, problems: [], server: server.origin });
		expect(Math.abs(Date.parse(status!.lastSynced) - Date.now())).toBeLessThan(60_000);
		expect(status!.devices.map(({ name, thisDevice, online }: Record<string, unknown>) => [name, thisDevice, online])).toEqual([["One", true, true], ["Two", false, true]]);

		// Connecting again is harmless.
		expect(await one.connect(a.path)).toMatchObject({ code: 0, alreadyConnected: true, newVault: false, background: true });

		// Another device needs a login, and this one does not.
		expect(await one.run("disconnect", notes, "Two")).toMatchObject({ code: 1, error: "logged_out" });
		expect(await one.run("login", server.origin, { input: PASSWORD })).toMatchObject({ code: 0, server: server.origin });
		expect(await one.run("disconnect", notes, "Three")).toMatchObject({ code: 1, error: "no_such_device", next: "There is: One, Two" });
		expect(await one.run("disconnect", "other", "Two")).toMatchObject({ code: 1, error: "no_such_vault", next: `There is: ${notes}` });
		expect(await one.run("disconnect", notes, "two")).toMatchObject({ code: 0, vault: notes, device: "Two", thisComputer: false });
		await until(async () => (await two.status())[0]!.state === "removed");
		expect(await two.connect(b.path)).toMatchObject({ code: 3, error: "removed" });

		// It can come back, and still knows its files.
		expect(await two.connect(b.path, (await one.run("invite", notes)).invite, "--name", "Two")).toMatchObject({ code: 0, alreadyConnected: false });
		expect(await two.run("disconnect", notes, "Two")).toMatchObject({ code: 0, thisComputer: true, state: "not_connected" });
		expect((await one.status())[0]!.devices.map(({ name }: { name: string }) => name)).toEqual(["One"]);
		expect(await two.status()).toEqual([]);
		expect(b.files()).toEqual({ "a.md": "a", "b.md": "b" });
		expect(existsSync(b.full(".syncette"))).toBe(false);

		expect(await one.run("disconnect", notes, "One")).toMatchObject({ code: 0 });
		expect(await one.status()).toEqual([]);
		expect(a.files()).toEqual({ "a.md": "a", "b.md": "b" });
	});

	it("disconnects while the server is away", { timeout: 60_000 }, async () => {
		const folder = new Folder();
		folder.write("a.md", "a");
		await one.connect(folder.path, await startInvite(server.origin), "--name", "Laptop");
		await server.close();
		expect(await one.run("disconnect", basename(folder.path), "Laptop")).toMatchObject({ code: 0 });
		expect(await one.status()).toEqual([]);
		expect(folder.files()).toEqual({ "a.md": "a" });
	});

	it("says how to keep syncing after a logout, if the computer does not allow it", { timeout: 60_000 }, async () => {
		const folder = new Folder();
		writeFileSync(join(one.config, "no-linger"), "");
		expect(await one.connect(folder.path, await startInvite(server.origin))).toMatchObject({ code: 0, background: true, whenLoggedOut: false });
	});

	it("says what is wrong while the server is away, or the folder is gone", { timeout: 60_000 }, async () => {
		const folder = new Folder();
		await one.connect(folder.path, await startInvite(server.origin));
		await server.close();
		await until(async () => (await one.status())[0]!.state === "offline");
		expect(await one.status()).toMatchObject([{ state: "offline", devices: null }]);
		folder.delete("");
		await until(async () => (await one.status())[0]!.state === "missing");
		// Nothing is left that says what the device was called.
		expect(await one.run("disconnect", basename(folder.path), readFileSync("/etc/hostname", "utf8").trim())).toMatchObject({ code: 0 });
		expect(await one.status()).toEqual([]);
	});
});

describe("with a login", () => {
	let server: Awaited<ReturnType<typeof startServer>>;
	let computer: Computer;
	beforeEach(async () => {
		[server, computer] = [await startServer(), new Computer()];
	});
	afterEach(async () => {
		computer.switchOff();
		await server.close();
	});

	it("does all that the server's page can do", { timeout: 60_000 }, async () => {
		const parent = new Folder();
		for (const path of ["notes/a.md", "other/notes/b.md", "photos/c.md"]) parent.write(path, path);
		expect(await computer.run("create", parent.full("notes"))).toMatchObject({ code: 1, error: "logged_out", next: expect.stringContaining("syncette login") });
		expect(await computer.run("login", server.origin, { input: "wrong" })).toMatchObject({ code: 1, error: "refused", message: "That is not the password" });
		expect(await computer.run("login", server.origin, { input: "" })).toMatchObject({ code: 1, error: "no_password" });
		expect((await computer.run("status")).server).toBe(null);
		expect(await computer.run("login", server.origin, { input: `${PASSWORD}\n` })).toMatchObject({ code: 0 });
		const saved = join(computer.config, "syncette/server.json");
		expect(statSync(saved).mode & 0o777).toBe(0o600);
		expect(readFileSync(saved, "utf8")).not.toContain(PASSWORD);

		expect(await computer.run("create", parent.full("notes"), "--name", "Laptop")).toMatchObject({ code: 0, newVault: true, state: "synced" });
		expect(await computer.run("create", parent.full("notes"))).toMatchObject({ code: 1, error: "already_connected" });
		// A second vault with the name of the first gets one of its own.
		expect(await computer.run("create", parent.full("other/notes"), "--name", "Laptop")).toMatchObject({ code: 0, newVault: true });
		const elsewhere = new Computer();
		await elsewhere.connect(parent.full("photos"), await startInvite(server.origin), "--name", "Laptop");

		const status = await computer.run("status");
		expect(status.folders.map(({ vault, path }: Record<string, string>) => [vault, path])).toEqual([["notes", parent.full("notes")], ["notes 2", parent.full("other/notes")]]);
		expect(status.server).toMatchObject({ address: server.origin, vaults: [{ name: "notes", onThisComputer: true }, { name: "notes 2", onThisComputer: true }, { name: "photos", onThisComputer: false, devices: [{ name: "Laptop" }] }] });
		const text = (await computer.say("status")).stdout;
		expect(text).toMatch(/^On this computer\n  notes \(\d+ KB\), [^]+\n  notes 2 \([^]+\nAlso on your server\n  photos \(\d+ KB\)\n    Laptop, /);

		// Tab knows them too, with quotes where a shell needs them.
		expect(await computer.tab("delete", "")).toEqual(["notes", "notes\\ 2", "photos"]);
		expect(await computer.tab("delete", "notes\\ ")).toEqual(["notes\\ 2"]);
		expect(await computer.tab("delete", '"notes ')).toEqual(["notes 2"]);
		expect(await computer.tab("invite", "")).toEqual(["notes", "notes\\ 2"]);
		expect(await computer.tab("disconnect", "--json", "p")).toEqual(["photos"]);
		expect(await computer.tab("disconnect", "notes\\ 2", "")).toEqual(["Laptop"]);
		expect(await computer.tab("disconnect", "photos", "L")).toEqual(["Laptop"]);

		// Vaults and devices also go by their IDs.
		const photos = status.server.vaults[2];
		const removed = await computer.say("disconnect", photos.id, photos.devices[0].id);
		expect(removed.stdout).toContain("It was the last device, so nobody can open this vault any more");
		expect(removed.stdout).toContain("Laptop is also in: notes, notes 2");
		await until(async () => (await elsewhere.status())[0]!.state === "removed");
		expect(await computer.run("delete", "photos")).toMatchObject({ code: 0, deleted: { name: "photos" } });
		expect(await computer.run("delete", "photos")).toMatchObject({ code: 1, error: "no_such_vault" });

		// This computer does not go on about a vault that is gone.
		expect((await computer.say("delete", "notes 2")).stdout).toBe("Deleted notes 2 from the server. Your devices keep their files\n");
		expect((await computer.status()).map(({ vault }) => vault)).toEqual(["notes"]);
		expect(parent.files()).toEqual({ "notes/a.md": "notes/a.md", "other/notes/b.md": "other/notes/b.md", "photos/c.md": "photos/c.md" });
		expect((await computer.say("disconnect", "notes", "laptop")).stdout).toContain("It was the last device");
		elsewhere.switchOff();
	});

	it("still shows this computer without the server", { timeout: 60_000 }, async () => {
		const folder = new Folder();
		await computer.run("login", server.origin, { input: PASSWORD });
		await computer.run("create", folder.path);
		await server.close();
		await until(async () => (await computer.status())[0]!.state === "offline");
		expect(await computer.run("status")).toMatchObject({ code: 0, folders: [{ state: "offline" }], server: { vaults: null, problem: { error: "offline" } } });
	});
});

describe.concurrent("the command", () => {
	it("names a new vault after its folder", async () => {
		const folder = new Folder();
		const name = basename(folder.path);
		expect(await connectFolder(folder, await startInvite())).toContain(`Started a new vault, "${name}"`);
		expect(await connectFolder(new Folder(), (await json(["invite", name], { cwd: folder.path })).invite)).toContain(`Connected to "${name}"`);
		// Vaults from before they had names have none.
		const other = new Folder();
		expect(await connectFolder(other, await link(await newVault()))).toContain(`Connected ${other.path}`);
	});

	it("explains what is wrong", async () => {
		const folder = new Folder();
		expect(await json(["sync", folder.path])).toMatchObject({ code: 1, error: "not_connected", next: expect.stringContaining(`syncette connect ${folder.path}`) });
		expect(await json(["connect", folder.path])).toMatchObject({ code: 1, error: "not_connected", next: expect.stringContaining("syncette invite") });
		const good = await startInvite();
		for (const wrong of ["nonsense", new URL(good).origin, `${new URL(good).origin}/invite`, "http://example.com/invite#start=a"]) {
			expect(await json(["connect", folder.path, wrong]), wrong).toMatchObject({ code: 1, error: "not_an_invite", next: expect.stringContaining("syncette create") });
		}
		expect(await json(["connect", good])).toMatchObject({ code: 2, error: "usage", message: "The folder is missing" });
		expect(folder.files()).toEqual({});
		// In the other order, as people also type it.
		expect(await json(["connect", good, folder.path, "--no-background"])).toMatchObject({ code: 0, newVault: true });
		const vault = await newVault();
		const connected = await Folder.paired(vault);
		// It has a vault already, so another invite is not used up.
		const other = await startInvite();
		expect(await json(["connect", connected.path, other, "--no-background"])).toMatchObject({ code: 0, alreadyConnected: true });
		expect(connected.access().vault).toBe(vault.vault);
		connected.write("inner/a.md", "");
		expect(await json(["connect", connected.full("inner"), other])).toMatchObject({ message: expect.stringMatching(/is inside/) });
	});

	it("points from other words to the right command", async () => {
		expect(await json(["pair"])).toMatchObject({ code: 2, error: "unknown_command", next: 'Did you mean "syncette connect <folder> <invite>"?' });
		expect(await json(["add-device"])).toMatchObject({ next: 'Did you mean "syncette invite <vault>"?' });
		expect(await json(["dance"])).toMatchObject({ code: 2, next: expect.stringContaining("syncette --help") });
		expect(await json(["connect"])).toMatchObject({ code: 2, error: "usage" });
		await expect(syncette("revoke")).rejects.toMatchObject({ code: 2, stderr: 'There is no command called revoke\nDid you mean "syncette disconnect <vault> <device>"?\n' });
	});

	it("prints the help by itself", async () => {
		expect((await syncette()).stdout.trim()).toBe((await syncette("--help")).stdout.trim());
	});

	it("completes commands, options and folders with Tab", async () => {
		const folder = new Folder();
		folder.write("my notes/a.md", "");
		folder.write("my file.md", "");
		const commands = await tab([""]);
		expect(commands).toEqual([...(await syncette("--help")).stdout.matchAll(/^  ([a-z]+) /gm)].map(([, command]) => command).sort());
		expect(await tab(["dis"])).toEqual(["disconnect"]);
		expect(await tab(["create", "my"], { cwd: folder.path })).toEqual(["my notes"]);
		expect(await tab(["create", "--n"])).toEqual(["--name"]);
		expect(await tab(["connect", "--name", ""])).toEqual([]);
		expect(await tab(["connect", "a", ""])).toEqual([]);
		expect(await tab(["delete", ""])).toEqual([]);
	});

	it("knows the folder that it is run in, or below", async () => {
		const vault = await newVault();
		const folder = await Folder.paired(vault, { "deep/a.md": "a" }, "Laptop");
		const at = { cwd: folder.full("deep") };
		expect(await json(["status"], at)).toMatchObject({ code: 0, folders: [{ path: folder.path, state: "stopped" }] });
		expect((await json(["invite", vault.vault], at)).invite).toContain(vault.vault);
		expect(await json(["invite", vault.vault])).toMatchObject({ code: 1, error: "not_connected" });
		expect(await json(["status"])).toMatchObject({ code: 0, folders: [], server: null });
	});

	it("learns the names for a folder that was connected before it noted them", async () => {
		const folder = await Folder.paired(await newVault(undefined, "Old notes"), {}, "Laptop");
		const database = new DatabaseSync(folder.full(".syncette/state.db"));
		database.exec("DROP TABLE names");
		database.close();
		expect(await json(["disconnect", "old notes", "laptop"], { cwd: folder.path })).toMatchObject({ code: 0, vault: "Old notes", device: "Laptop", thisComputer: true });
	});

	it("does not say that all is in sync before an edit is sent", async () => {
		const folder = await Folder.paired(await newVault(), { "a.md": "a", "b.md": "b", "c.md": "c" });
		const look = async () => (await json(["status"], { cwd: folder.path })).folders[0];
		expect(await look()).toMatchObject({ state: "stopped", waiting: 0 });
		folder.write("a.md", "changed");
		folder.move("b.md", "d.md");
		folder.delete("c.md");
		folder.write("new.md", "new");
		// The move counts as a file that is gone and one that is new.
		expect(await look()).toMatchObject({ state: "stopped", waiting: 5 });
		folder.watch();
		await until(async () => (await look()).state === "synced");
		expect(await look()).toMatchObject({ waiting: 0 });
		for (let round = 0; round < 5; round++) {
			folder.write("a.md", `round ${round}`);
			expect(await look()).toMatchObject({ state: "syncing", waiting: 1 });
			await until(async () => (await look()).state === "synced");
		}
	});

	it("gives each device in a vault a name of its own", async () => {
		const vault = await newVault();
		for (const name of ["Phone", "phone", "Phone"]) await Folder.paired(vault, {}, name);
		expect((await ask(vault, "devices")).map(({ name }) => name)).toEqual(["First device", "Phone", "phone 2", "Phone 3"]);
	});

	it("lists what cannot sync", async () => {
		const folder = await Folder.paired(await newVault(), { "a.md": "a" });
		symlinkSync("a.md", folder.full("link.md"));
		folder.watch();
		await until(async () => (await json(["status"], { cwd: folder.path })).folders[0].state === "problems");
		const [status] = (await json(["status"], { cwd: folder.path })).folders;
		expect(status.problems).toEqual([{ path: "link.md", message: "links do not sync" }]);
		folder.delete("link.md");
		await until(async () => (await json(["status"], { cwd: folder.path })).folders[0].state === "synced");
	});

	it("says so without systemd", async () => {
		const folder = new Folder();
		const address = await link(await newVault());
		const { stdout } = await new Promise<{ stdout: string }>((resolve) =>
			execFile("target/debug/syncette", ["connect", folder.path, address, "--json"], { env: { HOME: tmpdir(), PATH: "" } }, (_, stdout) => resolve({ stdout })),
		);
		expect(JSON.parse(stdout)).toMatchObject({ error: "no_background", next: expect.stringContaining("syncette watch") });
	});
});
