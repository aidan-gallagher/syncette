//! The `syncette` command.

mod login;
mod problem;
mod service;
mod status;

use std::collections::BTreeMap;
use std::env::{args_os, current_dir, var_os};
use std::io::{IsTerminal, stderr, stdin};
use std::path::{Path, PathBuf, absolute};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use syncette_engine::{Connection, Error, Look as Watching, Owner, Place, Report, Vault, connect, disconnect, plain};
use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;
use serde_json::{Value, json};

use problem::{Problem, Result};
use status::{Look, Notes, Overview};

/// Says that starting again does not help. The background service then stays off.
const DO_NOT_RESTART: u8 = 3;

const HELP: &str = "\
Keep a folder synced between your devices

Usage: syncette <command> [--json]

  login <server>               Log in to your server, once per computer
  status                       Is it working? Lists your vaults and devices
  create <folder>              Start a vault from this folder, and keep it in sync
  invite <vault>               Show an invite for a phone or another computer
  connect <folder> <invite>    Keep this folder in sync with a vault that you have
  disconnect <vault> <device>  Stop syncing a vault on a device. Its files stay
  delete <vault>               Delete a vault from the server. Devices keep their files

Syncing needs no login. Starting and deleting vaults does, and so does disconnecting another device.

Options:
  --json         Print the result as JSON, for scripts and agents
  -h, --help     Print help, also for one command
  -V, --version  Print the version
";

const INVITES: &str = "\
An invite works once. To get one, run \"syncette invite <vault>\" on a computer that is connected";

const STATES: &str = "\
With --json, \"folders\" has what is on this computer, and \"server\" has every vault, or null without a login.

Each folder has a \"state\":
  synced         Everything is in sync
  syncing        Changes are on their way. \"waiting\" counts those that are not sent yet
  problems       Everything is in sync, except the files in \"problems\"
  offline        The server cannot be reached. It is tried again
  stopped        The folder does not sync in the background
  removed        This computer was disconnected from elsewhere, or the vault was deleted
  not_connected  The folder has no vault
  missing        The folder is gone

The exit code only tells whether the command worked, so a script has to look at \"state\".";

/// Keep a folder synced between your devices
#[derive(Parser)]
#[command(version, override_help = HELP)]
struct Cli {
	#[command(subcommand)]
	command: Option<Command>,
	/// Print the result as JSON, for scripts and agents
	#[arg(long, global = true)]
	json: bool,
}

#[derive(Subcommand)]
enum Command {
	/// Log in to your server, once per computer. Keeps a key, and not your password
	Login {
		/// Your server's address
		server: String,
	},
	/// Show whether your folders are in sync, and your vaults with their devices
	#[command(after_help = STATES)]
	Status,
	/// Start a vault from a folder, and keep it in sync. Needs a login
	Create {
		/// The folder to sync. Created if it does not exist. The vault gets its name
		folder: PathBuf,
		/// What to call this device [default: the computer's name]
		#[arg(long)]
		name: Option<String>,
		/// Sync only once
		#[arg(long, hide = true)]
		no_background: bool,
	},
	/// Show an invite for a phone or another computer. It works once, within ten minutes
	Invite {
		/// The name or ID that "syncette status" shows
		vault: String,
	},
	/// Keep a folder in sync with a vault, from now on
	#[command(after_help = INVITES)]
	Connect {
		/// The folder to sync. Created if it does not exist
		folder: PathBuf,
		/// Asked for if you leave it out. Not needed for a folder that is connected
		invite: Option<String>,
		/// What to call this device [default: the computer's name]
		#[arg(long)]
		name: Option<String>,
		/// Sync only once
		#[arg(long, hide = true)]
		no_background: bool,
	},
	/// Stop syncing a vault on a device, this one or another. Its files stay. Another device needs a login
	Disconnect {
		/// The name or ID that "syncette status" shows
		vault: String,
		/// The name or ID that "syncette status" shows
		device: String,
	},
	/// Delete a vault from the server, for good. Your devices keep their files. Needs a login
	Delete {
		/// The name or ID that "syncette status" shows
		vault: String,
	},
	/// Sync a folder once. For folders that do not sync in the background
	#[command(hide = true)]
	Sync { folder: PathBuf },
	/// Keep a folder in sync until this is stopped. The background service runs this
	#[command(hide = true)]
	Watch { folder: PathBuf },
	/// List what can come next after a command, one on each line. Completion with Tab runs this
	#[command(hide = true)]
	Names { command: String, vault: Option<String> },
}

