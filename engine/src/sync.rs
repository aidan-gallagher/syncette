//! Brings the folder and the server in line.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::{fs, mem};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::folder::{Folder, Stat, parents};
use crate::merge::{lost_lines, merge};
use crate::report::Report;
use crate::rules::{IGNORE_FILE, IgnoreRules, LARGE_BYTES, MAX_TEXT_BYTES, can_merge, conflict_path, is_syncable, join_rules};
use crate::server::{FileInfo, Server, SetReply, TRANSFERS_AT_ONCE};
use crate::state::{Record, State};
use crate::transfers::{Status, Transfers, Way};
use crate::{Error, Result};

/// Each round can lead to another: merging a file means that it has to be sent.
const MAX_ROUNDS: usize = 20;
/// How much is prepared at a time. Small files are held in memory until they are sent.
const BATCH_FILES: usize = 500;
const BATCH_BYTES: u64 = 20_000_000;
/// Smaller files are uploaded without asking whether the server has their content already.
const SMALL_BYTES: u64 = 1_000_000;
/// If this many files are gone at once, and most of all files, it is probably a mistake. A disk may not be connected, for example.
const SUDDEN_LOSS: usize = 10;
/// How long to look out for an editor that saves an old version of a file over text from another device.
const WATCH_ARRIVALS: Duration = Duration::from_secs(24 * 60 * 60);

pub struct Syncer {
	folder: Folder,
	state: State,
	server: Server,
	transfers: Transfers,
	/// What the server has, or nothing if that has to be asked again.
	remote: Option<HashMap<String, FileInfo>>,
	/// For files that got text from another device: what they were before that, and when.
	arrivals: HashMap<String, (String, Instant)>,
	report: Box<dyn FnMut(Report) + Send>,
	/// Problems are reported once, not at every sync.
	told: HashSet<Report>,
	/// What could not sync the last time, and why.
	problems: BTreeMap<String, String>,
	/// What the server was last told about being in sync (see `Server::synced`).
	told_server: Option<(Option<u64>, bool)>,
}

/// The files of the folder as they are in this round.
struct Disk {
	files: BTreeMap<String, (Stat, String)>,
	blocked: Vec<String>,
}

impl Disk {
	fn hash(&self, path: &str) -> Option<&String> {
		self.files.get(path).map(|(_, hash)| hash)
	}

