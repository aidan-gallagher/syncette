//! Reads and changes the synced folder.

use std::collections::BTreeMap;
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind, Read, Write};
use std::iter;
use std::ops::Deref;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::crypt::Crypt;
use crate::rules::{IGNORE_FILE, IgnoreRules, OWN_FOLDER, conflict_path, is_own, is_syncable, stamp};
use crate::{Error, Result};

const KEEP_TRASH: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// A file that was changed more recently may not be complete yet. It could also change again without its time changing.
const SETTLE: Duration = Duration::from_millis(60);
const MAX_READS: usize = 20;
/// While a file is read, looks this often whether it changed. Otherwise a large one that is still being written would be read in vain, many times.
const LOOK_EVERY_BYTES: usize = 16 * 1024 * 1024;

/// Tells whether a file changed without reading it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stat {
	pub size: u64,
	/// Nanoseconds since 1970, like `changed`.
	pub modified: i64,
	/// Unlike `modified`, programs cannot set this one.
	pub changed: i64,
	pub inode: u64,
}

impl From<&Metadata> for Stat {
	fn from(data: &Metadata) -> Self {
		let nanos = |seconds: i64, nanos: i64| seconds.saturating_mul(1_000_000_000).saturating_add(nanos);
		Self { size: data.len(), modified: nanos(data.mtime(), data.mtime_nsec()), changed: nanos(data.ctime(), data.ctime_nsec()), inode: data.ino() }
	}
}

#[derive(Default)]
pub struct Scan {
	pub files: BTreeMap<String, Stat>,
	/// Files and folders that cannot be synced, with the reason. They must not count as deleted.
	pub blocked: Vec<(String, String)>,
}

/// A path for a file that is still being written. What is left there is removed when this is dropped.
pub struct Temporary(PathBuf);

impl Deref for Temporary {
	type Target = Path;

	fn deref(&self) -> &Path {
		&self.0
	}
}

impl Drop for Temporary {
	fn drop(&mut self) {
		let _ = fs::remove_file(&self.0);
	}
}

#[derive(Clone)]
pub struct Folder {
	root: PathBuf,
	/// Whether `a.md` and `A.md` are one file here, as on phones.
	ignores_case: bool,
	/// Whether some characters are not allowed in names here.
	is_strict: bool,
}

impl Folder {
	pub fn open(root: &Path) -> Result<Self> {
		let own = root.join(OWN_FOLDER);
		fs::create_dir_all(&own).map_err(|error| Error::at(&own, &error))?;
		// Others on this computer must not read the key, or copies of private files. A phone's shared storage has no permissions.
		let _ = fs::set_permissions(&own, fs::Permissions::from_mode(0o700));
		let trial = own.join("a?b");
		let is_strict = File::create(&trial).is_err();
		let _ = fs::remove_file(&trial);
		let folder = Self { root: root.to_owned(), ignores_case: root.join(OWN_FOLDER.to_uppercase()).exists(), is_strict };
		// Keeps the key and the token out of a repository, if the folder is one.
		let ignore = own.join(".gitignore");
		if !ignore.exists() {
			fs::write(&ignore, "*\n").map_err(|error| Error::at(&ignore, &error))?;
		}
		Ok(folder)
	}

	/// Removes unfinished files, and what has been in the trash for long. Only for the one process that syncs this folder.
	pub fn clean(&self) {
		let _ = fs::remove_dir_all(self.own("tmp"));
		let is_old = |entry: &fs::DirEntry| entry.metadata().and_then(|data| data.modified()).is_ok_and(|time| time.elapsed().is_ok_and(|age| age > KEEP_TRASH));
		for entry in fs::read_dir(self.own("trash")).into_iter().flatten().flatten().filter(is_old) {
			let _ = fs::remove_dir_all(entry.path());
		}
	}

	pub fn full(&self, path: &str) -> PathBuf {
		self.root.join(path)
	}

	pub fn ignores_case(&self) -> bool {
		self.ignores_case
	}

	/// Whether a file can have this path here.
	pub fn allows(&self, path: &str) -> bool {
		!self.is_strict || !path.contains(|letter: char| matches!(letter, '"' | '*' | ':' | '<' | '>' | '?' | '|' | '\x7f') || letter.is_control())
	}