/// What a command has to say, for people and for programs.
struct Answer {
	text: String,
	json: Value,
}

fn main() -> ExitCode {
	let is_json = args_os().any(|argument| argument == "--json");
	let result = match Cli::try_parse() {
		Ok(cli) => run(cli),
		Err(error) => match Problem::from_usage(&error, is_json) {
			Some(problem) if error.use_stderr() => Err(problem),
			_ => error.exit(),
		},
	};
	match result {
		Ok(Answer { text, json }) => {
			if is_json { println!("{json:#}") } else { println!("{}", printable(text.trim_end())) }
			ExitCode::SUCCESS
		}
		Err(problem) => {
			// Programs find everything in one place, and the exit code tells them that it failed.
			if is_json { println!("{:#}", problem.to_json()) } else { eprintln!("{}", printable(&problem.to_text())) }
			ExitCode::from(problem.exit_code())
		}
	}
}

/// File names can have characters in them that a terminal would obey.
fn printable(text: &str) -> String {
	text.split('\n').map(plain).collect::<Vec<_>>().join("\n")
}

fn run(Cli { command, json }: Cli) -> Result<Answer> {
	match command {
		None => Ok(Answer { text: HELP.into(), json: json!({ "help": HELP }) }),
		Some(Command::Connect { folder, invite, name, no_background }) => {
			// Either order is clear enough.
			let (folder, invite) = match invite {
				Some(other) if is_address(&folder) => (other.into(), Some(folder.to_string_lossy().into())),
				invite => (folder, invite),
			};
			if is_address(&folder) {
				return Err(Problem::new("usage", "The folder is missing").next("Run \"syncette connect <folder> <invite>\""));
			}
			connect_folder(&full(&folder)?, invite, &name.unwrap_or_else(computer), !no_background, json)
		}
		Some(Command::Login { server }) => {
			let owner = login::log_in(&server)?;
			Ok(Answer { text: format!("Logged in to {}", owner.server()), json: json!({ "server": owner.server() }) })
		}
		Some(Command::Create { folder, name, no_background }) => create(&full(&folder)?, &name.unwrap_or_else(computer), !no_background, json),
		Some(Command::Invite { vault }) => invite_device(&vault),
		Some(Command::Disconnect { vault, device }) => disconnect_device(&vault, &device),
		Some(Command::Delete { vault }) => delete(&vault),
		Some(Command::Status) => Ok(show_status()),
		Some(Command::Sync { folder }) => sync(&full(&folder)?, json),
		Some(Command::Watch { folder }) => watch(&full(&folder)?),
		Some(Command::Names { command, vault }) => Ok(names(&command, vault.as_deref(), json)),
	}
}

fn is_address(folder: &Path) -> bool {
	folder.to_string_lossy().contains("://")
}

/// Starts a vault with an invite of its own, because that is how every device begins.
fn create(folder: &Path, name: &str, in_background: bool, is_json: bool) -> Result<Answer> {
	let owner = owner()?;
	match Connection::open(&Place::new(folder)) {
		Err(Error::NotConnected(_)) => connect_folder(folder, Some(owner.new_vault()?), name, in_background, is_json),
		Ok(_) => Err(Error::AlreadyConnected(folder.to_owned()).into()),
		Err(error) => Err(error.into()),
	}
}

fn owner() -> Result<Owner> {
	login::saved().ok_or_else(|| Error::LoggedOut.into())
}

