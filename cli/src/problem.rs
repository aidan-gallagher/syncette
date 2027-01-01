//! What to say when something goes wrong: what it is, and what to do next.

use clap::error::{ContextKind, ContextValue, ErrorKind};
use syncette_engine::Error;
use serde_json::{Value, json};

use crate::shell;

const WHERE_FROM: &str = "For a new vault, run \"syncette create <folder>\" instead. For a vault that you have, run \"syncette invite <vault>\" on a computer that is connected";

pub type Result<T> = std::result::Result<T, Problem>;

#[derive(Debug)]
pub struct Problem {
	/// For programs. Unlike the message, it stays the same between versions.
	code: &'static str,
	message: String,
	next: Option<String>,
}

impl Problem {
	pub fn new(code: &'static str, message: impl Into<String>) -> Self {
		Self { code, message: message.into(), next: None }
	}

	/// Says what to do about it.
	pub fn next(self, next: impl Into<String>) -> Self {
		Self { next: Some(next.into()), ..self }
	}

	/// Explains a command that is not one of ours. Returns nothing if clap explains it better.
	pub fn from_usage(error: &clap::Error, is_json: bool) -> Option<Self> {
		if let (ErrorKind::InvalidSubcommand, Some(ContextValue::String(typed))) = (error.kind(), error.get(ContextKind::InvalidSubcommand)) {
			let next = likely(typed).map_or_else(|| "Run \"syncette --help\" to see the commands".to_owned(), |command| format!("Did you mean \"syncette {command}\"?"));
			return Some(Self::new("unknown_command", format!("There is no command called {typed}")).next(next));
		}
		let first = error.to_string().lines().next().unwrap_or_default().trim_start_matches("error: ").trim_end_matches(':').to_owned();
		is_json.then(|| Self::new("usage", first).next("Run \"syncette --help\" to see how to use it"))
	}

	/// systemd does not start the program again after a 3.
	pub fn exit_code(&self) -> u8 {
		match self.code {
			"unknown_command" | "usage" => 2,
			"removed" => crate::DO_NOT_RESTART,
			_ => 1,
		}
	}

	pub fn to_json(&self) -> Value {
		json!({ "error": self.code, "message": self.message, "next": self.next })
	}

	pub fn to_text(&self) -> String {
		self.next.as_ref().map_or_else(|| self.message.clone(), |next| format!("{}\n{next}", self.message))
	}
}

/// What people type when they have not read the help yet.
fn likely(typed: &str) -> Option<&'static str> {
	Some(match typed {
		"auth" | "log-in" | "server" | "signin" => "login <server>",
		"init" | "new" | "new-vault" | "setup" | "start" => "create <folder>",
		"folder" | "join" | "pair" | "resume" | "up" => "connect <folder> <invite>",
		"add" | "add-device" | "add-phone" | "device" | "link" | "qr" => "invite <vault>",
		"down" | "leave" | "pause" | "remove" | "remove-device" | "revoke" | "stop" | "unlink" => "disconnect <vault> <device>",
		"delete-vault" | "destroy" | "rm" => "delete <vault>",
		"check" | "devices" | "info" | "list" | "log" | "ls" | "ps" | "vaults" => "status",
		_ => return None,
	})
}

impl From<Error> for Problem {
	fn from(error: Error) -> Self {
		Self::from(&error)
	}
}

impl From<&Error> for Problem {
	fn from(error: &Error) -> Self {
		let message = error.to_string();
		let (code, next) = match error {
			Error::Offline(_) => ("offline", None),
			Error::Removed => ("removed", Some("Run \"syncette invite <vault>\" on a computer that is connected, and the command that it shows here".into())),
			Error::LoggedOut => ("logged_out", Some("Run \"syncette login <server>\", with your server's address".into())),
			Error::NotAnInvite => ("not_an_invite", Some(WHERE_FROM.into())),
			Error::NotConnected(folder) => ("not_connected", Some(format!("Run \"syncette connect {} <invite>\". {WHERE_FROM}", shell(folder)))),
			Error::AlreadyConnected(_) => ("already_connected", Some("To connect it to something else, run \"syncette disconnect <vault> <device>\" first. \"syncette status\" shows both names".into())),
			Error::Busy(_) => ("busy", None),
			Error::Refused(_) => ("refused", None),
			Error::Local(_) => ("failed", None),
		};
		Self { code, message, next }
	}
}
