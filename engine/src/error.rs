use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum Error {
	/// The server cannot be reached, or does not work right now. Trying again later can help.
	Offline(String),
	/// This device was removed from the vault. Trying again does not help.
	Removed,
	/// The server only starts a vault for those who know its key.
	NeedsKey,
	/// The server has a first device already, so this one needs a link from a connected device.
	NeedsLink,
	/// The folder does not belong to a vault yet.
	NotConnected(PathBuf),
	/// The folder belongs to a vault, so it cannot join one.
	AlreadyConnected(PathBuf),
	/// Another process syncs the folder.
	Busy(PathBuf),
	/// The server refused a request, and said why.
	Refused(String),
	/// Something is wrong with the folder, or with what was asked.
	Local(String),
}

impl Error {
	pub(crate) fn at(path: &Path, error: &io::Error) -> Self {
		Self::Local(format!("{}: {error}", path.display()))
	}
}

impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		match self {
			// The system's number for the error means nothing to most people.
			Self::Offline(why) => write!(f, "Cannot reach the server: {}", why.split(" (os error").next().unwrap_or(why)),
			Self::Removed => write!(f, "This device was removed from the vault. To connect it again, make a new pairing link on another device"),
			Self::NeedsKey => write!(f, "This server needs its key"),
			Self::NeedsLink => write!(f, "This server already has your files, so this device needs a link from one that is connected"),
			Self::NotConnected(folder) => write!(f, "{} is not connected yet", folder.display()),
			Self::AlreadyConnected(folder) => write!(f, "{} is connected already", folder.display()),
			Self::Busy(folder) => write!(f, "Another syncette already syncs {}", folder.display()),
			Self::Refused(why) | Self::Local(why) => write!(f, "{why}"),
		}
	}
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
	fn from(error: rusqlite::Error) -> Self {
		Self::Local(format!("Cannot use this folder's sync data: {error}"))
	}
}
