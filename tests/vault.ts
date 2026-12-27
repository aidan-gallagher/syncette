import { createHash, randomUUID } from "node:crypto";
import { inject } from "vitest";

import { API } from "../src/protocol.ts";
import type { Call, CallReply, Calls, FileInfo, SetReply } from "../src/protocol.ts";
import { SERVER_KEY } from "./server.ts";

/** What a device needs to reach its vault. */
export interface Connection {
	server: string;
	vault: string;
	token: string;
}

async function connect(server: string, path: string, body: object): Promise<Connection> {
	const response = await fetch(`${server}${API}${path}`, { method: "POST", body: JSON.stringify(body) });
	const reply = (await response.json()) as { vault: string; token: string; error?: string };
	if (reply.error) throw new Error(`${response.status}: ${reply.error}`);
	return { server, vault: reply.vault, token: reply.token };
}

export const create = (server: string, code: string | undefined, device: string) => connect(server, "", { code, device });
export const join = (server: string, vault: string, code: string, device: string) => connect(server, `/${vault}/join`, { code, device });
export const newVault = (server = inject("server")) => create(server, SERVER_KEY, "First device");

export async function call(connection: Connection, call: Call): Promise<{ status: number; reply: CallReply }> {
	const response = await fetch(`${connection.server}${API}/${connection.vault}/call`, {
		method: "POST",
		headers: { Authorization: `Bearer ${connection.token}` },
		body: JSON.stringify(call),
	});
	return { status: response.status, reply: (await response.json()) as CallReply };
}

export async function ask<Type extends keyof Calls>(connection: Connection, type: Type, request?: Calls[Type]["request"]): Promise<Calls[Type]["result"]> {
	const { reply } = await call(connection, { type, request } as Call);
	if ("error" in reply) throw new Error(reply.error);
	return reply.result as Calls[Type]["result"];
}

/** Adds a device to a vault. */
export const add = async (vault: Connection, device: string) => join(vault.server, vault.vault, await ask(vault, "invite"), device);
export const link = async (vault: Connection) => `${vault.server}/pair#${new URLSearchParams({ vault: vault.vault, code: await ask(vault, "invite") })}`;

export const hashOf = (text: string) => createHash("sha256").update(text).digest("hex");

const address = ({ server, vault }: Connection, hash: string) => `${server}${API}/${vault}/files/${hash}`;

export async function upload(connection: Connection, text: string, hash = hashOf(text)): Promise<number> {
	const headers = { Authorization: `Bearer ${connection.token}` };
	return (await fetch(address(connection, hash), { method: "PUT", headers, body: text })).status;
}

/** Returns undefined if the server does not have it. */
export async function download(connection: Connection, text: string): Promise<string | undefined> {
	const response = await fetch(address(connection, hashOf(text)), { headers: { Authorization: `Bearer ${connection.token}` } });
	return response.ok ? await response.text() : undefined;
}

/** Saves a file as a device would. Leave out `before` for a new one, and `text` for a deletion. */
export async function save(connection: Connection, path: string, text: string | null, before?: FileInfo): Promise<SetReply> {
	if (text !== null) await upload(connection, text);
	return await ask(connection, "set", { id: before?.id ?? randomUUID(), version: before?.version ?? 0, path, hash: text === null ? null : hashOf(text) });
}

export async function paths(connection: Connection): Promise<string[]> {
	return (await ask(connection, "list")).filter(({ hash }) => hash !== null).map(({ path }) => path).sort();
}

export async function until(check: () => boolean | Promise<boolean>, timeoutMs = 15_000): Promise<void> {
	const end = Date.now() + timeoutMs;
	while (!(await check())) {
		if (Date.now() > end) throw new Error("Timed out waiting");
		await sleep(20);
	}
}

export const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
