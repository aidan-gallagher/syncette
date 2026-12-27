/** One file in a vault. The server keeps an entry for deleted files too, so devices that were offline find out. */
export interface FileInfo {
	id: string;
	path: string;
	/** Goes up by one at every change. */
	version: number;
	/** The SHA-256 of its content, or null if the file was deleted. */
	hash: string | null;
}

/** Creates, changes, moves or deletes a file. `version` is the one this device last had, or 0 for a new file. If the server has another by now, nothing is saved. */
export type Change = FileInfo;

export interface SetReply {
	saved: boolean;
	/** What the server has now, if anything. Its path can differ from the one asked for, if another file has that one. */
	file: FileInfo | null;
	/** Nothing was saved, because the content has to be uploaded first. */
	needsContent?: boolean;
	/** Nothing was saved, because this other file already has the new one's path. */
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
	/** Makes a code that lets one more device join, once, within ten minutes. */
	invite: { request: undefined; result: string };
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
export const API = "/v2/vaults";
/** The code a WebSocket is closed with when its device is removed. */
export const REMOVED = 4001;

/** What a device hears over its WebSocket: a file that another device changed. */
export type ServerMessage = { type: "file"; file: FileInfo };

/** Says which files do not sync, with the same rules as `.gitignore`. It is the only hidden file that syncs. */
export const IGNORE_FILE = ".notetideignore";
/** An upload has to fit in what Cloudflare lets a Worker receive. */
export const MAX_FILE_BYTES = 50_000_000;

/** Whether a file at this path can sync. Paths come from other devices, so they must never reach outside the vault or into hidden folders. */
export function isSyncable(path: unknown): path is string {
	if (path === IGNORE_FILE) return true;
	return typeof path === "string" && path.length <= 1000 && !/[\\\0]/.test(path) && path.split("/").every((part) => part !== "" && !part.startsWith("."));
}

/** Adds a suffix to a file's name: `a/b.md` becomes `a/b suffix.md`. A second ignore file becomes a note, where it can be seen. */
export function withSuffix(path: string, suffix: string): string {
	if (path === IGNORE_FILE) return `${IGNORE_FILE.slice(1)} ${suffix}.md`;
	const dot = path.lastIndexOf(".");
	const [name, type] = dot > path.lastIndexOf("/") + 1 ? [path.slice(0, dot), path.slice(dot)] : [path, ""];
	return `${name} ${suffix}${type}`;
}
