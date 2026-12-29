//! Encrypts what goes to the server, and decrypts what comes back. `docs/encryption.md` describes the format.
//!
//! Uses only what browsers and Workers have built in too: HMAC-SHA-256 and AES-256-GCM.

use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::sync::Arc;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::{digest, hmac, rand};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD as BASE64;

use crate::{Error, Result};

const KEY_BYTES: usize = 32;
const SECRET_BYTES: usize = 16;
const TAG_BYTES: usize = 16;
/// Files are encrypted in parts, so that a large one never has to be in memory as a whole.
const PART_BYTES: usize = 64 * 1024;
const SEALED_PART_BYTES: usize = PART_BYTES + TAG_BYTES;
/// Large files are sent and fetched in chunks, which are always this long except for the last.
pub const CHUNK_BYTES: usize = 256 * PART_BYTES;
pub const SEALED_CHUNK_BYTES: usize = 256 * SEALED_PART_BYTES;
/// Paths are filled up to a multiple of this, so that their exact length does not show.
const PATH_BYTES: usize = 32;

/// The key of a vault, and the keys that are made from it. Each is for one purpose only.
#[derive(Clone)]
pub struct Crypt(Arc<Keys>);

struct Keys {
	vault: [u8; KEY_BYTES],
	hashes: hmac::Key,
	contents: hmac::Key,
	paths: LessSafeKey,
	path_nonces: hmac::Key,
	proofs: hmac::Key,
}

/// Keeps the key out of messages and logs.
impl fmt::Debug for Crypt {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		f.write_str("Crypt")
	}
}

impl Crypt {
	/// Makes a new key, for a new vault.
	pub fn random() -> Self {
		Self::new(random())
	}

	fn new(vault: [u8; KEY_BYTES]) -> Self {
		let root = hmac::Key::new(hmac::HMAC_SHA256, &vault);
		let derive = |purpose: &str| hmac::sign(&root, format!("syncette/1/{purpose}").as_bytes());
		let hmac_key = |purpose: &str| hmac::Key::new(hmac::HMAC_SHA256, derive(purpose).as_ref());
		Self(Arc::new(Keys {
			vault,
			hashes: hmac_key("hashes"),
			contents: hmac_key("contents"),
			paths: cipher(derive("paths").as_ref()),
			path_nonces: hmac_key("path-nonces"),
			proofs: hmac_key("proofs"),
		}))
	}

	pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
		bytes.try_into().ok().map(Self::new)
	}

	pub fn bytes(&self) -> &[u8] {
		&self.0.vault
	}

	/// The name of a content. Nobody can tell what it belongs to without the key, not even by trying contents that they know.
	pub fn hash(&self, bytes: &[u8]) -> String {
		hex(hmac::sign(&self.0.hashes, bytes).as_ref())
	}

	pub fn hash_reader(&self, mut reader: impl Read) -> io::Result<String> {
		let mut hasher = hmac::Context::with_key(&self.0.hashes);
		let mut buffer = vec![0; PART_BYTES];
		loop {
			match reader.read(&mut buffer)? {
				0 => return Ok(hex(hasher.sign().as_ref())),
				length => hasher.update(&buffer[..length]),
			}
		}
	}

	/// Every content has a key of its own, so its parts can simply be counted. That is only safe as long as one key never
	/// encrypts two contents, so nothing that this wrote may leave the device before `seal` has checked the hash.
	fn content_cipher(&self, hash: &str) -> LessSafeKey {
		cipher(hmac::sign(&self.0.contents, hash.as_bytes()).as_ref())
	}

	/// Encrypts the content with this hash. Returns the SHA-256 of the result.
	/// Fails if the content has another hash, and then the result must not be used.
	pub fn seal(&self, hash: &str, mut content: impl Read, mut sealed: impl Write) -> Result<String> {
		let failed = |error: io::Error| Error::Local(error.to_string());
		let key = self.content_cipher(hash);
		let mut hasher = hmac::Context::with_key(&self.0.hashes);
		let mut checksum = digest::Context::new(&digest::SHA256);
		let mut part = Vec::with_capacity(PART_BYTES + TAG_BYTES);
		for number in 0.. {
			read_part(&mut content, &mut part, PART_BYTES).map_err(failed)?;
			if part.is_empty() {
				break;
			}
			hasher.update(&part);
			key.seal_in_place_append_tag(nonce_of(number), Aad::empty(), &mut part).expect("a part that is not too long");
			checksum.update(&part);
			sealed.write_all(&part).map_err(failed)?;
		}
		if hex(hasher.sign().as_ref()) != hash {
			return Err(changed());
		}
		Ok(hex(checksum.finish().as_ref()))
	}

	/// Decrypts the content with this hash. If this fails, what it wrote must not be used.
	pub fn open(&self, hash: &str, mut sealed: impl Read, mut content: impl Write) -> Result<()> {
		let mut opener = self.opener(hash);
		let mut part = Vec::with_capacity(SEALED_PART_BYTES);
		loop {
			read_part(&mut sealed, &mut part, SEALED_PART_BYTES).map_err(|error| Error::Offline(error.to_string()))?;
			if part.is_empty() {
				return opener.finish();
			}
			opener.open(&mut part, &mut content)?;
		}
	}

	/// Decrypts the content with this hash bit by bit.
	pub fn opener(&self, hash: &str) -> Opener {
		Opener { hash: hash.to_owned(), key: self.content_cipher(hash), hasher: hmac::Context::with_key(&self.0.hashes), number: 0 }
	}

	/// Reads the whole content with this hash, so that its chunks can be encrypted. Fails if it has another hash.
	pub fn chunks(&self, hash: &str, mut content: impl Read) -> Result<Chunks> {
		let mut hasher = hmac::Context::with_key(&self.0.hashes);
		let mut digests = Vec::new();
		let mut chunk = Vec::new();
		loop {
			read_part(&mut content, &mut chunk, CHUNK_BYTES).map_err(|error| Error::Local(error.to_string()))?;
			if chunk.is_empty() {
				break;
			}
			hasher.update(&chunk);
			digests.push(digest::digest(&digest::SHA256, &chunk));
		}
		if hex(hasher.sign().as_ref()) != hash {
			return Err(changed());
		}
		Ok(Chunks { key: self.content_cipher(hash), digests })
	}

	/// Encrypts a path. The result is always the same for one path, so that the server can see whether it is taken.
	pub fn seal_path(&self, path: &str) -> String {
		let mut bytes = path.as_bytes().to_vec();
		// Paths never have this character.
		bytes.resize(bytes.len().next_multiple_of(PATH_BYTES), 0);
		let nonce: [u8; NONCE_LEN] = hmac::sign(&self.0.path_nonces, path.as_bytes()).as_ref()[..NONCE_LEN].try_into().expect("enough bytes");
		self.0.paths.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut bytes).expect("a path that is not too long");
		BASE64.encode([&nonce[..], &bytes].concat())
	}

	/// The server forgets the paths of files that were deleted long ago. Those are empty.
	pub fn open_path(&self, sealed: &str) -> Result<String> {
		if sealed.is_empty() {
			return Ok(String::new());
		}
		let open = || {
			let mut bytes = BASE64.decode(sealed).ok()?;
			let (nonce, path) = bytes.split_at_mut_checked(NONCE_LEN)?;
			let path = self.0.paths.open_in_place(Nonce::try_assume_unique_for_key(nonce).ok()?, Aad::empty(), path).ok()?;
			Some(str::from_utf8(path).ok()?.trim_end_matches('\0').to_owned())
		};
		// Leaving out just this file would look as if it had been deleted.
		open().ok_or_else(|| Error::Local("Cannot decrypt the server's list of files. It is damaged, or belongs to another key".into()))
	}

	/// Proves that a device of this vault made this version of a file. Without that, the server could put one file's content in place of another's, or say that a file was deleted.
	pub fn prove(&self, id: &str, version: u64, sealed_path: &str, hash: Option<&str>) -> String {
		BASE64.encode(hmac::sign(&self.0.proofs, statement(id, version, sealed_path, hash).as_bytes()))
	}

	pub fn is_proven(&self, id: &str, version: u64, sealed_path: &str, hash: Option<&str>, proof: &str) -> bool {
		BASE64.decode(proof).is_ok_and(|proof| hmac::verify(&self.0.proofs, statement(id, version, sealed_path, hash).as_bytes(), &proof).is_ok())
	}

	/// Locks the vault's key with a new secret, for one new device. Returns the secret, and the locked key.
	pub fn lock(&self, vault: &str) -> (String, String) {
		let secret: [u8; SECRET_BYTES] = random();
		let mut key = self.0.vault.to_vec();
		// The secret is only used here, so there is nothing to count.
		secret_cipher(&secret).seal_in_place_append_tag(nonce_of(0), Aad::from(vault), &mut key).expect("a short text");
		(BASE64.encode(secret), BASE64.encode(key))
	}

	/// Reads the vault's key, with the secret from an invite.
	pub fn unlock(vault: &str, secret: &str, locked: &str) -> Option<Self> {
		let mut key = BASE64.decode(locked).ok()?;
		let key = secret_cipher(&BASE64.decode(secret).ok()?).open_in_place(nonce_of(0), Aad::from(vault), &mut key).ok()?;
		Self::from_bytes(key)
	}
}

