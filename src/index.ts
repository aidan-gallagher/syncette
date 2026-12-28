import { MIN_KEY_LENGTH } from "./auth.ts";
import { homePage, pairPage } from "./pages.ts";
import { API, CHECKSUM, MAX_UPLOAD_BYTES } from "./protocol.ts";
import type { Call } from "./protocol.ts";
import { serverAuth, theServer } from "./server.ts";
import { contentKey, deviceName, isHash } from "./vault.ts";

export { Owner } from "./server.ts";
export { FileVault } from "./vault.ts";

const FIRST_IS_CONNECTED =
	"The first device is already connected to this server. To add a new device, run \"syncette add-device\" on a connected device";

const NOT_CONNECTED = "This device is not connected to the vault";

const refuse = (error: string) => Response.json({ error }, { status: 401 });

export default {
	async fetch(request, env, ctx) {
		const { pathname } = new URL(request.url);
		if (pathname === "/") return homePage(Boolean(env.SERVER_KEY));
		if (pathname === "/pair") return pairPage();
		if (env.SERVER_KEY && env.SERVER_KEY.length < MIN_KEY_LENGTH) {
			return Response.json({ error: `The server's key is too short. In Cloudflare, make SERVER_KEY at least ${MIN_KEY_LENGTH} characters` }, { status: 503 });
		}

		const auth = await serverAuth(env, ctx.exports);
		if (pathname === API && request.method === "POST") {
			const { code, device } = await readJson(request);
			if (env.SERVER_KEY) {
				if (!(await auth.isKey(code))) return refuse("That is not this server's key");
				const vault = crypto.randomUUID();
				const id = await ctx.exports.FileVault.getByName(vault).addDevice(deviceName(device));
				return Response.json({ vault, token: await auth.deviceToken(vault, id) });
			}
			const first = await theServer(ctx.exports).startFirst(deviceName(device));
			if (!first) return Response.json({ error: FIRST_IS_CONNECTED }, { status: 409 });
			return Response.json({ vault: first.vault, token: await auth.deviceToken(first.vault, first.id) });
		}

		const [vault, action, ...rest] = pathname.slice(API.length + 1).split("/");
		if (!pathname.startsWith(`${API}/`) || !vault || !action) return new Response("Not found", { status: 404 });

		if (action === "files" && rest.length === 1) {
			return await answerFile(request, env, ctx, vault, rest[0]!);
		}
		if (rest.length > 0) return new Response("Not found", { status: 404 });

		if (action === "join" && request.method === "POST") {
			const { code, device } = await readJson(request);
			const theVault = ctx.exports.FileVault.getByName(vault);
			if (await auth.isRecoveryCode(vault, code)) {
				return Response.json({ vault, token: await auth.deviceToken(vault, await theVault.addDevice(deviceName(device))) });
			}
			const invite = await auth.openInvite(vault, code);
			const joined = invite && (await theVault.join(invite, deviceName(device)));
			if (!joined) return refuse("This pairing link was already used or has expired. Make a new one on a device that is connected");
			return Response.json({ vault, token: await auth.deviceToken(vault, joined.id), locked: joined.locked });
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

/** Stores or returns the content of a file. Goes past the vault's Durable Object, which would have to hold all of it in memory. */
async function answerFile(request: Request, env: Cloudflare.Env, ctx: ExecutionContext, vault: string, hash: string): Promise<Response> {
	const device = await (await serverAuth(env, ctx.exports)).deviceOf(vault, bearer(request));
	const theVault = ctx.exports.FileVault.getByName(vault);
	if (!device || !(await theVault.hasDevice(device))) return refuse(NOT_CONNECTED);
	if (!isHash(hash)) return new Response("Not found", { status: 404 });
	const key = contentKey(vault, hash);

	if (request.method === "PUT") {
		const size = Number(request.headers.get("Content-Length") ?? NaN);
		if (!(size <= MAX_UPLOAD_BYTES)) return Response.json({ error: "The file is too large" }, { status: 413 });
		const checksum = request.headers.get(CHECKSUM);
		if (!isHash(checksum)) return Response.json({ error: "The checksum is missing" }, { status: 400 });
		try {
			// The bucket refuses content that does not match its checksum. Whether it matches the hash is for devices to check, because only they can.
			await env.FILES.put(key, size === 0 ? "" : request.body, { sha256: checksum });
		} catch (error) {
			return Response.json({ error: String(error) }, { status: 400 });
		}
		await theVault.addContent(hash);
		return Response.json({ result: null });
	}

	const file = request.method === "GET" && (await env.FILES.get(key));
	if (!file) return Response.json({ error: "The server does not have this file" }, { status: 404 });
	return new Response(file.body, { headers: { "Content-Type": "application/octet-stream", "Content-Length": String(file.size) } });
}

const bearer = (request: Request) => request.headers.get("Authorization")?.replace(/^Bearer /, "") ?? "";

/** Anything that is not a JSON object counts as an empty one, which is then refused for what it lacks. */
async function readJson(request: Request): Promise<Record<string, unknown>> {
	const body: unknown = await request.json().catch(() => null);
	return typeof body === "object" && body !== null ? (body as Record<string, unknown>) : {};
}