	fn is_blocked(&self, path: &str) -> bool {
		self.blocked.iter().any(|blocked| path.strip_prefix(blocked.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/') || blocked.is_empty()))
	}
}

#[derive(Default)]
struct Plan {
	trash: Vec<String>,
	/// Files that another device moved, with their new path.
	moves: Vec<(String, String)>,
	/// Files that were deleted here, and that the server still has.
	delete: Vec<String>,
	fetch: Vec<FileInfo>,
	/// Files whose content or path the server has to know.
	send: Vec<String>,
}

enum Source {
	Bytes(Vec<u8>),
	File(PathBuf),
	/// Goes in the background.
	Large,
}

impl Syncer {
	/// `wake` is called when a large file has arrived somewhere, and another sync can go on with it.
	pub fn new(folder: Folder, state: State, server: Server, report: Box<dyn FnMut(Report) + Send>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
		let transfers = Transfers::new(server.clone(), folder.clone(), wake);
		Self { folder, state, server, transfers, remote: None, arrivals: HashMap::new(), report, told: HashSet::new(), problems: BTreeMap::new(), told_server: None }
	}

	pub fn report(&mut self, report: Report) {
		(self.report)(report);
	}

	/// Changes may have been missed, so the next sync asks for everything.
	pub fn forget_remote(&mut self) {
		self.remote = None;
	}

	/// Notes that another device changed a file.
	pub fn hear(&mut self, file: FileInfo) {
		let Some(remote) = &mut self.remote else { return };
		if remote.get(&file.id).is_none_or(|known| known.version < file.version) {
			remote.insert(file.id.clone(), file);
		}
	}

	/// The files that could not sync the last time, with the reason.
	pub fn problems(&self) -> &BTreeMap<String, String> {
		&self.problems
	}

	/// Waits for a large file, but not longer than this. Returns false if none is on its way.
	pub fn wait(&mut self, time: Duration) -> bool {
		self.transfers.wait(time)
	}

	/// Syncs everything once. Returns false if some files have to be tried again later. Does not wait for large files.
	pub fn sync(&mut self) -> Result<bool> {
		if self.remote.is_none() {
			self.remote = Some(self.server.list()?.into_iter().map(|file| (file.id.clone(), file)).collect());
		}
		self.problems.clear();
		self.transfers.begin();
		let mut failed = HashSet::new();
		let mut is_done = true;
		// The rules come first, so that nothing is sent that a rule from another device keeps private.
		for only_rules in [true, false] {
			is_done = false;
			for _ in 0..MAX_ROUNDS {
				if !self.round(only_rules, &mut failed)? {
					is_done = true;
					break;
				}
			}
		}
		self.state.remove_unused_texts()?;
		self.transfers.finish();
		is_done &= failed.is_empty();
		self.tell_server(is_done);
		Ok(is_done)
	}

	/// Tells the server whether this device has everything, if that is news. Only the server's page shows it, so nothing depends on it.
	fn tell_server(&mut self, is_done: bool) {
		let is_stuck = !self.problems.is_empty();
		let total = self.remote.iter().flat_map(HashMap::values).map(|file| file.version).sum();
		let news = Some(((is_done && !is_stuck).then_some(total), is_stuck));
		// An older server refuses this. Asking again would not help.
		if let Some((total, is_stuck)) = news.filter(|_| news != self.told_server)
			&& !matches!(self.server.synced(total, is_stuck), Err(Error::Offline(_)))
		{
			self.told_server = news;
		}
	}

	/// Returns false if there was nothing to do. `failed` has the IDs and paths to leave alone until the next sync.
	fn round(&mut self, only_rules: bool, failed: &mut HashSet<String>) -> Result<bool> {
		let rules = self.folder.rules()?;
		let mut disk = self.survey(&rules, only_rules, failed)?;
		if !only_rules {
			self.find_moves(&disk)?;
			self.forgive_sudden_loss(&disk, &rules)?;
		}
		let Plan { trash, moves, delete, fetch, send } = self.plan(&disk, &rules, only_rules, failed)?;
		let is_busy = !(trash.is_empty() && moves.is_empty() && delete.is_empty() && fetch.is_empty() && send.is_empty());

		for id in trash {
			let record = self.state.records()[&id].clone();
			// Otherwise it was just edited, and an edit counts for more than a deletion.
			if self.folder.stat(&record.path) != disk.files.get(&record.path).map(|(stat, _)| *stat) {
				continue;
			}
			match self.folder.trash(&record.path) {
				Ok(()) => {
					disk.files.remove(&record.path);
					self.state.forget(&id)?;
					self.report(Report::DeletedHere(record.path));
				}
				Err(error) => self.fail(&id, &record.path, error, failed)?,
			}
		}
		// Before any other file can take their paths, here or on the server. It would look like an edit of the deleted one.
		self.delete(delete, failed)?;
		for (id, to) in moves {
			let from = self.state.records()[&id].path.clone();
			let way = if self.folder.are_same(&from, &to) { Ok(()) } else { self.make_way(&to, &mut disk) };
			match way.and_then(|()| self.move_here(&from, &to, &mut disk)) {
				Ok(()) => {
					let agreed = Record { agreed_path: to.clone(), ..self.state.records()[&id].clone() };
					self.state.save(agreed)?;
					self.report(Report::MovedHere { from, to });
				}
				Err(error) => self.fail(&id, &to, error, failed)?,
			}
		}
		self.fetch(fetch, &mut disk, failed)?;
		self.send(send, &disk, failed)?;
		Ok(is_busy)
	}

	/// Finds out what is in the folder. Only reads files that changed.
	fn survey(&mut self, rules: &IgnoreRules, only_rules: bool, failed: &mut HashSet<String>) -> Result<Disk> {
		let mut disk = Disk { files: BTreeMap::new(), blocked: Vec::new() };
		let files = if only_rules {
			let stat = self.folder.stat(IGNORE_FILE);
			if stat.is_none() && fs::symlink_metadata(self.folder.full(IGNORE_FILE)).is_ok() {
				disk.blocked.push(IGNORE_FILE.to_owned());
			}
			stat.map(|stat| (IGNORE_FILE.to_owned(), stat)).into_iter().collect()
		} else {
			let scan = self.folder.scan(rules)?;
			for (path, why) in scan.blocked {
				self.tell_once(Report::Problem { path: path.clone(), message: why });
				disk.blocked.push(path.trim_end_matches('/').to_owned());
			}
			scan.files
		};
		let mut records: HashMap<String, Record> = self.state.records().values().map(|record| (record.path.clone(), record.clone())).collect();
		let mut changed = Vec::new();
		// Folders that differ only in capitals are one here, but not on every device. Files in them keep the path that the others know.
		let known: HashMap<String, String> = if self.folder.ignores_case() {
			records.keys().filter(|path| !files.contains_key(*path)).map(|path| (path.to_lowercase(), path.clone())).collect()
		} else {
			HashMap::new()
		};
		let name = |path: &str| path.rsplit('/').next().map(str::to_owned);
		for (path, stat) in files {
			let path = known.get(&path.to_lowercase()).filter(|known| name(known) == name(&path)).cloned().unwrap_or(path);
			let record = records.remove(&path);
			if let Some((seen, hash)) = record.as_ref().and_then(|record| record.seen.as_ref())
				&& *seen == stat
			{
				disk.files.insert(path, (stat, hash.clone()));
				continue;
			}
			match self.folder.hash(self.server.crypt(), &path) {
				Ok(Some(seen)) => {
					changed.extend(record.map(|record| Record { seen: Some(seen.clone()), ..record }));
					disk.files.insert(path, seen);
				}
				Ok(None) => {}
				Err(error) => {
					self.tell_once(Report::Problem { path: path.clone(), message: error.to_string() });
					failed.insert(path.clone());
					disk.blocked.push(path);
				}
			}
		}
		self.state.together(|state| changed.into_iter().try_for_each(|record| state.save(record)))?;
		Ok(disk)
	}

	/// A file that is gone was moved if a new one has the same content.
	fn find_moves(&mut self, disk: &Disk) -> Result<()> {
		let gone: Vec<Record> = self.state.records().values().filter(|record| !disk.files.contains_key(&record.path) && !disk.is_blocked(&record.path)).cloned().collect();
		if gone.is_empty() {
			return Ok(());
		}
		let known: HashSet<&str> = self.state.records().values().map(|record| record.path.as_str()).collect();
		let mut new: HashMap<&str, Vec<&str>> = HashMap::new();
		for (path, (_, hash)) in disk.files.iter().filter(|(path, _)| !known.contains(path.as_str())) {
			new.entry(hash).or_default().push(path);
		}
		let mut moved = Vec::new();
		for record in gone {
			// A file can be edited after its capitals changed, and is still the same one.
			let renamed = disk.files.keys().find(|path| !known.contains(path.as_str()) && self.folder.are_same(path, &record.path));
			if let Some(path) = renamed {
				new.values_mut().for_each(|paths| paths.retain(|other| other != path));
				moved.push(Record { seen: disk.files.get(path).cloned(), path: path.clone(), ..record });
				continue;
			}
			let Some(paths) = record.seen.as_ref().and_then(|(_, hash)| new.get_mut(hash.as_str())).filter(|paths| !paths.is_empty()) else { continue };
			let name = |path: &str| path.rsplit('/').next().map(str::to_owned);
			let index = paths.iter().position(|path| name(path) == name(&record.path)).unwrap_or(0);
			let path = paths.remove(index).to_owned();
			moved.push(Record { seen: disk.files.get(&path).cloned(), path, ..record });
		}
		self.state.together(|state| moved.into_iter().try_for_each(|record| state.save(record)))
	}

	/// Fetches the files again if most of them are suddenly gone, instead of deleting them everywhere.
	fn forgive_sudden_loss(&mut self, disk: &Disk, rules: &IgnoreRules) -> Result<()> {
		let remote = self.remote.as_ref().expect("a list of the server's files");
		let is_there = |record: &&Record| remote.get(&record.id).is_some_and(|file| file.hash.is_some()) && !rules.cover(&record.path) && !disk.is_blocked(&record.path);
		let expected: Vec<_> = self.state.records().values().filter(is_there).collect();
		let gone: Vec<_> = expected.iter().filter(|record| !disk.files.contains_key(&record.path)).map(|record| record.id.clone()).collect();
		if gone.len() < SUDDEN_LOSS || gone.len() * 2 <= expected.len() {
			return Ok(());
		}
		self.report(Report::Restoring(gone.len()));
		self.state.together(|state| gone.iter().try_for_each(|id| state.forget(id)))
	}

	/// Compares three things for each file: this folder, the server, and what both had when they last agreed.
	fn plan(&mut self, disk: &Disk, rules: &IgnoreRules, only_rules: bool, failed: &HashSet<String>) -> Result<Plan> {
		let remote = self.remote.as_ref().expect("a list of the server's files");
		let is_usable = |path: &str| is_syncable(path) && !rules.cover(path) && !disk.is_blocked(path);
		let is_in_scope = |path: &str| (!only_rules || path == IGNORE_FILE) && is_usable(path);
		// Names that only differ in capitals cannot both exist on some devices. The file that is here already goes first.
		let mut names: HashMap<String, String> = if self.folder.ignores_case() { disk.files.keys().map(|path| (path.to_lowercase(), path.clone())).collect() } else { HashMap::new() };
		let mut problems = Vec::new();
		let mut can_be_here = |path: &str, own: Option<&str>| {
			let mut message = None;
			if !self.folder.allows(path) {
				message = Some("this device does not allow a character in its name".to_owned());
			} else if self.folder.ignores_case() {
				let other = names.entry(path.to_lowercase()).or_insert_with(|| path.to_owned());
				if other != path && Some(other.as_str()) != own {
					message = Some(format!("this device takes its name for the same as {other}"));
				}
			}
			let is_fine = message.is_none();
			problems.extend(message.map(|message| Report::Problem { path: path.to_owned(), message }));
			is_fine
		};
		let mut plan = Plan::default();
		let mut changed = Vec::new();
		let mut forgotten = HashSet::new();
		let mut outdated = Vec::new();
		// Files that this device has never had, by path.
		let new_there: HashMap<&str, &FileInfo> = remote
			.values()
			.filter(|file| file.hash.is_some() && !self.state.records().contains_key(&file.id) && !failed.contains(&file.id) && is_in_scope(&file.path) && can_be_here(&file.path, None))
			.map(|file| (file.path.as_str(), file))
			.collect();
		// They are not here yet, but their paths are taken.
		let awaited: HashSet<&str> = remote
			.values()
			.filter(|file| file.hash.is_some() && failed.contains(&file.id) && !self.state.records().contains_key(&file.id))
			.map(|file| file.path.as_str())
			.collect();

		for record in self.state.records().values() {
			if failed.contains(&record.id) || !is_in_scope(&record.path) {
				continue;
			}
			let mine = disk.hash(&record.path);
			let Some(file) = remote.get(&record.id) else {
				// The server has never had it, or lost it.
				if awaited.contains(record.path.as_str()) {
					continue;
				}
				if mine.is_none() || new_there.get(record.path.as_str()).is_some_and(|file| file.hash.as_ref() == mine) {
					forgotten.insert(record.id.clone());
				} else if !new_there.contains_key(record.path.as_str()) {
					changed.push(Record { version: 0, hash: None, ..record.clone() });
					plan.send.push(record.id.clone());
				}
				continue;
			};
			if file.version < record.version {
				// Taking it would undo edits.
				outdated.push(Report::Problem { path: record.path.clone(), message: "the server has an older version than this device had already".into() });
				continue;
			}
			let theirs = file.hash.as_ref();
			if theirs.is_some() && (!is_usable(&file.path) || (file.path != record.path && file.path != record.agreed_path && !can_be_here(&file.path, Some(&record.path)))) {
				continue;
			}
			let mut next = record.clone();
			if next.sent.is_some() && file.version > next.version && (file.hash == next.sent || next.hash.is_none()) {
				// The server did get what was sent last, even though its answer never came.
				next.hash = next.sent.take();
			}
			let is_moved_there = theirs.is_some() && file.path != next.agreed_path;
			let is_edited_here = mine != next.hash.as_ref();
			let is_edited_there = theirs != next.hash.as_ref();
			if is_moved_there && mine.is_some() {
				if file.path == next.path {
					next.agreed_path.clone_from(&file.path);
				} else {
					plan.moves.push((next.id.clone(), file.path.clone()));
				}
			}
			match (mine, theirs) {
				(None, None) => {
					forgotten.insert(next.id);
					continue;
				}
				(Some(mine), Some(theirs)) if mine == theirs => {
					(next.version, next.hash, next.sent) = (file.version, file.hash.clone(), None);
					if !is_moved_there && next.path != next.agreed_path {
						plan.send.push(next.id.clone());
					}
				}
				(Some(_), None) if !is_edited_here => plan.trash.push(next.id.clone()),
				(None, Some(_)) if is_edited_there => {
					// An edit counts for more than a deletion, so it comes back. As a new file, because another one can have its path by now.
					forgotten.insert(next.id);
					plan.fetch.push(file.clone());
					continue;
				}
				(None, Some(_)) => plan.delete.push(next.id.clone()),
				(_, Some(_)) if is_edited_there => plan.fetch.push(file.clone()),
				_ => plan.send.push(next.id.clone()),
			}
			if next != *record {
				changed.push(next);
			}
		}

		let known: HashSet<&str> = self.state.records().values().filter(|record| !forgotten.contains(&record.id)).map(|record| record.path.as_str()).collect();
		for (path, file) in &new_there {
			match disk.files.get(*path).filter(|(_, mine)| !known.contains(path) && file.hash.as_ref() == Some(mine)) {
				Some(seen) => changed.push(Record {
					id: file.id.clone(),
					path: file.path.clone(),
					agreed_path: file.path.clone(),
					version: file.version,
					hash: file.hash.clone(),
					seen: Some(seen.clone()),
					sent: None,
				}),
				None => plan.fetch.push((*file).clone()),
			}
		}
		for (path, seen) in disk.files.iter().filter(|(path, _)| !known.contains(path.as_str()) && !new_there.contains_key(path.as_str()) && !awaited.contains(path.as_str()) && !failed.contains(*path) && is_in_scope(path)) {
			let id = Uuid::new_v4().to_string();
			plan.send.push(id.clone());
			changed.push(Record { id, path: path.clone(), agreed_path: path.clone(), version: 0, hash: None, seen: Some(seen.clone()), sent: None });
		}

		problems.into_iter().chain(outdated).for_each(|problem| self.tell_once(problem));
		let (folder, crypt) = (&self.folder, self.server.crypt());
		self.state.together(|state| {
			for id in &forgotten {
				state.forget(id)?;
			}
			for record in changed {
				// Later merges start from what both sides have now.
				if let (Some(hash), Some((stat, seen))) = (&record.hash, &record.seen)
					&& hash == seen && can_merge(&record.path)
					&& stat.size <= MAX_TEXT_BYTES
					&& state.text(hash)?.is_none()
					&& let Some(text) = folder.read(crypt, &record.path, hash).and_then(|bytes| String::from_utf8(bytes).ok())
				{
					state.keep_text(hash, &text)?;
				}
				state.save(record)?;
			}
			Ok(())
		})?;
		Ok(plan)
	}

	fn fetch(&mut self, files: Vec<FileInfo>, disk: &mut Disk, failed: &mut HashSet<String>) -> Result<()> {
		let (server, folder) = (self.server.clone(), self.folder.clone());
		let hash_of = |file: &FileInfo| file.hash.clone().expect("a file that exists");
		let mut new = Vec::new();
		for file in files.into_iter().filter(|file| !failed.contains(&file.id)).collect::<Vec<_>>() {
			let result = match self.transfers.status(&Way::Down(hash_of(&file))) {
				Status::Idle => {
					new.push(file);
					continue;
				}
				Status::Running => {
					failed.insert(file.id);
					continue;
				}
				Status::Done => self.folder.partial(&hash_of(&file)).and_then(|partial| self.place(&file, &partial, disk)),
				Status::Failed(error) => Err(error),
			};
			result.or_else(|error| self.fail(&file.id, &file.path, error, failed))?;
		}
		let download = |file: FileInfo| {
			let result = folder.temporary().and_then(|temporary| server.download(&hash_of(&file), &temporary).map(|chunks| (temporary, chunks)));
			(file, result)
		};
		in_parallel(new, download, |(file, result)| {
			let result = match result {
				Ok((_, Some(chunks))) => {
					if self.transfers.fetch(&hash_of(&file), chunks) {
						self.report(Report::Receiving(file.path));
					}
					// The rest of this sync leaves it alone.
					failed.insert(file.id);
					return Ok(());
				}
				Ok((temporary, None)) => self.place(&file, &temporary, disk),
				Err(error) => Err(error),
			};
			result.or_else(|error| self.fail(&file.id, &file.path, error, failed))
		})
	}

	/// Puts a version from the server in the folder. Does nothing if the file here changed again, because the next round sees to that.
	fn place(&mut self, file: &FileInfo, temporary: &Path, disk: &mut Disk) -> Result<()> {
		let known = self.state.records().get(&file.id).cloned();
		let is_deleted_here = known.as_ref().is_some_and(|record| !disk.files.contains_key(&record.path));
		let path = known.as_ref().filter(|_| !is_deleted_here).map_or(&file.path, |record| &record.path).clone();
		let theirs = text_of(&path, temporary);
		let mut mine = disk.files.get(&path).cloned();
		let mut base = None;
		let mut merged = None;

		if let Some(record) = known.as_ref().filter(|_| !is_deleted_here) {
			base = self.base_text(&self.with_true_base(record)?)?;
			if let Some((stat, hash)) = mine.as_ref().filter(|(_, hash)| Some(hash) != record.hash.as_ref()) {
				// A large one must not be in memory, and only a text is merged.
				let ours = if can_merge(&path) && stat.size <= MAX_TEXT_BYTES {
					let Some(ours) = self.folder.read(self.server.crypt(), &path, hash) else { return Ok(()) };
					String::from_utf8(ours).ok()
				} else if self.folder.stat(&path) == Some(*stat) {
					None
				} else {
					return Ok(());
				};
				merged = match (&base, &ours, &theirs) {
					(Some(base), Some(ours), Some(theirs)) => {
						// Half of one rule and half of another would be a rule that nobody wrote.
						let merged = merge(base, ours, theirs, path != IGNORE_FILE);
						if merged.overlapped {
							self.folder.trash_text(&path, ours)?;
							self.folder.trash_text(&path, theirs)?;
						}
						Some(merged.text)
					}
					(None, Some(ours), Some(theirs)) if path == IGNORE_FILE => Some(join_rules(theirs, ours)),
					_ => {
						let copy = self.folder.spare_path(&path);
						self.folder.copy(&path, &copy)?;
						self.report(Report::Conflict { path: path.clone(), copy });
						None
					}
				};
			}
		} else if let (IGNORE_FILE, Some((_, hash)), Some(theirs)) = (path.as_str(), &mine, &theirs) {
			// Another device has rules too, so both sets count.
			let Some(ours) = self.folder.read(self.server.crypt(), &path, hash) else { return Ok(()) };
			merged = Some(join_rules(theirs, &String::from_utf8_lossy(&ours)));
			let own = self.state.records().values().find(|record| record.path == path).map(|record| record.id.clone());
			own.map_or(Ok(()), |id| self.state.forget(&id))?;
		} else {
			self.make_way(&path, disk)?;
			mine = None;
		}

		let expected = mine.map(|(stat, _)| stat);
		let (stat, hash) = match &merged {
			Some(text) => (self.folder.write(&path, text.as_bytes(), expected)?, self.server.crypt().hash(text.as_bytes())),
			None => (self.folder.put(&path, temporary, expected)?, file.hash.clone().expect("a file that exists")),
		};
		let Some(stat) = stat else { return Ok(()) };
		if let (Some(hash), Some(theirs)) = (&file.hash, &theirs) {
			self.state.keep_text(hash, theirs)?;
		}
		if let Some(base) = base {
			self.arrivals.entry(file.id.clone()).or_insert((base, Instant::now()));
		}
		disk.files.insert(path.clone(), (stat, hash.clone()));
		let agreed_path = known.filter(|_| !is_deleted_here).map_or(file.path.clone(), |record| record.agreed_path);
		self.state.save(Record { id: file.id.clone(), path: path.clone(), agreed_path, version: file.version, hash: file.hash.clone(), seen: Some((stat, hash)), sent: None })?;
		self.report(if merged.is_some() { Report::Merged(path) } else { Report::Received(path) });
		Ok(())
	}

	/// If the answer to the last change never came, the server can still have saved it. Then others may have built on it, and a merge has to start there.
	fn with_true_base(&self, record: &Record) -> Result<Record> {
		let mut record = record.clone();
		if record.sent.is_some() && self.server.versions(&record.id)?.iter().any(|saved| saved.version > record.version && saved.hash == record.sent) {
			record.hash = record.sent.take();
		}
		Ok(record)
	}

	/// The text that a merge starts from. The server usually still has it if this device does not.
	fn base_text(&self, record: &Record) -> Result<Option<String>> {
		let Some(hash) = record.hash.as_ref().filter(|_| can_merge(&record.path)) else { return Ok(None) };
		if let Some(text) = self.state.text(hash)? {
			return Ok(Some(text));
		}
		match self.server.download_bytes(hash) {
			Ok(bytes) => Ok(bytes.and_then(|bytes| String::from_utf8(bytes).ok()).filter(|text| text.len() as u64 <= MAX_TEXT_BYTES)),
			Err(Error::Refused(_) | Error::Local(_)) => Ok(None),
			Err(error) => Err(error),
		}
	}

	/// Moves files aside that are where another one has to go, or where a folder has to.
	fn make_way(&mut self, path: &str, disk: &mut Disk) -> Result<()> {
		for blocker in parents(path).chain([path]) {
			if self.folder.stat(blocker).is_none() {
				continue;
			}
			let copy = self.folder.spare_path(blocker);
			let is_known = self.state.records().values().any(|record| record.path == blocker && record.version > 0);
			self.move_here(blocker, &copy, disk)?;
			let path = blocker.to_owned();
			self.report(if is_known { Report::MovedHere { from: path, to: copy } } else { Report::Conflict { path, copy } });
		}
		Ok(())
	}

	fn move_here(&mut self, from: &str, to: &str, disk: &mut Disk) -> Result<()> {
		self.folder.rename(from, to)?;
		let before = disk.files.remove(from);
		// Moving a file changes one of its times. Anything else means that it was edited meanwhile.
		let is_same = |stat: &Stat, (old, _): &(Stat, String)| Stat { changed: old.changed, ..*stat } == *old;
		let seen = self.folder.stat(to).zip(before).filter(|(stat, before)| is_same(stat, before)).map(|(stat, (_, hash))| (stat, hash));
		if let Some(seen) = &seen {
			disk.files.insert(to.to_owned(), seen.clone());
		}
		let record = self.state.records().values().find(|record| record.path == from).cloned();
		record.map_or(Ok(()), |record| self.state.save(Record { path: to.to_owned(), seen, ..record }))
	}

	/// Tells the server which files were deleted here.
	fn delete(&mut self, ids: Vec<String>, failed: &mut HashSet<String>) -> Result<()> {
		for id in ids {
			let (path, version) = (self.state.records()[&id].path.clone(), self.remote.as_ref().and_then(|remote| remote.get(&id)).map_or(0, |file| file.version));
			// It can be back by now. The next round sees to that.
			if self.folder.stat(&path).is_some() {
				continue;
			}
			self.set(FileInfo { id: id.clone(), path, version, hash: None }, failed)?;
			// If another device was faster, the next round fetches its version as a new file.
			if !failed.contains(&id) {
				self.state.forget(&id)?;
			}
		}
		Ok(())
	}

	fn send(&mut self, ids: Vec<String>, disk: &Disk, failed: &mut HashSet<String>) -> Result<()> {
		let (mut moves, mut contents) = (Vec::new(), Vec::new());
		for id in ids {
			let Some(record) = self.state.records().get(&id).filter(|_| !failed.contains(&id)) else { continue };
			let there = self.remote.as_ref().and_then(|remote| remote.get(&id));
			let hash = disk.hash(&record.path).cloned();
			let change = FileInfo { path: record.path.clone(), version: there.map_or(0, |file| file.version), hash, id };
			// A file that this round moved or edited itself has to wait for the next one.
			match (&change.hash, there) {
				(None, _) => {}
				(hash, Some(file)) if *hash == file.hash => moves.push(change),
				_ => contents.push(change),
			}
		}
		self.send_moves(moves, failed)?;
		let (mut batch, mut bytes) = (Vec::new(), 0);
		for change in contents {
			// Larger ones are not held in memory.
			bytes += disk.files.get(&change.path).map_or(0, |(stat, _)| stat.size).min(MAX_TEXT_BYTES);
			batch.push(change);
			if batch.len() >= BATCH_FILES || bytes >= BATCH_BYTES {
				bytes = 0;
				self.send_contents(mem::take(&mut batch), disk, failed)?;
			}
		}
		self.send_contents(batch, disk, failed)?;
		Ok(())
	}

	fn set(&mut self, change: FileInfo, failed: &mut HashSet<String>) -> Result<()> {
		let reply = self.server.set(&change);
		self.note(&change, reply, failed)
	}

	/// Sends moves in an order in which each path is free by the time that it is needed.
	fn send_moves(&mut self, mut moves: Vec<FileInfo>, failed: &mut HashSet<String>) -> Result<()> {
		while !moves.is_empty() {
			let leaving: HashSet<&str> = moves.iter().map(|change| change.id.as_str()).collect();
			let remote = self.remote.as_ref().expect("a list of the server's files");
			let taken: HashSet<&str> = remote.values().filter(|file| file.hash.is_some() && leaving.contains(file.id.as_str())).map(|file| file.path.as_str()).collect();
			let free = moves.iter().position(|change| !taken.contains(change.path.as_str()));
			// If files swapped paths, one of them has to go somewhere else for a moment. The next round then moves it on.
			let index = free.unwrap_or(0);
			let mut change = moves.remove(index);
			if free.is_none() {
				change.path = conflict_path(&change.path);
			}
			self.set(change, failed)?;
		}
		Ok(())
	}

	fn send_contents(&mut self, changes: Vec<FileInfo>, disk: &Disk, failed: &mut HashSet<String>) -> Result<()> {
		let mut jobs = Vec::new();
		let mut lost = Vec::new();
		let mut stuck = Vec::new();
		let (folder, crypt, arrivals, transfers) = (&self.folder, self.server.crypt(), &mut self.arrivals, &mut self.transfers);
		self.state.together(|state| {
			for change in changes {
				let (Some(hash), Some((stat, _))) = (&change.hash, disk.files.get(&change.path)) else { continue };
				let Some(record) = state.records().get(&change.id).cloned() else { continue };
				let is_text = can_merge(&change.path) && stat.size <= MAX_TEXT_BYTES;
				let source = if stat.size > LARGE_BYTES {
					match transfers.status(&Way::Up(hash.clone())) {
						Status::Idle | Status::Done => Source::Large,
						Status::Running => {
							failed.insert(change.id);
							continue;
						}
						Status::Failed(error) => {
							stuck.push((change, error));
							continue;
						}
					}
				} else if is_text || stat.size <= SMALL_BYTES {
					// It changed again if this fails. The next round sends it.
					let Some(bytes) = folder.read(crypt, &change.path, hash) else { continue };
					Source::Bytes(bytes)
				} else {
					Source::File(folder.full(&change.path))
				};
				if let Source::Bytes(bytes) = &source
					&& is_text && let Ok(text) = str::from_utf8(bytes)
				{
					arrivals.retain(|_, (_, time)| time.elapsed() < WATCH_ARRIVALS);
					if let Some((earlier, _)) = arrivals.get(&change.id)
						&& let Some(before) = record.hash.as_ref().map_or(Ok(None), |hash| state.text(hash))?
						&& !lost_lines(earlier, &before, text).is_empty()
					{
						folder.trash_text(&change.path, &before)?;
						arrivals.remove(&change.id);
						lost.push(Report::KeptVersion(change.path.clone()));
					}
					state.keep_text(hash, text)?;
				}
				// Saved before it is sent, because the answer may never come.
				state.save(Record { sent: Some(hash.clone()), ..record })?;
				jobs.push((change, source));
			}
			Ok(())
		})?;
		lost.into_iter().for_each(|report| self.report(report));
		for (change, error) in stuck {
			self.fail(&change.id, &change.path, error, failed)?;
		}

		let (server, folder) = (self.server.clone(), self.folder.clone());
		let upload = |(change, source): (FileInfo, Source)| {
			let hash = change.hash.as_deref().expect("content to send");
			let upload = || match &source {
				Source::Bytes(bytes) => server.upload(hash, bytes),
				Source::File(path) => server.upload_file(hash, path, &folder.temporary()?),
				Source::Large => unreachable!("a large file goes in the background"),
			};
			let send = || {
				if matches!(source, Source::Bytes(_)) {
					upload()?;
					return server.set(&change);
				}
				// Asks first whether the server has the content already, because it is large.
				let reply = server.set(&change)?;
				if !reply.needs_content || matches!(source, Source::Large) {
					return Ok(reply);
				}
				upload()?;
				server.set(&change)
			};
			let reply = send();
			(change, reply, matches!(source, Source::Large))
		};
		in_parallel(jobs, upload, |(change, reply, is_large)| {
			let is_edited = self.folder.stat(&change.path) != disk.files.get(&change.path).map(|(stat, _)| *stat);
			match reply {
				// It was edited during the upload, so the content was not what it should be. The next round sends it.
				Err(Error::Refused(_) | Error::Local(_)) if is_edited => Ok(()),
				Ok(reply) if is_large && reply.needs_content => {
					if self.transfers.send(change.hash.as_deref().expect("content to send"), self.folder.full(&change.path)) {
						self.report(Report::Sending(change.path));
					}
					// The rest of this sync leaves it alone.
					failed.insert(change.id);
					Ok(())
				}
				reply => self.note(&change, reply, failed),
			}
		})
	}

	/// Notes what the server answered to a change.
	fn note(&mut self, change: &FileInfo, reply: Result<SetReply>, failed: &mut HashSet<String>) -> Result<()> {
		let reply = match reply {
			Ok(reply) if reply.needs_content => return self.fail(&change.id, &change.path, Error::Refused("the server lost its content".into()), failed),
			Ok(reply) => reply,
			Err(error) => return self.fail(&change.id, &change.path, error, failed),
		};
		let old_path = self.remote.as_ref().and_then(|remote| remote.get(&change.id)).filter(|file| file.hash.is_some()).map(|file| file.path.clone());
		if reply.file.is_none() && reply.taken.is_none() {
			self.remote.as_mut().map(|remote| remote.remove(&change.id));
		}
		let file = reply.file.clone();
		reply.file.into_iter().chain(reply.taken).for_each(|file| self.hear(file));
		if !reply.saved {
			// Another device was faster. The next round compares again.
			return Ok(());
		}
		let (Some(file), Some(hash)) = (file, &change.hash) else {
			self.state.forget(&change.id)?;
			self.report(Report::DeletedThere(old_path.unwrap_or_else(|| change.path.clone())));
			return Ok(());
		};
		let record = self.state.records()[&change.id].clone();
		let is_edited = record.hash.as_ref() != Some(hash);
		self.state.save(Record { agreed_path: change.path.clone(), version: file.version, hash: Some(hash.clone()), sent: None, ..record })?;
		if let Some(from) = old_path.filter(|path| *path != file.path) {
			self.report(Report::MovedThere { from, to: file.path });
		}
		if is_edited {
			self.report(Report::Sent(change.path.clone()));
		}
		Ok(())
	}

	/// Leaves one file for later, unless the problem is not about that file.
	fn fail(&mut self, id: &str, path: &str, error: Error, failed: &mut HashSet<String>) -> Result<()> {
		if !matches!(error, Error::Refused(_) | Error::Local(_)) {
			return Err(error);
		}
		failed.insert(id.to_owned());
		self.tell_once(Report::Problem { path: path.to_owned(), message: error.to_string() });
		Ok(())
	}

	fn tell_once(&mut self, report: Report) {
		if let Report::Problem { path, message } = &report {
			self.problems.insert(path.clone(), message.clone());
		}
		if self.told.insert(report.clone()) {
			self.report(report);
		}
	}
}

/// The text of a file that was just fetched, if it is one that can be merged.
fn text_of(path: &str, temporary: &Path) -> Option<String> {
	let is_small = fs::metadata(temporary).is_ok_and(|data| data.len() <= MAX_TEXT_BYTES);
	if can_merge(path) && is_small { fs::read_to_string(temporary).ok() } else { None }
}

/// Does several jobs at once, and hands their results to `done` one by one. Starts no more jobs after an error.
fn in_parallel<T: Send, R: Send>(jobs: Vec<T>, work: impl Fn(T) -> R + Sync, mut done: impl FnMut(R) -> Result<()>) -> Result<()> {
	let threads = jobs.len().min(TRANSFERS_AT_ONCE);
	let jobs = Mutex::new(jobs.into_iter());
	let (results, received) = mpsc::sync_channel(0);
	let mut outcome = Ok(());
	thread::scope(|scope| {
		for _ in 0..threads {
			let (results, jobs, work) = (results.clone(), &jobs, &work);
			scope.spawn(move || {
				loop {
					let Some(job) = jobs.lock().expect("no panics").next() else { break };
					if results.send(work(job)).is_err() {
						break;
					}
				}
			});
		}
		drop(results);
		for result in received {
			if let Err(error) = done(result)
				&& outcome.is_ok()
			{
				outcome = Err(error);
				jobs.lock().expect("no panics").by_ref().for_each(drop);
			}
		}
	});
	outcome
}
