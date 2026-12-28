//! Talks to the server over HTTP. `src/protocol.ts` describes the requests.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rustls::crypto::{CryptoProvider, aws_lc_rs};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, AsSendBody, Body, http};
use url::Url;

use crate::crypt::Crypt;
use crate::report::plain;
use crate::rules::MAX_FILE_BYTES;
use crate::{Error, Result};

const API: &str = "/v4/vaults";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Applies to each step of a request, because a large file can take long as a whole.
const STEP_TIMEOUT: Duration = Duration::from_secs(30);
/// Starting a connection takes longer than a small file, so each transfer keeps its own.
pub const TRANSFERS_AT_ONCE: usize = 32;
const MAX_LIST_BYTES: u64 = 500_000_000;
/// For every other answer. The longest has the versions of one file.
const MAX_ANSWER_BYTES: u64 = 10_000_000;
/// Content is a little larger when it is encrypted.
const MAX_SEALED_BYTES: u64 = MAX_FILE_BYTES + 100_000;

/// One file in a vault.
#[derive(Debug, Clone, PartialEq)]
pub struct FileInfo {
	pub id: String,
	pub path: String,
	/// Goes up by one at every change.
	pub version: u64,
	/// Stands for its content (see `Crypt::hash`), or nothing if the file was deleted.
	pub hash: Option<String>,
}

