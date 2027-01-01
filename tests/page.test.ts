import { mkdtempSync, readdirSync, rmSync } from "node:fs";
import { request } from "node:http";
import { tmpdir } from "node:os";
import { join as joinPath } from "node:path";
import { DatabaseSync } from "node:sqlite";

import { afterEach, describe, expect, inject, it } from "vitest";
import { WebSocket } from "ws";

import { API, CHECKSUM, OWNER_API, REMOVED } from "../src/protocol.ts";
import { hashOf, sealContent, sha256 } from "./crypt.ts";
import { PASSWORD, startServer, withSetting } from "./server.ts";
import { add, ask, call, create, download, invite, join, newVault, post, read, save, signIn, startInvite, upload, values } from "./vault.ts";

describe("the server's page", () => {
	it("lets only the owner in", async () => {
		const server = inject("server");
		await newVault(server, "Secret plans");
		const cookie = await signIn(server);
		expect(await read(server, cookie)).toContain("Secret plans");

		const [expires, signature] = cookie.split("=")[1]!.split(".");
		for (const wrong of ["", "__Host-session=", "__Host-session=1.2", `__Host-session=${Number(expires) + 1}.${signature}`, `x${cookie}`]) {
			expect(await read(server, wrong)).toContain("Sign in");
			expect(await read(server, wrong)).not.toContain("Secret plans");
			expect(await (await post(`${server}/new-vault`, {}, { Cookie: wrong })).text()).not.toContain("/invite#");
		}
		for (const password of ["", "wrong", `${PASSWORD}x`, PASSWORD.toUpperCase()]) expect((await post(server, { password })).status).toBe(401);
	});

	it("takes nothing from other sites", async () => {
		const server = inject("server");
		const Cookie = await signIn(server);
		for (const site of ["cross-site", "same-site", "none", ""]) {
			const answer = await post(`${server}/new-vault`, {}, { Cookie, "Sec-Fetch-Site": site });
			expect(answer.status).toBe(403);
			expect(await answer.text()).not.toContain("/invite#");
		}
		// Opening the address is not pressing the button.
		expect(await read(server, Cookie, "/new-vault")).not.toContain("/invite#");
	});

	it("keeps the cookie from scripts and other sites", async () => {
		const cookie = (await post(inject("server"), { password: PASSWORD })).headers.get("Set-Cookie");
		for (const part of ["__Host-", "Secure", "HttpOnly", "SameSite=Strict", "Path=/"]) expect(cookie).toContain(part);
	});
});

