//! What the server's owner can do: start, list and delete vaults, and disconnect devices.

use serde::{Deserialize, Serialize};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use ureq::{Agent, Body, http};

use crate::report::plain;
use crate::server::{MAX_ANSWER_BYTES, agent, offline, origin, read_json};
use crate::{Error, Result};

const API: &str = "/v4/server";

/// A vault as the server knows it, without the key.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VaultInfo {
	pub id: String,
	/// Nothing if it was started without one.
	pub name: Option<String>,
	pub devices: Vec<DeviceInfo>,
	/// How much the server stores, with old versions.
	pub bytes: u64,
}

/// Times are in milliseconds since 1970.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DeviceInfo {
	pub id: String,
	pub name: String,
	pub kind: Option<String>,
	pub online: bool,
	/// Whether it has everything, by its own account.
	pub complete: Option<bool>,
	/// Some of its files cannot sync.
	pub stuck: bool,
	pub synced: Option<u64>,
	pub seen: Option<u64>,
}

/// A login on the server.
pub struct Owner {
	agent: Agent,
	server: String,
	token: String,
}

impl Owner {
	pub fn new(server: String, token: String) -> Self {
		Self { agent: agent(), server, token }
	}

	/// Trades the password for a token, which works until the password changes.
	pub fn login(address: &str, password: &str) -> Result<Self> {
		#[derive(Deserialize)]
		struct Reply {
			token: String,
		}
		let server = origin(address)?;
		let response = agent().post(format!("{server}{API}/login")).send_json(json!({ "password": password }));
		let Reply { token } = read(response)?;
		Ok(Self::new(server, token))
	}

	pub fn server(&self) -> &str {
		&self.server
	}

	pub fn token(&self) -> &str {
		&self.token
	}

	pub fn vaults(&self) -> Result<Vec<VaultInfo>> {
		#[derive(Deserialize)]
		struct Reply {
			vaults: Vec<VaultInfo>,
		}
		let Reply { mut vaults } = read(self.agent.get(self.address("/vaults")).header("Authorization", self.authorization()).call())?;
		for vault in &mut vaults {
			vault.name = vault.name.as_deref().map(plain);
			vault.devices.iter_mut().for_each(|device| device.name = plain(&device.name));
		}
		Ok(vaults)
	}

	/// An invite that starts a vault, once, within a day.
	pub fn new_vault(&self) -> Result<String> {
		#[derive(Deserialize)]
		struct Reply {
			invite: String,
		}
		let Reply { invite } = read(self.agent.post(self.address("/vaults")).header("Authorization", self.authorization()).send_empty())?;
		Ok(invite)
	}

	/// The device keeps the files that it has.
	pub fn disconnect(&self, vault: &str, device: &str) -> Result<()> {
		self.delete_at(&format!("/vaults/{vault}/devices/{device}"))
	}

	/// Deletes everything that the server has of a vault, for good. Its devices keep their files.
	pub fn delete(&self, vault: &str) -> Result<()> {
		self.delete_at(&format!("/vaults/{vault}"))
	}

	fn delete_at(&self, path: &str) -> Result<()> {
		read::<Value>(self.agent.delete(self.address(path)).header("Authorization", self.authorization()).call()).map(|_| ())
	}

	fn address(&self, path: &str) -> String {
		format!("{}{API}{path}", self.server)
	}

	fn authorization(&self) -> String {
		format!("Bearer {}", self.token)
	}
}

fn read<T: DeserializeOwned>(response: std::result::Result<http::Response<Body>, ureq::Error>) -> Result<T> {
	let response = response.map_err(offline)?;
	match response.status().as_u16() {
		401 => Err(Error::LoggedOut),
		429 => Err(Error::Refused("Too many tries. Wait a minute, and try again".into())),
		_ => read_json(response, MAX_ANSWER_BYTES, Error::Refused),
	}
}
