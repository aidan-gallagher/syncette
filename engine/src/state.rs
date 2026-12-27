//! What this device remembers between syncs, in a small database.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::crypt::Crypt;
use crate::folder::Stat;
use crate::server::Access;
use crate::{Error, Result};

/// What is known about one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
	pub id: String,
	/// Where the file is in this folder.
	pub path: String,
	/// The path that this device and the server last agreed on.
	pub agreed_path: String,
	/// The last version from the server that this folder's file includes, or 0 if the server has none.
	pub version: u64,
	/// The content of that version. This is what a merge starts from.
	pub hash: Option<String>,
	/// The file as last seen in this folder, and the hash it had then. Spares reading it again.
	pub seen: Option<(Stat, String)>,
	/// Content that was sent, but which the server has not confirmed. Its answer may have got lost.
	pub sent: Option<String>,
}

pub struct State {
	db: Connection,
	records: HashMap<String, Record>,
}

impl State {
	/// Opens the database in a folder of its own, which has to be on this device only.
	pub fn open(folder: &Path) -> Result<Self> {
		fs::create_dir_all(folder).map_err(|error| Error::at(folder, &error))?;
		let path = folder.join("state.db");
		// Made here first, because it holds the token, which others on this computer must not read.
		OpenOptions::new().create(true).append(true).mode(0o600).open(&path).map_err(|error| Error::at(&path, &error))?;
		let db = Connection::open(&path)?;
		db.busy_timeout(std::time::Duration::from_secs(5))?;
		db.pragma_update(None, "journal_mode", "WAL")?;
		db.pragma_update(None, "synchronous", "NORMAL")?;
		// Before there was encryption, this had no key. Such a folder has to be connected again.
		if db.table_exists(None, "access")? && !db.column_exists(None, "access", "key")? {
			db.execute_batch("DROP TABLE access")?;
		}
		db.execute_batch(
			"CREATE TABLE IF NOT EXISTS access (server TEXT NOT NULL, vault TEXT NOT NULL, token TEXT NOT NULL, key BLOB NOT NULL);
			CREATE TABLE IF NOT EXISTS files (
				id TEXT PRIMARY KEY, path TEXT NOT NULL, agreed_path TEXT NOT NULL, version INTEGER NOT NULL, hash TEXT,
				size INTEGER, modified INTEGER, changed INTEGER, inode INTEGER, seen_hash TEXT, sent TEXT
			);
			CREATE TABLE IF NOT EXISTS texts (hash TEXT PRIMARY KEY, text TEXT NOT NULL);",
		)?;
		let records = db
			.prepare("SELECT id, path, agreed_path, version, hash, sent, seen_hash, size, modified, changed, inode FROM files")?
			.query_map([], |row| {
				let seen = match row.get::<_, Option<String>>(6)? {
					Some(hash) => {
						Some((Stat { size: row.get::<_, i64>(7)? as u64, modified: row.get(8)?, changed: row.get(9)?, inode: row.get::<_, i64>(10)? as u64 }, hash))
					}
					None => None,
				};
				Ok(Record {
					id: row.get(0)?,
					path: row.get(1)?,
					agreed_path: row.get(2)?,
					version: row.get::<_, i64>(3)? as u64,
					hash: row.get(4)?,
					sent: row.get(5)?,
					seen,
				})
			})?
			.map(|record| record.map(|record| (record.id.clone(), record)))
			.collect::<rusqlite::Result<_>>()?;
		Ok(Self { db, records })
	}

