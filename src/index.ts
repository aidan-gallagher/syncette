import { MIN_KEY_LENGTH } from "./auth.ts";
import type { Auth } from "./auth.ts";
import { invitePage, lockedPage, newVaultPage, signInPage, vaultsPage } from "./pages.ts";
import { API, CHECKSUM, MAX_UPLOAD_BYTES, OWNER_API } from "./protocol.ts";
import type { Call, InChunks } from "./protocol.ts";
import { serverAuth, theServer } from "./server.ts";
import { cleanName, contentKey, isHash } from "./vault.ts";

export { Owner } from "./server.ts";
export { FileVault } from "./vault.ts";

const NOT_CONNECTED = "This device is not connected to the vault";

const USED = "This invite was already used, or has expired. Get a new one";

/** Browsers only accept a cookie with this name over a secure connection, and never from another site. */
const COOKIE = "__Host-session";

const VAULT = "/vault/";

const deviceName = (name: unknown) => cleanName(name) ?? "Unnamed device";

const refuse = (error: string) => Response.json({ error }, { status: 401 });

export default {
	async fetch(request, env, ctx) {
		const { pathname } = new URL(request.url);
		if (pathname === "/invite") return invitePage();
		if (env.SERVER_KEY && env.SERVER_KEY.length < MIN_KEY_LENGTH) {
			return Response.json({ error: `The server's key is too short. In Cloudflare, make SERVER_KEY at least ${MIN_KEY_LENGTH} characters` }, { status: 503 });
		}

		const auth = await serverAuth(env, ctx.exports);
		if (pathname === "/" || pathname === "/new-vault" || pathname.startsWith(VAULT)) return await answerOwner(request, env, ctx, auth);
		if (pathname.startsWith(`${OWNER_API}/`)) return await answerProgram(request, env, ctx, auth);
		if (pathname === API && request.method === "POST") {
			const { code, name, device } = await readJson(request);
			const invite = await auth.openInvite(code);
			const started = invite && (await theServer(ctx.exports).start(invite, cleanName(name), deviceName(device)));
			if (!started) return refuse(USED);
			return Response.json({ vault: started.vault, name: started.name, device: started.device, token: await auth.deviceToken(started.vault, started.id) });
		}

		const [vault, action, ...rest] = pathname.slice(API.length + 1).split("/");
		if (!pathname.startsWith(`${API}/`) || !vault || !action) return new Response("Not found", { status: 404 });

		if (action === "files" && (rest.length === 1 || rest.length === 2)) {
			return await answerFile(request, env, ctx, vault, rest[0]!, rest[1]);
		}
		if (rest.length > 0) return new Response("Not found", { status: 404 });

		if (action === "join" && request.method === "POST") {
			const { code, device } = await readJson(request);
			const invite = await auth.openInvite(code, vault);
			const joined = invite && (await ctx.exports.FileVault.getByName(vault).join(invite, deviceName(device)));
			if (!joined) return refuse(USED);
			return Response.json({ vault, name: joined.name, device: joined.device, token: await auth.deviceToken(vault, joined.id), locked: joined.locked });
		}

		if (action === "call" && request.method === "POST") {
			const device = await auth.deviceOf(vault, bearer(request));
			const reply = device && (await ctx.exports.FileVault.getByName(vault).call(device, (await readJson(request)) as unknown as Call));
			return reply ? Response.json(reply) : refuse(NOT_CONNECTED);
		}

		if (action === "live") {
			if (request.headers.get("Upgrade") !== "websocket") return new Response("Expected a WebSocket", { status: 426 });
			const device = await auth.deviceOf(vault, bearer(request));
			if (!device) return refuse(NOT_CONNECTED);
			const headers = new Headers(request.headers);
			headers.set("Device", device);
			return await ctx.exports.FileVault.getByName(vault).fetch(new Request(request, { headers }));
		}

		return new Response("Not found", { status: 404 });
	},
} satisfies ExportedHandler<Cloudflare.Env>;

