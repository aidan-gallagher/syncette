//! Merges two versions of a text that both started from a third.

use std::collections::HashSet;
use std::ops::Range;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// Texts that differ almost everywhere take long to compare exactly. After this, the comparison gets rougher.
const MAX_COMPARE: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq)]
pub struct Merged {
	pub text: String,
	/// Whether both sides changed the same words, so the result may need tidying up.
	pub overlapped: bool,
}

/// Keeps the changes of both sides. Where both changed the same words, their words come first and ours after.
/// Without `by_word`, a line that both sides changed is kept twice.
pub fn merge(base: &str, ours: &str, theirs: &str, by_word: bool) -> Merged {
	let [base, ours, theirs] = [base, ours, theirs].map(|text| text.split_inclusive('\n').collect::<Vec<_>>());
	let mut merged = Merged { text: String::new(), overlapped: false };
	for part in split(&base, &ours, &theirs) {
		match part {
			Part::Clean(lines) => add_lines(&mut merged.text, lines),
			Part::Both { base, ours, theirs } => merge_lines(base, ours, theirs, by_word, &mut merged),
		}
	}
	merged
}

/// The last line of a text can lack its end, which it needs once another follows.
fn add_lines(text: &mut String, lines: &[&str]) {
	if !lines.is_empty() && !text.is_empty() && !text.ends_with('\n') {
		text.push('\n');
	}
	text.extend(lines.iter().copied());
}

/// Lines that `after` lacks, of those that `before` has and `earlier` did not.
pub fn lost_lines<'a>(earlier: &str, before: &'a str, after: &str) -> Vec<&'a str> {
	let [earlier, after] = [earlier, after].map(|text| text.lines().collect::<HashSet<_>>());
	before.lines().filter(|line| !line.trim().is_empty() && !earlier.contains(line) && !after.contains(line)).collect()
}

enum Part<'a, 't> {
	/// Changed by one side at most, or by both in the same way.
	Clean(&'a [&'t str]),
	Both { base: &'a [&'t str], ours: &'a [&'t str], theirs: &'a [&'t str] },
}

/// One change: the pieces of the base that it replaces, and what it puts there.
struct Change {
	base: Range<usize>,
	new: Range<usize>,
}

/// Splits the texts into parts that one side changed, or that both did. Changes next to each other stay apart.
fn split<'a, 't>(base: &'a [&'t str], ours: &'a [&'t str], theirs: &'a [&'t str]) -> Vec<Part<'a, 't>> {
	let mut changes = [changes(base, ours).into_iter().peekable(), changes(base, theirs).into_iter().peekable()];
	let mut parts = Vec::new();
	let mut done = 0;
	loop {
		let starts = changes.each_mut().map(|side| side.peek().map(|change| (change.base.start, change.base.end)));
		let Some((start, mut end)) = starts.into_iter().flatten().min() else { break };
		// Both sides take turns, because each change can make the part longer and so reach another one.
		let mut found: [Option<Change>; 2] = [None, None];
		let mut grew = true;
		while grew {
			grew = false;
			for (side, found) in changes.iter_mut().zip(&mut found) {
				while let Some(next) = side.next_if(|next| {
					(next.base.start, next.base.end) == (start, end) || (next.base.start < end && next.base.end > start)
				}) {
					end = end.max(next.base.end);
					match found {
						Some(first) => (first.base.end, first.new.end) = (next.base.end, next.new.end),
						None => *found = Some(next),
					}
					grew = true;
				}
			}
		}
		parts.push(Part::Clean(&base[done..start]));
		// What a side has for the whole part, which can start before its first change and end after its last.
		let whole = |change: &Change, side: &'a [&'t str]| &side[change.new.start - (change.base.start - start)..change.new.end + (end - change.base.end)];
		parts.push(match found {
			[Some(mine), Some(other)] => {
				let (ours, theirs) = (whole(&mine, ours), whole(&other, theirs));
				if ours == theirs { Part::Clean(ours) } else { Part::Both { base: &base[start..end], ours, theirs } }
			}
			[Some(mine), None] => Part::Clean(whole(&mine, ours)),
			[None, Some(other)] => Part::Clean(whole(&other, theirs)),
			[None, None] => unreachable!("the part starts at a change"),
		});
		done = end;
	}
	parts.push(Part::Clean(&base[done..]));
	parts
}

fn changes(base: &[&str], new: &[&str]) -> Vec<Change> {
	let mut changes: Vec<Change> = Vec::new();
	for change in capture_diff_slices_deadline(Algorithm::Myers, base, new, Some(Instant::now() + MAX_COMPARE)) {
		if matches!(change, DiffOp::Equal { .. }) {
			continue;
		}
		let (base, new) = (change.old_range(), change.new_range());
		match changes.last_mut() {
			Some(last) if last.base.end == base.start && last.new.end == new.start => (last.base.end, last.new.end) = (base.end, new.end),
			_ => changes.push(Change { base, new }),
		}
	}
	changes
}

