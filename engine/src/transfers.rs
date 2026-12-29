//! Sends and fetches large files in the background, so that small ones never wait for them.
//! What was sent or fetched of a file stays when the program stops, and the next transfer goes on from there.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle, sleep};
use std::time::{Duration, Instant};

use rustix::fs::statvfs;

use crate::crypt::{CHUNK_BYTES, SEALED_CHUNK_BYTES};
use crate::folder::Folder;
use crate::server::{Server, Stoppable};
use crate::{Error, Result};

/// Each holds one chunk in memory.
const AT_ONCE: usize = 3;
/// A chunk is tried again after each of these times, because connections fail now and then.
const RETRIES: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(4)];
/// Fetching a file leaves at least this much of the disk free.
const SPARE_BYTES: u64 = 100_000_000;

/// Which way a content goes, and its hash.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Way {
	Up(String),
	Down(String),
}

pub enum Status {
	/// Nothing happens with it yet.
	Idle,
	/// It has to wait. The next sync after the transfer goes on with it.
	Running,
	/// It is on the server, or in the folder's `partial` file.
	Done,
	Failed(Error),
}

/// What a transfer and the thread that syncs both see.
#[derive(Default)]
struct Shared {
	must_stop: AtomicBool,
	outcome: Mutex<Option<Result<()>>>,
}

struct Transfer {
	shared: Arc<Shared>,
	/// Whether somebody asked for the outcome since it was there.
	is_seen: bool,
	thread: Option<JoinHandle<()>>,
}

impl Transfer {
	fn is_over(&self) -> bool {
		self.shared.outcome.lock().expect("no panics").is_some()
	}

	fn stop(&self) {
		self.shared.must_stop.store(true, Ordering::Relaxed);
	}
}

pub struct Transfers {
	server: Server,
	folder: Folder,
	all: HashMap<Way, Transfer>,
	/// What this sync asked about. The rest is no longer needed.
	wanted: HashSet<Way>,
	/// Says that a transfer ended.
	ended: (Sender<()>, Receiver<()>),
	/// Asks for another sync.
	wake: Arc<dyn Fn() + Send + Sync>,
}

impl Transfers {
	pub fn new(server: Server, folder: Folder, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
		Self { server, folder, all: HashMap::new(), wanted: HashSet::new(), ended: mpsc::channel(), wake }
	}

	/// Call when a sync starts.
	pub fn begin(&mut self) {
		self.wanted.clear();
	}

	/// Call when a sync has looked at every file. Ends the transfers that it did not ask about, because those files changed or are gone.
	pub fn finish(&mut self) {
		self.all.retain(|way, transfer| {
			if self.wanted.contains(way) {
				return true;
			}
			transfer.stop();
			// One that still runs stays, so that no other writes the same file.
			!transfer.is_over()
		});
		self.folder.clean_partials(|hash| {
			let way = Way::Down(hash.to_owned());
			self.wanted.contains(&way) || self.all.contains_key(&way)
		});
	}

	pub fn status(&mut self, way: &Way) -> Status {
		self.wanted.insert(way.clone());
		let Some(transfer) = self.all.get_mut(way) else { return Status::Idle };
		if !transfer.is_over() {
			return Status::Running;
		}
		let shared = transfer.shared.clone();
		let outcome = shared.outcome.lock().expect("no panics").take().expect("an outcome");
		if let (Ok(()), Way::Down(hash)) = (&outcome, way)
			&& self.folder.partial(hash).is_ok_and(|path| path.exists())
		{
			// Stays until the file has moved to its place, because that can fail.
			*shared.outcome.lock().expect("no panics") = Some(outcome);
			transfer.is_seen = true;
			return Status::Done;
		}
		self.all.remove(way);
		match (outcome, way) {
			(Err(error), _) if !shared.must_stop.load(Ordering::Relaxed) => Status::Failed(error),
			(Ok(()), Way::Up(_)) => Status::Done,
			_ => Status::Idle,
		}
	}

	/// Sends the file with this hash. Returns false if it has to wait for others.
	pub fn send(&mut self, hash: &str, path: PathBuf) -> bool {
		let (server, own) = (self.server.clone(), hash.to_owned());
		self.start(Way::Up(hash.to_owned()), move |stop| send(&server, &own, &path, stop))
	}

