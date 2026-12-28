//! Listens for changes from other devices.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, sleep};
use std::time::{Duration, Instant, SystemTime};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use rustls_platform_verifier::BuilderVerifierExt;
use serde::Deserialize;
use tungstenite::client::IntoClientRequest;
use tungstenite::{HandshakeError, Message, WebSocket};
use url::Url;

use crate::server::{FileInfo, SealedFile, Server, crypto};
use crate::{Error, Result};

/// The code that the server closes the connection with when this device is removed.
const REMOVED: u16 = 4001;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(20);
/// Without an answer for this long, the connection is dead. Nothing else would tell.
const MAX_SILENCE: Duration = Duration::from_secs(30);
/// How often to check the clock while nothing arrives.
const TICK: Duration = Duration::from_secs(5);
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);

pub enum Event {
	/// Something in the folder changed.
	Folder,
	/// The folder cannot be watched any more.
	Unwatched(String),
	Connected,
	Disconnected(String),
	Changed(FileInfo),
	Removed,
	/// Somebody wants a sync right now.
	Asked,
	/// Somebody wants to stop after one more sync.
	Stop,
}

#[derive(Deserialize)]
struct Heard {
	#[serde(rename = "type")]
	kind: String,
	file: Option<SealedFile>,
}

/// Stops listening when it is dropped.
#[derive(Clone, Default)]
struct Line {
	is_over: Arc<AtomicBool>,
	tcp: Arc<Mutex<Option<TcpStream>>>,
}

pub struct Listening(Line);

impl Drop for Listening {
	fn drop(&mut self) {
		self.0.is_over.store(true, Ordering::Relaxed);
		if let Some(tcp) = self.0.tcp.lock().expect("no panics").take() {
			// Ends the wait for the next message.
			let _ = tcp.shutdown(Shutdown::Both);
		}
	}
}

/// Stays connected until the result is dropped.
pub fn listen(server: Server, events: Sender<Event>) -> Listening {
	let line = Line::default();
	let listening = Listening(line.clone());
	thread::spawn(move || {
		let mut retry = FIRST_RETRY;
		loop {
			let started = Instant::now();
			let error = match connect(&server) {
				Ok(mut socket) => {
					*line.tcp.lock().expect("no panics") = socket.tcp.try_clone().ok();
					if line.is_over.load(Ordering::Relaxed) || events.send(Event::Connected).is_err() {
						return;
					}
					hear(&mut socket, &server, &events)
				}
				Err(error) => error,
			};
			let event = if matches!(error, Error::Removed) { Event::Removed } else { Event::Disconnected(error.to_string()) };
			let is_over = matches!(event, Event::Removed);
			if line.is_over.load(Ordering::Relaxed) || events.send(event).is_err() || is_over {
				return;
			}
			// A connection that lasted was fine, so the next one is probably fine too.
			retry = if started.elapsed() > LAST_RETRY { FIRST_RETRY } else { retry };
			sleep_or_wake(retry);
			retry = (retry * 2).min(LAST_RETRY);
		}
	});
	listening
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

struct Socket {
	messages: WebSocket<Box<dyn Stream>>,
	/// The same connection, to set how long to wait for it.
	tcp: TcpStream,
}

/// Trusts what the computer trusts, as requests over HTTP do.
fn tls() -> Result<ClientConfig> {
	let failed = |error: rustls::Error| Error::Local(format!("Cannot make secure connections: {error}"));
	let config = ClientConfig::builder_with_provider(crypto()).with_safe_default_protocol_versions().map_err(failed)?;
	Ok(config.with_platform_verifier().map_err(failed)?.with_no_client_auth())
}

fn connect(server: &Server) -> Result<Socket> {
	let offline = |error: &dyn ToString| Error::Offline(error.to_string());
	let address = server.live_address();
	let url = Url::parse(&address).map_err(|error| offline(&error))?;
	let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']).to_owned();
	let port = url.port().unwrap_or(if url.scheme() == "wss" { 443 } else { 80 });

	let mut last = Error::Offline("It has no address".into());
	for address in (host.as_str(), port).to_socket_addrs().map_err(|error| offline(&error))? {
		let stream = match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
			Ok(stream) => stream,
			Err(error) => {
				last = offline(&error);
				continue;
			}
		};
		let set_up = stream.set_nodelay(true).and_then(|()| stream.set_read_timeout(Some(CONNECT_TIMEOUT))).and_then(|()| stream.set_write_timeout(Some(CONNECT_TIMEOUT)));
		set_up.map_err(|error| offline(&error))?;
		let mut request = url.as_str().into_client_request().map_err(|error| offline(&error))?;
		let authorization = server.authorization().parse().map_err(|_| Error::Local("This folder's token is damaged".into()))?;
		request.headers_mut().insert("Authorization", authorization);
		let tcp = stream.try_clone().map_err(|error| offline(&error))?;
		let stream: Box<dyn Stream> = if url.scheme() == "wss" {
			let name = ServerName::try_from(host).map_err(|error| offline(&error))?;
			let connection = ClientConnection::new(Arc::new(tls()?), name).map_err(|error| offline(&error))?;
			Box::new(StreamOwned::new(connection, stream))
		} else {
			Box::new(stream)
		};
		return match tungstenite::client(request, stream) {
			Ok((messages, _)) => Ok(Socket { messages, tcp }),
			Err(HandshakeError::Failure(tungstenite::Error::Http(response))) if response.status() == 401 => Err(Error::Removed),
			Err(HandshakeError::Failure(error)) => Err(offline(&error)),
			Err(HandshakeError::Interrupted(_)) => Err(Error::Offline("It took too long to answer".into())),
		};
	}
	Err(last)
}

