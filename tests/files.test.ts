import { randomUUID } from "node:crypto";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import type { FileInfo } from "../src/protocol.ts";
import { hashOf, sealContent, sha256 } from "./crypt.ts";
import { startServer, withSetting } from "./server.ts";
import { add, ask, call, download, newVault, paths, save, seal, upload } from "./vault.ts";

describe("saving a file", () => {
	it("needs its content first, and takes it only if it arrives in one piece", async () => {
		const vault = await newVault();
		const file = { id: randomUUID(), version: 0, path: "a.md", hash: hashOf(vault.key, "one") };
		expect(await ask(vault, "set", file)).toEqual({ saved: false, file: null, needsContent: true });
		for (const checksum of [sha256(sealContent(vault.key, "two")), "", "abc"]) expect(await upload(vault, "one", file.hash, undefined, checksum)).toBe(400);
		expect(await ask(vault, "set", file)).toMatchObject({ needsContent: true });
		expect(await upload(vault, "one")).toBe(200);
		expect(await ask(vault, "set", file)).toEqual({ saved: true, file: { ...file, version: 1 } });
		expect(await download(vault, "one")).toBe("one");
		expect(await ask(vault, "list")).toEqual([{ ...file, version: 1 }]);
	});

	it("is refused when another device was first, and says what is there now", async () => {
		const laptop = await newVault();
		const phone = await add(laptop, "Phone");
		const first = (await save(laptop, "a.md", "one")).file!;
		const second = (await save(laptop, "a.md", "two", first)).file!;
		expect(await save(phone, "a.md", "other", first)).toEqual({ saved: false, file: second });
		expect((await save(phone, "a.md", "both", second)).file).toMatchObject({ version: 3, hash: hashOf(laptop.key, "both") });
	});

	it("can be sent again when the reply was lost", async () => {
		const vault = await newVault();
		const { file } = await save(vault, "a.md", "one");
		expect(await save(vault, "a.md", "one", { ...file!, version: 0 })).toEqual({ saved: false, file });
		expect(await save(vault, "a.md", "one", file!)).toEqual({ saved: true, file });
	});

	it("moves it without its content, deletes it, and brings it back", async () => {
		const vault = await newVault();
		let file = (await save(vault, "a.md", "one")).file!;
		file = (await ask(vault, "set", { ...file, path: "b/c.md" })).file!;
		expect(file).toMatchObject({ version: 2, path: "b/c.md" });
		file = (await save(vault, "b/c.md", null, file)).file!;
		expect(file).toMatchObject({ version: 3, hash: null });
		expect(await paths(vault)).toEqual([]);
		expect((await save(vault, "b/c.md", "one more", file)).file).toMatchObject({ version: 4, path: "b/c.md" });
	});

	it("never gives two files one path", async () => {
		const vault = await newVault();
		const a = (await save(vault, "a.md", "a")).file!;
		const b = (await save(vault, "b.md", "b")).file!;
		expect(await save(vault, "a.md", "new")).toEqual({ saved: false, file: null, taken: a });
		expect(await ask(vault, "set", { ...b, path: "a.md" })).toEqual({ saved: false, file: b, taken: a });
		await save(vault, "a.md", null, a);
		expect((await save(vault, "a.md", "new")).saved).toBe(true);
	});

	it("is refused for input that makes no sense", async () => {
		const vault = await newVault();
		const file = { id: "a", version: 0, path: "a.md", hash: null };
		// A device that does not encrypt its paths gets nothing in.
		for (const path of ["a.md", "", "a".repeat(79), "/".repeat(100), "a".repeat(5000), 3 as unknown as string]) {
			expect((await call(vault, { type: "set", request: { ...file, path, proof: "" } })).reply).toEqual({ error: "Invalid path" });
		}
		await expect(ask(vault, "set", { ...file, id: "a/b" })).rejects.toThrow("Invalid file ID");
		await expect(ask(vault, "set", { ...file, hash: "abc" })).rejects.toThrow("Invalid hash");
		expect((await call(vault, { type: "set", request: { ...seal(vault.key, file), proof: "abc" } })).reply).toEqual({ error: "Invalid proof" });
		await expect(ask(vault, "nonsense" as "list")).rejects.toThrow("Update the server");
	});
});

describe("old versions", () => {
	it("are kept from before another device's change, but not every save by one device", async () => {
		const laptop = await newVault();
		const phone = await add(laptop, "Phone");
		let file: FileInfo | undefined;
		for (const text of ["1", "2", "3", "4"]) file = (await save(laptop, "a.md", text, file)).file!;
		for (const text of ["5", "6", "7"]) file = (await save(phone, "a.md", text, file)).file!;
		const versions = await ask(laptop, "versions", file!.id);
		expect(versions.map(({ device, hash }) => [device, hash])).toEqual([
			["Phone", hashOf(laptop.key, "7")],
			["Phone", hashOf(laptop.key, "5")],
			["First device", hashOf(laptop.key, "4")],
			["First device", hashOf(laptop.key, "1")],
		]);
		expect(await download(laptop, "4")).toBe("4");
	});

	it("include the last one of a deleted file", async () => {
		const vault = await newVault();
		const { file } = await save(vault, "a.md", "text");
		await save(vault, "a.md", null, file!);
		expect((await ask(vault, "versions", file!.id)).map(({ hash }) => hash)).toEqual([null, hashOf(vault.key, "text")]);
	});
});

describe("after they expire", () => {
	let server: Awaited<ReturnType<typeof startServer>>;
	beforeAll(async () => {
		server = await startServer("only-for-tests-0123456789-0123456789", [withSetting("KEEP_MS", "0"), withSetting("UNUSED_MS", "0")]);
	});
	afterAll(() => server.close());

	it("removes old versions, the names of deleted files, and content that nothing has", async () => {
		const vault = await newVault(server.origin);
		const a = (await save(vault, "a.md", "first")).file!;
		await save(vault, "a.md", "second", a);
		const b = (await save(vault, "b.md", "shared")).file!;
		await save(vault, "c.md", "shared");
		await save(vault, "b.md", null, b);
		const d = (await save(vault, "d.md", "gone")).file!;
		await save(vault, "d.md", null, d);
		expect((await ask(vault, "list")).map(({ path }) => path).sort()).toEqual(["", "", "a.md", "c.md"]);
		expect(await Promise.all(["first", "second", "shared", "gone"].map((text) => download(vault, text)))).toEqual([undefined, "second", "shared", undefined]);
		expect((await ask(vault, "versions", a.id)).map(({ hash }) => hash)).toEqual([hashOf(vault.key, "second")]);
		expect(await ask(vault, "versions", d.id)).toEqual([]);

		// The content has to come back when a file needs it again.
		expect(await ask(vault, "set", { id: "e", version: 0, path: "e.md", hash: hashOf(vault.key, "first") })).toMatchObject({ needsContent: true });
		expect((await save(vault, "e.md", "first")).saved).toBe(true);
	});
});