fn connect_folder(folder: &Path, invite: Option<String>, name: &str, in_background: bool, is_json: bool) -> Result<Answer> {
	let place = Place::new(folder);
	let why_not = match Connection::open(&place) {
		Ok(connection) => connection.devices().err().filter(|error| matches!(error, Error::Removed)),
		Err(error @ Error::NotConnected(_)) => Some(error),
		Err(error) => return Err(error.into()),
	};
	let joined = match why_not {
		// Without an invite, nothing changes.
		Some(error) => Some(connect(&place, &invite.or_else(|| ask_for_invite(is_json)).ok_or(error)?, name)?),
		None => {
			if invite.is_some() && !is_json {
				println!("{} is connected already, so the invite was not used", short(folder));
			}
			None
		}
	};
	if let Some(joined) = &joined && !is_json {
		println!("{}", match (&joined.name, joined.is_new) {
			(Some(name), true) => format!("Started a new vault, \"{name}\""),
			(Some(name), false) => format!("Connected to \"{name}\""),
			(None, _) => format!("Connected {}", short(folder)),
		});
	}
	let state = match sync_once(folder, is_json) {
		Ok(problems) if problems.is_empty() => "synced",
		Ok(_) => "problems",
		// The background service tries again by itself.
		Err(Error::Offline(_)) if in_background => "offline",
		Err(Error::Busy(_)) => "syncing",
		Err(error) => return Err(error.into()),
	};
	let when_logged_out = in_background && service::start(folder)?;
	let folder_name = short(folder);
	let mut text = match (state, in_background) {
		("offline", _) => format!("Cannot reach the server now. {folder_name} syncs as soon as it can\n"),
		(_, true) if when_logged_out => format!("{folder_name} now stays in sync, also after a restart\n"),
		(_, true) => format!("{folder_name} now stays in sync while you are logged in\n"),
		(_, false) => format!("{folder_name} is connected\n"),
	};
	if in_background && !when_logged_out {
		text += "\nTo keep it in sync when you are logged out too, as on a server, run: sudo loginctl enable-linger $USER\n";
	}
	if joined.is_some() && in_background {
		text += &format!("\nTo add a phone or another computer, run: syncette invite {}\n", quoted(&Here::at(folder).vault));
	}
	let json = json!({
		"path": folder,
		"state": state,
		"alreadyConnected": joined.is_none(),
		"newVault": joined.is_some_and(|joined| joined.is_new),
		"background": in_background,
		"whenLoggedOut": when_logged_out,
		"problems": Notes::read(folder).problems(),
	});
	Ok(Answer { text, json })
}

/// Returns nothing if there is nobody to answer, or no answer.
fn ask_for_invite(is_json: bool) -> Option<String> {
	if is_json || !stdin().is_terminal() || !stderr().is_terminal() {
		return None;
	}
	eprint!("Paste your invite: ");
	let mut line = String::new();
	stdin().read_line(&mut line).ok()?;
	Some(line.trim().to_owned()).filter(|invite| !invite.is_empty())
}

fn sync(folder: &Path, is_json: bool) -> Result<Answer> {
	match sync_once(folder, is_json) {
		Ok(problems) if problems.is_empty() => Ok(Answer { text: "Everything is in sync".into(), json: json!({ "path": folder, "state": "synced" }) }),
		Ok(problems) => Err(Problem::new("not_synced", format!("Some files are not in sync: {}", problems.into_keys().collect::<Vec<_>>().join(", ")))),
		Err(error @ Error::Busy(_)) => Err(Problem::from(error).next("It syncs in the background, so there is no need to do it by hand")),
		Err(error) => Err(error.into()),
	}
}

/// Returns the files that could not sync, with the reason.
fn sync_once(folder: &Path, is_quiet: bool) -> std::result::Result<BTreeMap<String, String>, Error> {
	let print = move |report: Report| if !is_quiet { println!("{}", plain(&report.to_string())) };
	let mut vault = Vault::open(&Place::new(folder), print)?;
	let in_sync = vault.sync()?;
	Notes::read(folder).finish(folder, in_sync, vault.problems().clone());
	Ok(vault.problems().clone())
}