/// Decrypts one content. See `Crypt::opener`.
pub struct Opener {
	hash: String,
	key: LessSafeKey,
	hasher: hmac::Context,
	/// How many parts came already.
	number: u64,
}

impl Opener {
	/// Goes on after content that was decrypted before. It has to be whole chunks.
	pub fn skip(&mut self, mut content: impl Read) -> io::Result<()> {
		let mut part = Vec::with_capacity(PART_BYTES);
		loop {
			read_part(&mut content, &mut part, PART_BYTES)?;
			if part.is_empty() {
				return Ok(());
			}
			self.hasher.update(&part);
			self.number += 1;
		}
	}

	/// Decrypts the next parts. All but the last of a content have to be complete.
	pub fn open(&mut self, sealed: &mut [u8], mut content: impl Write) -> Result<()> {
		for part in sealed.chunks_mut(SEALED_PART_BYTES) {
			let opened = self.key.open_in_place(nonce_of(self.number), Aad::empty(), part).map_err(|_| damaged())?;
			self.hasher.update(opened);
			self.number += 1;
			content.write_all(opened).map_err(|error| Error::Local(error.to_string()))?;
		}
		Ok(())
	}

	/// Fails if this was not the content with the hash. Also notices parts that are missing at the end.
	pub fn finish(self) -> Result<()> {
		if hex(self.hasher.sign().as_ref()) == self.hash { Ok(()) } else { Err(damaged()) }
	}
}

/// Encrypts the chunks of a content that was read before. See `Crypt::chunks`.
pub struct Chunks {
	key: LessSafeKey,
	/// The SHA-256 of each chunk, before it is encrypted. Tells whether it is still the same.
	digests: Vec<digest::Digest>,
}

impl Chunks {
	pub fn count(&self) -> u64 {
		self.digests.len() as u64
	}

