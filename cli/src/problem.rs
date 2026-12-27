//! What to say when something goes wrong: what it is, and what to do next.

use clap::error::{ContextKind, ContextValue, ErrorKind};
use notetide_engine::Error;
use serde_json::{Value, json};

use crate::shell;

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
			let next = likely(typed).map_or_else(|| "Run \"notetide --help\" to see the commands".to_owned(), |command| format!("Did you mean \"notetide {command}\"?"));
			return Some(Self::new("unknown_command", format!("There is no command called {typed}")).next(next));
		}
		let first = error.to_string().lines().next().unwrap_or_default().trim_start_matches("error: ").trim_end_matches(':').to_owned();
		is_json.then(|| Self::new("usage", first).next("Run \"notetide --help\" to see how to use it"))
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

/// What people type when they have not read the help yet, and what earlier versions had.
fn likely(typed: &str) -> Option<&'static str> {
	Some(match typed {
		"add" | "create" | "folder" | "init" | "install" | "join" | "login" | "pair" | "resume" | "setup" | "start" | "up" => "connect <folder> <address or link>",
		"add-phone" | "device" | "invite" | "link" | "qr" => "add-device",
		"revoke" => "remove-device <name>",
		"down" | "leave" | "pause" | "remove" | "stop" | "uninstall" | "unlink" => "disconnect <folder>",
		"backup" | "key" | "recover" | "recovery" | "recovery-key" | "restore" => "recovery-code",
		"check" | "devices" | "info" | "list" | "log" | "ls" | "ps" => "status",
		_ => return None,
	})
}

impl From<Error> for Problem {
	fn from(error: Error) -> Self {
		let message = error.to_string();
		let (code, next) = match &error {
			Error::Offline(_) => ("offline", None),
			Error::Removed => ("removed", Some("Run \"notetide add-device\" on a computer that is connected, and \"notetide connect <folder> <link>\" here".into())),
			Error::NeedsKey => ("needs_key", Some("Put it in NOTETIDE_KEY, and run this again".into())),
			Error::NeedsLink => {
				("needs_link", Some("Run \"notetide add-device\" on a computer that is connected, and use the link that it shows instead of the address. If you lost every device, use your recovery code".into()))
			}
			Error::NotConnected(folder) => ("not_connected", Some(format!("Run \"notetide connect {} <address or link>\"", shell(folder)))),
			Error::AlreadyConnected(folder) => ("already_connected", Some(format!("To connect it to something else, run \"notetide disconnect {}\" first", shell(folder)))),
			Error::Busy(_) => ("busy", None),
			Error::Refused(_) => ("refused", None),
			Error::Local(_) => ("failed", None),
		};
		Self { code, message, next }
	}
}
