//! The `notetide` command.

mod problem;
mod service;
mod status;

use std::collections::BTreeMap;
use std::env::{args_os, current_dir, var, var_os};
use std::io::{IsTerminal, stderr, stdin};
use std::path::{Path, PathBuf, absolute};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use notetide_engine::{Connection, Device, Error, Look as Watching, Place, Report, Vault, create, disconnect, pair};
use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;
use serde_json::{Value, json};

use problem::{Problem, Result};
use status::{Look, Notes};

/// Says that starting again does not help. The background service then stays off.
const DO_NOT_RESTART: u8 = 3;

const HELP: &str = "\
Keeps a folder of notes the same on your devices, through your own server

Usage: notetide <command> [--json]

  connect <folder> <address or link>  Keep this folder in sync, from now on
  disconnect <folder>                 Stop syncing here. Your notes stay
  add-device                          Show a code for a phone, or a link for a computer
  remove-device <name>                Cut off a lost or old device
  status                              Is it working? Lists your folders and devices

Examples:
  First computer    notetide connect ~/notes https://notetide.example.workers.dev
  Another computer  Run \"notetide add-device\" on the first one, then here:
                    notetide connect ~/notes '<link>'

Edit the files in the folder as usual. They sync by themselves.

Options:
  --json         Print the result as JSON, for scripts and agents
  --yes          Do not ask before a step that is hard to undo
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

/// Keeps a folder of notes the same on your devices, through your own server
#[derive(Parser)]
#[command(version, override_help = HELP)]
struct Cli {
	#[command(subcommand)]
	command: Option<Command>,
	/// Print the result as JSON, for scripts and agents
	#[arg(long, global = true)]
	json: bool,
	/// Do not ask before a step that is hard to undo
	#[arg(long, global = true)]
	yes: bool,
}

#[derive(Subcommand)]
enum Command {
	/// Keep a folder in sync, from now on and after every login
	Connect {
		/// Your notes. Created if it does not exist
		folder: PathBuf,
		/// Your server's address on the first computer. On others, the link that "notetide add-device" shows on a connected one
		#[arg(value_name = "ADDRESS OR LINK")]
		address: Option<String>,
		/// What to call this device in the list of devices [default: the computer's name]
		#[arg(long)]
		name: Option<String>,
		/// Sync only once
		#[arg(long, hide = true)]
		no_background: bool,
	},
	/// Stop syncing a folder on this computer. Your notes stay in it
	Disconnect { folder: PathBuf },
	/// Show a code for a phone, or a link for a computer. It works once, within ten minutes
	AddDevice {
		/// Needed only if several folders are connected
		folder: Option<PathBuf>,
	},
	/// Cut off a lost or old device. It keeps the notes that it already has
	RemoveDevice {
		/// The name or ID that "notetide status" shows
		name: String,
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
	yes: bool,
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
			if is_json { println!("{json:#}") } else { println!("{}", text.trim_end()) }
			ExitCode::SUCCESS
		}
		Err(problem) => {
			// Programs find everything in one place, and the exit code tells them that it failed.
			if is_json { println!("{:#}", problem.to_json()) } else { eprintln!("{}", problem.to_text()) }
			ExitCode::from(problem.exit_code())
		}
	}
}

