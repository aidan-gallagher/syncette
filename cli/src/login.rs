//! The login on the server. Kept for the next commands, without the password.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{IsTerminal, Write, stdin};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use syncette_engine::Owner;

use crate::problem::{Problem, Result};
use crate::service::settings;

#[derive(Serialize, Deserialize)]
struct Saved {
	server: String,
	token: String,
}

fn path() -> Result<PathBuf> {
	Ok(settings()?.join("syncette/server.json"))
}

/// Asks for the password, or reads it from a file or another program if nobody is typing.
pub fn log_in(address: &str) -> Result<Owner> {
	let password = if stdin().is_terminal() {
		rpassword::prompt_password("Password: ").map_err(|error| failed(error.to_string()))?
	} else {
		let mut line = String::new();
		stdin().read_line(&mut line).map_err(|error| failed(error.to_string()))?;
		line
	};
	if password.trim().is_empty() {
		return Err(Problem::new("no_password", "The password is missing").next("Type it when this asks for it, or give a file that has it: syncette login <server> < file"));
	}
	let owner = Owner::login(address, password.trim())?;
	save(&owner)?;
	Ok(owner)
}

/// It gives access to every vault's settings, so nobody else on this computer may read it.
fn save(owner: &Owner) -> Result<()> {
	let path = path()?;
	let unfinished = path.with_extension("new");
	let text = serde_json::to_vec(&Saved { server: owner.server().into(), token: owner.token().into() }).expect("plain texts");
	let folder = path.parent().expect("a folder for settings");
	let write = || {
		DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
		let _ = fs::remove_file(&unfinished);
		OpenOptions::new().write(true).create_new(true).mode(0o600).open(&unfinished)?.write_all(&text)?;
		fs::rename(&unfinished, &path)
	};
	write().map_err(|error| failed(format!("Cannot write to {}: {error}", path.display())))
}

/// Nothing if nobody logged in on this computer.
pub fn saved() -> Option<Owner> {
	let Saved { server, token } = serde_json::from_slice(&fs::read(path().ok()?).ok()?).ok()?;
	Some(Owner::new(server, token))
}

fn failed(message: String) -> Problem {
	Problem::new("failed", message)
}