	pub fn access(&self) -> Result<Option<Access>> {
		let read = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get::<_, Vec<u8>>(3)?));
		let Some((server, vault, token, key)) = self.db.query_row("SELECT server, vault, token, key FROM access", [], read).optional()? else { return Ok(None) };
		let crypt = Crypt::from_bytes(&key).ok_or_else(|| Error::Local("This folder's key is damaged. Disconnect the folder, and connect it again".into()))?;
		Ok(Some(Access { server, vault, token, crypt }))
	}

	/// What is known about the files of one vault says nothing about those of another.
	pub fn set_access(&mut self, access: &Access) -> Result<()> {
		if self.access()?.is_none_or(|old| old.vault != access.vault) {
			self.db.execute_batch("DELETE FROM files; DELETE FROM texts;")?;
			self.records.clear();
		}
		self.db.execute("DELETE FROM access", [])?;
		self.db.execute("INSERT INTO access VALUES (?, ?, ?, ?)", params![access.server, access.vault, access.token, access.crypt.bytes()])?;
		Ok(())
	}

	pub fn records(&self) -> &HashMap<String, Record> {
		&self.records
	}

	pub fn save(&mut self, record: Record) -> Result<()> {
		if self.records.get(&record.id) == Some(&record) {
			return Ok(());
		}
		let (stat, seen_hash) = record.seen.as_ref().map_or((None, None), |(stat, hash)| (Some(*stat), Some(hash)));
		self.db.prepare_cached("INSERT OR REPLACE INTO files VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")?.execute(params![
			record.id,
			record.path,
			record.agreed_path,
			record.version as i64,
			record.hash,
			stat.map(|stat| stat.size as i64),
			stat.map(|stat| stat.modified),
			stat.map(|stat| stat.changed),
			stat.map(|stat| stat.inode as i64),
			seen_hash,
			record.sent,
		])?;
		self.records.insert(record.id.clone(), record);
		Ok(())
	}

	pub fn forget(&mut self, id: &str) -> Result<()> {
		self.db.prepare_cached("DELETE FROM files WHERE id = ?")?.execute([id])?;
		self.records.remove(id);
		Ok(())
	}

	/// Makes the saves in between faster, by writing them to the disk at once.
	pub fn together<T>(&mut self, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
		self.db.execute_batch("BEGIN")?;
		let result = work(self);
		// What was done to files cannot be undone, so what was noted about them stays too.
		self.db.execute_batch("COMMIT")?;
		result
	}

	/// Keeps a text for later merges.
	pub fn keep_text(&self, hash: &str, text: &str) -> Result<()> {
		self.db.prepare_cached("INSERT OR IGNORE INTO texts VALUES (?, ?)")?.execute([hash, text])?;
		Ok(())
	}

	pub fn text(&self, hash: &str) -> Result<Option<String>> {
		Ok(self.db.prepare_cached("SELECT text FROM texts WHERE hash = ?")?.query_row([hash], |row| row.get(0)).optional()?)
	}

	pub fn remove_unused_texts(&self) -> Result<()> {
		self.db.execute(
			"DELETE FROM texts WHERE hash NOT IN (SELECT hash FROM files WHERE hash IS NOT NULL UNION SELECT sent FROM files WHERE sent IS NOT NULL)",
			[],
		)?;
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use std::os::unix::fs::PermissionsExt;

	use super::*;

	#[test]
	fn remembers_files_and_drops_unused_texts() {
		let folder = tempfile::tempdir().unwrap();
		let stat = Stat { size: 3, modified: 1, changed: 2, inode: u64::MAX };
		let record = Record {
			id: "1".into(),
			path: "a.md".into(),
			agreed_path: "b.md".into(),
			version: 4,
			hash: Some("base".into()),
			seen: Some((stat, "mine".into())),
			sent: Some("sent".into()),
		};
		let mut state = State::open(folder.path()).unwrap();
		state.save(record.clone()).unwrap();
		for hash in ["base", "sent", "old"] {
			state.keep_text(hash, hash).unwrap();
		}
		state.remove_unused_texts().unwrap();
		drop(state);

		let mut state = State::open(folder.path()).unwrap();
		assert_eq!(state.records()["1"], record);
		assert_eq!(["base", "sent", "old"].map(|hash| state.text(hash).unwrap().is_some()), [true, true, false]);
		state.forget("1").unwrap();
		assert!(State::open(folder.path()).unwrap().records().is_empty());
		assert_eq!(fs::metadata(folder.path().join("state.db")).unwrap().permissions().mode() & 0o777, 0o600);
	}

	#[test]
	fn starts_afresh_after_a_version_without_encryption() {
		let folder = tempfile::tempdir().unwrap();
		drop(State::open(folder.path()).unwrap());
		let old = Connection::open(folder.path().join("state.db")).unwrap();
		old.execute_batch(
			"DROP TABLE access; CREATE TABLE access (server TEXT NOT NULL, vault TEXT NOT NULL, token TEXT NOT NULL); INSERT INTO access VALUES ('s', 'v', 't');
			INSERT INTO files (id, path, agreed_path, version, hash) VALUES ('1', 'a.md', 'a.md', 1, 'old')",
		)
		.unwrap();
		drop(old);

		let mut state = State::open(folder.path()).unwrap();
		assert!(state.access().unwrap().is_none());
		let access = Access { server: "s".into(), vault: "w".into(), token: "t".into(), crypt: Crypt::random() };
		state.set_access(&access).unwrap();
		assert!(state.records().is_empty());
		assert_eq!(state.access().unwrap().unwrap().crypt.bytes(), access.crypt.bytes());
	}
}
