//! Which files sync, and how files are named.

use std::sync::atomic::{AtomicUsize, Ordering};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use jiff::Timestamp;

/// Holds the key, the trash, and files that are still being written. It never syncs.
pub const OWN_FOLDER: &str = ".syncette";
/// Says which files do not sync, with the same rules as `.gitignore`.
pub const IGNORE_FILE: &str = ".syncetteignore";
/// Larger files travel in chunks, and in the background.
pub const LARGE_BYTES: u64 = 50_000_000;
/// Larger texts are not merged. If two devices change one, both versions are kept.
pub const MAX_TEXT_BYTES: u64 = 5_000_000;

/// Files that can be merged. Not JSON, canvases or the like, because merging two edits can leave a file that no longer opens.
const TEXT_TYPES: &str = " md txt text log csv tsv tex bib rst org adoc diff patch srt vtt \
	html htm xml css scss sass less js mjs cjs jsx ts mts cts tsx vue svelte astro \
	py rb php pl lua r go rs java kt swift c h cc cpp hpp cs sql sh bash zsh fish ps1 bat \
	yml yaml toml ini cfg conf ";

/// Whether a file at this path can sync. Paths come from other devices, so they must never reach outside the folder or into our own.
pub fn is_syncable(path: &str) -> bool {
	// On a phone, a file whose name only differs in capitals would replace the ignore file.
	let is_false_ignore_file = path != IGNORE_FILE && path.eq_ignore_ascii_case(IGNORE_FILE);
	path.encode_utf16().count() <= 1000 && !path.contains(['\\', '\0']) && !is_false_ignore_file && path.split('/').all(|part| !matches!(part, "" | "." | "..") && !is_own(part))
}

/// Whether a folder with this name is Syncette's own. A folder further down can have one too, if it is connected by itself.
pub fn is_own(name: &str) -> bool {
	name.eq_ignore_ascii_case(OWN_FOLDER)
}

pub fn can_merge(path: &str) -> bool {
	let kind = split_name(path).1.trim_start_matches('.').to_lowercase();
	path == IGNORE_FILE || (!kind.is_empty() && TEXT_TYPES.contains(&format!(" {kind} ")))
}

/// Splits `a/b.md` into `a/b` and `.md`. The type is empty if the name has none.
fn split_name(path: &str) -> (&str, &str) {
	let name = path.rfind('/').map_or(0, |slash| slash + 1);
	match path.rfind('.') {
		Some(dot) if dot > name => path.split_at(dot),
		_ => (path, ""),
	}
}

/// Adds a suffix to a file's name: `a/b.md` becomes `a/b suffix.md`. A second ignore file becomes a visible file.
fn with_suffix(path: &str, suffix: &str) -> String {
	let (name, kind) = if path == IGNORE_FILE { (&IGNORE_FILE[1..], ".md") } else { split_name(path) };
	format!("{name} {suffix}{kind}")
}

/// A new path for a file that has to make room, or for a second version of it. Something can be there already.
pub fn conflict_path(path: &str) -> String {
	static COPIES: AtomicUsize = AtomicUsize::new(0);
	let copy = COPIES.fetch_add(1, Ordering::Relaxed);
	let number = if copy > 0 { format!(" {}", copy + 1) } else { String::new() };
	with_suffix(path, &format!("(conflict {}{number})", stamp()))
}

/// The time in UTC, in a way that every system allows in file names.
pub fn stamp() -> String {
	Timestamp::now().strftime("%Y-%m-%d %H%M%S").to_string()
}

/// What a folder's ignore file says.
pub struct IgnoreRules(Gitignore);

impl IgnoreRules {
	pub fn new(text: &str) -> Self {
		let mut builder = GitignoreBuilder::new("");
		// Every device has to read the rules in the same way, and some do not tell `Private` from `private`.
		builder.case_insensitive(true).expect("a valid setting");
		// Some Windows programs start a file with an invisible mark, which would become part of the first rule.
		for line in text.trim_start_matches('\u{feff}').lines() {
			// A rule that makes no sense counts for nothing, as in git.
			let _ = builder.add_line(None, line);
		}
		Self(builder.build().unwrap_or_else(|_| Gitignore::empty()))
	}

