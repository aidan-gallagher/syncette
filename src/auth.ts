export interface Invite {
	id: string;
	/** Milliseconds since 1970. */
	expires: number;
}

const INVITE_MS = 10 * 60 * 1000;
export const MIN_KEY_LENGTH = 32;

/**
 * Makes and checks credentials. All of them are signed with the server's key, so a made-up one is
 * refused straight away, without reaching or creating a Durable Object.
 */
export class Auth {
	private readonly key: Promise<CryptoKey>;

	constructor(secret: string) {
		if (secret.length < MIN_KEY_LENGTH) throw new Error(`SERVER_KEY has to be at least ${MIN_KEY_LENGTH} characters`);
		const algorithm = { name: "HMAC", hash: "SHA-256" };
		this.key = crypto.subtle.importKey("raw", new TextEncoder().encode(secret), algorithm, false, ["sign", "verify"]);
	}

	/** Whether this is the server's own key, which it takes to start a vault. */
	async isKey(given: unknown): Promise<boolean> {
		return typeof given === "string" && given.length >= MIN_KEY_LENGTH && this.verify("key", await new Auth(given).sign("key"));
	}

	async deviceToken(vault: string, device: string): Promise<string> {
		return `${device}.${await this.sign(`device/${vault}/${device}`)}`;
	}

	/** Returns the device the token was made for. Whether it has been removed since is for the vault to say. */
	async deviceOf(vault: string, token: string): Promise<string | undefined> {
		const [device, signature] = token.split(".");
		return (await this.verify(`device/${vault}/${device}`, signature)) ? device : undefined;
	}

	async invite(vault: string): Promise<Invite & { code: string }> {
		const [id, expires] = [crypto.randomUUID(), Date.now() + INVITE_MS];
		return { id, expires, code: `${id}.${expires}.${await this.sign(`invite/${vault}/${id}.${expires}`)}` };
	}

	/** Returns the invitation's ID and expiry. Whether it was used before is for the vault to say. */
	async openInvite(vault: string, code: unknown): Promise<Invite | undefined> {
		const [id, expires, signature] = String(code).split(".");
		if (!(await this.verify(`invite/${vault}/${id}.${expires}`, signature))) return undefined;
		return Number(expires) > Date.now() ? { id: id!, expires: Number(expires) } : undefined;
	}

	/** For when no device is left that could invite another. */
	async recoveryCode(vault: string): Promise<string> {
		return this.sign(`recovery/${vault}`);
	}

	async isRecoveryCode(vault: string, code: unknown): Promise<boolean> {
		return this.verify(`recovery/${vault}`, code);
	}

	private async sign(text: string): Promise<string> {
		const signature = await crypto.subtle.sign("HMAC", await this.key, new TextEncoder().encode(text));
		return encode(new Uint8Array(signature));
	}

	private async verify(text: string, signature: unknown): Promise<boolean> {
		if (typeof signature !== "string" || !/^[\w-]{43}$/.test(signature)) return false;
		const bytes = Uint8Array.fromBase64(signature, { alphabet: "base64url" });
		return await crypto.subtle.verify("HMAC", await this.key, bytes, new TextEncoder().encode(text));
	}
}

/** Writes bytes with characters that are safe in an address. */
export const encode = (bytes: Uint8Array): string => bytes.toBase64({ alphabet: "base64url", omitPadding: true });
