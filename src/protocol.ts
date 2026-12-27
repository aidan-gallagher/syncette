/** One file in a vault. Devices encrypt its path and content, and `docs/encryption.md` says how. The server keeps an entry for deleted files too, so devices that were offline find out. */
export interface FileInfo {
	id: string;
	/** Encrypted, and always the same for one path. Empty for a file that was deleted long ago. */
	path: string;
	/** Goes up by one at every change. */
	version: number;
	/** Stands for its content, or null if the file was deleted. Devices make it with the vault's key, so it says nothing about the content. */
	hash: string | null;
}

/** Creates, changes, moves or deletes a file. `version` is the one this device last had, or 0 for a new file. If the server has another by now, nothing is saved. */
export type Change = FileInfo;

export interface SetReply {
	saved: boolean;
	/** What the server has now, if anything. */
	file: FileInfo | null;
	/** Nothing was saved, because the content has to be uploaded first. */
	needsContent?: boolean;
	/** Nothing was saved, because this other file already has that path. */
	taken?: FileInfo;
}

/** An earlier state of a file, or its present one. */
export interface Version extends FileInfo {
	/** The name of the device that made it. */
	device: string;
	/** Milliseconds since 1970. */
	time: number;
}

export interface Device {
	id: string;
	name: string;
	/** Milliseconds since 1970. */
	added: number;
	/** The same as `added` until the device first syncs. */
	seen: number;
	online: boolean;
}

/** Each kind of request a device can make, with what it sends and what it gets back. */
export interface Calls {
	list: { request: undefined; result: FileInfo[] };
	set: { request: Change; result: SetReply };
	/** The versions of the file with this ID that the server still has, newest first. */
	versions: { request: string; result: Version[] };
	/** Makes a code that lets one more device join, once, within ten minutes. That device gets what is sent here: the vault's key, locked with a secret that only the pairing link has. */
	invite: { request: string; result: string };
	/** Returns a code that lets a device join at any time. It is always the same one. */
	recovery: { request: undefined; result: string };
	/** The same, for the first device of a new, empty vault on this server. */
	inviteVault: { request: undefined; result: { vault: string; code: string } };
	devices: { request: undefined; result: Device[] };
	removeDevice: { request: string; result: null };
	/** Renames the device that asks. */
	renameDevice: { request: string; result: null };
}

export type Call = { [Type in keyof Calls]: { type: Type; request?: Calls[Type]["request"] } }[keyof Calls];
export type CallReply = { result: unknown } | { error: string };

/** The number changes when clients can no longer talk to the server. */
export const API = "/v3/vaults";
/** The code a WebSocket is closed with when its device is removed. */
export const REMOVED = 4001;

/** What a device hears over its WebSocket: a file that another device changed. */
export type ServerMessage = { type: "file"; file: FileInfo };

/** An upload has to fit in what Cloudflare lets a Worker receive. Devices sync files of up to 50 MB, which are a little larger once they are encrypted. */
export const MAX_UPLOAD_BYTES = 50_100_000;
/** The header of an upload that has the SHA-256 of what is sent, in hexadecimal. */
export const CHECKSUM = "Checksum";
