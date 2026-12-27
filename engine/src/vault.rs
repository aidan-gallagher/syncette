use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use url::{Url, form_urlencoded};

use crate::folder::{Folder, OWN_FOLDER};
use crate::live::Event;
use crate::report::Report;
use crate::server::{self, Access, Device, Server};
use crate::state::State;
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

	/// For a folder that others can read. The records hold a token, which gives access to the notes.
	pub fn with_private_state(folder: &Path, state: &Path) -> Self {
		Self { folder: folder.to_owned(), state: state.to_owned() }
	}
}

/// Starts a new vault on a server, and connects a folder to it. Creates the folder if needed.
pub fn create(place: &Place, server: &str, key: Option<&str>, device: &str) -> Result<()> {
	let server = server::origin(server)?;
	connect(place, || server::create(&server, key, device))
}

/// Connects a folder to a vault, with a pairing link from another device. Creates the folder if needed.
pub fn pair(place: &Place, link: &str, device: &str) -> Result<()> {
	let invalid = || Error::Local("This is not a pairing link. Make one with \"notetide invite\" on a device that is connected".into());
	let server = server::origin(link).map_err(|_| invalid())?;
	let url = Url::parse(link).map_err(|_| invalid())?;
	let values: Vec<_> = form_urlencoded::parse(url.fragment().unwrap_or_default().as_bytes()).collect();
	let value = |name: &str| values.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_ref()).ok_or_else(invalid);
	let (vault, code) = (value("vault")?, value("code")?);
	if !vault.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-') {
		return Err(invalid());
	}
	connect(place, || server::join(&server, vault, code, device))
}

fn connect(place: &Place, access: impl FnOnce() -> Result<Access>) -> Result<()> {
	let folder = &place.folder;
	fs::create_dir_all(folder).map_err(|error| Error::at(folder, &error))?;
	// One inside the other would send each file twice, and could never agree.
	if let Some(outer) = full_path(folder)?.ancestors().skip(1).find(|outer| outer.join(OWN_FOLDER).join("state.db").exists()) {
		return Err(Error::Local(format!("This folder is inside {}, which is connected already", outer.display())));
	}
	Folder::open(folder)?;
	let state = State::open(&place.state)?;
	if state.access()?.is_some() {
		return Err(Error::Local(format!("{} is connected already", folder.display())));
	}
	state.set_access(&access()?)
}

fn full_path(folder: &Path) -> Result<PathBuf> {
	folder.canonicalize().map_err(|error| Error::at(folder, &error))
}

fn open_state(Place { folder, state }: &Place) -> Result<(State, Server)> {
	let not_connected = || Error::Local(format!("{} is not connected. Use \"notetide create\" or \"notetide pair\" first", folder.display()));
	if !state.join("state.db").exists() {
		return Err(not_connected());
	}
	let state = State::open(state)?;
	let server = Server::new(state.access()?.ok_or_else(not_connected)?);
	Ok((state, server))
}

/// The connection of a folder to its vault. Works while another process syncs the folder.
pub struct Connection(Server);

impl Connection {
	pub fn open(place: &Place) -> Result<Self> {
		Ok(Self(open_state(place)?.1))
	}

	/// Makes a link that lets one more device join, once, within ten minutes.
	pub fn invite(&self) -> Result<String> {
		let Access { server, vault, .. } = self.0.access();
		let query = form_urlencoded::Serializer::new(String::new()).append_pair("vault", vault).append_pair("code", &self.0.invite()?).finish();
		Ok(format!("{server}/pair#{query}"))
	}

	pub fn devices(&self) -> Result<Vec<Device>> {
		self.0.devices()
	}

	pub fn remove_device(&self, id: &str) -> Result<()> {
		self.0.remove_device(id)
	}

	/// Removes this device itself.
	pub fn leave(&self) -> Result<()> {
		// A token starts with the ID of its device.
		self.0.remove_device(self.0.access().token.split('.').next().unwrap_or_default())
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
		let path = place.state.join("lock");
		let lock = File::create(&path).map_err(|error| Error::at(&path, &error))?;
		match lock.try_lock() {
			Err(TryLockError::WouldBlock) => return Err(Error::Local(format!("Another notetide already syncs {}", root.display()))),
			// Android has no locks. The app there has to see to it that it syncs only once at a time.
			Err(TryLockError::Error(error)) if error.kind() != ErrorKind::Unsupported => return Err(Error::at(&path, &error)),
			_ => {}
		}
		let folder = Folder::open(&root)?;
		folder.clean();
		Ok(Self { syncer: Syncer::new(folder, state, server.clone(), Box::new(report)), server, root, events: mpsc::channel(), _lock: lock })
	}

	/// Syncs once. Returns false if some files could not be synced.
	pub fn sync(&mut self) -> Result<bool> {
		self.syncer.forget_remote();
		self.syncer.sync()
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
