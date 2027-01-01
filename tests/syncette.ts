import { execFile, execFileSync, spawn } from "node:child_process";
import type { ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { promisify } from "node:util";

import { link } from "./vault.ts";
import type { Connection } from "./vault.ts";

const PROGRAM = "target/debug/syncette";
execFileSync("cargo", ["build", "--quiet"], { stdio: "inherit" });

/** Has stand-ins for `systemctl` and `loginctl` first, and its own settings, so that tests leave this computer's own services alone. */
const env = (config: string) => ({ ...process.env, PATH: `${resolve("tests/bin")}:${process.env.PATH}`, XDG_CONFIG_HOME: config });
const noServices = mkdtempSync(join(tmpdir(), "syncette-config-"));

const run = promisify(execFile);

export const syncetteAt = ({ config = noServices, cwd = tmpdir() }, ...args: string[]) => run(resolve(PROGRAM), args, { env: env(config), cwd });
export const syncette = (...args: string[]) => syncetteAt({}, ...args);

/** Runs the program with `--json`, and returns what it printed and the code that it ended with. */
export async function json(args: string[], { config = noServices, cwd = tmpdir(), input = "" }: { config?: string; cwd?: string; input?: string | undefined } = {}) {
	const running = run(resolve(PROGRAM), [...args, "--json"], { env: env(config), cwd });
	// Most commands read nothing, and can be done before this is written.
	running.child.stdin?.on("error", () => {}).end(input);
	const { stdout, code } = await running.then(
		({ stdout }) => ({ stdout, code: 0 }),
		(error: { stdout: string; code: number }) => error,
	);
	return { ...(JSON.parse(stdout) as Record<string, any>), code } as Record<string, any> & { code: number };
}

/** What bash offers when somebody presses Tab at the end of these words, which come after `syncette`. */
export async function tab(words: string[], { config = noServices, cwd = tmpdir() } = {}): Promise<string[]> {
	const script = 'source "$1"; shift; COMP_WORDS=("$@"); COMP_CWORD=$(($# - 1)); _syncette; ((${#COMPREPLY[@]})) && printf "%s\\n" "${COMPREPLY[@]}"; true';
	const { stdout } = await run("bash", ["-c", script, "bash", resolve("packaging/completion.bash"), resolve(PROGRAM), ...words], { env: env(config), cwd });
	return [...new Set(stdout.split("\n").filter(Boolean))].sort();
}

/** Connects a folder, and does not sync it in the background. Returns what the program printed. */
export const connectFolder = async (folder: Folder, invite: string, name = "Folder") =>
	(await syncette("connect", folder.path, invite, "--name", name, "--no-background")).stdout;

const everyFolder: Folder[] = [];

/** Stops everything that a test file started, and removes its folders. */
export function cleanUp(): void {
	for (const folder of everyFolder) {
		void folder.kill();
		rmSync(folder.path, { recursive: true, force: true });
	}
	rmSync(noServices, { recursive: true, force: true });
}

/** A folder that syncs with the real program. */
export class Folder {
	readonly path = mkdtempSync(join(tmpdir(), "syncette-"));
	/** What `watch` printed. */
	log = "";
	private process: ChildProcess | undefined;

	constructor() {
		everyFolder.push(this);
	}

	static async paired(vault: Connection, files: Record<string, string | Buffer> = {}, name = "Folder"): Promise<Folder> {
		const folder = new Folder();
		for (const [path, content] of Object.entries(files)) folder.write(path, content);
		await connectFolder(folder, await link(vault), name);
		return folder;
	}

	full = (path: string) => join(this.path, path);
	has = (path: string) => existsSync(this.full(path));
	read = (path: string) => readFileSync(this.full(path), "utf8");

	write(path: string, content: string | Buffer): void {
		mkdirSync(dirname(this.full(path)), { recursive: true });
		writeFileSync(this.full(path), content);
	}

	move(from: string, to: string): void {
		mkdirSync(dirname(this.full(to)), { recursive: true });
		renameSync(this.full(from), this.full(to));
	}

	delete = (path: string) => rmSync(this.full(path), { recursive: true });

	/** Every file with its content, but not the ignore file. Does not look in the program's own folder, where it can remove things at any time. */
	files(folder = ""): Record<string, string> {
		const paths = (folder: string): string[] =>
			readdirSync(this.full(folder), { withFileTypes: true })
				.filter(({ name }) => !name.startsWith(".syncette"))
				.flatMap((entry) => (entry.isDirectory() ? paths(join(folder, entry.name)) : [join(folder, entry.name)]));
		return Object.fromEntries(paths(folder).sort().map((path) => [path, this.read(path)]));
	}

	trash = () => (this.has(".syncette/trash") ? Object.values(this.files(".syncette/trash")) : []);

	/** What the program stored to reach the vault, with the key. */
	access(): Connection {
		const database = new DatabaseSync(this.full(".syncette/state.db"));
		const row = database.prepare("SELECT server, vault, token, key FROM access").get() as (Omit<Connection, "key"> & { key: Uint8Array }) | undefined;
		database.close();
		if (!row) throw new Error("This folder is not connected");
		return { ...row, key: Buffer.from(row.key) };
	}

	/** Returns what the program printed. */
	sync = async () => (await syncette("sync", this.path)).stdout;

	watch(): void {
		const child = spawn(PROGRAM, ["watch", this.path]);
		this.process = child;
		for (const output of [child.stdout, child.stderr]) output.on("data", (data) => (this.log += String(data)));
	}

	get pid(): number | undefined {
		return this.process?.pid;
	}

	/** The code that `watch` ended with, or null while it runs. */
	get exitCode(): number | null | undefined {
		return this.process?.exitCode;
	}

	/** Stops `watch` at once, as a power cut would. Resolves when it is gone, because until then it can still hold the folder. */
	async kill(): Promise<void> {
		const child = this.process;
		this.process = undefined;
		if (!child || child.exitCode !== null || child.signalCode !== null) return;
		const gone = new Promise((resolve) => child.once("exit", resolve));
		child.kill("SIGKILL");
		await gone;
	}
}
