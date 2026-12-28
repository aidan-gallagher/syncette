import { randomUUID } from "node:crypto";
import { inject } from "vitest";

import { API, CHECKSUM } from "../src/protocol.ts";
import type { Call, CallReply, Calls, Change, FileInfo, SetReply } from "../src/protocol.ts";
import { hashOf, lock, newKey, openContent, openPath, prove, sealContent, sealPath, sha256, unlock } from "./crypt.ts";
import { SERVER_KEY } from "./server.ts";

/** What a device needs to reach its vault. */
export interface Connection {
	server: string;
	vault: string;
	token: string;
	key: Buffer;
}

async function connect(server: string, path: string, body: object): Promise<Omit<Connection, "key"> & { locked?: string }> {
	const response = await fetch(`${server}${API}${path}`, { method: "POST", body: JSON.stringify(body) });
	const reply = (await response.json()) as { vault: string; token: string; locked?: string; error?: string };
	if (reply.error) throw new Error(`${response.status}: ${reply.error}`);
	return { server, vault: reply.vault, token: reply.token, ...(reply.locked && { locked: reply.locked }) };
}

export const create = async (server: string, code: string | undefined, device: string): Promise<Connection> => ({ ...(await connect(server, "", { code, device })), key: newKey() });

/** Joins with a code, and with the secret that came with it. */
export async function join(server: string, vault: string, code: string, device: string, secret = ""): Promise<Connection> {
	const { locked, ...connection } = await connect(server, `/${vault}/join`, { code, device });
	return { ...connection, key: unlock(vault, secret, locked!) };
}

export const newVault = (server = inject("server")) => create(server, SERVER_KEY, "First device");

export async function call(connection: Connection, call: Call): Promise<{ status: number; reply: CallReply }> {
	const response = await fetch(`${connection.server}${API}/${connection.vault}/call`, {
		method: "POST",
		headers: { Authorization: `Bearer ${connection.token}` },
		body: JSON.stringify(call),
	});
	return { status: response.status, reply: (await response.json()) as CallReply };
}

/** What a device does to a change before it sends it. */
export function seal(key: Buffer, change: Unproven): Change {
	const sealed = { ...change, path: sealPath(key, change.path) };
	return { ...sealed, proof: prove(key, { ...sealed, version: change.version + 1 }) };
}

type Unproven = Omit<Change, "proof">;

/** Encrypts and decrypts as a device does. */
export async function ask<Type extends keyof Calls>(connection: Connection, type: Type, request?: Type extends "set" ? Unproven : Calls[Type]["request"]): Promise<Calls[Type]["result"]> {
	const sealed = type === "set" ? seal(connection.key, request as Unproven) : request;
	const { reply } = await call(connection, { type, request: sealed } as Call);
	if ("error" in reply) throw new Error(reply.error);
	return readable(connection, reply.result) as Calls[Type]["result"];
}

/** Checks and decrypts every file in what the server says. */
export function readable<T>({ key }: Connection, value: T): T {
	return JSON.parse(JSON.stringify(value), (_, inner: FileInfo | null) => {
		if (typeof inner?.proof !== "string") return inner;
		const { proof, ...file } = inner;
		if (proof !== prove(key, file)) throw new Error("No device made this version");
		return { ...file, path: openPath(key, file.path) };
	}) as T;
}

/** Returns what goes in a pairing link. */
export async function invite(vault: Connection): Promise<{ code: string; secret: string }> {
	const { secret, locked } = lock(vault.key, vault.vault);
	return { code: await ask(vault, "invite", locked), secret };
}

/** Adds a device to a vault. */
export async function add(vault: Connection, device: string): Promise<Connection> {
	const { code, secret } = await invite(vault);
	return join(vault.server, vault.vault, code, device, secret);
}

export const link = async (vault: Connection) => `${vault.server}/pair#${new URLSearchParams({ vault: vault.vault, ...(await invite(vault)) })}`;

const address = ({ server, vault }: Connection, hash: string) => `${server}${API}/${vault}/files/${hash}`;

export async function upload(connection: Connection, text: string, hash = hashOf(connection.key, text), sealed = sealContent(connection.key, text), checksum = sha256(sealed)): Promise<number> {
	const headers = { Authorization: `Bearer ${connection.token}`, [CHECKSUM]: checksum };
	return (await fetch(address(connection, hash), { method: "PUT", headers, body: new Uint8Array(sealed) })).status;
}

/** Returns undefined if the server does not have it. */
export async function download(connection: Connection, text: string): Promise<string | undefined> {
	const response = await fetch(address(connection, hashOf(connection.key, text)), { headers: { Authorization: `Bearer ${connection.token}` } });
	return response.ok ? openContent(connection.key, hashOf(connection.key, text), Buffer.from(await response.arrayBuffer())).toString() : undefined;
}

/** Saves a file as a device would. Leave out `before` for a new one, and `text` for a deletion. */
export async function save(connection: Connection, path: string, text: string | null, before?: FileInfo): Promise<SetReply> {
	if (text !== null) await upload(connection, text);
	return await ask(connection, "set", { id: before?.id ?? randomUUID(), version: before?.version ?? 0, path, hash: text === null ? null : hashOf(connection.key, text) });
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