	/// Fetches the content with this hash, which has this many chunks. Returns false if it has to wait for others.
	pub fn fetch(&mut self, hash: &str, count: u64) -> bool {
		let (server, folder, own) = (self.server.clone(), self.folder.clone(), hash.to_owned());
		self.start(Way::Down(hash.to_owned()), move |stop| fetch(&server, &own, count, &folder.partial(&own)?, stop))
	}

	fn start(&mut self, way: Way, work: impl FnOnce(&AtomicBool) -> Result<()> + Send + 'static) -> bool {
		self.wanted.insert(way.clone());
		if self.all.contains_key(&way) || self.all.values().filter(|transfer| !transfer.is_over()).count() >= AT_ONCE {
			return false;
		}
		let shared = Arc::new(Shared::default());
		let (own, ended, wake) = (shared.clone(), self.ended.0.clone(), self.wake.clone());
		let thread = thread::spawn(move || {
			let outcome = work(&own.must_stop);
			*own.outcome.lock().expect("no panics") = Some(outcome);
			let _ = ended.send(());
			wake();
		});
		self.all.insert(way, Transfer { shared, is_seen: false, thread: Some(thread) });
		true
	}

	/// Waits until a transfer ends, but not longer than this. Returns false if there is none to wait for.
	pub fn wait(&mut self, time: Duration) -> bool {
		while self.ended.1.try_recv().is_ok() {}
		if self.all.values().any(|transfer| transfer.is_over() && !transfer.is_seen) {
			return true;
		}
		if self.all.values().all(Transfer::is_over) {
			return false;
		}
		let _ = self.ended.1.recv_timeout(time);
		true
	}
}

/// Another program may sync the folder next, and must find nobody writing in it.
impl Drop for Transfers {
	fn drop(&mut self) {
		self.all.values().for_each(Transfer::stop);
		for thread in self.all.values_mut().filter_map(|transfer| transfer.thread.take()) {
			let _ = thread.join();
		}
	}
}

/// Sends the chunks that the server does not have yet.
fn send(server: &Server, hash: &str, path: &Path, stop: &AtomicBool) -> Result<()> {
	let failed = |error| Error::at(path, &error);
	let Some(there) = again(stop, || server.chunks(hash))? else { return Ok(()) };
	let there: HashSet<u64> = there.into_iter().collect();
	let mut file = File::open(path).map_err(failed)?;
	let chunks = server.crypt().chunks(hash, Stoppable(&file, stop))?;
	let mut sealed = Vec::with_capacity(SEALED_CHUNK_BYTES);
	for number in (0..chunks.count()).filter(|number| !there.contains(number)) {
		file.seek(SeekFrom::Start(number * CHUNK_BYTES as u64)).map_err(failed)?;
		let checksum = chunks.seal(number, &mut file, &mut sealed)?;
		again(stop, || server.upload_chunk(hash, number, chunks.count(), &checksum, &sealed, stop))?;
	}
	Ok(())
}

/// Fetches the chunks that are not in the file yet, and makes sure that the whole is what it should be.
fn fetch(server: &Server, hash: &str, count: u64, path: &Path, stop: &AtomicBool) -> Result<()> {
	let failed = |error| Error::at(path, &error);
	let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path).map_err(failed)?;
	// The last chunk is fetched again in any case, because only it can have any length.
	let done = (file.metadata().map_err(failed)?.len() / CHUNK_BYTES as u64).min(count.saturating_sub(1));
	file.set_len(done * CHUNK_BYTES as u64).map_err(failed)?;
	let mut opener = server.crypt().opener(hash);
	opener.skip(Stoppable((&file).take(done * CHUNK_BYTES as u64), stop)).map_err(failed)?;
	file.seek(SeekFrom::End(0)).map_err(failed)?;
	let mut sealed = Vec::with_capacity(SEALED_CHUNK_BYTES);
	for number in done..count {
		// A full disk would stop more than Syncette.
		let free = statvfs(path).map_err(|error| failed(error.into())).map(|disk| disk.f_bavail.saturating_mul(disk.f_frsize))?;
		if free < ((count - number) * CHUNK_BYTES as u64).saturating_add(SPARE_BYTES) {
			return Err(Error::Local("there is not enough free space for it on this device".into()));
		}
		again(stop, || server.download_chunk(hash, number, &mut sealed, stop))?;
		if number + 1 < count && sealed.len() != SEALED_CHUNK_BYTES {
			return Err(Error::Local("the server's copy is damaged".into()));
		}
		opener.open(&mut sealed, &file)?;
		// So that a power cut loses no more than the next chunk.
		file.sync_data().map_err(failed)?;
	}
	opener.finish().inspect_err(|_| {
		// Going on from this would fail in the same way every time.
		let _ = fs::remove_file(path);
	})?;
	file.sync_all().map_err(failed)
}

