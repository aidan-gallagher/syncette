//! The `notetide` command.

mod service;

use std::io::{IsTerminal, stdin};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use notetide_engine::{Connection, Error, Look, Place, Report, Vault, create, pair};
use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;

/// Says that starting again does not help. The background service then stays off.
const DO_NOT_RESTART: u8 = 3;

/// Keeps a folder of notes in sync, through your own Cloudflare server
#[derive(Parser)]
#[command(version)]
struct Cli {
	#[command(subcommand)]
	command: Command,
}

#[derive(Subcommand)]
enum Command {
	/// Start a new vault on your server, with this folder as its first device
	Create {
		folder: PathBuf,
		/// Your server's address, such as https://notetide.example.workers.dev
		server: String,
		#[command(flatten)]
		device: DeviceName,
	},
	/// Connect a folder to a vault that you already have
	Pair {
		folder: PathBuf,
		/// The link that "notetide invite" shows on another device
		link: String,
		#[command(flatten)]
		device: DeviceName,
	},
	/// Make a link that connects one more device
	Invite { folder: PathBuf },
	/// List the devices of a vault, or remove one
	Devices {
		folder: PathBuf,
		/// The ID of a device to remove
		#[arg(long, value_name = "ID")]
		remove: Option<String>,
	},
	/// Sync a folder once
	Sync { folder: PathBuf },
	/// Keep a folder in sync until you stop it
	Watch { folder: PathBuf },
	/// Keep a folder in sync in the background, from now on and after every login
	Install { folder: PathBuf },
	/// Undo "install". The folder stays connected
	Uninstall { folder: PathBuf },
}

#[derive(Args)]
struct DeviceName {
	/// What to call this device in the list of devices [default: the computer's name]
	#[arg(long)]
	name: Option<String>,
}

impl DeviceName {
	fn get(self) -> String {
		let computer = || std::fs::read_to_string("/etc/hostname").ok().map(|name| name.trim().to_owned());
		self.name.or_else(computer).filter(|name| !name.is_empty()).unwrap_or_else(|| "Laptop".into())
	}
}

fn main() -> ExitCode {
	match run(Cli::parse().command) {
		Ok(code) => code,
		Err(error) => {
			eprintln!("{error:#}");
			let is_final = matches!(error.downcast_ref(), Some(Error::Removed));
			if is_final { ExitCode::from(DO_NOT_RESTART) } else { ExitCode::FAILURE }
		}
	}
}

fn run(command: Command) -> Result<ExitCode> {
	match command {
		Command::Create { folder, server, device } => {
			let name = device.get();
			match create(&Place::new(&folder), &server, None, &name) {
				Err(Error::NeedsKey) => create(&Place::new(&folder), &server, Some(&ask_key()?), &name)?,
				result => result?,
			}
			println!("Connected {} to a new vault", folder.display());
			sync(&folder)
		}
		Command::Pair { folder, link, device } => {
			pair(&Place::new(&folder), &link, &device.get())?;
			println!("Connected {}", folder.display());
			sync(&folder)
		}
		Command::Invite { folder } => {
			let link = Connection::open(&Place::new(&folder))?.invite()?;
			println!("{}", QrCode::new(&link)?.render::<Dense1x2>().build());
			println!("On a phone, scan this code, or paste this link into the app:\n\n  {link}\n\nOn another computer, run:\n\n  notetide pair ~/notes '{link}'\n\nThe link works once, within ten minutes. Anyone who has it can read your notes, so do not share it.");
			Ok(ExitCode::SUCCESS)
		}
		Command::Devices { folder, remove } => {
			let connection = Connection::open(&Place::new(&folder))?;
			if let Some(id) = remove {
				if !connection.devices()?.iter().any(|device| device.id == id) {
					bail!("There is no device with that ID");
				}
				connection.remove_device(&id)?;
				println!("Removed. It keeps the files that it already has");
				return Ok(ExitCode::SUCCESS);
			}
			for device in connection.devices()? {
				let seen = if device.online { "online".into() } else { format!("last seen {}", ago(device.seen)) };
				println!("{}  {} ({seen})", device.id, device.name);
			}
			Ok(ExitCode::SUCCESS)
		}
		Command::Sync { folder } => sync(&folder),
		Command::Watch { folder } => {
			let print = |report| match report {
				Report::Finished(_) => {}
				report => println!("{report}"),
			};
			Vault::open(&Place::new(&folder), print)?.watch(Look::WhenTold)?;
			Ok(ExitCode::SUCCESS)
		}
		Command::Install { folder } => {
			Connection::open(&Place::new(&folder))?;
			service::install(&folder)?;
			println!("{} now stays in sync in the background", folder.display());
			Ok(ExitCode::SUCCESS)
		}
		Command::Uninstall { folder } => {
			service::uninstall(&folder)?;
			println!("{} does not sync in the background any more", folder.display());
			Ok(ExitCode::SUCCESS)
		}
	}
}

fn sync(folder: &Path) -> Result<ExitCode> {
	if Vault::open(&Place::new(folder), |report| println!("{report}"))?.sync()? {
		println!("Everything is in sync");
		return Ok(ExitCode::SUCCESS);
	}
	eprintln!("Some files are not in sync");
	Ok(ExitCode::FAILURE)
}

fn ask_key() -> Result<String> {
	let key = if stdin().is_terminal() {
		rpassword::prompt_password("Your server's key: ").context("Cannot read the key")?
	} else {
		eprintln!("This server needs its key. Reading it from standard input");
		let mut line = String::new();
		stdin().read_line(&mut line)?;
		line
	};
	Ok(key.trim().to_owned())
}

fn ago(time: u64) -> String {
	let seconds = SystemTime::now().duration_since(UNIX_EPOCH + Duration::from_millis(time)).unwrap_or_default().as_secs();
	let (count, unit) = match seconds {
		0..60 => return "just now".into(),
		60..3600 => (seconds / 60, "minute"),
		3600..86400 => (seconds / 3600, "hour"),
		_ => (seconds / 86400, "day"),
	};
	format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}
