export interface Invite {
	id: string;
	/** Milliseconds since 1970. */
	expires: number;
}

/** For one more device in a vault. */
const INVITE_MS = 10 * 60 * 1000;
/** For a new vault. Longer, because the first device often needs Syncette installed first. */
const START_MS = 24 * 60 * 60 * 1000;
const SESSION_MS = 60 * 60 * 1000;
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

	async deviceToken(vault: string, device: string): Promise<string> {
		return `${device}.${await this.sign(`device/${vault}/${device}`)}`;
	}

	/** Returns the device the token was made for. Whether it has been removed since is for the vault to say. */
	async deviceOf(vault: string, token: string): Promise<string | undefined> {
		const [device, signature] = token.split(".");
		return (await this.verify(`device/${vault}/${device}`, signature)) ? device : undefined;
	}

	/** Makes a code for one more device in a vault, or without one, for a new vault. */
	async invite(vault?: string): Promise<Invite & { code: string }> {
		const [id, expires] = [crypto.randomUUID(), Date.now() + (vault ? INVITE_MS : START_MS)];
		return { id, expires, code: `${id}.${expires}.${await this.sign(invitation(id, expires, vault))}` };
	}

	/** Returns the invitation's ID and expiry. Whether it was used before is not for this to say. */
	async openInvite(code: unknown, vault?: string): Promise<Invite | undefined> {
		const [id, expires, signature] = String(code).split(".");
		if (!(await this.verify(invitation(id, expires, vault), signature))) return undefined;
		return Number(expires) > Date.now() ? { id: id!, expires: Number(expires) } : undefined;
	}

	/** Compares signatures and not the passwords, so that the time it takes says nothing. */
	async isPassword(password: string, given: string): Promise<boolean> {
		return await this.verify(`password/${password}`, await this.sign(`password/${given}`));
	}

	/** Shows that the owner signed in. A new password ends it. */
	async session(password: string): Promise<string> {
		const expires = Date.now() + SESSION_MS;
		return `${expires}.${await this.sign(`session/${expires}/${password}`)}`;
	}

	async isSession(password: string, session: string): Promise<boolean> {
		const [expires, signature] = session.split(".");
		return (await this.verify(`session/${expires}/${password}`, signature)) && Number(expires) > Date.now();
	}

	/** For a computer on which the owner logged in. It lasts until the password changes. */
	async ownerToken(password: string): Promise<string> {
		return await this.sign(`owner/${password}`);
	}

	async isOwner(password: string, token: string): Promise<boolean> {
		return await this.verify(`owner/${password}`, token);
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

const invitation = (id: unknown, expires: unknown, vault?: string) => `${vault ? `invite/${vault}` : "start"}/${id}.${expires}`;

/** Writes bytes with characters that are safe in an address. */
export const encode = (bytes: Uint8Array): string => bytes.toBase64({ alphabet: "base64url", omitPadding: true });
