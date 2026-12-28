/** The same encryption as in `engine/src/crypt.rs`, made separately, so that tests can tell whether that does what `docs/encryption.md` says. */
import { createCipheriv, createDecipheriv, createHash, createHmac, randomBytes } from "node:crypto";

const PART = 64 * 1024;
const TAG = 16;

const mac = (key: Buffer, text: string | Buffer) => createHmac("sha256", key).update(text).digest();
const derive = (key: Buffer, purpose: string) => mac(key, `syncette/1/${purpose}`);

function seal(key: Buffer, nonce: Buffer, bytes: Buffer, about = ""): Buffer {
	const cipher = createCipheriv("aes-256-gcm", key, nonce).setAAD(Buffer.from(about));
	return Buffer.concat([cipher.update(bytes), cipher.final(), cipher.getAuthTag()]);
}

function open(key: Buffer, nonce: Buffer, sealed: Buffer, about = ""): Buffer {
	const cipher = createDecipheriv("aes-256-gcm", key, nonce).setAAD(Buffer.from(about)).setAuthTag(sealed.subarray(-TAG));
	return Buffer.concat([cipher.update(sealed.subarray(0, -TAG)), cipher.final()]);
}

function nonceOf(number: number): Buffer {
	const nonce = Buffer.alloc(12);
	nonce.writeBigUInt64BE(BigInt(number), 4);
	return nonce;
}

const parts = (bytes: Buffer, size: number) => Array.from({ length: Math.ceil(bytes.length / size) }, (_, index) => bytes.subarray(index * size, (index + 1) * size));

export const newKey = () => randomBytes(32);
export const sha256 = (bytes: Buffer) => createHash("sha256").update(bytes).digest("hex");
export const hashOf = (key: Buffer, content: string | Buffer) => mac(derive(key, "hashes"), content).toString("hex");

const contentKey = (key: Buffer, hash: string) => mac(derive(key, "contents"), hash);

export function sealContent(key: Buffer, content: string | Buffer): Buffer {
	const own = contentKey(key, hashOf(key, content));
	return Buffer.concat(parts(Buffer.from(content), PART).map((part, index) => seal(own, nonceOf(index), part)));
}

export function openContent(key: Buffer, hash: string, sealed: Buffer): Buffer {
	const content = Buffer.concat(parts(sealed, PART + TAG).map((part, index) => open(contentKey(key, hash), nonceOf(index), part)));
	if (hashOf(key, content) !== hash) throw new Error("This is not the content with that hash");
	return content;
}

export function sealPath(key: Buffer, path: string): string {
	const bytes = Buffer.from(path);
	const nonce = mac(derive(key, "path-nonces"), path).subarray(0, 12);
	const filled = Buffer.concat([bytes, Buffer.alloc(Math.ceil(bytes.length / 32) * 32 - bytes.length)]);
	return Buffer.concat([nonce, seal(derive(key, "paths"), nonce, filled)]).toString("base64url");
}

export function openPath(key: Buffer, sealed: string): string {
	const bytes = Buffer.from(sealed, "base64url");
	return sealed && open(derive(key, "paths"), bytes.subarray(0, 12), bytes.subarray(12)).toString().replace(/\0+$/, "");
}

/** Proves that a device made this version of a file. The path is the encrypted one. */
export const prove = (key: Buffer, { id, version, path, hash }: { id: string; version: number; path: string; hash: string | null }) =>
	mac(derive(key, "proofs"), hash === null ? `${id}:${version}::` : `${id}:${version}:${path}:${hash}`).toString("base64url");

/** Returns the secret for the pairing link, and the locked key for the server. */
export function lock(key: Buffer, vault: string): { secret: string; locked: string } {
	const secret = randomBytes(16);
	return { secret: secret.toString("base64url"), locked: seal(derive(secret, "invite"), nonceOf(0), key, vault).toString("base64url") };
}

export const unlock = (vault: string, secret: string, locked: string) => open(derive(Buffer.from(secret, "base64url"), "invite"), nonceOf(0), Buffer.from(locked, "base64url"), vault);
