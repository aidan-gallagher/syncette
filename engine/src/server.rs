//! Talks to the server over HTTP. `src/protocol.ts` describes the requests.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rustls::crypto::{CryptoProvider, aws_lc_rs};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, AsSendBody, Body, http};
use url::Url;

use crate::rules::MAX_FILE_BYTES;
use crate::{Error, Result};

const API: &str = "/v2/vaults";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Applies to each step of a request, because a large file can take long as a whole.
const STEP_TIMEOUT: Duration = Duration::from_secs(30);
/// Starting a connection takes longer than a small file, so each transfer keeps its own.
pub const TRANSFERS_AT_ONCE: usize = 32;
const MAX_LIST_BYTES: u64 = 500_000_000;

/// One file in a vault, as the server knows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
	pub id: String,
	pub path: String,
	/// Goes up by one at every change.
	pub version: u64,
	/// The SHA-256 of its content, or nothing if the file was deleted.
	pub hash: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetReply {
	pub saved: bool,
	pub file: Option<FileInfo>,
	#[serde(default)]
	pub needs_content: bool,
	pub taken: Option<FileInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Device {
	pub id: String,
	pub name: String,
	/// Milliseconds since 1970.
	pub seen: u64,
	pub online: bool,
}

/// What a device needs to reach its vault.
#[derive(Clone, Deserialize)]
pub struct Access {
	#[serde(default)]
	pub server: String,
	pub vault: String,
	pub token: String,
}

/// Checks a server's address, and leaves out everything after the host.
pub fn origin(address: &str) -> Result<String> {
	let with_scheme = if address.contains("://") { address.to_owned() } else { format!("https://{address}") };
	let url = Url::parse(&with_scheme).map_err(|_| Error::Local(format!("This is not a server address: {address}")))?;
	let is_local = matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
	if url.scheme() != "https" && !(url.scheme() == "http" && is_local) {
		return Err(Error::Local("The server's address has to start with https://".into()));
	}
	Ok(url.origin().ascii_serialization())
}

/// Starts a new vault on a server, with this device as its first.
pub fn create(server: &str, key: Option<&str>, device: &str) -> Result<Access> {
	match connect(server, "", &json!({ "code": key, "device": device })) {
		Err(Error::Refused(_)) if key.is_none() => Err(Error::NeedsKey),
		access => access,
	}
}

/// Adds this device to a vault, with the code from a pairing link.
pub fn join(server: &str, vault: &str, code: &str, device: &str) -> Result<Access> {
	connect(server, &format!("/{vault}/join"), &json!({ "code": code, "device": device }))
}

fn connect(server: &str, path: &str, body: &Value) -> Result<Access> {
	let response = agent().post(format!("{server}{API}{path}")).send_json(body).map_err(offline)?;
	let status = response.status().as_u16();
	let is_conflict = status == 409;
	let mut access: Access = read_json(response, |error| if is_conflict { Error::Local(error) } else { Error::Refused(error) })?;
	access.server = server.into();
	Ok(access)
}

#[derive(Clone)]
pub struct Server {
	agent: Agent,
	access: Access,
}

impl Server {
	pub fn new(access: Access) -> Self {
		Self { agent: agent(), access }
	}

	pub fn access(&self) -> &Access {
		&self.access
	}

	/// The address to listen at for changes from other devices.
	pub fn live_address(&self) -> String {
		format!("ws{}/live", self.address().trim_start_matches("http"))
	}

	pub fn authorization(&self) -> String {
		format!("Bearer {}", self.access.token)
	}

	pub fn list(&self) -> Result<Vec<FileInfo>> {
		self.call("list", &Value::Null)
	}

	pub fn set(&self, change: &FileInfo) -> Result<SetReply> {
		self.call("set", &json!(change))
	}

	/// The versions of a file that the server still has, newest first.
	pub fn versions(&self, id: &str) -> Result<Vec<FileInfo>> {
		self.call("versions", &json!(id))
	}

	pub fn invite(&self) -> Result<String> {
		self.call("invite", &Value::Null)
	}

	pub fn devices(&self) -> Result<Vec<Device>> {
		self.call("devices", &Value::Null)
	}

	pub fn remove_device(&self, id: &str) -> Result<()> {
		self.call::<Option<()>>("removeDevice", &json!(id)).map(|_| ())
	}

	fn call<T: DeserializeOwned>(&self, kind: &str, request: &Value) -> Result<T> {
		#[derive(Deserialize)]
		struct Reply<T> {
			result: T,
		}
		let response = self
			.agent
			.post(format!("{}/call", self.address()))
			.header("Authorization", self.authorization())
			.send_json(json!({ "type": kind, "request": request }))
			.map_err(offline)?;
		let is_removed = response.status() == 401;
		read_json::<Reply<T>>(response, |error| if is_removed { Error::Removed } else { Error::Refused(error) }).map(|reply| reply.result)
	}

	/// The server refuses content that does not match the hash.
	pub fn upload(&self, hash: &str, content: impl AsSendBody) -> Result<()> {
		let response = self
			.agent
			.put(self.content_address(hash))
			.header("Authorization", self.authorization())
			.header("Content-Type", "application/octet-stream")
			.send(content)
			.map_err(offline)?;
		let is_removed = response.status() == 401;
		read_json::<Value>(response, |error| if is_removed { Error::Removed } else { Error::Refused(error) }).map(|_| ())
	}

	pub fn upload_file(&self, hash: &str, path: &Path) -> Result<()> {
		let file = File::open(path).map_err(|error| Error::at(path, &error))?;
		self.upload(hash, &file)
	}

	/// Writes content to a file, and makes sure that it is complete.
	pub fn download(&self, hash: &str, path: &Path) -> Result<()> {
		let mut body = self.content(hash)?.into_with_config().limit(MAX_FILE_BYTES + 1).reader();
		let mut file = File::create(path).map_err(|error| Error::at(path, &error))?;
		let mut hasher = Sha256::new();
		let mut buffer = vec![0; 64 * 1024];
		loop {
			let length = body.read(&mut buffer).map_err(|error| Error::Offline(error.to_string()))?;
			if length == 0 {
				break;
			}
			hasher.update(&buffer[..length]);
			file.write_all(&buffer[..length]).map_err(|error| Error::at(path, &error))?;
		}
		check_hash(hash, hasher)?;
		// Otherwise a power cut could leave an empty file, which would look like an edit.
		file.sync_all().map_err(|error| Error::at(path, &error))
	}

	pub fn download_bytes(&self, hash: &str) -> Result<Vec<u8>> {
		let bytes = self.content(hash)?.with_config().limit(MAX_FILE_BYTES + 1).read_to_vec().map_err(offline)?;
		check_hash(hash, Sha256::new_with_prefix(&bytes))?;
		Ok(bytes)
	}

	fn content(&self, hash: &str) -> Result<Body> {
		let response = self.agent.get(self.content_address(hash)).header("Authorization", self.authorization()).call().map_err(offline)?;
		if response.status() == 200 {
			return Ok(response.into_body());
		}
		let is_removed = response.status() == 401;
		Err(read_json::<Value>(response, |error| if is_removed { Error::Removed } else { Error::Refused(error) })
			.err()
			.unwrap_or_else(|| Error::Offline("It did not send the file".into())))
	}

	fn address(&self) -> String {
		format!("{}{API}/{}", self.access.server, self.access.vault)
	}

	fn content_address(&self, hash: &str) -> String {
		format!("{}/files/{hash}", self.address())
	}
}

/// Unlike others, this one can check the certificates of some company networks that look into secure connections.
pub fn crypto() -> Arc<CryptoProvider> {
	Arc::new(aws_lc_rs::default_provider())
}

fn agent() -> Agent {
	Agent::config_builder()
		.http_status_as_error(false)
		.max_redirects(0)
		// The computer's own list of trusted certificates, which a company can add to.
		.tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).unversioned_rustls_crypto_provider(crypto()).build())
		.timeout_resolve(Some(CONNECT_TIMEOUT))
		.timeout_connect(Some(CONNECT_TIMEOUT))
		.timeout_recv_response(Some(STEP_TIMEOUT))
		.timeout_per_read(Some(STEP_TIMEOUT))
		.timeout_per_write(Some(STEP_TIMEOUT))
		.max_idle_connections(TRANSFERS_AT_ONCE)
		.max_idle_connections_per_host(TRANSFERS_AT_ONCE)
		.user_agent("notetide")
		.build()
		.new_agent()
}