describe("a server of its own", () => {
	let server: Awaited<ReturnType<typeof startServer>>;
	afterEach(() => server.close());
	const start = async (...args: Parameters<typeof startServer>) => (server = await startServer(...args)).origin;

	it("lists the vaults, with their devices and sizes", async () => {
		const origin = await start();
		const page = async () => read(origin, cookie);
		const cookie = await signIn(origin);
		expect(await page()).toContain("Start your first vault");

		const notes = await newVault(origin, " <b>notes</b> ");
		await add(notes, "Tom & Jerry's phone");
		await save(notes, "a.md", "a");
		await upload(notes, "x".repeat(1_500_000));
		await newVault(origin);
		const text = await page();
		expect(text).toContain('<h2>&#60;b&#62;notes&#60;/b&#62;</h2><span class="size"><small>Vault size</small>1.5 MB</span>');
		expect(text).toContain('<h2>Unnamed vault</h2><span class="size"><small>Vault size</small>0 KB</span>');
		expect(text).toContain("<b>Tom &#38; Jerry&#39;s phone</b>");
		expect(text).not.toContain("<b>notes");
	});

	it("offers a new vault to a phone and a computer, whatever the browser says it is", async () => {
		const server = await start();
		const page = await (await post(`${server}/new-vault`, {}, { Cookie: await signIn(server) })).text();
		const invite = page.match(/syncette connect ~\/my-folder ([^<]+)</)![1]!;
		expect(page).toContain(`href="${invite.replace("http", "syncette")}"`);
		expect(await read(server, "", "/invite")).toMatch(/Open the Syncette app[^]*Run this, with your own folder/);
	});

	it("says which devices have everything, by what they said themselves", async () => {
		const origin = await start();
		const cookie = await signIn(origin);
		const status = async () => [...(await read(origin, cookie)).matchAll(/<span class="status [a-z]*">([^<]+)</g)].map(([, text]) => text);
		const laptop = await newVault(origin);
		expect(await status()).toEqual(["Not synced yet"]);
		const { file } = await save(laptop, "a.md", "a");
		expect(await status()).toEqual(["Last seen just now"]);
		await ask(laptop, "synced", { total: 1, stuck: false, kind: "laptop" });
		expect(await status()).toEqual(["Last synced just now"]);

		const socket = new WebSocket(`${origin.replace("http", "ws")}${API}/${laptop.vault}/live`, { headers: { Authorization: `Bearer ${laptop.token}` } });
		await new Promise((resolve) => socket.once("open", resolve));
		expect(await status()).toEqual(["Fully synced"]);
		await save(laptop, "a.md", "b", file!);
		expect(await status()).toEqual(["Syncing"]);
		await ask(laptop, "synced", { total: 2, stuck: false, kind: "laptop" });
		expect(await status()).toEqual(["Fully synced"]);
		await ask(laptop, "synced", { total: null, stuck: false, kind: "laptop" });
		expect(await status()).toEqual(["Syncing"]);
		await ask(laptop, "synced", { total: null, stuck: true, kind: "laptop" });
		expect(await status()).toEqual(["Some files can’t sync"]);
		await expect(ask(laptop, "synced", { total: -1, stuck: false, kind: "laptop" })).rejects.toThrow("Invalid");
		socket.close();
	});

	it("removes a device", async () => {
		const origin = await start();
		const Cookie = await signIn(origin);
		const laptop = await newVault(origin, "Notes");
		const phone = await add(laptop, "Lost phone");
		const address = `/vault/${laptop.vault}`;
		expect(await read(origin, Cookie)).toContain(`action="${address}"`);
		const { id } = (await ask(laptop, "devices")).find(({ name }) => name === "Lost phone")!;
		expect(await read(origin, Cookie)).toContain(`name="remove" value="${id}"`);
		expect(await read(origin, Cookie)).not.toContain("It is the last device");

		await post(origin + address, { remove: id });
		expect((await post(origin + address, { remove: id }, { Cookie, "Sec-Fetch-Site": "cross-site" })).status).toBe(403);
		expect((await call(phone, { type: "list" })).status).toBe(200);

		expect((await post(origin + address, { remove: id }, { Cookie })).headers.get("Location")).toBe("/");
		expect((await call(phone, { type: "list" })).status).toBe(401);
		expect((await call(laptop, { type: "list" })).status).toBe(200);
		expect(await read(origin, Cookie)).not.toContain("Lost phone");
		expect(await read(origin, Cookie)).toContain("It is the last device");
	});

	it("deletes a vault with all that is in it, and no other", { timeout: 60_000 }, async () => {
		const folder = mkdtempSync(joinPath(tmpdir(), "syncette-server-"));
		// So few at a time that it takes several rounds.
		const origin = await start({}, [withSetting("MAX_REMOVED", "2")], folder);
		const Cookie = await signIn(origin);
		const [doomed, other] = [await newVault(origin, "My notes"), await newVault(origin, "Other")];
		for (const text of ["a", "b", "c", "d", "e"]) await save(doomed, `${text}.md`, text);
		await save(other, "a.md", "a");
		const unused = await invite(doomed);
		const address = `${origin}/vault/${doomed.vault}`;
		const socket = new WebSocket(`${origin.replace("http", "ws")}${API}/${doomed.vault}/live`, { headers: { Authorization: `Bearer ${doomed.token}` } });
		const closed = new Promise((resolve) => socket.once("close", resolve));
		await new Promise((resolve) => socket.once("open", resolve));

		await post(address, {}, { Cookie });
		await post(address, { delete: "" });
		expect((await post(address, { delete: "" }, { Cookie, "Sec-Fetch-Site": "cross-site" })).status).toBe(403);
		expect(await download(doomed, "a")).toBe("a");

		// One upload is half done when the vault goes.
		const sealed = Buffer.from(sealContent(doomed.key, "f".repeat(200_000)));
		const upload = request(`${origin}${API}/${doomed.vault}/files/${hashOf(doomed.key, "f".repeat(200_000))}`, {
			method: "PUT",
			headers: { Authorization: `Bearer ${doomed.token}`, [CHECKSUM]: sha256(sealed), "Content-Length": sealed.length },
		});
		const uploaded = new Promise((resolve, reject) => upload.once("response", (response) => resolve(response.resume().statusCode)).once("error", reject));
		upload.write(sealed.subarray(0, 100_000));
		await new Promise((resolve) => setTimeout(resolve, 500));

		expect((await post(address, { delete: "" }, { Cookie })).headers.get("Location")).toBe("/");
		expect(await closed).toBe(REMOVED);
		upload.end(sealed.subarray(100_000));
		expect(await uploaded).toBe(200);

		expect(await read(origin, Cookie)).not.toContain(doomed.vault);
		expect((await call(doomed, { type: "list" })).status).toBe(401);
		await expect(join(origin, doomed.vault, unused.code, "Late", unused.secret)).rejects.toThrow("already used");
		expect((await post(address, { delete: "" }, { Cookie })).headers.get("Location")).toBe("/");
		expect(await download(other, "a")).toBe("a");
		expect(await read(origin, Cookie)).toContain(other.vault);

		const keys = readdirSync(folder, { recursive: true, encoding: "utf8" })
			.filter((path) => path.endsWith(".sqlite"))
			.flatMap((path) => {
				const database = new DatabaseSync(joinPath(folder, path), { readOnly: true });
				const isBucket = database.prepare("SELECT 1 FROM sqlite_master WHERE name = '_mf_objects'").get();
				const found = isBucket ? database.prepare("SELECT key FROM _mf_objects").all().map(({ key }) => String(key)) : [];
				database.close();
				return found;
			});
		expect(keys).toEqual([expect.stringContaining(other.vault)]);
		rmSync(folder, { recursive: true });
	});

	it("lets programs in with a token of their own", async () => {
		const origin = await start();
		const ask = (path: string, token: string, method = "GET") => fetch(`${origin}${OWNER_API}${path}`, { method, headers: { Authorization: `Bearer ${token}` } });
		const login = (password: string) => fetch(`${origin}${OWNER_API}/login`, { method: "POST", body: JSON.stringify({ password }) });
		const notes = await newVault(origin, "Notes");
		expect((await login("wrong")).status).toBe(403);
		const { token } = (await (await login(PASSWORD)).json()) as { token: string };
		const session = (await signIn(origin)).split("=")[1]!;
		for (const wrong of ["", "x", `${token}x`, notes.token, session, session.split(".")[1]!]) {
			expect((await ask("/vaults", wrong)).status).toBe(401);
			expect((await ask("/vaults", wrong, "POST")).status).toBe(401);
			expect((await ask(`/vaults/${notes.vault}`, wrong, "DELETE")).status).toBe(401);
		}
		expect(await (await ask("/vaults", token)).json()).toMatchObject({ vaults: [{ id: notes.vault, name: "Notes", devices: [{ name: "First device" }] }] });
		for (const [path, method] of [["/vaults/x", "DELETE"], [`/vaults/${notes.vault}/x`, "DELETE"], [`/vaults/${notes.vault}/devices/x/y`, "DELETE"], ["/x", "GET"], [`/vaults/${notes.vault}`, "GET"]]) {
			expect((await ask(path!, token, method)).status, path).toBe(404);
		}
		expect((await call(notes, { type: "list" })).status).toBe(200);
		expect((await ask(`/vaults/${notes.vault}`, token, "DELETE")).status).toBe(200);
		expect((await call(notes, { type: "list" })).status).toBe(401);

		// The count starts again each minute, which can be in the middle of this.
		const guesses: number[] = [];
		while (guesses.length < 25 && guesses.at(-1) !== 429) guesses.push((await login("guess")).status);
		expect(guesses.at(-1)).toBe(429);
		// Who is in already stays in.
		expect((await ask("/vaults", token)).status).toBe(200);
	});

	it("gives each vault a name of its own", async () => {
		const origin = await start();
		for (const name of ["Notes", "notes", "Notes"]) await newVault(origin, name);
		expect([...(await read(origin, await signIn(origin))).matchAll(/<h2>([^<]+)</g)].map(([, name]) => name)).toEqual(["Notes", "notes 2", "Notes 3"]);
	});

	it("slows down who guesses the password", async () => {
		const origin = await start();
		const statuses: number[] = [];
		for (let i = 0; i < 12; i++) statuses.push((await post(origin, { password: `guess ${i}` })).status);
		expect(statuses).toEqual([...Array(10).fill(401), 429, 429]);
		// Not even the right one tells them anything now.
		expect((await post(origin, { password: PASSWORD })).status).toBe(429);
	});

	it("ends sessions and invites after a while", async () => {
		const origin = await start({}, [withSetting("SESSION_MS", "1000", "auth"), withSetting("START_MS", "1000", "auth")]);
		const cookie = await signIn(origin);
		const code = values(await startInvite(origin)).start;
		await new Promise((resolve) => setTimeout(resolve, 1100));
		expect(await read(origin, cookie)).toContain("Sign in");
		await expect(create(origin, code, "Laptop")).rejects.toThrow("has expired");
	});
});
