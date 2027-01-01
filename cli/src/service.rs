//! Runs `syncette watch` in the background with systemd, which most Linux systems have.

use std::env::{current_exe, var_os};
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use syncette_engine::{Place, is_syncing};

use crate::problem::{Problem, Result};
use crate::{DO_NOT_RESTART, shell};

const NAME: &str = "syncette@";

/// Keeps a folder in sync from now on. Also puts a newer version of this program to use.
/// Returns false if it only runs while the user is logged in.
pub fn start(folder: &Path) -> Result<bool> {
	let program = current_exe().ok().and_then(|path| path.into_os_string().into_string().ok()).ok_or_else(|| failed("Cannot find this program"))?;
	if program.contains(['"', '\\', '\n', '%', '$']) {
		return Err(failed(format!("Move this program to a path without special characters first: {program}")));
	}
	// systemd puts the folder in place of %f.
	let unit = format!(
		"[Unit]\nDescription=Keeps %f in sync\n\n[Service]\nExecStart=\"{program}\" watch %f\nRestart=on-failure\nRestartSec=10\nRestartPreventExitStatus={DO_NOT_RESTART}\n\n[Install]\nWantedBy=default.target\n"
	);
	let name = unit_of(folder);
	let units = units()?;
	let write = || fs::create_dir_all(&units).and_then(|()| fs::write(units.join(format!("{NAME}.service")), unit));
	write().map_err(|error| failed(format!("Cannot write to {}: {error}", units.display())))?;
	systemctl(&["daemon-reload"], folder)?;
	systemctl(&["enable", &name], folder)?;
	systemctl(&["restart", &name], folder)?;
	for _ in 0..60 {
		if is_syncing(&Place::new(folder)) {
			return Ok(linger());
		}
		sleep(Duration::from_millis(50));
	}
	Err(failed("The background program stopped at once").next(format!("To see why, run \"journalctl --user --unit '{name}'\"")))
}

/// Lets the user's services start with the computer, and go on after a logout. A server that nobody logs in to needs this. Returns false if the system does not allow it.
fn linger() -> bool {
	let loginctl = |arguments: &[&str]| Command::new("loginctl").arg("--no-ask-password").args(arguments).output().ok().filter(|output| output.status.success());
	// Somebody else may have allowed it, so ask first.
	let user = fs::metadata("/proc/self").map(|process| process.uid().to_string()).unwrap_or_default();
	loginctl(&["show-user", &user, "--property=Linger", "--value"]).is_some_and(|output| output.stdout.trim_ascii() == b"yes") || loginctl(&["enable-linger"]).is_some()
}

/// Does nothing if the folder does not sync in the background.
pub fn stop(folder: &Path) -> Result<()> {
	if folders().iter().any(|other| other == folder) { systemctl(&["disable", "--now", &unit_of(folder)], folder) } else { Ok(()) }
}

/// The folders that sync in the background.
pub fn folders() -> Vec<PathBuf> {
	let Ok(units) = units() else { return Vec::new() };
	let names = fs::read_dir(units.join("default.target.wants")).into_iter().flatten().flatten().map(|entry| entry.file_name());
	let mut folders: Vec<_> = names.filter_map(|name| folder_of(name.to_str()?)).collect();
	folders.sort();
	folders
}

fn failed(message: impl Into<String>) -> Problem {
	Problem::new("no_background", message)
}

/// Where programs keep their settings.
pub fn settings() -> Result<PathBuf> {
	let config = var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(var_os("HOME")?).join(".config")));
	config.ok_or_else(|| failed("HOME is not set"))
}

fn units() -> Result<PathBuf> {
	Ok(settings()?.join("systemd/user"))
}

/// The name of the service for one folder, which has its path in the way that `systemd-escape --path` writes it.
fn unit_of(folder: &Path) -> String {
	let path = folder.as_os_str().as_bytes();
	let path = path.strip_prefix(b"/").unwrap_or(path);
	let escaped = path.iter().enumerate().map(|(index, &byte)| match byte {
		b'/' => "-".into(),
		b'.' if index > 0 => ".".into(),
		b'_' | b':' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' => char::from(byte).to_string(),
		_ => format!("\\x{byte:02x}"),
	});
	format!("{NAME}{}.service", escaped.collect::<String>())
}

fn folder_of(unit: &str) -> Option<PathBuf> {
	let mut rest = unit.strip_prefix(NAME)?.strip_suffix(".service").filter(|path| !path.is_empty())?;
	let mut path = vec![b'/'];
	while let Some(letter) = rest.bytes().next() {
		let code = rest.strip_prefix("\\x").and_then(|rest| u8::from_str_radix(rest.get(..2)?, 16).ok());
		path.push(code.unwrap_or(if letter == b'-' { b'/' } else { letter }));
		rest = rest.get(if code.is_some() { 4 } else { 1 }..)?;
	}
	Some(PathBuf::from(OsString::from_vec(path)))
}

fn systemctl(arguments: &[&str], folder: &Path) -> Result<()> {
	let by_hand = || format!("Without systemd, keep \"syncette watch {}\" running yourself", shell(folder));
	let output = Command::new("systemctl").arg("--user").args(arguments).output().map_err(|_| failed("Syncing in the background needs systemd").next(by_hand()))?;
	if output.status.success() {
		return Ok(());
	}
	let why = String::from_utf8_lossy(&output.stderr);
	Err(failed(format!("systemd cannot sync the folder in the background: {}", why.trim())).next(by_hand()))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_services_as_systemd_does() {
		// From `systemd-escape --path --template=syncette@.service`.
		for (folder, unit) in [
			("/home/me/notes", "syncette@home-me-notes.service"),
			("/home/me/my notes-1.2", r"syncette@home-me-my\x20notes\x2d1.2.service"),
			("/home/me/.é_x", r"syncette@home-me-.\xc3\xa9_x.service"),
			("/.a", r"syncette@\x2ea.service"),
		] {
			assert_eq!(unit_of(Path::new(folder)), unit);
			assert_eq!(folder_of(unit).unwrap(), Path::new(folder));
		}
		assert_eq!(folder_of("other@home.service"), None);
		assert_eq!(folder_of("syncette@.service"), None);
	}
}