/// Merges lines that both sides changed, word by word if they still have most words in common.
fn merge_lines(base: &[&str], ours: &[&str], theirs: &[&str], by_word: bool, merged: &mut Merged) {
	if let Some(all) = whole(ours, theirs) {
		add_lines(&mut merged.text, all);
		return;
	}
	if by_word && !base.is_empty() && !ours.is_empty() && !theirs.is_empty() {
		let [base, ours, theirs] = [base, ours, theirs].map(|lines| lines.concat());
		let [base, ours, theirs] = [&base, &ours, &theirs].map(|text| words(text));
		let mut text = String::new();
		let mut clashes = 0;
		for part in split(&base, &ours, &theirs) {
			match part {
				Part::Clean(words) => text.extend(words.iter().copied()),
				Part::Both { base, ours, theirs } => {
					clashes += count(base);
					if let Some(all) = whole(ours, theirs) {
						text.extend(all.iter().copied());
						continue;
					}
					text.extend(theirs.iter().copied());
					let is_joined = [theirs.last(), ours.first()].iter().all(|word| word.is_some_and(|word| !word.trim().is_empty()));
					if is_joined {
						text.push(' ');
					}
					text.extend(ours.iter().copied());
				}
			}
		}
		if clashes * 2 <= count(&base) {
			add_lines(&mut merged.text, &[&text]);
			merged.overlapped |= clashes > 0;
			return;
		}
	}
	// Two new pieces in one place do not overlap. They only need an order.
	merged.overlapped |= !base.is_empty();
	add_both(&mut merged.text, ours, theirs);
}

/// Adds the lines of both sides, but those that they share only once.
fn add_both(text: &mut String, ours: &[&str], theirs: &[&str]) {
	let [mine, other] = [ours, theirs].map(|lines| lines.iter().map(|line| line.trim_end_matches('\n')).collect::<Vec<_>>());
	for change in capture_diff_slices_deadline(Algorithm::Myers, &other, &mine, Some(Instant::now() + MAX_COMPARE)) {
		add_lines(text, &theirs[change.old_range()]);
		if !matches!(change, DiffOp::Equal { .. }) {
			add_lines(text, &ours[change.new_range()]);
		}
	}
	if text.ends_with(|letter| letter != '\n') && ours.last().is_some_and(|line| line.ends_with('\n')) {
		text.push('\n');
	}
}

/// The side that has everything the other one has, if one does. This also keeps text from doubling when a merge is done again.
fn whole<'a, 't>(ours: &'a [&'t str], theirs: &'a [&'t str]) -> Option<&'a [&'t str]> {
	let has = |more: &[&str], less: &[&str]| !less.is_empty() && (more.starts_with(less) || more.ends_with(less));
	if has(ours, theirs) {
		Some(ours)
	} else if has(theirs, ours) {
		Some(theirs)
	} else {
		None
	}
}

fn count(words: &[&str]) -> usize {
	words.iter().filter(|word| !word.trim().is_empty()).count()
}

/// Splits a text into words, spaces, and single other characters.
fn words(text: &str) -> Vec<&str> {
	let kind = |letter: char| match letter {
		_ if letter.is_alphanumeric() => 0,
		'\n' => 1,
		_ if letter.is_whitespace() => 2,
		_ => 3,
	};
	let mut words = Vec::new();
	let mut start = 0;
	let mut last = None;
	for (index, letter) in text.char_indices() {
		let this = kind(letter);
		if last.is_some_and(|last| last != this || this == 1 || this == 3) {
			words.push(&text[start..index]);
			start = index;
		}
		last = Some(this);
	}
	if start < text.len() {
		words.push(&text[start..]);
	}
	words
}

#[cfg(test)]
mod tests {
	use super::*;

	fn check(base: &str, ours: &str, theirs: &str, text: &str, overlapped: bool) {
		assert_eq!(merge(base, ours, theirs, true), Merged { text: text.into(), overlapped }, "{base:?} {ours:?} {theirs:?}");
	}

	#[test]
	fn keeps_changes_to_different_lines() {
		check("eggs\nbread\n", "milk\neggs\nbread\n", "eggs\nbread\ncheese\n", "milk\neggs\nbread\ncheese\n", false);
		check("a\nb\nc\n", "a\nc\n", "a\nb\nC\n", "a\nC\n", false);
		check("one\ntwo\n", "one!\ntwo\n", "one\ntwo!\n", "one!\ntwo!\n", false);
	}

	#[test]
	fn keeps_changes_to_different_words_of_one_line() {
		check("the cat sat on the mat", "the big cat sat on the mat", "the cat sat on the red mat", "the big cat sat on the red mat", false);
	}

