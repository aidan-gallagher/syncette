//! How a folder is doing. The process that syncs it writes that down, so others can tell.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use syncette_engine::{Connection, Device, Error, Place, Report, is_syncing, plain, waiting};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{shell, short};

/// What the process that syncs a folder knows, in a file next to its records.
#[derive(Default, Serialize, Deserialize)]
pub struct Notes {
	is_online: bool,
	in_sync: bool,
	/// When everything was last in sync, in seconds since 1970.
	synced: Option<u64>,
	problems: BTreeMap<String, String>,
}

impl Notes {
	fn path(folder: &Path) -> PathBuf {
		folder.join(".syncette/status.json")
	}

	pub fn read(folder: &Path) -> Self {
		fs::read(Self::path(folder)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
	}

	/// Syncing matters more than this, so it goes on if this fails.
	fn write(&self, folder: &Path) {
		let (path, unfinished) = (Self::path(folder), folder.join(".syncette/status.new"));
		let _ = serde_json::to_vec(self).map(|bytes| fs::write(&unfinished, bytes).and_then(|()| fs::rename(&unfinished, &path)));
	}

	pub fn problems(&self) -> Vec<Value> {
		self.problems.iter().map(|(path, message)| json!({ "path": path, "message": message })).collect()
	}

	pub fn forget(folder: &Path) {
		let _ = fs::remove_file(Self::path(folder));
	}

	/// Follows what `watch` reports.
	pub fn hear(&mut self, folder: &Path, report: &Report) {
		match report {
			Report::Disconnected(_) => self.is_online = false,
			Report::Finished { in_sync, problems } => return self.finish(folder, *in_sync, problems.clone()),
			_ => return,
		}
		self.write(folder);
	}

	pub fn finish(&mut self, folder: &Path, in_sync: bool, problems: BTreeMap<String, String>) {
		let synced = if in_sync { Some(now()) } else { self.synced };
		*self = Self { is_online: true, in_sync, synced, problems };
		self.write(folder);
	}
}

fn now() -> u64 {
	SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// One folder, as `syncette status` shows it.
pub struct Look {
	folder: PathBuf,
	/// For programs, so these stay the same between versions.
	state: &'static str,
	notes: Notes,
	/// How many files changed here, but are not sent yet.
	waiting: usize,
	server: Option<String>,
	/// This device's ID, and all devices. Nothing if the server did not say.
	devices: Option<(String, Vec<Device>)>,
}

impl Look {
	pub fn at(folder: &Path) -> Self {
		let place = Place::new(folder);
		let mut look = Self { folder: folder.to_owned(), state: "missing", notes: Notes::read(folder), waiting: 0, server: None, devices: None };
		if !folder.is_dir() {
			return look;
		}
		let Ok(connection) = Connection::open(&place) else {
			look.state = "not_connected";
			return look;
		};
		look.server = Some(connection.server().to_owned());
		let devices = connection.devices();
		look.waiting = waiting(&place).unwrap_or(0);
		look.state = match &devices {
			Err(Error::Removed) => "removed",
			_ if !is_syncing(&place) => "stopped",
			Err(_) => "offline",
			_ if !(look.notes.is_online && look.notes.in_sync) => "syncing",
			_ if look.waiting > look.notes.problems.len() => "syncing",
			_ if !look.notes.problems.is_empty() => "problems",
			_ => "synced",
		};
		if look.state == "synced" {
			// It was just checked.
			look.notes.synced = Some(now());
		}
		look.devices = devices.ok().map(|devices| (connection.device().to_owned(), devices));
		look
	}

	pub fn to_json(&self) -> Value {
		json!({
			"path": self.folder,
			"state": self.state,
			"lastSynced": self.notes.synced.map(iso),
			"waiting": self.waiting,
			"problems": self.notes.problems(),
			"server": self.server,
			"devices": self.devices.as_ref().map(|(this, devices)| {
				let show = |device: &Device| json!({
					"name": device.name, "id": device.id, "thisDevice": device.id == *this, "online": device.online, "lastSeen": iso(if device.online { now() } else { device.seen / 1000 }),
				});
				devices.iter().map(show).collect::<Vec<_>>()
			}),
		})
	}

	pub fn to_text(&self) -> String {
		let since = self.notes.synced.map_or_else(String::new, |time| format!(", last synced {}", ago(time)));
		let changes = if self.waiting == 1 { "1 change".into() } else { format!("{} changes", self.waiting) };
		let since = if self.waiting == 0 { since } else { format!(", {changes} not sent yet{since}") };
		let folder = shell(&self.folder);
		let state = match self.state {
			"synced" => "in sync".into(),
			"syncing" => format!("syncing{since}"),
			"problems" => "in sync, except for the files below".into(),
			"offline" => format!("cannot reach the server{since}"),
			"stopped" => format!("not syncing in the background{since}\n  To start it, run: syncette connect {folder}"),
			"removed" => "this computer was removed\n  To connect it again, run \"syncette add-device\" on another computer, and the command that it shows here".into(),
			"missing" => format!("the folder is gone\n  To stop looking for it, run: syncette disconnect {folder}"),
			_ => format!("not connected\n  To connect it, run: syncette connect {folder} <address or link>"),
		};
		let mut text = format!("{}: {state}\n", short(&self.folder));
		for (path, message) in &self.notes.problems {
			text += &format!("  Cannot sync {}: {}\n", plain(path), plain(message));
		}
		for device in self.devices.iter().flat_map(|(_, devices)| devices) {
			let is_this = self.devices.as_ref().is_some_and(|(this, _)| device.id == *this);
			let seen = if device.online { "online".into() } else { format!("last seen {}", ago(device.seen / 1000)) };
			text += &format!("  {}, {}\n", device.name, if is_this { "this computer".into() } else { seen });
		}
		text
	}
}

fn iso(seconds: u64) -> String {
	Timestamp::from_second(seconds as i64).unwrap_or_default().to_string()
}

/// Takes seconds since 1970.
fn ago(time: u64) -> String {
	let seconds = now().saturating_sub(time);
	let (count, unit) = match seconds {
		0..60 => return "just now".into(),
		60..3600 => (seconds / 60, "minute"),
		3600..86400 => (seconds / 3600, "hour"),
		_ => (seconds / 86400, "day"),
	};
	format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
	#[test]
	fn writes_times_for_programs() {
		assert_eq!(super::iso(1_798_761_599), "2026-12-31T23:59:59Z");
	}
}