/// Passes on what the server says, until the connection ends. Returns why it did.
fn hear(socket: &mut Socket, server: &Server, events: &Sender<Event>) -> Error {
	let offline = |error: &dyn ToString| Error::Offline(error.to_string());
	if let Err(error) = socket.tcp.set_read_timeout(Some(TICK)) {
		return offline(&error);
	}
	let (mut heard, mut pinged) = (Instant::now(), Instant::now());
	let mut clock = Clock::new();
	loop {
		match socket.messages.read() {
			Ok(Message::Text(text)) => {
				heard = Instant::now();
				if let Ok(Heard { kind, file: Some(file) }) = serde_json::from_str(&text)
					&& kind == "file"
				{
					// If something is wrong with it, the next sync asks for the whole list, and says what it is.
					let file = match server.readable(file) {
						Ok(file) => file,
						Err(error) => return offline(&error),
					};
					if events.send(Event::Changed(file)).is_err() {
						return Error::Offline("Stopped".into());
					}
				}
			}
			Ok(Message::Close(Some(frame))) if u16::from(frame.code) == REMOVED => return Error::Removed,
			Ok(_) => heard = Instant::now(),
			Err(tungstenite::Error::Io(error)) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
			Err(error) => return offline(&error),
		}
		if clock.has_slept() {
			return Error::Offline("This computer was asleep".into());
		}
		if heard.elapsed() > MAX_SILENCE {
			return Error::Offline("It stopped answering".into());
		}
		if pinged.elapsed() >= PING_EVERY {
			pinged = Instant::now();
			if let Err(error) = socket.messages.send(Message::text("ping")) {
				return offline(&error);
			}
		}
	}
}

/// Waits, but not longer once the computer wakes up from sleep.
fn sleep_or_wake(time: Duration) {
	let end = Instant::now() + time;
	let mut clock = Clock::new();
	while let Some(left) = end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
		sleep(left.min(TICK));
		if clock.has_slept() {
			return;
		}
	}
}

/// Notices when the computer was asleep. `Instant` stands still during that time, and `SystemTime` does not.
struct Clock {
	steady: Instant,
	wall: SystemTime,
}

impl Clock {
	fn new() -> Self {
		Self { steady: Instant::now(), wall: SystemTime::now() }
	}

	fn has_slept(&mut self) -> bool {
		let now = Self::new();
		let passed = now.wall.duration_since(self.wall).unwrap_or_default();
		let is_ahead = passed > now.steady.duration_since(self.steady) + TICK;
		*self = now;
		is_ahead
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// The other tests use a local server, which has no TLS.
	#[test]
	fn can_make_secure_connections() {
		tls().unwrap();
	}
}
