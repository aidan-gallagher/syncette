use std::fmt;
use std::io;
use std::path::Path;

#[derive(Debug)]
pub enum Error {
	/// The server cannot be reached, or does not work right now. Trying again later can help.
	Offline(String),
	/// This device was removed from the vault. Trying again does not help.
	Removed,
	/// The server only starts a vault for those who know its key.
	NeedsKey,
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
