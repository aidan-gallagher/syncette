use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::sleep;
use std::time::Duration;

use url::{Url, form_urlencoded};

use crate::crypt::{Crypt, is_secret};
use crate::folder::Folder;
use crate::live::Event;
use crate::report::Report;
use crate::rules::OWN_FOLDER;
use crate::server::{self, Access, Device, KeySource, Server};
use crate::state::{Record, State};
use crate::sync::Syncer;
use crate::watch::{Look, watch};
use crate::{Error, Result};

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

/// Starts a new vault on a server, and connects a folder to it. Creates the folder if needed.
pub fn create(place: &Place, server: &str, key: Option<&str>, device: &str) -> Result<()> {
	let server = server::origin(server)?;
	connect(place, || server::create(&server, key, device))
}

/// Connects a folder to a vault, with a pairing link from another device, or a recovery link. Creates the folder if needed.
pub fn pair(place: &Place, link: &str, device: &str) -> Result<()> {
	let invalid = || Error::Local("This is not a complete pairing link. To get one, run \"syncette add-device\" on a computer that is connected".into());
	let server = server::origin(link).map_err(|_| invalid())?;
	let url = Url::parse(link).map_err(|_| invalid())?;
	let values: Vec<_> = form_urlencoded::parse(url.fragment().unwrap_or_default().as_bytes()).collect();
	let value = |name: &str| values.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_ref()).ok_or_else(invalid);
	let (vault, code) = (value("vault")?, value("code")?);
	if !vault.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-') {
		return Err(invalid());
	}
	// Checked before the link is used up.
	let key = match value("key") {
		Ok(key) => KeySource::Key(Crypt::from_text(key).ok_or_else(|| Error::Local("There is a mistake in this recovery code. Copy the whole code again".into()))?),
		Err(_) => KeySource::Secret(value("secret").ok().filter(|secret| is_secret(secret)).ok_or_else(invalid)?.to_owned()),
	};
	connect(place, || server::join(&server, vault, code, key, device))
}

fn connect(place: &Place, access: impl FnOnce() -> Result<Access>) -> Result<()> {
	let folder = &place.folder;
	fs::create_dir_all(folder).map_err(|error| Error::at(folder, &error))?;
	// One inside the other would send each file twice, and could never agree.
	if let Some(outer) = full_path(folder)?.ancestors().skip(1).find(|outer| outer.join(OWN_FOLDER).join("state.db").exists()) {
		return Err(Error::Local(format!("This folder is inside {}, which is connected already", outer.display())));
	}
	Folder::open(folder)?;
	let mut state = State::open(&place.state)?;
	// A device that was removed from its vault may join again.
	if let Some(old) = state.access()? && !matches!(Server::new(old).devices(), Err(Error::Removed)) {
		return Err(Error::AlreadyConnected(folder.clone()));
	}
	state.set_access(&access()?)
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
			let hash = is_seen.map(|(_, hash)| hash.clone()).or_else(|| folder.hash(server.crypt(), path).ok().flatten().map(|(_, hash)| hash));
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
	let _ = fs::remove_dir_all(place.state.join("tmp"));
	// Leaves nothing behind, unless there is something in the trash.
	if !place.state.join("trash").exists() && fs::remove_file(place.state.join(".gitignore")).is_ok() {
		let _ = fs::remove_dir(&place.state);
	}
	Ok(())
}

/// The connection of a folder to its vault. Works while another process syncs the folder.
pub struct Connection(Server);

impl Connection {
	pub fn open(place: &Place) -> Result<Self> {
		Ok(Self(open_state(place)?.1))
	}

	/// Makes a link that lets one more device join, once, within ten minutes.
	pub fn invite(&self) -> Result<String> {
		let (code, secret) = self.0.invite()?;
		Ok(self.link("pair", &[("code", &code), ("secret", &secret)]))
	}

	/// Makes a link that lets a device join at any time, however often. It has the key itself, for when no other device is left.
	pub fn recovery(&self) -> Result<String> {
		Ok(self.link("recover", &[("code", &self.0.recovery()?), ("key", &self.0.crypt().text())]))
	}

	/// Everything secret goes after the #, which browsers never send to the server.
	fn link(&self, page: &str, values: &[(&str, &str)]) -> String {
		let Access { server, vault, .. } = self.0.access();
		let query = form_urlencoded::Serializer::new(String::new()).append_pair("vault", vault).extend_pairs(values).finish();
		format!("{server}/{page}#{query}")
	}

	pub fn devices(&self) -> Result<Vec<Device>> {
		self.0.devices()
	}

	pub fn remove_device(&self, id: &str) -> Result<()> {
		self.0.remove_device(id)
	}

	/// Removes this device itself.
	pub fn leave(&self) -> Result<()> {
		self.0.remove_device(self.device())
	}

	/// The ID of this device.
	pub fn device(&self) -> &str {
		// A token starts with it.
		self.0.access().token.split('.').next().unwrap_or_default()
	}

	pub fn server(&self) -> &str {
		&self.0.access().server
	}

	/// Whether a server's address or a pairing link belongs to this vault.
	pub fn leads_to(&self, address: &str) -> bool {
		let vault = Url::parse(address).ok().and_then(|url| form_urlencoded::parse(url.fragment()?.as_bytes()).find(|(key, _)| key == "vault").map(|(_, vault)| vault.into_owned()));
		server::origin(address).is_ok_and(|server| server == self.server()) && vault.is_none_or(|vault| vault == self.0.access().vault)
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
		Ok(Self { syncer: Syncer::new(folder, state, server.clone(), Box::new(report)), server, root, events: mpsc::channel(), _lock: lock })
	}

	/// Syncs once. Returns false if some files could not be synced.
	pub fn sync(&mut self) -> Result<bool> {
		self.syncer.forget_remote();
		self.syncer.sync()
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
