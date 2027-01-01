//! How a folder is doing. The process that syncs it writes that down, so others can tell.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use syncette_engine::{Connection, Device, DeviceInfo, Error, Place, Report, VaultInfo, is_syncing, plain, waiting};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::problem::Problem;
use crate::{Here, name_of, quoted, shell, short};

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
	here: Here,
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
		let mut look = Self { folder: folder.to_owned(), here: Here::at(folder), state: "missing", notes: Notes::read(folder), waiting: 0, server: None, devices: None };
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
			"vault": self.here.vault,
			"vaultId": self.here.vault_id,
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

	/// The server knows its size, if somebody logged in.
	fn to_text(&self, bytes: Option<u64>) -> String {
		let since = self.notes.synced.map_or_else(String::new, |time| format!(", last synced {}", ago(time)));
		let changes = if self.waiting == 1 { "1 change".into() } else { format!("{} changes", self.waiting) };
		let since = if self.waiting == 0 { since } else { format!(", {changes} not sent yet{since}") };
		let (folder, vault) = (shell(&self.folder), quoted(&self.here.vault));
		let state = match self.state {
			"synced" => "in sync".into(),
			"syncing" => format!("syncing{since}"),
			"problems" => "in sync, except for the files below".into(),
			"offline" => format!("cannot reach the server{since}"),
			"stopped" => format!("not syncing in the background{since}\n    To start it, run: syncette connect {folder}"),
			"removed" => format!("this computer was disconnected\n    To connect it again, run \"syncette invite {vault}\" on another computer, and the command that it shows here"),
			"missing" => format!("the folder is gone\n    To stop looking for it, run: syncette disconnect {vault} {}", quoted(&self.here.device)),
			_ => format!("not connected\n    To connect it, run: syncette connect {folder} <invite>"),
		};
		let mut text = format!("  {}{}, {}: {state}\n", self.here.vault, bytes.map_or_else(String::new, |bytes| format!(" ({})", size(bytes))), short(&self.folder));
		for (path, message) in &self.notes.problems {
			text += &format!("    Cannot sync {}: {}\n", plain(path), plain(message));
		}
		for device in self.devices.iter().flat_map(|(_, devices)| devices) {
			let is_this = self.devices.as_ref().is_some_and(|(this, _)| device.id == *this);
			let seen = if device.online { "online".into() } else { format!("last seen {}", ago(device.seen / 1000)) };
			text += &format!("    {}, {}\n", device.name, if is_this { "this computer".into() } else { seen });
		}
		text
	}
}

/// All that `syncette status` shows: what is on this computer, and with a login, what else is on the server.
pub struct Overview {
	pub here: Vec<Look>,
	/// Its address, and what it said.
	pub server: Option<(String, Result<Vec<VaultInfo>, Error>)>,
}

impl Overview {
	fn is_here(&self, vault: &VaultInfo) -> bool {
		self.here.iter().any(|look| look.here.vault_id.as_ref() == Some(&vault.id))
	}

	pub fn to_json(&self) -> Value {
		let server = self.server.as_ref().map(|(address, vaults)| match vaults {
			Ok(vaults) => json!({ "address": address, "vaults": vaults.iter().map(|vault| json!({
				"name": vault.name, "id": vault.id, "bytes": vault.bytes, "onThisComputer": self.is_here(vault), "devices": vault.devices.iter().map(device_to_json).collect::<Vec<_>>(),
			})).collect::<Vec<_>>() }),
			Err(error) => json!({ "address": address, "vaults": null, "problem": Problem::from(error).to_json() }),
		});
		json!({ "folders": self.here.iter().map(Look::to_json).collect::<Vec<_>>(), "server": server })
	}

	pub fn to_text(&self) -> String {
		let vaults = self.server.as_ref().and_then(|(_, vaults)| vaults.as_ref().ok());
		let bytes = |look: &Look| vaults?.iter().find(|vault| Some(&vault.id) == look.here.vault_id.as_ref()).map(|vault| vault.bytes);
		let mut text = String::from("On this computer\n");
		if self.here.is_empty() {
			text += "  Nothing syncs here yet. To start, run: syncette create <folder>, or: syncette connect <folder> <invite>\n";
		}
		self.here.iter().for_each(|look| text += &look.to_text(bytes(look)));
		match &self.server {
			None => {
				let address = self.here.iter().find_map(|look| look.server.as_deref()).unwrap_or("<server>");
				text += &format!("\nTo see everything on your server, run: syncette login {address}\n");
			}
			Some((_, Err(Error::LoggedOut))) => text += "\nThe server's password changed, so log in again to see everything on it: syncette login <server>\n",
			Some((_, Err(error))) => text += &format!("\nAlso on your server\n  {error}\n"),
			Some((_, Ok(vaults))) => {
				let others: Vec<_> = vaults.iter().filter(|vault| !self.is_here(vault)).collect();
				if !others.is_empty() {
					text += "\nAlso on your server\n";
				}
				for vault in others {
					text += &format!("  {} ({})\n", name_of(&vault.name), size(vault.bytes));
					if vault.devices.is_empty() {
						text += "    No devices\n";
					}
					for device in &vault.devices {
						text += &format!("    {}, {}\n", device.name, how(device));
					}
				}
			}
		}
		text
	}
}

fn device_to_json(device: &DeviceInfo) -> Value {
	let time = |time: Option<u64>| time.map(|time| iso(time / 1000));
	json!({ "name": device.name, "id": device.id, "kind": device.kind, "online": device.online, "inSync": device.complete, "stuck": device.stuck, "lastSynced": time(device.synced), "lastSeen": time(device.seen) })
}

/// The same words as on the server's page.
fn how(device: &DeviceInfo) -> String {
	match (device.online, device.complete) {
		_ if device.stuck => "some files cannot sync".into(),
		(true, None) => "online".into(),
		(true, Some(true)) => "in sync".into(),
		(true, Some(false)) => "syncing".into(),
		(false, _) => match (device.synced, device.seen) {
			(Some(time), _) => format!("last synced {}", ago(time / 1000)),
			(None, Some(time)) => format!("last seen {}", ago(time / 1000)),
			(None, None) => "not synced yet".into(),
		},
	}
}

fn size(bytes: u64) -> String {
	let (mut amount, mut units) = ((bytes as f64 / 1000.).ceil(), ["KB", "MB", "GB", "TB"].iter().peekable());
	let mut unit = units.next().expect("one unit");
	while amount >= 999.5 && units.peek().is_some() {
		amount /= 1000.;
		unit = units.next().expect("another unit");
	}
	if *unit != "KB" && amount < 10. { format!("{amount:.1} {unit}") } else { format!("{amount:.0} {unit}") }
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
	fn writes_sizes_as_the_page_does() {
		assert_eq!([0, 1, 999_000, 1_500_000, 12_345_678, 3_100_000_000].map(super::size), ["0 KB", "1 KB", "999 KB", "1.5 MB", "12 MB", "3.1 GB"]);
	}

	#[test]
	fn writes_times_for_programs() {
		assert_eq!(super::iso(1_798_761_599), "2026-12-31T23:59:59Z");
	}
}