/** The pages on which the server's owner sees the vaults, starts new ones, and deletes them. */
async function answerOwner(request: Request, env: Cloudflare.Env, ctx: ExecutionContext, auth: Auth): Promise<Response> {
	const { origin, pathname } = new URL(request.url);
	const password = env.ADMIN_PASSWORD?.trim() ?? "";
	if (!password) return lockedPage();
	const isPost = request.method === "POST";
	// Browsers say this themselves, so no other site can press the buttons here.
	if (isPost && request.headers.get("Sec-Fetch-Site") !== "same-origin") return signInPage("Something went wrong. Try again.", 403);

	if (isPost && pathname === "/") {
		if (!(await maySignIn(request, env))) return signInPage("Too many tries. Wait a minute, and try again.", 429);
		const form = await request.formData().catch(() => new FormData());
		if (!(await auth.isPassword(password, String(form.get("password")).trim()))) return signInPage("That is not the password.", 401);
		const cookie = `${COOKIE}=${await auth.session(password)}; Path=/; Secure; HttpOnly; SameSite=Strict`;
		return new Response(null, { status: 303, headers: { Location: "/", "Set-Cookie": cookie } });
	}

	const session = request.headers.get("Cookie")?.match(new RegExp(`(?:^|; )${COOKIE}=([^;]*)`))?.[1] ?? "";
	if (!(await auth.isSession(password, session))) return signInPage();
	if (pathname === "/") return vaultsPage(await theServer(ctx.exports).vaults());
	if (isPost && pathname.startsWith(VAULT)) await changeVault(request, ctx, pathname.slice(VAULT.length));
	// Somebody who reloads or reopens this address did not ask for another invite.
	if (!isPost || pathname.startsWith(VAULT)) return new Response(null, { status: 303, headers: { Location: "/" } });
	return newVaultPage(await startInvite(origin, auth));
}

/** Removes a device from a vault, or deletes the vault. */
async function changeVault(request: Request, ctx: ExecutionContext, id: string): Promise<void> {
	const server = theServer(ctx.exports);
	const form = await request.formData().catch(() => new FormData());
	// It can be deleted already, in another tab.
	if (!(await server.hasVault(id))) return;
	const device = form.get("remove");
	if (typeof device === "string") await ctx.exports.FileVault.getByName(id).removeDevice(device);
	else if (form.has("delete")) await server.deleteVault(id);
}

/**
 * The same as the pages, for programs:
 *   POST   /login                       {"password"} gives {"token"}
 *   GET    /vaults                      gives every vault, with its devices and size
 *   POST   /vaults                      gives {"invite"}, which starts a vault
 *   DELETE /vaults/<id>
 *   DELETE /vaults/<id>/devices/<id>
 */
async function answerProgram(request: Request, env: Cloudflare.Env, ctx: ExecutionContext, auth: Auth): Promise<Response> {
	const fail = (error: string, status: number) => Response.json({ error }, { status });
	const password = env.ADMIN_PASSWORD?.trim() ?? "";
	if (!password) return fail("The server has no password yet. Open its address in a browser to see how to set one", 503);
	const { origin, pathname } = new URL(request.url);
	const [what, id, devices, device, ...rest] = pathname.slice(OWNER_API.length + 1).split("/");

	if (what === "login" && id === undefined && request.method === "POST") {
		if (!(await maySignIn(request, env))) return fail("Too many tries. Wait a minute, and try again", 429);
		if (!(await auth.isPassword(password, String((await readJson(request)).password).trim()))) return fail("That is not the password", 403);
		return Response.json({ token: await auth.ownerToken(password) });
	}

	if (!(await auth.isOwner(password, bearer(request)))) return refuse("This computer is not logged in");
	const server = theServer(ctx.exports);
	if (what === "vaults" && id === undefined) {
		if (request.method === "GET") return Response.json({ vaults: await server.vaults() });
		if (request.method === "POST") return Response.json({ invite: await startInvite(origin, auth) });
	}
	if (what === "vaults" && id && request.method === "DELETE" && rest.length === 0) {
		if (!(await server.hasVault(id))) return fail("There is no such vault", 404);
		if (devices === undefined) await server.deleteVault(id);
		else if (devices === "devices" && device) await ctx.exports.FileVault.getByName(id).removeDevice(device);
		else return fail("Not found", 404);
		return Response.json({ result: null });
	}
	return fail("Not found", 404);
}

