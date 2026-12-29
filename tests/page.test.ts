import { afterEach, describe, expect, inject, it } from "vitest";

import { PASSWORD, startServer, withSetting } from "./server.ts";
import { add, create, newVault, post, read, save, signIn, startInvite, upload, values } from "./vault.ts";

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
		expect(await page()).toContain("None yet");

		const notes = await newVault(origin, " <b>notes</b> ");
		await add(notes, "Tom & Jerry's phone");
		await save(notes, "a.md", "a");
		await upload(notes, "x".repeat(1_500_000));
		await newVault(origin);
		const text = await page();
		expect(text).toContain("&#60;b&#62;notes&#60;/b&#62;<small>First device, Tom &#38; Jerry&#39;s phone</small></span><small>1.5 MB</small>");
		expect(text).toContain("Unnamed vault<small>First device</small></span><small>0 KB</small>");
		expect(text).not.toContain("<b>notes");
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
