import { diff3Merge, diffIndices } from "node-diff3";

const words = (text: string) => text.match(/\n|[^\S\n]+|\S+/g) ?? [];

const lines = (text: string) => text.split("\n");

function mergeWords(base: string, ours: string, theirs: string): string {
	return diff3Merge(words(ours), words(base), words(theirs))
		.flatMap(({ ok, conflict }) => ok ?? [...conflict!.b, ...conflict!.a])
		.join("");
}

/** Merges like Syncette: line by line, then word by word. Where both sides changed the same words, theirs come first. */
export function merge(base: string, ours: string, theirs: string): string {
	return diff3Merge(lines(ours), lines(base), lines(theirs))
		.flatMap(({ ok, conflict }) => {
			if (ok) return ok;
			const { a, o, b } = conflict!;
			// Changes to lines next to each other come as one clash, but they do not touch.
			if (a.length === o.length && b.length === o.length) return o.map((line, n) => (a[n] === line ? b[n] : b[n] === line ? a[n] : mergeWords(line, a[n], b[n])));
			return o.length === 0 ? [...b, ...a] : lines(mergeWords(o.join("\n"), a.join("\n"), b.join("\n")));
		})
		.join("\n");
}

/** A text in pieces, with those that `before` lacks marked as new. */
export function compare(before: string, after: string): { text: string; isNew: boolean }[] {
	const now = words(after);
	const pieces = [];
	let done = 0;
	for (const { buffer2: [start, length] } of diffIndices(words(before), now)) {
		pieces.push({ text: now.slice(done, start).join(""), isNew: false }, { text: now.slice(start, start + length).join(""), isNew: true });
		done = start + length;
	}
	return [...pieces, { text: now.slice(done).join(""), isNew: false }];
}
