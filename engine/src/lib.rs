//! Keeps a folder in sync with a Syncette server.

mod crypt;
mod error;
mod folder;
mod kind;
mod live;
mod merge;
mod owner;
mod report;
mod rules;
mod server;
mod state;
mod sync;
mod transfers;
mod vault;
mod watch;

pub use error::Error;
pub use owner::{DeviceInfo, Owner, VaultInfo};
pub use report::{Report, plain};
pub use server::Device;
pub use vault::{Connection, Controls, Joined, Place, Vault, connect, disconnect, is_syncing, waiting};
pub use watch::Look;

pub type Result<T> = std::result::Result<T, Error>;