	/// Reads the chunk with this number from where it starts, and encrypts it to `sealed`. Returns the SHA-256 of the result.
	pub fn seal(&self, number: u64, content: &mut impl Read, sealed: &mut Vec<u8>) -> Result<String> {
		sealed.resize(SEALED_CHUNK_BYTES, 0);
		let mut digest = digest::Context::new(&digest::SHA256);
		let mut length = 0;
		// Leaves room for the tag after each part.
		for part in sealed.chunks_mut(SEALED_PART_BYTES) {
			let filled = fill(content, &mut part[..PART_BYTES]).map_err(|error| Error::Local(error.to_string()))?;
			digest.update(&part[..filled]);
			length += if filled > 0 { filled + TAG_BYTES } else { 0 };
			if filled < PART_BYTES {
				break;
			}
		}
		// One key must never encrypt two contents, so nothing is encrypted that was not there when the hash was checked.
		if digest.finish().as_ref() != self.digests[number as usize].as_ref() {
			return Err(changed());
		}
		sealed.truncate(length);
		let first = number * (CHUNK_BYTES / PART_BYTES) as u64;
		for (number, part) in (first..).zip(sealed.chunks_mut(SEALED_PART_BYTES)) {
			let (part, room) = part.split_at_mut(part.len() - TAG_BYTES);
			let tag = self.key.seal_in_place_separate_tag(nonce_of(number), Aad::empty(), part).expect("a part that is not too long");
			room.copy_from_slice(tag.as_ref());
		}
		Ok(hex(digest::digest(&digest::SHA256, sealed).as_ref()))
	}
}

fn damaged() -> Error {
	Error::Local("the server's copy is damaged".into())
}

fn changed() -> Error {
	Error::Local("it changed while it was being sent".into())
}

/// None of these can have a colon in it. A deletion leaves out the path, which the server forgets in the end.
fn statement(id: &str, version: u64, sealed_path: &str, hash: Option<&str>) -> String {
	hash.map_or_else(|| format!("{id}:{version}::"), |hash| format!("{id}:{version}:{sealed_path}:{hash}"))
}

/// Whether this could be the secret from an invite.
pub fn is_secret(text: &str) -> bool {
	BASE64.decode(text).is_ok_and(|bytes| bytes.len() == SECRET_BYTES)
}

fn random<const LENGTH: usize>() -> [u8; LENGTH] {
	let mut bytes = [0; LENGTH];
	rand::fill(&mut bytes).expect("the system's random numbers");
	bytes
}

fn cipher(key: &[u8]) -> LessSafeKey {
	LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("a key of the right length"))
}

fn secret_cipher(secret: &[u8]) -> LessSafeKey {
	cipher(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret), b"syncette/1/invite").as_ref())
}

fn nonce_of(number: u64) -> Nonce {
	let mut nonce = [0; NONCE_LEN];
	nonce[NONCE_LEN - 8..].copy_from_slice(&number.to_be_bytes());
	Nonce::assume_unique_for_key(nonce)
}

/// Fills `part` with as much as there is, up to `length`. A connection can hand over less at a time.
fn read_part(reader: &mut impl Read, part: &mut Vec<u8>, length: usize) -> io::Result<()> {
	part.resize(length, 0);
	let filled = fill(reader, part)?;
	part.truncate(filled);
	Ok(())
}

/// Reads until the buffer is full, or until there is no more. Returns how much there was.
fn fill(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
	let mut filled = 0;
	while filled < buffer.len() {
		match reader.read(&mut buffer[filled..]) {
			Ok(0) => break,
			Ok(read) => filled += read,
			Err(error) if error.kind() == ErrorKind::Interrupted => {}
			Err(error) => return Err(error),
		}
	}
	Ok(filled)
}