	/// Whether two paths lead to one file here, although they are not the same.
	pub fn are_same(&self, a: &str, b: &str) -> bool {
		self.ignores_case && a != b && a.to_lowercase() == b.to_lowercase()
	}

	fn own(&self, name: &str) -> PathBuf {
		self.root.join(OWN_FOLDER).join(name)
	}

	pub fn rules(&self) -> Result<IgnoreRules> {
		let path = self.full(IGNORE_FILE);
		match fs::read(&path) {
			Ok(bytes) => Ok(IgnoreRules::new(&String::from_utf8_lossy(&bytes))),
			Err(error) if error.kind() == ErrorKind::NotFound => Ok(IgnoreRules::new("")),
			// Going on without the rules could send a private file.
			Err(error) => Err(Error::at(&path, &error)),
		}
	}

	/// Finds every file that syncs.
	pub fn scan(&self, rules: &IgnoreRules) -> Result<Scan> {
		let mut scan = Scan::default();
		let entries = fs::read_dir(&self.root).map_err(|error| Error::at(&self.root, &error))?;
		self.scan_entries(entries, "", rules, &mut scan);
		Ok(scan)
	}

	fn scan_entries(&self, entries: fs::ReadDir, parent: &str, rules: &IgnoreRules, scan: &mut Scan) {
		for entry in entries {
			let entry = match entry {
				Ok(entry) => entry,
				Err(error) => {
					scan.blocked.push((parent.into(), error.to_string()));
					continue;
				}
			};
			let name = entry.file_name();
			let path = format!("{parent}{}", name.to_string_lossy());
			if name.to_str().is_some_and(is_own) {
				continue;
			}
			// Does not follow links, which could lead out of the folder.
			let data = match entry.metadata() {
				Ok(data) => data,
				Err(error) if error.kind() == ErrorKind::NotFound => continue,
				Err(error) => {
					scan.blocked.push((path, error.to_string()));
					continue;
				}
			};
			if if data.is_dir() { rules.cover_folder(&path) } else { rules.cover(&path) } {
				continue;
			}
			let blocked = if name.to_str().is_none() || (!data.is_dir() && !is_syncable(&path)) {
				Some("its name cannot be used on every device".into())
			} else if data.is_dir() {
				match fs::read_dir(entry.path()) {
					Ok(entries) => {
						self.scan_entries(entries, &format!("{path}/"), rules, scan);
						None
					}
					Err(error) if error.kind() == ErrorKind::NotFound => None,
					Err(error) => Some(error.to_string()),
				}
			} else if data.is_symlink() {
				Some("links do not sync".into())
			} else if !data.is_file() {
				Some("it is not a normal file".into())
			} else {
				scan.files.insert(path.clone(), Stat::from(&data));
				None
			};
			scan.blocked.extend(blocked.map(|why| (path, why)));
		}
	}

	/// Returns nothing if there is no normal file here.
	pub fn stat(&self, path: &str) -> Option<Stat> {
		fs::symlink_metadata(self.full(path)).ok().filter(Metadata::is_file).map(|data| Stat::from(&data))
	}

	/// Waits until nobody is writing the file, and hashes it. Returns nothing if it is gone.
	pub fn hash(&self, crypt: &Crypt, path: &str) -> io::Result<Option<(Stat, String)>> {
		for _ in 0..MAX_READS {
			let Some(before) = self.stat(path) else { return Ok(None) };
			if let Some(wait) = settles_in(&before) {
				sleep(wait);
				if self.stat(path) != Some(before) {
					continue;
				}
			}
			let settled = File::open(self.full(path)).and_then(|file| crypt.hash_reader(Settled { file, is_same: || self.stat(path) == Some(before), read: 0 }));
			let hash = match settled {
				Ok(hash) => hash,
				Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
				Err(error) if error.kind() == ErrorKind::ResourceBusy => continue,
				Err(error) => return Err(error),
			};
			if self.stat(path) == Some(before) {
				return Ok(Some((before, hash)));
			}
		}
		Err(io::Error::new(ErrorKind::ResourceBusy, "it keeps changing"))
	}

