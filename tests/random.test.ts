import { afterAll, describe, expect, it } from "vitest";

import { cleanUp, Folder } from "./syncette.ts";
import { newVault, paths as serverPaths, sleep } from "./vault.ts";

// More runs: RANDOM_RUNS=50 npx vitest run tests/random.test.ts. One of them again: RANDOM_RUNS=1 RANDOM_FROM=<seed>. Its timing differs, so it can end differently.
const RUNS = Number(process.env.RANDOM_RUNS ?? 2);
const FROM = Number(process.env.RANDOM_FROM ?? 1);
const STEPS = 40;
const TEXT = ["a.md", "b.md", "c.txt", "d/a.md", "d/b.md", ".h/a.md", "ignored/a.md"];
/** Edits to these replace the whole file. */
const WHOLE = ["a.png", "b.png", "c.json", "d/a.png", "d/b.png", ".b", ".h/c.json", "ignored/a.png"];

/** Gives the same numbers for the same seed (mulberry32). */
function numbers(seed: number): () => number {
	return () => {
		seed = (seed + 0x6d2b79f5) | 0;
		let mixed = Math.imul(seed ^ (seed >>> 15), 1 | seed);
		mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
		return ((mixed ^ (mixed >>> 14)) >>> 0) / 2 ** 32;
	};
}

/** Every line is one letter, repeated. Lines that have letters in common would merge into each other, and look lost. */
const LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const written = (text: string) => text.split("\n").filter((line) => line !== "");
const view = (folder: Folder) => Object.fromEntries(Object.entries(folder.files()).filter(([path]) => !path.startsWith("ignored/")));

afterAll(cleanUp);

describe("three folders where anything happens at any time", () => {
	const seeds = Array.from({ length: RUNS }, (_, index) => FROM + index);
	it.concurrent.each(seeds)("end up the same and lose no text (seed %i)", { timeout: 120_000 }, (seed) => run(seed, TEXT));
	it.concurrent.each(seeds)("end up the same and lose no other files (seed %i)", { timeout: 120_000 }, (seed) => run(seed, WHOLE));
});

async function run(seed: number, all: string[]): Promise<void> {
	const random = numbers(seed);
	const pick = <T>(list: T[]): T => list[Math.floor(random() * list.length)]!;
	const vault = await newVault();
	const folders = [
		await Folder.paired(vault, { [all[0]!]: `${"0".repeat(20)}\n`, ".syncetteignore": "ignored/\n" }),
		await Folder.paired(vault),
		await Folder.paired(vault),
	];
	for (const folder of folders) folder.watch();
	const running = new Set(folders);
	/** The lines that nobody removed, by editing or by deleting a file. */
	const kept = new Set<string>();
	const steps: string[] = [];
	let added = 0;

	for (let count = 0; count < STEPS; count++) {
		const folder = pick(folders);
		const log = (text: string) => steps.push(`${folders.indexOf(folder)} ${text}`);
		const action = random();
		const paths = Object.keys(folder.files());
		// Nothing here waits, so that a file cannot change between reading and writing it.
		if (action < 0.55) {
			const path = pick(paths.length > 0 && random() < 0.7 ? paths : all);
			const lines = (folder.has(path) ? folder.read(path) : "").split("\n");
			const at = Math.floor(random() * lines.length);
			if (lines[at] && all === TEXT && random() < 0.25) {
				log(`removes ${lines[at][0]} from ${path}`);
				kept.delete(lines[at]);
				lines.splice(at, 1);
			} else {
				const line = LETTERS[added++]!.repeat(20);
				log(`adds ${line[0]} to ${path}`);
				if (all === WHOLE) for (const old of written(lines.splice(0).join("\n"))) kept.delete(old);
				kept.add(line);
				lines.splice(at, 0, line);
			}
			folder.write(path, lines.join("\n"));
		} else if (action < 0.7 && paths.length > 0) {
			const [from, to] = [pick(paths), pick(all)];
			if (!folder.has(to)) {
				log(`moves ${from} to ${to}`);
				folder.move(from, to);
			}
		} else if (action < 0.8 && paths.length > 0) {
			const path = pick(paths);
			log(`deletes ${path}`);
			for (const line of written(folder.read(path))) kept.delete(line);
			folder.delete(path);
		} else if (action >= 0.8) {
			log(running.has(folder) ? "is killed" : "starts");
			if (running.delete(folder)) await folder.kill();
			else {
				folder.watch();
				running.add(folder);
			}
		}
		if (random() < 0.7) await sleep(random() * 400);
	}

	for (const folder of folders) await folder.kill();
	await sleep(100);
	const output: string[] = [];
	for (let round = 0; round < 4; round++) for (const folder of folders) output.push(await folder.sync());

	const story = [...steps, ...folders.map((folder, index) => `--- ${index}\n${folder.log}`), ...output].join("\n");
	const [first, ...others] = folders.map(view);
	for (const other of others) expect(other, story).toEqual(first);
	expect((await serverPaths(vault)).filter((path) => path !== ".syncetteignore"), story).toEqual(Object.keys(first!).sort());
	const everything = folders.flatMap((folder) => [...Object.values(folder.files()), ...folder.trash()]).join("\n");
	const lost = [...kept].filter((line) => !everything.includes(line));
	const repeated = Object.entries(first!).filter(([, text]) => new Set(written(text)).size < written(text).length);
	expect({ lost, repeated }, story).toEqual({ lost: [], repeated: [] });
}
