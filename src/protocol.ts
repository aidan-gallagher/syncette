/** One file in a vault. Devices encrypt its path and content, as in `engine/src/crypt.rs`. The server keeps an entry for deleted files too, so devices that were offline find out. */
export interface FileInfo {
	id: string;
	/** Encrypted, and always the same for one path. Empty for a file that was deleted long ago. */
	path: string;
	/** Goes up by one at every change. */
	version: number;
	/** Stands for its content, or null if the file was deleted. Devices make it with the vault's key, so it says nothing about the content. */
	hash: string | null;
	/** Shows other devices that one of them made this version, and not the server. */
	proof: string;
}

/** Creates, changes, moves or deletes a file. `version` is the one this device last had, or 0 for a new file. If the server has another by now, nothing is saved. `proof` is already for the next version. */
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

/** What the server's page draws for a device. */
export const KINDS = ["phone", "laptop", "desktop", "server"] as const;
export type Kind = (typeof KINDS)[number];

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
	/** Makes a code that lets one more device join, once, within ten minutes. That device gets what is sent here: the vault's key, locked with a secret that only the invite has. */
	invite: { request: string; result: string };
	/** Says that the device has everything, with all versions of its files added up. That is the same number only if nothing is missing, because versions only go up. `total` is null if something is still on its way or cannot sync, and `stuck` says that some files cannot. */
	synced: { request: { total: number | null; stuck: boolean; kind: Kind }; result: null };
	/** The vault's name. Null for one that was started without. */
	name: { request: undefined; result: string | null };
	devices: { request: undefined; result: Device[] };
	removeDevice: { request: string; result: null };
	/** The numbers of the chunks that the server has of the large content with this hash, or null if it has all of it. */
	chunks: { request: string; result: number[] | null };
}

export type Call = { [Type in keyof Calls]: { type: Type; request?: Calls[Type]["request"] } }[keyof Calls];
export type CallReply = { result: unknown } | { error: string };

/** The number changes when clients can no longer talk to the server. */
export const API = "/v4/vaults";
/** What the server's owner can do, for programs. Starts with a login, and the rest needs the token that it gives. */
export const OWNER_API = "/v4/server";
/** The code a WebSocket is closed with when its device is removed. */
export const REMOVED = 4001;

/** What a device hears over its WebSocket: a file that another device changed. */
export type ServerMessage = { type: "file"; file: FileInfo };

/** An upload has to fit in what Cloudflare lets a Worker receive. Devices send files of up to 50 MB at once, which are a little larger when they are encrypted. They send larger ones in chunks of 16 MiB. */
export const MAX_UPLOAD_BYTES = 50_100_000;
/** The answer to a download of content that has to be fetched in chunks. Clients from before there were chunks show the error to their user. */
export type InChunks = { error: string; chunks: number };
/** The header of an upload that has the SHA-256 of what is sent, in hexadecimal. */
export const CHECKSUM = "Checksum";