fn run(Cli { command, json, yes }: Cli) -> Result<Answer> {
	let asker = Asker { json, yes, is_person: !json && stdin().is_terminal() && stderr().is_terminal() };
	match command {
		None => asker.welcome(),
		// Either order is clear enough.
		Some(Command::Connect { folder, address: Some(other), name, no_background }) if folder.to_string_lossy().contains("://") => {
			asker.connect(&full(Path::new(&other))?, Some(folder.to_string_lossy().into()), name, !no_background)
		}
		Some(Command::Connect { folder, address, name, no_background }) => asker.connect(&full(&folder)?, address, name, !no_background),
		Some(Command::Disconnect { folder }) => asker.disconnect(&full(&folder)?),
		Some(Command::AddDevice { folder }) => add_device(&find_folder(folder)?),
		Some(Command::RemoveDevice { name, folder }) => asker.remove_device(&name, &find_folder(folder)?),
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

	/// Goes on only if a person agrees, or if `--yes` said so before.
	fn confirm(&self, warning: &str) -> Result<()> {
		if self.yes || self.ask(&format!("{warning}\nGo on? [y/N]")).is_some_and(|answer| matches!(answer.to_lowercase().as_str(), "y" | "yes")) {
			return Ok(());
		}
		let problem = Problem::new("needs_yes", if self.is_person { "Nothing was changed" } else { warning });
		Err(if self.is_person { problem } else { problem.next("To go on, run this again with --yes") })
	}

	/// What `notetide` does by itself: the first steps, or how it is going.
	fn welcome(&self) -> Result<Answer> {
		let mut answer = show_status();
		if known_folders().is_empty() {
			if !self.is_person {
				return Ok(answer);
			}
			eprintln!("Notetide keeps a folder of notes the same on your devices.\n");
			let folder = self.ask("Which folder has your notes? [~/notes]").unwrap_or_else(|| "~/notes".into());
			// A shell does this for arguments.
			let folder = folder.strip_prefix("~/").zip(var_os("HOME")).map_or_else(|| PathBuf::from(&folder), |(rest, home)| Path::new(&home).join(rest));
			return self.connect(&full(&folder)?, None, None, true);
		}
		answer.text += "\nTo add a phone or a computer, run: notetide add-device\nFor everything else: notetide --help\n";
		Ok(answer)
	}

	fn connect(&self, folder: &Path, address: Option<String>, name: Option<String>, in_background: bool) -> Result<Answer> {
		let place = Place::new(folder);
		let is_new = !is_connected(folder, address.as_deref())?;
		if is_new {
			self.join(&place, folder, address, &name.unwrap_or_else(computer))?;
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
			text += "\nTo add a phone or another computer, run: notetide add-device\n";
		}
		let problems = Notes::read(folder).problems();
		Ok(Answer { text, json: json!({ "path": folder, "state": state, "alreadyConnected": !is_new, "background": in_background, "problems": problems }) })
	}

	/// Starts a vault, or joins one, whichever the address or link is for.
	fn join(&self, place: &Place, folder: &Path, address: Option<String>, name: &str) -> Result<()> {
		let question = "Paste your server's address. If another computer is connected already,\nrun \"notetide add-device\" there, and paste the link that it shows:";
		let missing = || Problem::from(Error::NotConnected(folder.to_owned()));
		let mut address = address.or_else(|| self.ask(question)).ok_or_else(missing)?;
		let mut key = var("NOTETIDE_KEY").ok();
		loop {
			let result = if address.contains('#') || address.ends_with("/pair") { pair(place, &address, name) } else { create(place, &address, key.as_deref(), name) };
			match result {
				Err(Error::NeedsKey) if self.is_person => {
					key = Some(rpassword::prompt_password("Your server's key: ").map_err(|error| Problem::new("needs_key", error.to_string()))?.trim().to_owned());
				}
				Err(Error::NeedsLink) if self.is_person => {
					let question = "This server already has your notes. To connect this computer too,\nrun this on one that is already connected:\n\n  notetide add-device\n\nThen paste the link here:";
					address = self.ask(question).ok_or(Error::NeedsLink)?;
				}
				result => return Ok(result?),
			}
		}
	}

	fn disconnect(&self, folder: &Path) -> Result<Answer> {
		let place = Place::new(folder);
		let answer = Answer {
			text: format!("{} does not sync any more. Your notes are still in it", short(folder)),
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
		match connection.devices() {
			Ok(devices) if devices.len() == 1 => self.confirm(&format!(
				"This is the only device that is connected. The server keeps its copy of the notes, but nothing can reach that copy any more.\nThe notes in {} stay.",
				short(folder)
			))?,
			Ok(_) | Err(Error::Removed) => {}
			Err(Error::Offline(_)) if self.yes => {}
			Err(error @ Error::Offline(_)) => {
				return Err(Problem::from(error).next("Try again later. To disconnect anyway, add --yes. This computer then stays in the list of devices"));
			}
			Err(error) => return Err(error.into()),
		}
		service::stop(folder)?;
		Notes::forget(folder);
		disconnect(&place, self.yes)?;
		Ok(answer)
	}

	fn remove_device(&self, name: &str, folder: &Path) -> Result<Answer> {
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
			return Err(Problem::new("this_device", "That is this computer").next(format!("Run \"notetide disconnect {}\" instead", shell(folder))));
		}
		self.confirm(&format!("{} will not sync any more. It keeps the notes that it already has.", device.name))?;
		connection.remove_device(&device.id)?;
		Ok(Answer {
			text: format!("Removed {}. It keeps the notes that it already has", device.name),
			json: json!({ "removed": { "name": device.name, "id": device.id } }),
		})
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
		let print = move |report| if !is_quiet { println!("{report}") };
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
	let command = format!("notetide connect ~/notes '{link}'");
	let text = format!(
		"{code}\nOn a phone, scan this code, or paste this link into the app:\n\n  {link}\n\nOn another computer, run:\n\n  {command}\n\nThe link works once, within ten minutes. Anyone who has it can read your notes, so do not share it."
	);
	Ok(Answer { text, json: json!({ "link": link, "command": command, "validForSeconds": 600 }) })
}

fn show_status() -> Answer {
	let looks: Vec<_> = known_folders().iter().map(|folder| Look::at(folder)).collect();
	let mut text = looks.iter().map(Look::to_text).collect::<Vec<_>>().join("\n");
	if looks.is_empty() {
		text = "No folder is connected yet. To connect one, run:\n\n  notetide connect <folder> <your server's address, or a link from \"notetide add-device\" on another computer>\n".into();
	}
	Answer { text, json: json!({ "folders": looks.iter().map(Look::to_json).collect::<Vec<_>>() }) }
}

fn watch(folder: &Path) -> Result<Answer> {
	let mut notes = Notes::read(folder);
	let at = folder.to_owned();
	let mut vault = Vault::open(&Place::new(folder), move |report| {
		notes.hear(&at, &report);
		if !matches!(report, Report::Finished { .. }) {
			println!("{report}");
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
			.next("Run this on a computer that is connected. To connect a folder here, run \"notetide connect <folder> <address or link>\"")),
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
