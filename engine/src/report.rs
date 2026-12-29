use std::collections::BTreeMap;
use std::fmt;

/// Text from another device or the server, without characters that a terminal would obey.
pub fn plain(text: &str) -> String {
	text.replace(char::is_control, "\u{fffd}")
}

/// What happened during a sync.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Report {
	Connected,
	Disconnected(String),
	/// A large file is on its way, which can take long.
	Sending(String),
	Receiving(String),
	Sent(String),
	Received(String),
	/// Both this device and another one had changed the file.
	Merged(String),
	MovedThere { from: String, to: String },
	MovedHere { from: String, to: String },
	DeletedThere(String),
	/// The file is in the trash.
	DeletedHere(String),
	/// The two versions of a file could not be merged, so this device's version has a file of its own now.
	Conflict { path: String, copy: String },
	/// A version of a file was put in the trash, because parts of it may have been lost by accident.
	KeptVersion(String),
	/// Most files were suddenly gone, so they are fetched again.
	Restoring(usize),
	Problem { path: String, message: String },
	/// A sync during `watch` ended. If not everything is in sync, it is tried again. Has the files that cannot sync, and why.
	Finished { in_sync: bool, problems: BTreeMap<String, String> },
}

impl fmt::Display for Report {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		match self {
			Self::Connected => write!(f, "Connected"),
			Self::Disconnected(why) => write!(f, "Not connected: {why}"),
			Self::Sending(path) => write!(f, "Sending {path}. It is large, so this can take a while"),
			Self::Receiving(path) => write!(f, "Receiving {path}. It is large, so this can take a while"),
			Self::Sent(path) => write!(f, "Sent {path}"),
			Self::Received(path) => write!(f, "Received {path}"),
			Self::Merged(path) => write!(f, "Merged two versions of {path}"),
			Self::MovedThere { from, to } => write!(f, "Moved {from} to {to} on the server"),
			Self::MovedHere { from, to } => write!(f, "Moved {from} to {to} here"),
			Self::DeletedThere(path) => write!(f, "Deleted {path} on the server"),
			Self::DeletedHere(path) => write!(f, "Moved {path} to the trash, because another device deleted it"),
			Self::Conflict { path, copy } => write!(f, "Two versions of {path} could not be merged. This device's version is now {copy}"),
			Self::KeptVersion(path) => write!(f, "Kept an older version of {path} in the trash"),
			Self::Restoring(count) => write!(f, "{count} files were suddenly gone. Fetching them again"),
			Self::Problem { path, message } => write!(f, "Cannot sync {path}: {message}"),
			Self::Finished { in_sync: true, .. } => write!(f, "Everything is in sync"),
			Self::Finished { in_sync: false, .. } => write!(f, "Not everything is in sync"),
		}
	}
}