/// Tries again if the server could not be reached for a moment.
fn again<T>(stop: &AtomicBool, mut work: impl FnMut() -> Result<T>) -> Result<T> {
	for wait in RETRIES {
		match work() {
			Err(Error::Offline(_)) if !stop.load(Ordering::Relaxed) => {}
			result => return result,
		}
		let start = Instant::now();
		while start.elapsed() < wait && !stop.load(Ordering::Relaxed) {
			sleep(Duration::from_millis(50));
		}
	}
	work()
}

#[cfg(test)]
mod tests {
	use crate::crypt::Crypt;
	use crate::server::Access;

	use super::*;

	fn transfers(wake: Arc<dyn Fn() + Send + Sync>) -> (tempfile::TempDir, Transfers) {
		let root = tempfile::tempdir().unwrap();
		// Nothing listens there.
		let access = Access { server: "http://127.0.0.1:9".into(), vault: "v".into(), token: "t".into(), crypt: Crypt::random() };
		let folder = Folder::open(root.path()).unwrap();
		(root, Transfers::new(Server::new(access), folder, wake))
	}

	#[test]
	fn fetches_nothing_that_does_not_fit_on_the_disk() {
		let (_root, transfers) = transfers(Arc::new(|| {}));
		let path = transfers.folder.partial("aa").unwrap();
		let error = fetch(&transfers.server, "aa", 1 << 38, &path, &AtomicBool::new(false)).unwrap_err();
		assert!(error.to_string().contains("not enough free space"), "{error}");
		assert_eq!(fs::metadata(&path).unwrap().len(), 0);
	}

	#[test]
	fn runs_a_few_at_once_and_forgets_what_nobody_asks_about() {
		let (_root, mut transfers) = transfers(Arc::new(|| {}));
		let until_stopped = |stop: &AtomicBool| {
			while !stop.load(Ordering::Relaxed) {
				sleep(Duration::from_millis(1));
			}
			Err(Error::Local("it was stopped".into()))
		};
		let ways: Vec<_> = (0..=AT_ONCE).map(|number| Way::Up(number.to_string())).collect();
		assert_eq!(ways.iter().filter(|way| transfers.start((*way).clone(), until_stopped)).count(), AT_ONCE);
		assert!(matches!(transfers.status(&ways[0]), Status::Running));
		assert!(matches!(transfers.status(&ways[AT_ONCE]), Status::Idle));

		transfers.begin();
		assert!(matches!(transfers.status(&ways[0]), Status::Running));
		transfers.finish();
		while transfers.all.values().filter(|transfer| !transfer.is_over()).count() > 1 {
			sleep(Duration::from_millis(1));
		}
		// What was stopped has to start again if somebody does need it.
		assert!(matches!(transfers.status(&ways[1]), Status::Idle));
		assert!(transfers.start(ways[AT_ONCE].clone(), |_| Err(Error::Local("no".into()))));
		assert!(transfers.wait(Duration::from_secs(10)));
		while !transfers.all[&ways[AT_ONCE]].is_over() {
			sleep(Duration::from_millis(1));
		}
		assert!(matches!(transfers.status(&ways[AT_ONCE]), Status::Failed(_)));
		// Ends the one that still runs, and waits for it.
		drop(transfers);
	}
}
