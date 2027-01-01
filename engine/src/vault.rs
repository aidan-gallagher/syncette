use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::sleep;
use std::time::Duration;

use url::Url;

use crate::crypt::is_secret;
use crate::folder::Folder;
use crate::live::Event;
use crate::report::Report;
use crate::rules::{LARGE_BYTES, OWN_FOLDER};
use crate::server::{self, Access, Device, Server};
use crate::state::{Record, State};
use crate::sync::Syncer;
use crate::watch::{Look, watch};
use crate::{Error, Result};

/// While a single sync waits for large files, it syncs the others again this often.
const SYNC_EVERY: Duration = Duration::from_secs(30);

/// What a vault without a name is called, here and on the server's page.
const UNNAMED: &str = "Unnamed vault";

/// A folder, and where to keep what this device knows about it.
#[derive(Clone)]
pub struct Place {
	folder: PathBuf,
	state: PathBuf,
}

impl Place {
	/// Keeps everything in the folder itself.
	pub fn new(folder: &Path) -> Self {
		Self { folder: folder.to_owned(), state: folder.join(OWN_FOLDER) }
	}

	/// For a folder that others can read. The records hold the token and the key, which give access to the files.
	pub fn with_private_state(folder: &Path, state: &Path) -> Self {
		Self { folder: folder.to_owned(), state: state.to_owned() }
	}
}

/// What a device got with its invite.
pub struct Joined {
	/// Whether the vault is new, with this device as its first.
	pub is_new: bool,
	/// Vaults from before they had names have none.
	pub name: Option<String>,
}

/// What is in an invite.
enum Invite {
	/// For a new vault.
	Start { code: String },
	/// For one more device in a vault.
	Join { vault: String, code: String, secret: String },
}

impl Invite {
	/// Reads an invite. Returns its server too.
	fn parse(text: &str) -> Option<(String, Self)> {
		let server = server::origin(text).ok()?;
		let url = Url::parse(text).ok()?;
		let (kind, value) = url.fragment()?.split_once('=')?;
		if kind == "start" {
			return (!value.is_empty()).then(|| (server, Self::Start { code: value.into() }));
		}
		// The code in the middle has dots of its own.
		let (vault, rest) = value.split_once('.').filter(|_| kind == "join")?;
		let (code, secret) = rest.rsplit_once('.')?;
		let is_id = !vault.is_empty() && vault.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-');
		// Checked before the invite is used up.
		(is_id && is_secret(secret)).then(|| (server, Self::Join { vault: vault.into(), code: code.into(), secret: secret.into() }))
	}
}

/// Connects a folder with an invite, to a new vault or to one that other devices have. Creates the folder if needed.
pub fn connect(place: &Place, invite: &str, device: &str) -> Result<Joined> {
	let (server, invite) = Invite::parse(invite.trim()).ok_or(Error::NotAnInvite)?;
	let folder = &place.folder;
	fs::create_dir_all(folder).map_err(|error| Error::at(folder, &error))?;
	// One inside the other would send each file twice, and could never agree.
	let full = full_path(folder)?;
	if let Some(outer) = full.ancestors().skip(1).find(|outer| outer.join(OWN_FOLDER).join("state.db").exists()) {
		return Err(Error::Local(format!("This folder is inside {}, which is connected already", outer.display())));
	}
	Folder::open(folder)?;
	let mut state = State::open(&place.state)?;
	// A device that was removed from its vault may join again.
	if let Some(old) = state.access()? && !matches!(Server::new(old).devices(), Err(Error::Removed)) {
		return Err(Error::AlreadyConnected(folder.clone()));
	}
	let is_new = matches!(invite, Invite::Start { .. });
	let (access, (name, device)) = match invite {
		// People know a folder by its name, so the vault has that too.
		Invite::Start { code } => server::create(&server, &code, full.file_name().and_then(OsStr::to_str), device)?,
		Invite::Join { vault, code, secret } => server::join(&server, &vault, &code, &secret, device)?,
	};
	state.set_access(&access)?;
	state.set_names(name.as_deref().unwrap_or(UNNAMED), &device)?;
	Ok(Joined { is_new, name })
}

fn full_path(folder: &Path) -> Result<PathBuf> {
	folder.canonicalize().map_err(|error| Error::at(folder, &error))
}

