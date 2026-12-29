import { execFile } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { afterAll, afterEach, beforeEach, describe, expect, it } from "vitest";

import { cleanUp, connectFolder, Folder, json, syncette } from "./syncette.ts";
import { startServer } from "./server.ts";
import { ask, link, newVault, startInvite, until } from "./vault.ts";

afterAll(cleanUp);

/** A computer with background services of its own. */
class Computer {
	readonly config = mkdtempSync(join(tmpdir(), "syncette-config-"));
	run = (...args: string[]) => json(args, { config: this.config });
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

		const { invite, command } = await one.run("add-device");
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

		expect(await one.run("remove-device", "one")).toMatchObject({ code: 1, error: "this_device" });
		expect(await one.run("remove-device", "Three")).toMatchObject({ code: 1, error: "no_such_device", next: "Your devices: One, Two" });
		expect(await one.run("remove-device", "two")).toMatchObject({ code: 0, removed: { name: "Two" } });
		await until(async () => (await two.status())[0]!.state === "removed");
		expect(await two.connect(b.path)).toMatchObject({ code: 3, error: "removed" });

		// It can come back, and still knows its files.
		expect(await two.connect(b.path, (await one.run("add-device")).invite)).toMatchObject({ code: 0, alreadyConnected: false });
		expect(await two.run("disconnect", b.path)).toMatchObject({ code: 0, state: "not_connected" });
		expect(await two.status()).toEqual([]);
		expect(b.files()).toEqual({ "a.md": "a", "b.md": "b" });
		expect(existsSync(b.full(".syncette"))).toBe(false);

		expect(await one.run("disconnect", a.path)).toMatchObject({ code: 0 });
		expect(await one.status()).toEqual([]);
		expect(a.files()).toEqual({ "a.md": "a", "b.md": "b" });
	});

	it("disconnects while the server is away", { timeout: 60_000 }, async () => {
		const folder = new Folder();
		folder.write("a.md", "a");
		await one.connect(folder.path, await startInvite(server.origin));
		await server.close();
		expect(await one.run("disconnect", folder.path)).toMatchObject({ code: 0 });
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
		expect(await one.run("disconnect", folder.path)).toMatchObject({ code: 0 });
		expect(await one.status()).toEqual([]);
	});
});

describe.concurrent("the command", () => {
	it("names a new vault after its folder", async () => {
		const folder = new Folder();
		const name = basename(folder.path);
		expect(await connectFolder(folder, await startInvite())).toContain(`Started a new vault, "${name}"`);
		expect(await connectFolder(new Folder(), (await json(["add-device", folder.path])).invite)).toContain(`Connected to "${name}"`);
		// Vaults from before they had names have none.
		const other = new Folder();
		expect(await connectFolder(other, await link(await newVault()))).toContain(`Connected ${other.path}`);
	});

	it("explains what is wrong", async () => {
		const folder = new Folder();
		expect(await json(["sync", folder.path])).toMatchObject({ code: 1, error: "not_connected", next: expect.stringContaining(`syncette connect ${folder.path}`) });
		expect(await json(["connect", folder.path])).toMatchObject({ code: 1, error: "not_connected", next: expect.stringContaining("syncette add-device") });
		const good = await startInvite();
		for (const wrong of ["nonsense", new URL(good).origin, `${new URL(good).origin}/invite`, "http://example.com/invite#start=a"]) {
			expect(await json(["connect", folder.path, wrong]), wrong).toMatchObject({ code: 1, error: "not_an_invite", next: expect.stringContaining("press New vault") });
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
		expect(await json(["invite"])).toMatchObject({ next: 'Did you mean "syncette add-device"?' });
		expect(await json(["dance"])).toMatchObject({ code: 2, next: expect.stringContaining("syncette --help") });
		expect(await json(["connect"])).toMatchObject({ code: 2, error: "usage" });
		await expect(syncette("invite")).rejects.toMatchObject({ code: 2, stderr: 'There is no command called invite\nDid you mean "syncette add-device"?\n' });
	});

	it("prints the help by itself", async () => {
		expect((await syncette()).stdout.trim()).toBe((await syncette("--help")).stdout.trim());
	});

	it("needs no folder in a folder that is connected, or below it", async () => {
		const vault = await newVault();
		const folder = await Folder.paired(vault, { "deep/a.md": "a" }, "Laptop");
		const at = { cwd: folder.full("deep") };
		expect(await json(["status"], at)).toMatchObject({ code: 0, folders: [{ path: folder.path, state: "stopped" }] });
		expect((await json(["add-device"], at)).invite).toContain(vault.vault);
		expect(await json(["add-device"])).toMatchObject({ code: 1, error: "not_connected" });
		expect(await json(["status"])).toMatchObject({ code: 0, folders: [] });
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

	it("tells two devices with one name apart", async () => {
		const vault = await newVault();
		const [folder] = [await Folder.paired(vault, {}, "Laptop"), await Folder.paired(vault, {}, "Phone"), await Folder.paired(vault, {}, "Phone")];
		const ids = (await ask(vault, "devices")).filter(({ name }) => name === "Phone").map(({ id }) => id);
		expect(await json(["remove-device", "Phone", folder.path])).toMatchObject({ code: 1, error: "which_device", next: expect.stringContaining(ids.join(", ")) });
		expect(await json(["remove-device", ids[1]!, folder.path])).toMatchObject({ code: 0, removed: { id: ids[1] } });
	});

	it("lists what cannot sync", async () => {
		const folder = await Folder.paired(await newVault(), { "a.md": "a", "large.bin": Buffer.alloc(50_000_001) });
		folder.watch();
		await until(async () => (await json(["status"], { cwd: folder.path })).folders[0].state === "problems");
		const [status] = (await json(["status"], { cwd: folder.path })).folders;
		expect(status.problems).toEqual([{ path: "large.bin", message: expect.stringContaining("larger than 50 MB") }]);
		folder.delete("large.bin");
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