/// A file as the server knows it.
#[derive(Serialize, Deserialize)]
pub struct SealedFile {
	id: String,
	/// Encrypted.
	path: String,
	version: u64,
	hash: Option<String>,
	/// See `Crypt::prove`.
	proof: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetReply<File = FileInfo> {
	pub saved: bool,
	pub file: Option<File>,
	#[serde(default)]
	pub needs_content: bool,
	pub taken: Option<File>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Device {
	pub id: String,
	pub name: String,
	/// Milliseconds since 1970.
	pub seen: u64,
	pub online: bool,
}

/// What a device needs to reach its vault, and to read what is in it.
#[derive(Clone)]
pub struct Access {
	pub server: String,
	pub vault: String,
	pub token: String,
	pub crypt: Crypt,
}

/// What the server says to a new device.
#[derive(Deserialize)]
struct Welcome {
	vault: String,
	token: String,
	/// The vault's key, for the secret in the pairing link.
	#[serde(default)]
	locked: Option<String>,
}

/// How a new device gets the vault's key.
pub enum KeySource {
	/// With the secret from a pairing link.
	Secret(String),
	/// From a recovery link, which has the key itself.
	Key(Crypt),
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
		welcome => welcome.map(|Welcome { vault, token, .. }| Access { server: server.into(), vault, token, crypt: Crypt::random() }),
	}
}

/// Adds this device to a vault, with the code from a pairing link or a recovery link.
pub fn join(server: &str, vault: &str, code: &str, key: KeySource, device: &str) -> Result<Access> {
	let Welcome { token, locked, .. } = connect(server, &format!("/{vault}/join"), &json!({ "code": code, "device": device }))?;
	let crypt = match key {
		KeySource::Key(crypt) => crypt,
		KeySource::Secret(secret) => locked
			.and_then(|locked| Crypt::unlock(vault, &secret, &locked))
			.ok_or_else(|| Error::Refused("This pairing link does not fit the vault's key. Make a new one on a device that is connected".into()))?,
	};
	Ok(Access { server: server.into(), vault: vault.into(), token, crypt })
}

fn connect(server: &str, path: &str, body: &Value) -> Result<Welcome> {
	let response = agent().post(format!("{server}{API}{path}")).send_json(body).map_err(offline)?;
	let status = response.status().as_u16();
	let is_conflict = status == 409;
	read_json(response, MAX_ANSWER_BYTES, |error| if is_conflict { Error::NeedsLink } else { Error::Refused(error) })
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

	pub fn crypt(&self) -> &Crypt {
		&self.access.crypt
	}

	/// Decrypts what the server says about a file, and makes sure that a device said it first.
	pub fn readable(&self, SealedFile { id, path, version, hash, proof }: SealedFile) -> Result<FileInfo> {
		if !self.crypt().is_proven(&id, version, &path, hash.as_deref(), &proof) {
			// Leaving out just this file would look as if it had been deleted.
			return Err(Error::Local("The server's list of files is not what your devices sent. It is damaged, or somebody changed it".into()));
		}
		Ok(FileInfo { path: self.crypt().open_path(&path)?, id, version, hash })
	}

	/// The address to listen at for changes from other devices.
	pub fn live_address(&self) -> String {
		format!("ws{}/live", self.address().trim_start_matches("http"))
	}

	pub fn authorization(&self) -> String {
		format!("Bearer {}", self.access.token)
	}

	pub fn list(&self) -> Result<Vec<FileInfo>> {
		self.call::<Vec<SealedFile>>("list", &Value::Null)?.into_iter().map(|file| self.readable(file)).collect()
	}

	pub fn set(&self, change: &FileInfo) -> Result<SetReply> {
		let FileInfo { id, path, version, hash } = change.clone();
		let path = self.crypt().seal_path(&path);
		// The server saves it as the next version.
		let proof = self.crypt().prove(&id, version + 1, &path, hash.as_deref());
		let SetReply { saved, file, needs_content, taken } = self.call("set", &json!(SealedFile { id, path, version, hash, proof }))?;
		let readable = |file: Option<SealedFile>| file.map(|file| self.readable(file)).transpose();
		let (file, taken) = (readable(file)?, readable(taken)?);
		let is_this = |file: &FileInfo| file.id == change.id && file.hash == change.hash && file.version >= change.version;
		if saved && !file.as_ref().map_or(change.hash.is_none(), is_this) {
			return Err(Error::Refused("the server's answer does not fit what was sent".into()));
		}
		Ok(SetReply { saved, file, needs_content, taken })
	}

	/// The versions of a file that the server still has, newest first.
	pub fn versions(&self, id: &str) -> Result<Vec<FileInfo>> {
		let versions = self.call::<Vec<SealedFile>>("versions", &json!(id))?;
		versions.into_iter().filter(|file| file.id == id).map(|file| self.readable(file)).collect()
	}

	/// Makes a code for one more device, and the secret with which it can read the vault's key.
	pub fn invite(&self) -> Result<(String, String)> {
		let (secret, locked) = self.crypt().lock(&self.access.vault);
		Ok((self.call("invite", &json!(locked))?, secret))
	}

	/// A code that lets a device join at any time, for when no other device is left.
	pub fn recovery(&self) -> Result<String> {
		self.call("recovery", &Value::Null)
	}

	pub fn devices(&self) -> Result<Vec<Device>> {
		let devices: Vec<Device> = self.call("devices", &Value::Null)?;
		Ok(devices.into_iter().map(|device| Device { name: plain(&device.name), ..device }).collect())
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
		let limit = if kind == "list" { MAX_LIST_BYTES } else { MAX_ANSWER_BYTES };
		read_answer::<Reply<T>>(response, limit).map(|reply| reply.result)
	}

	pub fn upload(&self, hash: &str, content: &[u8]) -> Result<()> {
		let mut sealed = Vec::with_capacity(content.len() + 1024);
		let checksum = self.crypt().seal(hash, content, &mut sealed)?;
		self.send(hash, &checksum, &sealed)
	}

	/// Encrypts to `temporary` first. If the file changes meanwhile, nothing is sent.
	pub fn upload_file(&self, hash: &str, path: &Path, temporary: &Path) -> Result<()> {
		let file = File::open(path).map_err(|error| Error::at(path, &error))?;
		let sealed = File::create(temporary).map_err(|error| Error::at(temporary, &error))?;
		let checksum = self.crypt().seal(hash, file, sealed)?;
		self.send(hash, &checksum, &File::open(temporary).map_err(|error| Error::at(temporary, &error))?)
	}

	/// The server refuses content that does not match the checksum.
	fn send(&self, hash: &str, checksum: &str, sealed: impl AsSendBody) -> Result<()> {
		let response = self
			.agent
			.put(self.content_address(hash))
			.header("Authorization", self.authorization())
			.header("Content-Type", "application/octet-stream")
			.header("Checksum", checksum)
			.send(sealed)
			.map_err(offline)?;
		read_answer::<Value>(response, MAX_ANSWER_BYTES).map(|_| ())
	}

	/// Decrypts content to a file, and makes sure that it is complete.
	pub fn download(&self, hash: &str, path: &Path) -> Result<()> {
		let sealed = self.content(hash)?.into_with_config().limit(MAX_SEALED_BYTES).reader();
		let file = File::create(path).map_err(|error| Error::at(path, &error))?;
		self.crypt().open(hash, sealed, &file)?;
		// Otherwise a power cut could leave an empty file, which would look like an edit.
		file.sync_all().map_err(|error| Error::at(path, &error))
	}

	pub fn download_bytes(&self, hash: &str) -> Result<Vec<u8>> {
		let mut bytes = Vec::new();
		self.crypt().open(hash, self.content(hash)?.into_with_config().limit(MAX_SEALED_BYTES).reader(), &mut bytes)?;
		Ok(bytes)
	}

	fn content(&self, hash: &str) -> Result<Body> {
		let response = self.agent.get(self.content_address(hash)).header("Authorization", self.authorization()).call().map_err(offline)?;
		if response.status() == 200 {
			return Ok(response.into_body());
		}
		Err(read_answer::<Value>(response, MAX_ANSWER_BYTES).err().unwrap_or_else(|| Error::Offline("It did not send the file".into())))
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
		.user_agent("syncette")
		.build()
		.new_agent()
}

/// Reads an answer to a device that was connected.
fn read_answer<T: DeserializeOwned>(response: http::Response<Body>, limit: u64) -> Result<T> {
	let is_removed = response.status() == 401;
	read_json(response, limit, |error| if is_removed { Error::Removed } else { Error::Refused(error) })
}

/// Reads an answer. Anything but JSON comes from something between here and the server, or from a server that is failing.
fn read_json<T: DeserializeOwned>(mut response: http::Response<Body>, limit: u64, refused: impl Fn(String) -> Error) -> Result<T> {
	#[derive(Deserialize)]
	struct Refusal {
		error: String,
	}
	let status = response.status();
	if status.is_server_error() && status != 503 || status == 429 {
		return Err(Error::Offline(format!("It answered {status}")));
	}
	let text = response.body_mut().with_config().limit(limit).read_to_string().map_err(offline)?;
	if let Ok(Refusal { error }) = serde_json::from_str(&text) {
		return Err(refused(plain(&error)));
	}
	if status == 404 {
		return Err(Error::Offline("It has no Syncette server of this version. If it is yours, update it with \"npm run deploy\"".into()));
	}
	serde_json::from_str(&text).map_err(|_| Error::Offline(format!("It answered {status}, but not in the way a Syncette server does")))
}

fn offline(error: ureq::Error) -> Error {
	Error::Offline(match error {
		ureq::Error::Io(error) => error.to_string(),
		error => error.to_string(),
	})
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
}