	/// Never the ignore file itself, or devices would no longer share its rules.
	pub fn cover(&self, path: &str) -> bool {
		if path == IGNORE_FILE {
			return false;
		}
		// As in git, nothing inside an ignored folder can be let through again.
		let in_ignored = path.match_indices('/').any(|(end, _)| self.0.matched(&path[..end], true).is_ignore());
		in_ignored || self.0.matched(path, false).is_ignore()
	}

	/// Whether nothing in this folder syncs.
	pub fn cover_folder(&self, path: &str) -> bool {
		path.match_indices('/').map(|(end, _)| &path[..end]).chain([path]).any(|folder| self.0.matched(folder, true).is_ignore())
	}
}

/// Adds the lines that only `ours` has to `theirs`. Losing a rule could send a private file.
pub fn join_rules(theirs: &str, ours: &str) -> String {
	let known: Vec<_> = theirs.lines().collect();
	let mut joined = theirs.to_owned();
	for line in ours.lines().filter(|line| !line.trim().is_empty() && !known.contains(line)) {
		if !joined.is_empty() && !joined.ends_with('\n') {
			joined.push('\n');
		}
		joined.push_str(line);
		joined.push('\n');
	}
	joined
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn accepts_only_paths_inside_the_folder() {
		for path in ["a.md", "a/b c.png", "noext", IGNORE_FILE, ".hidden", ".git/a", "a/.b", "...", "a/.syncetteignore", ".syncette2/a"] {
			assert!(is_syncable(path), "{path}");
		}
		for path in ["", "/a", "a//b", "../a", "a/../b", "./a", "a/.", "a\\b", "a/", ".syncette", ".syncette/state.db", ".SyncEtte/a", "a/.syncette/state.db", ".SyncetteIgnore"] {
			assert!(!is_syncable(path), "{path}");
		}
	}

	#[test]
	fn merges_only_types_that_stay_readable() {
		assert_eq!(["a.md", "a/B.TXT", IGNORE_FILE].map(can_merge), [true; 3]);
		assert_eq!(["a.json", "a.canvas", "md", "a/.md", "a.png", "a.md/b"].map(can_merge), [false; 6]);
	}

	#[test]
	fn keeps_the_type_of_a_copy() {
		let named = ["a.b/c.txt", "a/b.md", IGNORE_FILE, "a.b/c", "a/.b", ".b.json"].map(|path| with_suffix(path, "2"));
		assert_eq!(named, ["a.b/c 2.txt", "a/b 2.md", "syncetteignore 2.md", "a.b/c 2", "a/.b 2", ".b 2.json"]);
		assert_ne!(conflict_path("a.md"), conflict_path("a.md"));
		let digits_as_zero: String = stamp().chars().map(|letter| if letter.is_ascii_digit() { '0' } else { letter }).collect();
		assert_eq!(digits_as_zero, "0000-00-00 000000");
	}

	#[test]
	fn ignores_like_git_but_without_regard_to_case() {
		let rules = IgnoreRules::new("\u{feff}secret.md\r\n# a comment\n/top/\n*.draft.md\n!kept.draft.md\nPrivate/\n!private/open.md\n[\n");
		let paths = ["secret.md", "a/secret.md", "top/a.md", "a/top/b.md", "x.draft.md", "a/kept.draft.md", "# a comment", "private/a.md", "PRIVATE/open.md", "a/private/b/c.md"];
		let covered: Vec<_> = paths.into_iter().filter(|path| rules.cover(path)).collect();
		assert_eq!(covered, ["secret.md", "a/secret.md", "top/a.md", "x.draft.md", "private/a.md", "PRIVATE/open.md", "a/private/b/c.md"]);
		let all = IgnoreRules::new("*\n");
		assert_eq!([all.cover(IGNORE_FILE), all.cover("a.md")], [false, true]);
	}

	#[test]
	fn joins_rules_without_repeating_any() {
		assert_eq!(join_rules("a\nb", "b\n\nc\n"), "a\nb\nc\n");
		assert_eq!(join_rules("a\nb\n", "b"), "a\nb\n");
		assert_eq!(join_rules("", "a"), "a\n");
	}
}