fn invite_device(vault: &str) -> Result<Answer> {
	let here: Vec<_> = Here::all().into_iter().filter(|here| is_meant(vault, &here.vault, here.vault_id.as_deref())).collect();
	let Some(first) = here.first() else {
		return Err(Problem::new("not_connected", format!("This computer is not connected to {vault}, so it cannot invite to it"))
			.next("Run this on a computer that is connected, or press Add a device in the app on a phone. \"syncette status\" shows your vaults"));
	};
	if here.iter().any(|other| other.vault_id != first.vault_id) {
		return Err(several("vault", vault, here.iter().filter_map(|here| here.vault_id.clone())));
	}
	let invite = Connection::open(&Place::new(&first.folder))?.invite()?;
	let code = QrCode::new(&invite).map_err(|error| Problem::new("failed", error.to_string()))?.render::<Dense1x2>().build();
	let command = format!("syncette connect ~/my-folder {invite}");
	let text = format!(
		"{code}\nThis connects one more device to {}.\n\nOn a phone, scan this in the Syncette app.\nOn a computer, run this, with your own folder:\n\n  {command}\n\nIt works once, within ten minutes. Anyone who has it can read your files, so do not share it.",
		first.vault
	);
	Ok(Answer { text, json: json!({ "vault": first.vault, "path": first.folder, "invite": invite, "command": command, "validForSeconds": 600 }) })
}

/// A folder on this computer, with the names by which people point at it.
struct Here {
	folder: PathBuf,
	vault: String,
	/// Nothing if the folder is gone, and what was known about it too.
	vault_id: Option<String>,
	device: String,
	device_id: Option<String>,
}

impl Here {
	fn at(folder: &Path) -> Self {
		let connection = Connection::open(&Place::new(folder)).ok();
		// Without a better one, it is what a new vault and a new device would be called.
		let (vault, device) = connection.as_ref().and_then(|connection| connection.names().ok()).unwrap_or_else(|| {
			let name = folder.file_name().unwrap_or(folder.as_os_str());
			(name.to_string_lossy().into_owned(), computer())
		});
		let (vault_id, device_id) = connection.map(|connection| (connection.vault().to_owned(), connection.device().to_owned())).unzip();
		Self { folder: folder.to_owned(), vault, vault_id, device, device_id }
	}

	fn all() -> Vec<Self> {
		known_folders().iter().map(|folder| Self::at(folder)).collect()
	}
}

/// Whether somebody who typed this means the one with this name or ID.
fn is_meant(typed: &str, name: &str, id: Option<&str>) -> bool {
	id == Some(typed) || name.to_lowercase() == typed.to_lowercase()
}

fn several(what: &str, typed: &str, ids: impl Iterator<Item = String>) -> Problem {
	let code = if what == "vault" { "which_vault" } else { "which_device" };
	Problem::new(code, format!("There is more than one {what} called {typed}")).next(format!("Use an ID instead: {}", ids.collect::<Vec<_>>().join(", ")))
}

/// The one thing in a list that somebody means.
fn find<'a, T>(what: &str, typed: &str, all: &'a [T], of: impl Fn(&T) -> (String, String)) -> Result<&'a T> {
	match all.iter().filter(|one| is_meant(typed, &of(one).0, Some(&of(one).1))).collect::<Vec<_>>()[..] {
		[one] => Ok(one),
		[] => {
			let code = if what == "vault" { "no_such_vault" } else { "no_such_device" };
			let names: Vec<_> = all.iter().map(|one| of(one).0).collect();
			Err(Problem::new(code, format!("There is no {what} called {typed}")).next(if names.is_empty() { format!("There is no {what} at all") } else { format!("There is: {}", names.join(", ")) }))
		}
		ref many => Err(several(what, typed, many.iter().map(|one| of(one).1))),
	}
}

const fn name_of(name: &Option<String>) -> &str {
	match name {
		Some(name) => name.as_str(),
		None => "Unnamed vault",
	}
}

/// Only devices have the key.
const LAST_DEVICE: &str = "\nIt was the last device, so nobody can open this vault any more";