	/// Reads a file that should have this content. Returns nothing if it does not.
	pub fn read(&self, crypt: &Crypt, path: &str, hash: &str) -> Option<Vec<u8>> {
		fs::read(self.full(path)).ok().filter(|bytes| crypt.hash(bytes) == hash)
	}

	pub fn temporary(&self) -> Result<Temporary> {
		static FILES: AtomicUsize = AtomicUsize::new(0);
		let folder = self.own("tmp");
		fs::create_dir_all(&folder).map_err(|error| Error::at(&folder, &error))?;
		Ok(Temporary(folder.join(FILES.fetch_add(1, Ordering::Relaxed).to_string())))
	}

	/// Where a large file is kept while it is fetched. Unlike a temporary one, it stays until it is complete, even if the program stops.
	pub fn partial(&self, hash: &str) -> Result<PathBuf> {
		// It comes from another device, and must not lead anywhere else.
		if hash.is_empty() || !hash.bytes().all(|letter| letter.is_ascii_hexdigit()) {
			return Err(Error::Local("its hash is not valid".into()));
		}
		let folder = self.own("partial");
		fs::create_dir_all(&folder).map_err(|error| Error::at(&folder, &error))?;
		Ok(folder.join(hash))
	}

	/// Removes what was fetched of large files, except of those with these hashes.
	pub fn clean_partials(&self, is_wanted: impl Fn(&str) -> bool) {
		for entry in fs::read_dir(self.own("partial")).into_iter().flatten().flatten() {
			if !entry.file_name().to_str().is_some_and(&is_wanted) {
				let _ = fs::remove_file(entry.path());
			}
		}
	}

	/// Puts a finished file in its place at once, so that no program ever reads half of it.
	/// Returns nothing if the file that was there is not the expected one any more.
	pub fn put(&self, path: &str, temporary: &Path, expected: Option<Stat>) -> Result<Option<Stat>> {
		let target = self.full(path);
		self.make_parents(path)?;
		let there = fs::symlink_metadata(&target).ok();
		if there.as_ref().is_some_and(Metadata::is_dir) {
			return Err(Error::Local("there is a folder with its name".into()));
		}
		if let Some(there) = &there {
			fs::set_permissions(temporary, there.permissions()).map_err(|error| Error::at(temporary, &error))?;
		}
		if there.as_ref().map(Stat::from) != expected {
			return Ok(None);
		}
		fs::rename(temporary, &target).map_err(|error| Error::at(&target, &error))?;
		Ok(self.stat(path))
	}

	/// Like `put`, for a text.
	pub fn write(&self, path: &str, text: &[u8], expected: Option<Stat>) -> Result<Option<Stat>> {
		let temporary = self.temporary()?;
		File::create(&*temporary)
			.and_then(|mut file| file.write_all(text).and_then(|()| file.sync_all()))
			.map_err(|error| Error::at(&temporary, &error))?;
		self.put(path, &temporary, expected)
	}

	/// Moves a file to a path that is free.
	pub fn rename(&self, from: &str, to: &str) -> Result<()> {
		if self.are_same(from, to) {
			// The system takes both paths for one, and would do nothing.
			let between = self.spare_path(to);
			self.rename(from, &between)?;
			return self.rename(&between, to);
		}
		let (source, target) = (self.full(from), self.full(to));
		self.make_parents(to)?;
		if fs::symlink_metadata(&target).is_ok() {
			return Err(Error::Local(format!("there is something else at {to}")));
		}
		fs::rename(&source, &target).map_err(|error| Error::at(&source, &error))?;
		self.remove_empty_parents(from);
		Ok(())
	}

	/// Copies a file to a path that is free.
	pub fn copy(&self, from: &str, to: &str) -> Result<()> {
		let target = self.full(to);
		let temporary = self.temporary()?;
		fs::copy(self.full(from), &*temporary).map_err(|error| Error::at(&target, &error))?;
		// Not every system has hard links. Renaming replaces what is there, so look first.
		fs::hard_link(&*temporary, &target)
			.or_else(|error| if fs::symlink_metadata(&target).is_ok() { Err(error) } else { fs::rename(&*temporary, &target) })
			.map_err(|error| Error::at(&target, &error))
	}

