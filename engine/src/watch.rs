//! Keeps a folder in sync for as long as the program runs.

use std::path::{Component, Path};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode};
use notify::{ErrorKind, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::live::{Event, listen};
use crate::report::Report;
use crate::rules::IGNORE_FILE;
use crate::server::Server;
use crate::sync::Syncer;
use crate::{Error, Result};

/// Programs often change a file, or several, in quick steps. Waits until it was quiet for this long.
const QUIET: Duration = Duration::from_millis(100);
/// But not longer than this in all.
const MAX_WAIT: Duration = Duration::from_secs(1);
/// While there is no live connection, asks the server this often.
const ASK_EVERY: Duration = Duration::from_secs(60);
/// Looks through the folder this often even if nothing seems to change, because the system can miss a change.
const LOOK_EVERY: Duration = Duration::from_secs(10 * 60);
const FIRST_RETRY: Duration = Duration::from_secs(2);
const LAST_RETRY: Duration = Duration::from_secs(60);

/// How to find out that something in the folder changed.
#[derive(Clone, Copy)]
pub enum Look {
	/// The system says so.
	WhenTold,
	/// By looking this often. For phones, where the system does not say it reliably.
	Every(Duration),
}

/// Runs until it is told to stop, or until something goes wrong that waiting does not solve.
pub fn watch(syncer: &mut Syncer, server: &Server, root: &Path, look: Look, sender: Sender<Event>, events: &Receiver<Event>) -> Result<()> {
	let (_watcher, look_every) = match look {
		Look::WhenTold => (Some(watch_folder(root, sender.clone())?), LOOK_EVERY),
		Look::Every(time) => (None, time),
	};
	let _listening = listen(server.clone(), sender);

	let mut is_connected = false;
	let mut was_told = false;
	let mut retry = FIRST_RETRY;
	// The first sync waits for the connection, so that no change falls between the two. Not for long, because some networks do not allow it.
	let mut next = Instant::now() + Duration::from_secs(5);
	let mut is_last = false;
	while !is_last {
		let mut has_news = false;
		let mut first = None;
		loop {
			let wait = first.map_or_else(|| next.saturating_duration_since(Instant::now()), |first: Instant| QUIET.min(MAX_WAIT.saturating_sub(first.elapsed())));
			match events.recv_timeout(wait) {
				Ok(Event::Folder | Event::Asked) => has_news = true,
				Ok(Event::Stop) => {
					is_last = true;
					break;
				}
				Ok(Event::Changed(file)) => {
					syncer.hear(file);
					has_news = true;
				}
				Ok(Event::Connected) => {
					is_connected = true;
					syncer.forget_remote();
					syncer.report(Report::Connected);
					has_news = true;
				}
				Ok(Event::Disconnected(why)) => {
					// Once is enough, however many times it is tried again.
					if is_connected || !was_told {
						syncer.report(Report::Disconnected(why));
						was_told = true;
					}
					is_connected = false;
					next = next.min(Instant::now() + ASK_EVERY);
				}
				Ok(Event::Removed) => return Err(Error::Removed),
				Ok(Event::Unwatched(why)) => return Err(Error::Local(why)),
				Err(RecvTimeoutError::Timeout) => break,
				Err(RecvTimeoutError::Disconnected) => return Err(Error::Local("Stopped watching".into())),
			}
			if has_news && first.is_none() {
				first = Some(Instant::now());
			}
		}
		if !is_connected {
			// Nobody says what changed there, so it has to be asked every time.
			syncer.forget_remote();
		}
		let (is_done, usual) = match syncer.sync() {
			Ok(is_done) => {
				syncer.report(Report::Finished { in_sync: is_done, problems: syncer.problems().clone() });
				(is_done, if is_connected { look_every } else { ASK_EVERY })
			}
			Err(Error::Offline(_)) if !is_last => {
				// What was sent may have arrived, so the server's list is out of date.
				syncer.forget_remote();
				(false, ASK_EVERY)
			}
			Err(error) => return Err(error),
		};
		if is_done {
			retry = FIRST_RETRY;
			next = Instant::now() + usual;
		} else {
			next = Instant::now() + retry.min(usual);
			retry = (retry * 2).min(LAST_RETRY);
		}
	}
	Ok(())
}

fn watch_folder(root: &Path, events: Sender<Event>) -> Result<RecommendedWatcher> {
	let folder = root.to_owned();
	let explain = |error: &notify::Error| match error.kind {
		ErrorKind::MaxFilesWatch => "This computer watches as many files as it allows. Raise the limit with: sudo sysctl fs.inotify.max_user_watches=524288".to_owned(),
		_ => format!("Cannot watch the folder: {error}"),
	};
	let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
		let news = match event {
			// The folder itself is gone or was moved.
			Ok(event) if matches!(event.kind, EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_))) && event.paths.contains(&folder) => {
				Event::Unwatched(format!("{} is gone", folder.display()))
			}
			Ok(event) if is_reading(event.kind) || !(event.need_rescan() || event.paths.iter().any(|path| can_matter(&folder, path))) => return,
			Ok(_) => Event::Folder,
			Err(error) if matches!(error.kind, ErrorKind::MaxFilesWatch) => Event::Unwatched(explain(&error)),
			// Something could have been missed.
			Err(_) => Event::Folder,
		};
		// Fails only once nobody listens any more.
		let _ = events.send(news);
	})
	.map_err(|error| Error::Local(explain(&error)))?;
	watcher.watch(root, RecursiveMode::Recursive).map_err(|error| Error::Local(explain(&error)))?;
	Ok(watcher)
}

fn is_reading(kind: EventKind) -> bool {
	matches!(kind, EventKind::Access(access) if access != AccessKind::Close(AccessMode::Write))
}

/// Hidden files do not sync. Our own are among them, and they change at every sync.
fn can_matter(root: &Path, path: &Path) -> bool {
	let Ok(path) = path.strip_prefix(root) else { return false };
	path == Path::new(IGNORE_FILE) || !path.components().any(|part| matches!(part, Component::Normal(name) if name.as_encoded_bytes().starts_with(b".")))
}