/// On this computer, that also stops syncing and forgets the key. Nothing can do that on another device.
fn disconnect_device(vault: &str, device: &str) -> Result<Answer> {
	let here: Vec<_> = Here::all().into_iter().filter(|here| is_meant(vault, &here.vault, here.vault_id.as_deref()) && is_meant(device, &here.device, here.device_id.as_deref())).collect();
	match &here[..] {
		[here] => return disconnect_folder(here),
		[] => {}
		many => return Err(several("vault", vault, many.iter().filter_map(|here| here.vault_id.clone()))),
	}
	let owner = login::saved().ok_or_else(|| {
		Problem::new("logged_out", format!("{device} in {vault} is not this computer, and another device needs a login")).next("Run \"syncette login <server>\" first. \"syncette status\" shows what is on this computer")
	})?;
	let vaults = owner.vaults()?;
	let vault = find("vault", vault, &vaults, |vault| (name_of(&vault.name).into(), vault.id.clone()))?;
	let device = find("device", device, &vault.devices, |device| (device.name.clone(), device.id.clone()))?;
	owner.disconnect(&vault.id, &device.id)?;
	let name = name_of(&vault.name);
	let mut text = format!("Disconnected {} from {name}. It keeps the files that it already has", device.name);
	if vault.devices.len() == 1 {
		text += LAST_DEVICE;
	}
	let others: Vec<_> = vaults.iter().filter(|other| other.id != vault.id && other.devices.iter().any(|other| other.name == device.name)).map(|other| name_of(&other.name)).collect();
	if !others.is_empty() {
		text += &format!("\n{} is also in: {}", device.name, others.join(", "));
	}
	let json = json!({ "vault": name, "vaultId": vault.id, "device": device.name, "deviceId": device.id, "thisComputer": false, "alsoIn": others });
	Ok(Answer { text, json })
}

fn delete(vault: &str) -> Result<Answer> {
	let owner = owner()?;
	let vaults = owner.vaults()?;
	let vault = find("vault", vault, &vaults, |vault| (name_of(&vault.name).into(), vault.id.clone()))?;
	owner.delete(&vault.id)?;
	// Otherwise the folder would go on about a vault that is gone.
	for here in Here::all().iter().filter(|here| here.vault_id.as_ref() == Some(&vault.id)) {
		disconnect_folder(here)?;
	}
	let name = name_of(&vault.name);
	Ok(Answer { text: format!("Deleted {name} from the server. Your devices keep their files"), json: json!({ "deleted": { "name": name, "id": vault.id } }) })
}

fn disconnect_folder(here: &Here) -> Result<Answer> {
	let folder = &here.folder;
	let place = Place::new(folder);
	let mut answer = Answer {
		text: format!("{} does not sync any more. Your files are still in it", short(folder)),
		json: json!({ "vault": here.vault, "vaultId": here.vault_id, "device": here.device, "deviceId": here.device_id, "thisComputer": true, "path": folder, "state": "not_connected" }),
	};
	let connection = match Connection::open(&place) {
		// The folder may be gone, or have been connected before.
		Err(Error::NotConnected(_)) if service::folders().contains(folder) => {
			service::stop(folder)?;
			return Ok(answer);
		}
		connection => connection?,
	};
	let (is_offline, is_last) = match connection.devices() {
		Ok(devices) => (false, devices.len() == 1),
		Err(Error::Removed) => (false, false),
		Err(Error::Offline(_)) => (true, false),
		Err(error) => return Err(error.into()),
	};
	service::stop(folder)?;
	Notes::forget(folder);
	disconnect(&place, is_offline)?;
	if is_last {
		answer.text += LAST_DEVICE;
	}
	if is_offline {
		answer.text += "\nThe server cannot be reached, so this computer stays in the list of devices. To take it off later, log in and run this again";
	}
	Ok(answer)
}

fn show_status() -> Answer {
	let overview = Overview { here: known_folders().iter().map(|folder| Look::at(folder)).collect(), server: login::saved().map(|owner| (owner.server().to_owned(), owner.vaults())) };
	Answer { text: overview.to_text(), json: overview.to_json() }
}