	/// A free path for a file that has to make room, or for a second version of it. Another device can have chosen the same name in the same second.
	pub fn spare_path(&self, path: &str) -> String {
		iter::repeat_with(|| conflict_path(path)).find(|path| fs::symlink_metadata(self.full(path)).is_err()).expect("a free name")
	}

	pub fn trash(&self, path: &str) -> Result<()> {
		let target = self.trash_path(path)?;
		fs::rename(self.full(path), &target).map_err(|error| Error::at(&target, &error))?;
		self.remove_empty_parents(path);
		Ok(())
	}

	/// Puts a version of a file in the trash that is not in the folder any more.
	pub fn trash_text(&self, path: &str, text: &str) -> Result<()> {
		let target = self.trash_path(path)?;
		fs::write(&target, text).map_err(|error| Error::at(&target, &error))
	}

	fn trash_path(&self, path: &str) -> Result<PathBuf> {
		let trash = self.own("trash");
		let now = stamp();
		let target = (1..)
			.map(|number| trash.join(if number == 1 { now.clone() } else { format!("{now} {number}") }).join(path))
			.find(|target| fs::symlink_metadata(target).is_err())
			.expect("a free name");
		let parent = target.parent().expect("a path in the trash");
		fs::create_dir_all(parent).map_err(|error| Error::at(parent, &error))?;
		Ok(target)
	}

	fn make_parents(&self, path: &str) -> Result<()> {
		let target = self.full(path);
		let parent = target.parent().expect("a path in the folder");
		// A link could lead out of the folder.
		if parents(path).any(|parent| fs::symlink_metadata(self.full(parent)).is_ok_and(|data| data.is_symlink())) {
			return Err(Error::Local("it would be inside a link".into()));
		}
		fs::create_dir_all(parent).map_err(|error| Error::at(parent, &error))
	}

	fn remove_empty_parents(&self, path: &str) {
		for parent in parents(path) {
			if fs::remove_dir(self.full(parent)).is_err() {
				return;
			}
		}
	}
}

/// Fails as soon as the file that it reads has changed.
struct Settled<IsSame> {
	file: File,
	is_same: IsSame,
	/// How much was read since the last look.
	read: usize,
}

impl<IsSame: Fn() -> bool> Read for Settled<IsSame> {
	fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
		if self.read >= LOOK_EVERY_BYTES {
			self.read = 0;
			if !(self.is_same)() {
				return Err(ErrorKind::ResourceBusy.into());
			}
		}
		let length = self.file.read(buffer)?;
		self.read += length;
		Ok(length)
	}
}

/// The folders that a file is in, starting with the closest.
pub fn parents(path: &str) -> impl Iterator<Item = &str> {
	path.rmatch_indices('/').map(|(end, _)| &path[..end])
}

fn settles_in(stat: &Stat) -> Option<Duration> {
	let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos() as i64;
	let age = now.checked_sub(stat.changed).filter(|age| *age >= 0)?;
	SETTLE.checked_sub(Duration::from_nanos(age as u64)).filter(|wait| !wait.is_zero())
}

#[cfg(test)]
mod tests {
	use std::os::unix::fs::{PermissionsExt, symlink};

	use super::*;

	fn folder() -> (tempfile::TempDir, Folder) {
		let root = tempfile::tempdir().unwrap();
		let folder = Folder::open(root.path()).unwrap();
		(root, folder)
	}

	#[test]
	fn finds_what_syncs() {
		let (root, folder) = folder();
		for path in ["a.md", "b/c.md", ".hidden", ".git/x", "b/.x", "b/.syncette/state.db", "private/n.md", IGNORE_FILE] {
			fs::create_dir_all(root.path().join(path).parent().unwrap()).unwrap();
			fs::write(root.path().join(path), path).unwrap();
		}
		symlink("a.md", root.path().join("link.md")).unwrap();
		File::create(root.path().join("large")).unwrap().set_len(1 << 40).unwrap();
		let scan = folder.scan(&IgnoreRules::new("private/")).unwrap();
		assert_eq!(scan.files.keys().collect::<Vec<_>>(), [".git/x", ".hidden", IGNORE_FILE, "a.md", "b/.x", "b/c.md", "large"]);
		assert_eq!(scan.blocked.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>(), ["link.md"]);
	}

