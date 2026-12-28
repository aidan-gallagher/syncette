//! The `syncette` command.

mod problem;
mod service;
mod status;

use std::collections::BTreeMap;
use std::env::{args_os, current_dir, var, var_os};
use std::io::{IsTerminal, stderr, stdin};
use std::path::{Path, PathBuf, absolute};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use syncette_engine::{Connection, Device, Error, Look as Watching, Place, Report, Vault, create, disconnect, pair, plain};
use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;
use serde_json::{Value, json};

use problem::{Problem, Result};
use status::{Look, Notes};

/// Says that starting again does not help. The background service then stays off.
const DO_NOT_RESTART: u8 = 3;

const HELP: &str = "\
Keep a folder synced between your devices

Usage: syncette <command> [--json]

  connect <folder> <address or link>  Keep this folder in sync, from now on
  disconnect <folder>                 Stop syncing here. Your files stay
  add-device                          Show a code for a phone, or a link for a computer
  remove-device <name>                Cut off a lost or old device
  recovery-code                       Show the code that brings your files back if you lose every device
  status                              Is it working? Lists your folders and devices

Options:
  --json         Print the result as JSON, for scripts and agents
  -h, --help     Print help, also for one command
  -V, --version  Print the version
";

const STATES: &str = "\
With --json, each folder has a \"state\":
  synced         Everything is in sync
  syncing        Changes are on their way. \"waiting\" counts those that are not sent yet
  problems       Everything is in sync, except the files in \"problems\"
  offline        The server cannot be reached. It is tried again
  stopped        The folder does not sync in the background
  removed        Another device removed this one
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
	/// Keep a folder in sync, from now on and after every login
	Connect {
		/// The folder to sync. Created if it does not exist
		folder: PathBuf,
		/// Your server's address on the first computer. On others, the link that "syncette add-device" shows on a connected one. If you lost them all, your recovery code
		#[arg(value_name = "ADDRESS OR LINK")]
		address: Option<String>,
		/// What to call this device in the list of devices [default: the computer's name]
		#[arg(long)]
		name: Option<String>,
		/// Sync only once
		#[arg(long, hide = true)]
		no_background: bool,
	},
	/// Stop syncing a folder on this computer. Your files stay in it
	Disconnect { folder: PathBuf },
	/// Show a code for a phone, or a link for a computer. It works once, within ten minutes
	AddDevice {
		/// Needed only if several folders are connected
		folder: Option<PathBuf>,
	},
	/// Cut off a lost or old device. It keeps the files that it already has
	RemoveDevice {
		/// The name or ID that "syncette status" shows
		name: String,
		/// Needed only if several folders are connected
		folder: Option<PathBuf>,
	},
	/// Show the code that brings your files back if you lose every device. Keep it private, and outside the folder
	RecoveryCode {
		/// Needed only if several folders are connected
		folder: Option<PathBuf>,
	},
	/// Show whether your folders are in sync, and which devices they are on
	#[command(after_help = STATES)]
	Status,
	/// Sync a folder once. For folders that do not sync in the background
	#[command(hide = true)]
	Sync { folder: PathBuf },
	/// Keep a folder in sync until this is stopped. The background service runs this
	#[command(hide = true)]
	Watch { folder: PathBuf },
}

/// What a command has to say, for people and for programs.
struct Answer {
	text: String,
	json: Value,
}

/// Who is asking.
struct Asker {
	json: bool,
	/// Whether someone is there to answer a question.
	is_person: bool,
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
	let asker = Asker { json, is_person: !json && stdin().is_terminal() && stderr().is_terminal() };
	match command {
		None => Ok(Answer { text: HELP.into(), json: json!({ "help": HELP }) }),
		// Either order is clear enough.
		Some(Command::Connect { folder, address: Some(other), name, no_background }) if folder.to_string_lossy().contains("://") => {
			asker.connect(&full(Path::new(&other))?, Some(folder.to_string_lossy().into()), name, !no_background)
		}
		Some(Command::Connect { folder, address, name, no_background }) => asker.connect(&full(&folder)?, address, name, !no_background),
		Some(Command::Disconnect { folder }) => disconnect_folder(&full(&folder)?),
		Some(Command::AddDevice { folder }) => add_device(&find_folder(folder)?),
		Some(Command::RemoveDevice { name, folder }) => remove_device(&name, &find_folder(folder)?),
		Some(Command::RecoveryCode { folder }) => recovery_code(&find_folder(folder)?),
		Some(Command::Status) => Ok(show_status()),
		Some(Command::Sync { folder }) => asker.sync(&full(&folder)?),
		Some(Command::Watch { folder }) => watch(&full(&folder)?),
	}
}

impl Asker {
	/// Returns nothing if there is nobody to answer, or no answer.
	fn ask(&self, question: &str) -> Option<String> {
		if !self.is_person {
			return None;
		}
		eprint!("{question} ");
		let mut line = String::new();
		stdin().read_line(&mut line).ok()?;
		Some(line.trim().to_owned()).filter(|answer| !answer.is_empty())
	}