/// The vaults that a command can be about, or with a vault, its devices.
fn names(command: &str, vault: Option<&str>, is_json: bool) -> Answer {
	let mut names = Vec::new();
	// Only the server can delete a vault.
	for here in Here::all().into_iter().filter(|_| command != "delete") {
		match vault {
			None => names.push(here.vault),
			Some(vault) if is_meant(vault, &here.vault, here.vault_id.as_deref()) => names.push(here.device),
			Some(_) => {}
		}
	}
	if !is_json {
		// The server can take long, and whoever asked may not wait for it.
		names.iter().for_each(|name| println!("{}", plain(name)));
	}
	let here = names.len();
	// An invite needs the key, which the server does not have.
	let vaults = login::saved().filter(|_| command != "invite").and_then(|owner| owner.vaults().ok()).unwrap_or_default();
	for other in vaults {
		let name = name_of(&other.name);
		match vault {
			None => names.push(name.into()),
			Some(vault) if is_meant(vault, name, Some(&other.id)) => names.extend(other.devices.into_iter().map(|device| device.name)),
			Some(_) => {}
		}
	}
	Answer { text: names[here..].join("\n"), json: json!({ "names": names }) }
}

fn watch(folder: &Path) -> Result<Answer> {
	let mut notes = Notes::read(folder);
	let at = folder.to_owned();
	let mut vault = Vault::open(&Place::new(folder), move |report| {
		notes.hear(&at, &report);
		if !matches!(report, Report::Finished { .. }) {
			println!("{}", plain(&report.to_string()));
		}
	})?;
	vault.watch(Watching::WhenTold)?;
	Ok(Answer { text: "Stopped".into(), json: json!({ "path": folder }) })
}

/// The folder that this is run in, if it is connected, and every folder that syncs in the background.
fn known_folders() -> Vec<PathBuf> {
	let mut folders = service::folders();
	if let Some(here) = folder_here().filter(|here| !folders.contains(here)) {
		folders.insert(0, here);
	}
	folders
}

fn folder_here() -> Option<PathBuf> {
	current_dir().ok()?.ancestors().find(|folder| Connection::open(&Place::new(folder)).is_ok()).map(Path::to_owned)
}

/// The background service needs the whole path. A folder that does not exist yet has no other.
fn full(folder: &Path) -> Result<PathBuf> {
	folder.canonicalize().or_else(|_| absolute(folder)).map_err(|error| Problem::new("failed", format!("{}: {error}", folder.display())))
}

fn computer() -> String {
	let name = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_owned();
	if name.is_empty() { "Laptop".into() } else { name }
}

/// A path as people write it.
fn short(path: &Path) -> String {
	let below_home = var_os("HOME").and_then(|home| Some(format!("~/{}", path.strip_prefix(home).ok()?.display())));
	below_home.unwrap_or_else(|| path.display().to_string())
}

/// A path to copy into a command.
fn shell(path: &Path) -> String {
	let short = short(path);
	// A shell only knows what ~ means outside quotes.
	let (home, rest) = short.strip_prefix("~/").map_or(("", &short[..]), |rest| ("~/", rest));
	let is_plain = rest.chars().all(|letter| letter.is_alphanumeric() || "/._-+,:@%".contains(letter));
	if is_plain { short } else { format!("{home}'{}'", rest.replace('\'', r"'\''")) }
}

/// A name to copy into a command.
fn quoted(name: &str) -> String {
	let is_plain = !name.is_empty() && name.chars().all(|letter| letter.is_alphanumeric() || "._-+,:@%".contains(letter));
	if is_plain { name.into() } else { format!("'{}'", name.replace('\'', r"'\''")) }
}

#[cfg(test)]
mod tests {
	use clap::CommandFactory;

	use super::*;

	#[test]
	fn the_help_has_every_command() {
		for command in Cli::command().get_subcommands().filter(|command| !command.is_hide_set()) {
			assert!(HELP.contains(&format!("\n  {}", command.get_name())), "{} is missing", command.get_name());
		}
	}

	#[test]
	fn quotes_paths_for_a_shell() {
		assert_eq!(shell(Path::new("/srv/notes")), "/srv/notes");
		assert_eq!(shell(Path::new("/srv/my notes")), "'/srv/my notes'");
		let home = PathBuf::from(var_os("HOME").unwrap());
		assert_eq!(shell(&home.join("it's")), r"~/'it'\''s'");
	}
}