	#[test]
	fn notices_a_change_that_leaves_size_and_time_alone() {
		let (root, folder) = folder();
		let path = root.path().join("a.md");
		fs::write(&path, "one").unwrap();
		let time = fs::metadata(&path).unwrap().modified().unwrap();
		let crypt = Crypt::random();
		let (stat, hash) = folder.hash(&crypt, "a.md").unwrap().unwrap();
		assert_eq!(hash, crypt.hash(b"one"));
		fs::write(&path, "two").unwrap();
		File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
		assert_ne!(folder.stat("a.md"), Some(stat));
	}

	#[test]
	fn stops_reading_a_file_that_changes() {
		let root = tempfile::tempdir().unwrap();
		let path = root.path().join("large");
		fs::write(&path, "x").unwrap();
		let looks = std::cell::Cell::new(0);
		let is_same = || {
			looks.set(looks.get() + 1);
			looks.get() < 3
		};
		File::options().write(true).open(&path).unwrap().set_len(10 * LOOK_EVERY_BYTES as u64).unwrap();
		let error = Crypt::random().hash_reader(Settled { file: File::open(&path).unwrap(), is_same, read: 0 }).unwrap_err();
		assert_eq!((error.kind(), looks.get()), (ErrorKind::ResourceBusy, 3));
	}

	#[test]
	fn keeps_only_the_partial_files_that_are_wanted() {
		let (_root, folder) = folder();
		for wrong in ["", "../a", "/etc/a", "a/b"] {
			assert!(folder.partial(wrong).is_err());
		}
		let (a, b) = (folder.partial("aa").unwrap(), folder.partial("bb").unwrap());
		for path in [&a, &b] {
			fs::write(path, "x").unwrap();
		}
		folder.clean();
		folder.clean_partials(|hash| hash == "aa");
		assert_eq!((a.exists(), b.exists()), (true, false));
	}

	#[test]
	fn replaces_a_file_only_if_it_is_the_expected_one() {
		let (root, folder) = folder();
		let path = root.path().join("a.md");
		fs::write(&path, "one").unwrap();
		fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
		let stat = folder.stat("a.md");
		assert!(folder.write("a.md", b"new", None).unwrap().is_none());
		assert!(folder.write("a.md", b"new", stat).unwrap().is_some());
		assert_eq!(fs::read_to_string(&path).unwrap(), "new");
		assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640);
		assert!(folder.write("x/y.md", b"new", None).unwrap().is_some());
	}

	#[test]
	fn never_copies_over_another_file() {
		let (root, folder) = folder();
		fs::write(root.path().join("a.png"), "a").unwrap();
		fs::write(root.path().join("b.png"), "b").unwrap();
		assert!(folder.copy("a.png", "b.png").is_err());
		assert_eq!(fs::read(root.path().join("b.png")).unwrap(), b"b");
		folder.copy("a.png", "c.png").unwrap();
		assert_eq!(fs::read(root.path().join("c.png")).unwrap(), b"a");
	}

	#[test]
	fn never_writes_through_a_link() {
		let (root, folder) = folder();
		let outside = tempfile::tempdir().unwrap();
		symlink(outside.path(), root.path().join("out")).unwrap();
		assert!(folder.write("out/a.md", b"new", None).is_err());
		assert!(fs::read_dir(outside.path()).unwrap().next().is_none());
	}

	#[test]
	fn keeps_what_it_removes() {
		let (root, folder) = folder();
		for text in ["one", "two"] {
			fs::create_dir_all(root.path().join("b/c")).unwrap();
			fs::write(root.path().join("b/c/a.md"), text).unwrap();
			folder.trash("b/c/a.md").unwrap();
		}
		assert!(!root.path().join("b").exists());
		let mut texts: Vec<_> = fs::read_dir(folder.own("trash")).unwrap().map(|entry| fs::read_to_string(entry.unwrap().path().join("b/c/a.md")).unwrap()).collect();
		texts.sort_unstable();
		assert_eq!(texts, ["one", "two"]);
		folder.clean();
		assert_eq!(fs::read_dir(folder.own("trash")).unwrap().count(), 2);
	}
}