	fn connect(&self, folder: &Path, address: Option<String>, name: Option<String>, in_background: bool) -> Result<Answer> {
		let place = Place::new(folder);
		let is_new = !is_connected(folder, address.as_deref())?;
		let mut starts_vault = false;
		if is_new {
			starts_vault = self.join(&place, folder, address, &name.unwrap_or_else(computer))?;
			self.say(&format!("Connected {}. Syncing it for the first time", short(folder)));
		}
		let state = match self.sync_once(folder) {
			Ok(problems) if problems.is_empty() => "synced",
			Ok(_) => "problems",
			// The background service tries again by itself.
			Err(Error::Offline(_)) if in_background => "offline",
			Err(Error::Busy(_)) => "syncing",
			Err(error) => return Err(error.into()),
		};
		if in_background {
			service::start(folder)?;
		}
		let mut text = match (state, in_background) {
			("offline", _) => format!("Cannot reach the server now. {} syncs as soon as it can\n", short(folder)),
			(_, true) => format!("{} now stays in sync, also after a restart\n", short(folder)),
			(_, false) => format!("{} is connected\n", short(folder)),
		};
		if is_new && in_background {
			text += "\nTo add a phone or another computer, run: syncette add-device\n";
		}
		if starts_vault {
			text += &match recovery_code(folder) {
				Ok(Answer { text, .. }) => format!("\n{text}\n"),
				Err(_) => format!("\nTo be able to get your files back if you lose every device, run: syncette recovery-code {}\n", shell(folder)),
			};
		}
		let problems = Notes::read(folder).problems();
		let mut json = json!({ "path": folder, "state": state, "alreadyConnected": !is_new, "background": in_background, "problems": problems });
		if starts_vault {
			// Not the code itself, because what programs print is often kept, or sent on to an AI provider.
			json["recoveryCommand"] = format!("syncette recovery-code {}", shell(folder)).into();
		}
		Ok(Answer { text, json })
	}

	/// Starts a vault, or joins one, whichever the address or link is for. Returns whether it started one.
	fn join(&self, place: &Place, folder: &Path, address: Option<String>, name: &str) -> Result<bool> {
		let question = "Paste your server's address. If another computer is connected already,\nrun \"syncette add-device\" there, and paste the link that it shows. If you lost every device, paste your recovery code:";
		let missing = || Problem::from(Error::NotConnected(folder.to_owned()));
		let mut address = address.or_else(|| self.ask(question)).ok_or_else(missing)?;
		let mut key = var("SYNCETTE_KEY").ok();
		loop {
			let is_link = address.contains('#') || address.ends_with("/pair");
			let result = if is_link { pair(place, &address, name) } else { create(place, &address, key.as_deref(), name) };
			match result {
				Err(Error::NeedsKey) if self.is_person => {
					key = Some(rpassword::prompt_password("Your server's key: ").map_err(|error| Problem::new("needs_key", error.to_string()))?.trim().to_owned());
				}
				Err(Error::NeedsLink) if self.is_person => {
					let question = "This server already has your files. To connect this computer too,\nrun this on one that is already connected:\n\n  syncette add-device\n\nIf you lost every device, use your recovery code instead of a link.\n\nPaste it here:";
					address = self.ask(question).ok_or(Error::NeedsLink)?;
				}
				result => return Ok(result.map(|()| !is_link)?),
			}
		}
	}

	fn sync(&self, folder: &Path) -> Result<Answer> {
		match self.sync_once(folder) {
			Ok(problems) if problems.is_empty() => Ok(Answer { text: "Everything is in sync".into(), json: json!({ "path": folder, "state": "synced" }) }),
			Ok(problems) => Err(Problem::new("not_synced", format!("Some files are not in sync: {}", problems.into_keys().collect::<Vec<_>>().join(", ")))),
			Err(error @ Error::Busy(_)) => Err(Problem::from(error).next("It syncs in the background, so there is no need to do it by hand")),
			Err(error) => Err(error.into()),
		}
	}

	/// Returns the files that could not sync, with the reason.
	fn sync_once(&self, folder: &Path) -> std::result::Result<BTreeMap<String, String>, Error> {
		let is_quiet = self.json;
		let print = move |report: Report| if !is_quiet { println!("{}", plain(&report.to_string())) };
		let mut vault = Vault::open(&Place::new(folder), print)?;
		let in_sync = vault.sync()?;
		Notes::read(folder).finish(folder, in_sync, vault.problems().clone());
		Ok(vault.problems().clone())
	}

	fn say(&self, text: &str) {
		if !self.json {
			println!("{text}");
		}
	}
}

fn add_device(folder: &Path) -> Result<Answer> {
	let link = Connection::open(&Place::new(folder))?.invite()?;
	let code = QrCode::new(&link).map_err(|error| Problem::new("failed", error.to_string()))?.render::<Dense1x2>().build();
	let command = format!("syncette connect ~/my-folder '{link}'");
	let text = format!(
		"{code}\nThis connects one more device to the files in {}.\n\nOn a phone, scan this code, or paste this link into the app:\n\n  {link}\n\nOn another computer, run:\n\n  {command}\n\nThe link works once, within ten minutes. Anyone who has it can read your files, so do not share it.",
		short(folder)
	);
	Ok(Answer { text, json: json!({ "path": folder, "link": link, "command": command, "validForSeconds": 600 }) })
}

