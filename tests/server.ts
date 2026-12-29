import { randomUUID } from "node:crypto";
import { rm } from "node:fs/promises";
import { cloudflare } from "@cloudflare/vite-plugin";
import { createServer } from "vite";
import type { Plugin } from "vite";
import type { TestProject } from "vitest/node";

export const PASSWORD = "only-for-tests";

declare module "vitest" {
	interface ProvidedContext {
		server: string;
	}
}

interface Secrets {
	password?: string;
	/** Few servers have one. The others make their own. */
	key?: string;
}

/** Runs the real Worker locally, so tests go through the same HTTP and WebSocket paths as real devices. It starts out empty, and keeps what it stores in `folder`, if there is one. */
export async function startServer({ password = PASSWORD, key = "" }: Secrets = {}, plugins: Plugin[] = [], folder?: string): Promise<{ origin: string; close: () => Promise<void> }> {
	Object.assign(process.env, { ADMIN_PASSWORD: password, SERVER_KEY: key, CLOUDFLARE_INCLUDE_PROCESS_ENV: "true" });
	// Test files run at the same time, and servers that share a cache delete files from it that another is about to load.
	const cacheDir = `node_modules/.vite/server-${randomUUID()}`;
	const server = await createServer({
		configFile: false,
		cacheDir,
		plugins: [...plugins, cloudflare({ persistState: folder ? { path: folder } : false, inspectorPort: false })],
		// Watching the whole repository, with what Rust built, can use up the file watchers that the command needs.
		server: { host: "127.0.0.1", port: 8798, watch: null },
		logLevel: "warn",
	});
	await server.listen();
	const close = async () => {
		await server.close();
		await rm(cacheDir, { recursive: true, force: true });
	};
	return { origin: new URL(server.resolvedUrls!.local[0]!).origin, close };
}

/** Changes a setting in the server's code, such as how long things are kept. */
export const withSetting = (name: string, value: string, where = "vault"): Plugin => ({
	name: `set-${name}`,
	enforce: "pre",
	transform(code, file) {
		if (!file.endsWith(`/src/${where}.ts`)) return undefined;
		const changed = code.replace(new RegExp(`const ${name} = .*;`), `const ${name} = ${value};`);
		if (changed === code) throw new Error(`There is no ${name} to change`);
		return changed;
	},
});

/** Most tests share a server, and each starts a vault of its own there. */
export default async function setup(project: TestProject): Promise<() => Promise<void>> {
	const { origin, close } = await startServer();
	project.provide("server", origin);
	return close;
}