fn hex(bytes: &[u8]) -> String {
	bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn sealed(crypt: &Crypt, content: &[u8]) -> (String, Vec<u8>) {
		let hash = crypt.hash(content);
		let mut sealed = Vec::new();
		assert_eq!(crypt.seal(&hash, content, &mut sealed).unwrap(), hex(digest::digest(&digest::SHA256, &sealed).as_ref()));
		(hash, sealed)
	}

	fn opened(crypt: &Crypt, hash: &str, sealed: &[u8]) -> Option<Vec<u8>> {
		let mut content = Vec::new();
		crypt.open(hash, sealed, &mut content).ok().map(|()| content)
	}

	#[test]
	fn opens_what_it_sealed() {
		let crypt = Crypt::random();
		for length in [0, 1, PART_BYTES - 1, PART_BYTES, PART_BYTES + 1, 3 * PART_BYTES] {
			let content: Vec<u8> = (0..length).map(|index| (index % 251) as u8).collect();
			let (hash, sealed) = sealed(&crypt, &content);
			assert_eq!(sealed.len(), length + length.div_ceil(PART_BYTES) * TAG_BYTES);
			assert_eq!(crypt.hash_reader(&content[..]).unwrap(), hash);
			assert_eq!(opened(&crypt, &hash, &sealed).unwrap(), content);
		}
	}

	#[test]
	fn refuses_content_that_was_changed() {
		let crypt = Crypt::random();
		let (hash, sealed) = sealed(&crypt, &vec![7; 3 * PART_BYTES]);
		let part = PART_BYTES + TAG_BYTES;
		let mut flipped = sealed.clone();
		flipped[part + 5] ^= 1;
		let swapped = [&sealed[part..2 * part], &sealed[..part], &sealed[2 * part..]].concat();
		for wrong in [&flipped, &swapped, &sealed[..2 * part].to_vec(), &sealed[..part + 9].to_vec(), &Vec::new(), &[&sealed[..], &[0]].concat()] {
			assert!(opened(&crypt, &hash, wrong).is_none());
		}
		// The server cannot pass off one content as another either.
		assert!(opened(&crypt, &crypt.hash(b"other"), &sealed).is_none());
		assert!(opened(&Crypt::random(), &hash, &sealed).is_none());
	}

	#[test]
	fn refuses_to_seal_content_under_the_wrong_hash() {
		let crypt = Crypt::random();
		assert!(crypt.seal(&crypt.hash(b"one"), &b"two"[..], Vec::new()).is_err());
	}

	#[test]
	fn seals_and_opens_chunks_like_the_whole() {
		let crypt = Crypt::random();
		for length in [CHUNK_BYTES - 1, CHUNK_BYTES, CHUNK_BYTES + 1, 2 * CHUNK_BYTES + PART_BYTES, 2 * CHUNK_BYTES + PART_BYTES + 7] {
			let content: Vec<u8> = (0..length).map(|index| (index / 7 % 251) as u8).collect();
			let (hash, whole) = sealed(&crypt, &content);
			let chunks = crypt.chunks(&hash, &*content).unwrap();
			assert_eq!(chunks.count() as usize, length.div_ceil(CHUNK_BYTES));
			let (mut joined, mut chunk) = (Vec::new(), Vec::new());
			// In any order, because some may have been sent before.
			for number in (0..chunks.count()).rev() {
				let checksum = chunks.seal(number, &mut &content[number as usize * CHUNK_BYTES..], &mut chunk).unwrap();
				assert_eq!(checksum, hex(digest::digest(&digest::SHA256, &chunk).as_ref()));
				joined.splice(0..0, chunk.iter().copied());
			}
			assert!(joined == whole, "{length}");

			// Goes on after the first chunk, as after a restart.
			let mut opener = crypt.opener(&hash);
			let first = &content[..CHUNK_BYTES.min(length)];
			opener.skip(first).unwrap();
			let mut opened = first.to_vec();
			for chunk in joined.chunks_mut(SEALED_CHUNK_BYTES).skip(1) {
				opener.open(chunk, &mut opened).unwrap();
			}
			assert!(opened == content && opener.finish().is_ok(), "{length}");
		}
	}

	#[test]
	fn never_seals_a_chunk_that_changed() {
		let crypt = Crypt::random();
		let mut content = vec![1; CHUNK_BYTES + 100];
		let hash = crypt.hash(&content);
		assert!(crypt.chunks(&hash, &content[1..]).is_err());
		let chunks = crypt.chunks(&hash, &*content).unwrap();
		content[CHUNK_BYTES + 50] = 2;
		let mut sealed = Vec::new();
		assert!(chunks.seal(0, &mut &*content, &mut sealed).is_ok());
		assert!(chunks.seal(1, &mut &content[CHUNK_BYTES..], &mut sealed).is_err());
		assert!(chunks.seal(1, &mut &content[CHUNK_BYTES..CHUNK_BYTES + 99], &mut sealed).is_err());
		// The last chunk is missing.
		let mut opener = crypt.opener(&hash);
		opener.skip(&vec![1; CHUNK_BYTES][..]).unwrap();
		assert!(opener.finish().is_err());
	}

	#[test]
	fn hides_paths_but_keeps_them_comparable() {
		let crypt = Crypt::random();
		for path in ["a.md", "Ordner/Übung 🌊.md", &"x".repeat(1000), &"y".repeat(32)] {
			let sealed = crypt.seal_path(path);
			assert_eq!(sealed, crypt.seal_path(path));
			assert_eq!(crypt.open_path(&sealed).unwrap(), path);
			assert!(Crypt::random().open_path(&sealed).is_err());
		}
		assert_ne!(crypt.seal_path("a.md"), crypt.seal_path("b.md"));
		assert_eq!(crypt.seal_path("a.md").len(), crypt.seal_path("a longer path.md").len());
		assert_eq!(crypt.open_path("").unwrap(), "");
		for wrong in ["a.md", "AAAA", &crypt.seal_path("a.md")[1..]] {
			assert!(crypt.open_path(wrong).is_err(), "{wrong}");
		}
	}

	#[test]
	fn proves_each_part_of_a_version() {
		let crypt = Crypt::random();
		let proof = crypt.prove("id", 3, "path", Some("hash"));
		assert!(crypt.is_proven("id", 3, "path", Some("hash"), &proof));
		assert!(!crypt.is_proven("other", 3, "path", Some("hash"), &proof));
		assert!(!crypt.is_proven("id", 4, "path", Some("hash"), &proof));
		assert!(!crypt.is_proven("id", 3, "other", Some("hash"), &proof));
		assert!(!crypt.is_proven("id", 3, "path", Some("other"), &proof));
		assert!(!crypt.is_proven("id", 3, "path", None, &proof));
		assert!(!Crypt::random().is_proven("id", 3, "path", Some("hash"), &proof));
		for wrong in ["", "AAAA", &proof[1..]] {
			assert!(!crypt.is_proven("id", 3, "path", Some("hash"), wrong));
		}
		assert!(crypt.is_proven("id", 4, "", None, &crypt.prove("id", 4, "path", None)));
	}

	#[test]
	fn hands_the_key_to_who_has_the_secret() {
		let crypt = Crypt::random();
		let (secret, locked) = crypt.lock("vault");
		assert!(is_secret(&secret) && !is_secret(&locked) && !is_secret(""));
		assert_eq!(Crypt::unlock("vault", &secret, &locked).unwrap().bytes(), crypt.bytes());
		assert!(Crypt::unlock("other", &secret, &locked).is_none());
		assert!(Crypt::unlock("vault", &crypt.lock("vault").0, &locked).is_none());
	}

	/// Files on servers are in this format, so it cannot change by accident. `tests/encryption.test.ts` checks the same values with other code.
	#[test]
	fn keeps_its_format() {
		let crypt = Crypt::from_bytes(&(0..32).collect::<Vec<_>>()).unwrap();
		let (hash, sealed) = sealed(&crypt, b"hello");
		let path = crypt.seal_path("a.md");
		let proofs = [crypt.prove("file", 1, &path, Some(&hash)), crypt.prove("file", 2, &path, None)];
		assert_eq!([hash, hex(&sealed), path], KNOWN);
		assert_eq!(proofs, KNOWN_PROOFS);
	}

	const KNOWN_PROOFS: [&str; 2] = ["sEvasVtAtxMikTPKsCq8vkmfNCpdHm2pJEjtZ2me_ZU", "R02YT3X6jPAUQzUwa_0aF624mr8cq_jMeQfmBNcJXcg"];

	const KNOWN: [&str; 3] = [
		"1b3c216ed07af6875a74155b3d3acffeb8d1007247917cd721f8fde74936119d",
		"494a1eb812225514753689ac7222106afd6c6fbd6e",
		"oH3pIwdBCc3-KxahHqw5YKq3yZ7PuuR2fjPjtgjKXfjA653AIiYGNwyXY_J4w2bBxP1tHbYJurMNTY8p",
	];
}