fn recovery_code(folder: &Path) -> Result<Answer> {
	let code = Connection::open(&Place::new(folder))?.recovery()?;
	let text = format!(
		"Save this recovery code in a password manager, or on paper:\n\n  {code}\n\nYour files are encrypted on the server. If you lose every device, only this code brings them back:\nrun \"syncette connect <folder>\", and paste it when that asks. Anyone who has it can read your files, at any time."
	);
	Ok(Answer { text, json: json!({ "recoveryCode": code }) })
}

fn disconnect_folder(folder: &Path) -> Result<Answer> {
	let place = Place::new(folder);
	let mut answer = Answer {
		text: format!("{} does not sync any more. Your files are still in it", short(folder)),
		json: json!({ "path": folder, "state": "not_connected" }),
	};
	let connection = match Connection::open(&place) {
		// The folder may be gone, or have been connected before.
		Err(Error::NotConnected(_)) if service::folders().iter().any(|other| other == folder) => {
			service::stop(folder)?;
			return Ok(answer);
		}
		connection => connection?,
	};
	let is_offline = match connection.devices() {
		Ok(_) | Err(Error::Removed) => false,
		Err(Error::Offline(_)) => true,
		Err(error) => return Err(error.into()),
	};
	service::stop(folder)?;
	Notes::forget(folder);
	disconnect(&place, is_offline)?;
	if is_offline {
		answer.text += "\nThe server cannot be reached, so this computer stays in the list of devices";
	}
	Ok(answer)
}

fn remove_device(name: &str, folder: &Path) -> Result<Answer> {
	let connection = Connection::open(&Place::new(folder))?;
	let devices = connection.devices()?;
	let is_meant = |device: &&Device| device.id == name || device.name.to_lowercase() == name.to_lowercase();
	let device = match devices.iter().filter(is_meant).collect::<Vec<_>>()[..] {
		[device] => device,
		[] => {
			let names: Vec<_> = devices.iter().map(|device| device.name.as_str()).collect();
			return Err(Problem::new("no_such_device", format!("There is no device called {name}")).next(format!("Your devices: {}", names.join(", "))));
		}
		ref several => {
			let ids: Vec<_> = several.iter().map(|device| device.id.as_str()).collect();
			return Err(Problem::new("which_device", format!("Several devices are called {name}")).next(format!("Use an ID instead: {}", ids.join(", "))));
		}
	};
	if device.id == connection.device() {
		return Err(Problem::new("this_device", "That is this computer").next(format!("Run \"syncette disconnect {}\" instead", shell(folder))));
	}
	connection.remove_device(&device.id)?;
	Ok(Answer {
		text: format!("Removed {}. It keeps the files that it already has", device.name),
		json: json!({ "removed": { "name": device.name, "id": device.id } }),
	})
}

fn show_status() -> Answer {
	let looks: Vec<_> = known_folders().iter().map(|folder| Look::at(folder)).collect();
	let mut text = looks.iter().map(Look::to_text).collect::<Vec<_>>().join("\n");
	if looks.is_empty() {
		text = "No folder is connected yet. To connect one, run:\n\n  syncette connect <folder> <your server's address, or a link from \"syncette add-device\" on another computer>\n".into();
	}
	Answer { text, json: json!({ "folders": looks.iter().map(Look::to_json).collect::<Vec<_>>() }) }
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

/// Whether a folder has a vault already, and the right one. A device that was removed can join again.
fn is_connected(folder: &Path, address: Option<&str>) -> Result<bool> {
	let connection = match Connection::open(&Place::new(folder)) {
		Err(Error::NotConnected(_)) => return Ok(false),
		connection => connection?,
	};
	if matches!(connection.devices(), Err(Error::Removed)) {
		// Without a link, there is nothing to join with.
		return if address.is_some() { Ok(false) } else { Err(Error::Removed.into()) };
	}
	if address.is_some_and(|address| !connection.leads_to(address)) {
		return Err(Error::AlreadyConnected(folder.to_owned()).into());
	}
	Ok(true)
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

/// Most people have one folder, so they should not have to name it.
fn find_folder(given: Option<PathBuf>) -> Result<PathBuf> {
	if let Some(folder) = given {
		return full(&folder);
	}
	if let Some(folder) = folder_here() {
		return Ok(folder);
	}
	match &service::folders()[..] {
		[folder] => Ok(folder.clone()),
		[] => Err(Problem::new("not_connected", "No folder on this computer is connected")
			.next("Run this on a computer that is connected. To connect a folder here, run \"syncette connect <folder> <address or link>\"")),
		several => {
			let names: Vec<_> = several.iter().map(|folder| shell(folder)).collect();
			Err(Problem::new("which_folder", "Several folders are connected").next(format!("Add one of these to the command: {}", names.join(", "))))
		}
	}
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