const startInvite = async (origin: string, auth: Auth) => `${origin}/invite#start=${(await auth.invite()).code}`;

/** Slows down who guesses the password. */
const maySignIn = async (request: Request, env: Cloudflare.Env) => (await env.SIGN_INS.limit({ key: request.headers.get("CF-Connecting-IP") ?? "" })).success;

/** Stores or returns the content of a file, or one chunk of it. Goes past the vault's Durable Object, which would have to hold all of it in memory. */
async function answerFile(request: Request, env: Cloudflare.Env, ctx: ExecutionContext, vault: string, hash: string, chunk?: string): Promise<Response> {
	const device = await (await serverAuth(env, ctx.exports)).deviceOf(vault, bearer(request));
	const theVault = ctx.exports.FileVault.getByName(vault);
	if (!device || !(await theVault.hasDevice(device))) return refuse(NOT_CONNECTED);
	if (!isHash(hash) || (chunk !== undefined && !isNumber(chunk))) return new Response("Not found", { status: 404 });
	const key = contentKey(vault, hash, chunk);

	if (request.method === "PUT") {
		const size = Number(request.headers.get("Content-Length") ?? NaN);
		if (!(size <= MAX_UPLOAD_BYTES)) return Response.json({ error: "The file is too large" }, { status: 413 });
		const checksum = request.headers.get(CHECKSUM);
		if (!isHash(checksum)) return Response.json({ error: "The checksum is missing" }, { status: 400 });
		const count = new URL(request.url).searchParams.get("of") ?? "";
		if (chunk !== undefined && !(isNumber(count) && Number(chunk) < Number(count))) return Response.json({ error: "The number of chunks is wrong" }, { status: 400 });
		try {
			// The bucket refuses content that does not match its checksum. Whether it matches the hash is for devices to check, because only they can.
			await env.FILES.put(key, size === 0 ? "" : request.body, { sha256: checksum });
		} catch (error) {
			return Response.json({ error: String(error) }, { status: 400 });
		}
		if (chunk === undefined) await theVault.addContent(hash);
		else await theVault.addChunk(hash, Number(chunk), Number(count));
		return Response.json({ result: null });
	}

	const file = request.method === "GET" && (await env.FILES.get(key));
	if (!file) {
		const chunks = chunk === undefined ? await theVault.chunksOf(hash) : null;
		if (chunks === null) return Response.json({ error: "The server does not have this file" }, { status: 404 });
		const answer: InChunks = { error: "it is too large for this version of Syncette. Update Syncette on this device", chunks };
		return Response.json(answer, { status: 409 });
	}
	return new Response(file.body, { headers: { "Content-Type": "application/octet-stream", "Content-Length": String(file.size) } });
}

/** Leaves no two ways to write one number, because it becomes part of a key in the bucket. */
const isNumber = (text: string) => /^(0|[1-9]\d{0,8})$/.test(text);

const bearer = (request: Request) => request.headers.get("Authorization")?.replace(/^Bearer /, "") ?? "";

/** Anything that is not a JSON object counts as an empty one, which is then refused for what it lacks. */
async function readJson(request: Request): Promise<Record<string, unknown>> {
	const body: unknown = await request.json().catch(() => null);
	return typeof body === "object" && body !== null ? (body as Record<string, unknown>) : {};
}