	#[test]
	fn keeps_both_when_the_same_words_changed() {
		check("eggs\n", "12 eggs\n", "6 eggs\n", "6 12 eggs\n", false);
		check("buy some red apples today\n", "buy some green apples today\n", "buy some old apples today\n", "buy some old green apples today\n", true);
	}

	#[test]
	fn keeps_whole_lines_apart_when_both_were_rewritten() {
		check("a b c d\n", "one two\n", "three four\n", "three four\none two\n", true);
		check("a b c d", "one two", "three four", "three four\none two", true);
	}

	#[test]
	fn keeps_an_edit_when_the_other_side_deleted_the_line() {
		check("a\nold line here\nb\n", "a\nb\n", "a\nold line there\nb\n", "a\nold line there\nb\n", true);
	}

	#[test]
	fn keeps_two_additions_in_one_place() {
		check("a\n", "a\nours\n", "a\ntheirs\n", "a\ntheirs\nours\n", false);
		check("a", "a\nours", "a\ntheirs", "a\ntheirs\nours", false);
		check("", "ours", "theirs", "theirs\nours", false);
	}

	#[test]
	fn does_not_double_what_both_sides_have() {
		check("a\n", "a\nb\nc\n", "a\nb\n", "a\nb\nc\n", false);
		check("a\n", "a\nsame\n", "a\nsame\n", "a\nsame\n", false);
		let once = merge("a\nb\n", "a\nx\nb\n", "a\nb\ny\n", true).text;
		check("a\nb\n", &once, "a\nb\ny\n", &once, false);
	}

	#[test]
	fn does_not_take_long_when_everything_changed() {
		let text = |seed: &str| (0..100_000).map(|line| format!("{line} {seed} {}\n", line * 7919 % 1000)).collect::<String>();
		let start = Instant::now();
		let merged = merge(&text("base"), &text("ours"), &text("theirs"), true);
		assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
		assert!(merged.text.contains("ours") && merged.text.contains("theirs"));
	}

	#[test]
	fn keeps_a_line_twice_when_words_must_not_mix() {
		let merged = merge("a\nnotes\n", "a\nnotes 1\n", "a\nnotes 2", false);
		assert_eq!(merged, Merged { text: "a\nnotes 2\nnotes 1\n".into(), overlapped: true });
	}

	#[test]
	fn keeps_lines_once_that_both_sides_added() {
		check("a\n", "a\nshared\nours\n", "a\ntheirs\nshared\n", "a\ntheirs\nshared\nours\n", false);
		check("a\n", "a\nours\nshared\n", "a\nshared\ntheirs", "a\nours\nshared\ntheirs\n", false);
	}

	#[test]
	fn does_not_join_lines_when_the_end_of_one_is_missing() {
		check("a\nb\n", "a\nb\nc\n", "a\nB", "a\nB\nc\n", false);
	}

	/// Whatever happens, a word that one side added must still be there.
	#[test]
	fn never_loses_an_added_word() {
		let mut seed = 1_u32;
		let mut random = move |below: usize| {
			seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
			(seed >> 8) as usize % below
		};
		for round in 0..3000 {
			let base: Vec<String> = (0..random(12)).map(|word| format!("w{word}{}", ["\n", " ", ". "][random(3)])).collect();
			let mut edit = |side: &str| {
				let mut words = base.clone();
				let mut added = Vec::new();
				for number in 0..random(4) {
					let at = random(words.len() + 1);
					if random(3) == 0 && at < words.len() {
						words.remove(at);
						continue;
					}
					added.push(format!("{side}{number}"));
					words.insert(at, format!("{side}{number}{}", ["\n", " ", ""][random(3)]));
				}
				let text = words.concat();
				// A word can be removed again by the same side.
				added.retain(|word| text.contains(word.as_str()));
				(text, added)
			};
			let (ours, mine) = edit("ours");
			let (theirs, other) = edit("theirs");
			let base = base.concat();
			for by_word in [true, false] {
				let text = merge(&base, &ours, &theirs, by_word).text;
				for word in mine.iter().chain(&other) {
					assert!(text.contains(word.as_str()), "round {round} lost {word}: {base:?} {ours:?} {theirs:?} {text:?}");
				}
				assert_eq!(merge(&base, &ours, &base, by_word).text, ours);
				assert_eq!(merge(&base, &base, &theirs, by_word).text, theirs);
			}
		}
	}

	#[test]
	fn finds_what_an_old_version_removed() {
		assert_eq!(lost_lines("a\n", "a\nfrom the phone\n\n", "a\nmine\n"), ["from the phone"]);
		assert!(lost_lines("a\n", "a\nb\n", "b\n").is_empty());
	}
}