/// Reads an answer. Anything but JSON comes from something between here and the server, or from a server that is failing.
fn read_json<T: DeserializeOwned>(mut response: http::Response<Body>, refused: impl Fn(String) -> Error) -> Result<T> {
	#[derive(Deserialize)]
	struct Refusal {
		error: String,
	}
	let status = response.status();
	if status.is_server_error() && status != 503 || status == 429 {
		return Err(Error::Offline(format!("It answered {status}")));
	}
	let text = response.body_mut().with_config().limit(MAX_LIST_BYTES).read_to_string().map_err(offline)?;
	if let Ok(Refusal { error }) = serde_json::from_str(&text) {
		return Err(refused(error));
	}
	serde_json::from_str(&text).map_err(|_| Error::Offline(format!("It answered {status}, but not in the way a Notetide server does")))
}

fn offline(error: ureq::Error) -> Error {
	Error::Offline(match error {
		ureq::Error::Io(error) => error.to_string(),
		error => error.to_string(),
	})
}

fn check_hash(expected: &str, hasher: Sha256) -> Result<()> {
	if hex(hasher) == expected { Ok(()) } else { Err(Error::Offline("A file did not arrive in one piece".into())) }
}

pub fn hash_of(bytes: &[u8]) -> String {
	hex(Sha256::new_with_prefix(bytes))
}

pub fn hash_reader(mut reader: impl Read) -> io::Result<String> {
	let mut hasher = Sha256::new();
	let mut buffer = vec![0; 64 * 1024];
	loop {
		match reader.read(&mut buffer)? {
			0 => return Ok(hex(hasher)),
			length => hasher.update(&buffer[..length]),
		}
	}
}

fn hex(hasher: Sha256) -> String {
	hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn accepts_only_safe_addresses() {
		assert_eq!(origin("notes.example.com/").unwrap(), "https://notes.example.com");
		assert_eq!(origin("https://notes.example.com/pair#x").unwrap(), "https://notes.example.com");
		assert_eq!(origin("http://localhost:8787").unwrap(), "http://localhost:8787");
		assert!(origin("http://notes.example.com").is_err());
		assert!(origin("ftp://localhost").is_err());
	}

	#[test]
	fn hashes_like_the_server() {
		let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
		assert_eq!(hash_of(b"abc"), expected);
		assert_eq!(hash_reader(&b"abc"[..]).unwrap(), expected);
	}
}