fn open_state(Place { folder, state }: &Place) -> Result<(State, Server)> {
	let not_connected = || Error::NotConnected(folder.clone());
	if !state.join("state.db").exists() {
		return Err(not_connected());
	}
	let state = State::open(state)?;
	let server = Server::new(state.access()?.ok_or_else(not_connected)?);
	Ok((state, server))
}

/// Makes sure that nothing else syncs the folder, until the file is dropped.
fn lock(place: &Place) -> Result<File> {
	let path = place.state.join("lock");
	let lock = File::create(&path).map_err(|error| Error::at(&path, &error))?;
	// `is_syncing` can hold it for a moment.
	for _ in 0..5 {
		match lock.try_lock() {
			Err(TryLockError::WouldBlock) => sleep(Duration::from_millis(20)),
			// Android has no locks. The app there has to see to it that it syncs only once at a time.
			Err(TryLockError::Error(error)) if error.kind() != ErrorKind::Unsupported => return Err(Error::at(&path, &error)),
			_ => return Ok(lock),
		}
	}
	Err(Error::Busy(place.folder.clone()))
}

/// Whether a process has the folder open to sync it.
pub fn is_syncing(place: &Place) -> bool {
	File::open(place.state.join("lock")).is_ok_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Counts the files that changed here since they were last sent. Looks for itself, so it also knows what the process that syncs has yet to notice.
pub fn waiting(place: &Place) -> Result<usize> {
	let (state, server) = open_state(place)?;
	let folder = Folder::open(&full_path(&place.folder)?)?;
	let scan = folder.scan(&folder.rules()?)?;
	let records: HashMap<_, _> = state.records().values().map(|record| (record.path.as_str(), record)).collect();
	let mut count = 0;
	for (path, stat) in &scan.files {
		let is_sent = records.get(path.as_str()).is_some_and(|record| {
			let is_seen = record.seen.as_ref().filter(|(seen, _)| seen == stat);
			// Reading a large file takes long, and it most likely did change.
			let read = || if stat.size > LARGE_BYTES { None } else { folder.hash(server.crypt(), path).ok().flatten().map(|(_, hash)| hash) };
			let hash = is_seen.map(|(_, hash)| hash.clone()).or_else(read);
			record.agreed_path == *path && hash.is_some() && hash == record.hash
		});
		count += usize::from(!is_sent);
	}
	// What is not here any more was deleted, unless it is only out of reach.
	let is_gone = |record: &&Record| record.hash.is_some() && fs::symlink_metadata(folder.full(&record.path)).is_err_and(|error| error.kind() == ErrorKind::NotFound);
	Ok(count + state.records().values().filter(is_gone).count())
}

/// Takes this device off the vault's list, and forgets the vault. The files and the trash stay.
/// With `even_offline`, the device stays on the list if the server cannot be reached.
pub fn disconnect(place: &Place, even_offline: bool) -> Result<()> {
	let connection = Connection::open(place)?;
	let _lock = lock(place)?;
	match connection.leave() {
		Err(Error::Offline(_)) if even_offline => {}
		Ok(()) | Err(Error::Removed) => {}
		Err(error) => return Err(error),
	}
	for name in ["state.db-wal", "state.db-shm", "state.db", "lock"] {
		let path = place.state.join(name);
		match fs::remove_file(&path) {
			Err(error) if error.kind() != ErrorKind::NotFound => return Err(Error::at(&path, &error)),
			_ => {}
		}
	}
	for name in ["tmp", "partial"] {
		let _ = fs::remove_dir_all(place.folder.join(OWN_FOLDER).join(name));
	}
	// Leaves nothing behind, unless there is something in the trash.
	if !place.state.join("trash").exists() && fs::remove_file(place.state.join(".gitignore")).is_ok() {
		let _ = fs::remove_dir(&place.state);
	}
	Ok(())
}

/// The connection of a folder to its vault. Works while another process syncs the folder.
pub struct Connection {
	server: Server,
	state: State,
}

impl Connection {
	pub fn open(place: &Place) -> Result<Self> {
		let (state, server) = open_state(place)?;
		Ok(Self { server, state })
	}

	/// Makes an invite that lets one more device join, once, within ten minutes.
	pub fn invite(&self) -> Result<String> {
		let (code, secret) = self.server.invite()?;
		let Access { server, vault, .. } = self.server.access();
		// Everything secret goes after the #, which browsers never send to the server. Nothing in it needs quotes in a shell.
		Ok(format!("{server}/invite#join={vault}.{code}.{secret}"))
	}

	pub fn devices(&self) -> Result<Vec<Device>> {
		self.server.devices()
	}

	/// The names of the vault and of this device. Asks the server only if they were never noted here.
	pub fn names(&self) -> Result<(String, String)> {
		if let Some(names) = self.state.names()? {
			return Ok(names);
		}
		let vault = self.server.vault_name()?.unwrap_or_else(|| UNNAMED.into());
		let device = self.devices()?.into_iter().find(|device| device.id == self.device()).ok_or(Error::Removed)?.name;
		self.state.set_names(&vault, &device)?;
		Ok((vault, device))
	}

	/// Removes this device itself.
	pub fn leave(&self) -> Result<()> {
		self.server.remove_device(self.device())
	}

	/// The ID of this device.
	pub fn device(&self) -> &str {
		// A token starts with it.
		self.server.access().token.split('.').next().unwrap_or_default()
	}

	/// The ID of the vault.
	pub fn vault(&self) -> &str {
		&self.server.access().vault
	}

	pub fn server(&self) -> &str {
		&self.server.access().server
	}
}

/// A connected folder. Only one process can have it open.
pub struct Vault {
	root: PathBuf,
	server: Server,
	syncer: Syncer,
	events: (Sender<Event>, Receiver<Event>),
	/// Unlocks when it is dropped.
	_lock: File,
}

impl Vault {
	pub fn open(place: &Place, report: impl FnMut(Report) + Send + 'static) -> Result<Self> {
		let root = full_path(&place.folder)?;
		let (state, server) = open_state(place)?;
		let lock = lock(place)?;
		let folder = Folder::open(&root)?;
		folder.clean();
		let events = mpsc::channel();
		let sender = events.0.clone();
		let wake = Arc::new(move || {
			let _ = sender.send(Event::Asked);
		});
		Ok(Self { syncer: Syncer::new(folder, state, server.clone(), Box::new(report), wake), server, root, events, _lock: lock })
	}

	/// Syncs once, and waits until large files have arrived too. Returns false if some files could not be synced.
	pub fn sync(&mut self) -> Result<bool> {
		loop {
			self.syncer.forget_remote();
			let is_done = self.syncer.sync()?;
			if !self.syncer.wait(SYNC_EVERY) {
				return Ok(is_done);
			}
		}
	}

	/// The files that could not sync the last time, with the reason.
	pub fn problems(&self) -> &BTreeMap<String, String> {
		self.syncer.problems()
	}

	/// Syncs at every change, here or on another device, until it is told to stop or cannot go on.
	pub fn watch(&mut self, look: Look) -> Result<()> {
		watch(&mut self.syncer, &self.server, &self.root, look, self.events.0.clone(), &self.events.1)
	}

	/// Steers `watch` from another thread.
	pub fn controls(&self) -> Controls {
		Controls(self.events.0.clone())
	}
}

#[derive(Clone)]
pub struct Controls(Sender<Event>);

impl Controls {
	pub fn sync_now(&self) {
		let _ = self.0.send(Event::Asked);
	}

	/// Lets `watch` sync once more, and end.
	pub fn stop(&self) {
		let _ = self.0.send(Event::Stop);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn takes_only_complete_invites() {
		let secret = "AAAAAAAAAAAAAAAAAAAAAA";
		let join = format!("https://notes.example.com/invite#join=a-1.b.2.c.{secret}");
		assert!(matches!(Invite::parse(&join), Some((server, Invite::Join { vault, code, .. })) if server == "https://notes.example.com" && vault == "a-1" && code == "b.2.c"));
		assert!(matches!(Invite::parse("https://notes.example.com/invite#start=b"), Some((_, Invite::Start { code })) if code == "b"));
		for wrong in [
			"",
			"notes",
			"https://notes.example.com",
			"https://notes.example.com/invite",
			"http://notes.example.com/invite#start=b",
			"https://notes.example.com/invite#start=",
			"https://notes.example.com/invite#join=a.b",
			"https://notes.example.com/invite#join=a.b.short",
			&join.replace("join", "other"),
			&join.replace("a-1", "../a"),
			&join.replace("a-1", ""),
		] {
			assert!(Invite::parse(wrong).is_none(), "{wrong}");
		}
	}
}
