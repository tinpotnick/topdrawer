//! The files on the device and the key that locks them.
//!
//! ```text
//! key.tdk       the store key, sealed under a passphrase            (or)
//! key.dev       the store key, wrapped by the platform keystore
//! profile.tds   who this is, and the spaces in display order
//! <space>.tds   one replica: its keys, log and state
//! file-<space>-<hash>.tds   one attached file
//! ```
//!
//! Every `.tds` file is a sealed file (SPEC.md §8.2) under the store key.
//! The store key is random; the passphrase or the keystore only unwraps it.
//!
//! Changing the passphrase also changes the store key (SPEC.md §8.6), so
//! that an old copy of `key.tdk` opens nothing that is here now. Several
//! files cannot be replaced in one step, so the key file is: first it is
//! written under the new passphrase holding the new key *and* the old one,
//! then each `.tds` file is sealed again under the new key, then the key
//! file is written once more without the old key. Stopped anywhere, the
//! next unlock finds the old key still listed and finishes the job.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use topdrawer_core::vault::{self, Key, Stretch};
use topdrawer_core::{BlobId, Blobs, Card, Entropy, Joining, Replica, ReplicaId, SpaceId};

/// The store key sealed under a passphrase.
const KEY_FILE: [u8; 4] = *b"TDK1";
const PASSPHRASE_KEY: &str = "key.tdk";
const DEVICE_KEY: &str = "key.dev";
const PROFILE: &str = "profile.tds";

/// What `key.tdk` holds. Files from before the passphrase could be changed
/// hold the store key alone.
#[derive(Serialize, Deserialize)]
struct KeyFile {
    key: Key,
    /// Set only while the store is part way from this key to `key`.
    #[serde(default)]
    old: Option<Key>,
}

/// The store key as unlocked by a passphrase.
pub struct Unlocked {
    pub key: Key,
    /// The key before a change of passphrase that did not finish.
    pub old: Option<Key>,
    /// The key made from the passphrase, to write the key file again.
    wrap: Key,
}

/// Random bytes from the operating system.
pub struct OsEntropy;

impl Entropy for OsEntropy {
    fn fill(&mut self, buf: &mut [u8]) {
        getrandom::fill(buf).expect("the operating system's random source is unavailable");
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lock {
    /// Unlocked by typing a passphrase.
    Passphrase,
    /// Unlocked by the device: fingerprint, face or screen lock.
    Device,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub version: u8,
    pub person: String,
    pub device: String,
    /// In display order.
    pub spaces: Vec<SpaceEntry>,
    /// A space this device is part way through joining.
    #[serde(default)]
    pub joining: Option<PendingJoin>,
    /// The key this device's backups are made with, derived from the
    /// recovery words when they were shown. The words are not kept.
    #[serde(default)]
    pub backup_key: Option<Key>,
    /// This device is waiting to take over from another (SPEC.md §7.8).
    #[serde(default)]
    pub moving: Option<PendingMove>,
    /// This device has made the file that hands everything to another.
    #[serde(default)]
    pub moved: Option<Moved>,
}

/// On the new device, between showing its code and opening the file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingMove {
    /// Holds the one-time pairing key.
    pub joining: Joining,
    /// What the old device showed once it had made the file.
    #[serde(default)]
    pub check: Option<Vec<u8>>,
}

/// On the old device, once the file has been made.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Moved {
    /// The name of the device that takes over, and the id it was let in under.
    pub device: String,
    pub replica: ReplicaId,
    pub at: u64,
}

/// Between showing an invite and opening the welcome (SPEC.md §7.4).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingJoin {
    /// Holds the one-time pairing key.
    pub joining: Joining,
    /// The member's card, once scanned.
    pub card: Option<Card>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpaceEntry {
    pub id: SpaceId,
    /// This device's own name for the space; not shared.
    pub name: String,
    /// How many changes this device had made when it last made a file to
    /// send. What it has made since is what there is to send; whether the
    /// others have received the earlier ones is a separate matter, known
    /// only when a file comes back.
    #[serde(default)]
    pub sent: u64,
    /// Files with something new, and the changes in them, taken in since
    /// this device last made a file. The others learn that they arrived
    /// only from a file sent back, so after a few the person is asked to
    /// send one.
    #[serde(default)]
    pub owed_files: u32,
    #[serde(default)]
    pub owed_changes: u64,
}

pub struct Store {
    dir: PathBuf,
}

fn to_cbor<T: Serialize>(value: &T) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(value, &mut out).expect("writing to memory cannot fail");
    out
}

fn from_cbor<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Option<T> {
    // The core's reader: it has room for a value of any length.
    topdrawer_core::from_cbor(bytes)
}

impl Store {
    pub fn new(dir: &Path) -> Store {
        Store { dir: dir.to_path_buf() }
    }

    /// How the store is locked, or `None` if nothing has been set up.
    pub fn lock(&self) -> Option<Lock> {
        if self.dir.join(PASSPHRASE_KEY).exists() {
            Some(Lock::Passphrase)
        } else if self.dir.join(DEVICE_KEY).exists() {
            Some(Lock::Device)
        } else {
            None
        }
    }

    /// Make a new store key and seal it under a passphrase.
    pub fn create_with_passphrase(&self, passphrase: &str, entropy: &mut impl Entropy) -> Result<Key, String> {
        let key = Key::random(entropy);
        let wrap = Key::from_passphrase(passphrase, Stretch::STORE, entropy).map_err(|e| e.to_string())?;
        let sealed = vault::seal(KEY_FILE, b"", &wrap, &to_cbor(&key), entropy);
        self.write(PASSPHRASE_KEY, &sealed)?;
        Ok(key)
    }

    pub fn open_with_passphrase(&self, passphrase: &str) -> Result<Unlocked, String> {
        let sealed = self.read(PASSPHRASE_KEY)?;
        let (plain, wrap) = vault::open_with_passphrase(&sealed, KEY_FILE, passphrase).map_err(|e| match e {
            vault::VaultError::WrongKeyOrDamaged => "That passphrase is not right.".to_string(),
            other => format!("The key file cannot be read: {other}."),
        })?;
        if let Some(file) = from_cbor::<KeyFile>(&plain) {
            return Ok(Unlocked { key: file.key, old: file.old, wrap });
        }
        let key = from_cbor(&plain).ok_or_else(|| "The key file is damaged.".to_string())?;
        Ok(Unlocked { key, old: None, wrap })
    }

    /// The first step of changing the passphrase: from here on only the
    /// new passphrase unlocks, and the key file knows both store keys.
    pub fn rekey_begin(&self, passphrase: &str, old: &Key, entropy: &mut impl Entropy) -> Result<Unlocked, String> {
        let key = Key::random(entropy);
        let wrap = Key::from_passphrase(passphrase, Stretch::STORE, entropy).map_err(|e| e.to_string())?;
        let file = KeyFile { key: key.clone(), old: Some(old.clone()) };
        self.write(PASSPHRASE_KEY, &vault::seal(KEY_FILE, b"", &wrap, &to_cbor(&file), entropy))?;
        Ok(Unlocked { key, old: Some(old.clone()), wrap })
    }

    /// Seal every data file under the new key, then drop the old key from
    /// the key file. Safe to run again after being stopped: a file already
    /// under the new key is left as it is.
    pub fn rekey_finish(&self, unlocked: &Unlocked, entropy: &mut impl Entropy) -> Result<(), String> {
        let Some(old) = &unlocked.old else { return Ok(()) };
        let listing = fs::read_dir(&self.dir).map_err(|e| format!("The store cannot be read: {e}."))?;
        for entry in listing.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".tds") {
                continue;
            }
            let sealed = self.read(&name)?;
            if vault::open(&sealed, vault::STORE, &unlocked.key).is_ok() {
                continue;
            }
            let plain = vault::open(&sealed, vault::STORE, old).map_err(|e| format!("{name} cannot be opened: {e}."))?;
            self.write(&name, &vault::seal(vault::STORE, b"", &unlocked.key, &plain, entropy))?;
        }
        let file = KeyFile { key: unlocked.key.clone(), old: None };
        self.write(PASSPHRASE_KEY, &vault::seal(KEY_FILE, b"", &unlocked.wrap, &to_cbor(&file), entropy))
    }

    /// A new store key in the form the platform keystore is to wrap.
    pub fn new_device_key(entropy: &mut impl Entropy) -> Vec<u8> {
        to_cbor(&Key::random(entropy))
    }

    pub fn device_key(raw: &[u8]) -> Result<Key, String> {
        from_cbor(raw).ok_or_else(|| "The device gave back a key that cannot be read.".to_string())
    }

    /// Keep the store key as the platform keystore wrapped it.
    pub fn write_wrapped_key(&self, wrapped: &[u8]) -> Result<(), String> {
        self.write(DEVICE_KEY, wrapped)
    }

    pub fn wrapped_key(&self) -> Result<Vec<u8>, String> {
        self.read(DEVICE_KEY)
    }

    /// Forget a key file written by a set-up that did not finish.
    pub fn discard_keys(&self) {
        let _ = fs::remove_file(self.dir.join(PASSPHRASE_KEY));
        let _ = fs::remove_file(self.dir.join(DEVICE_KEY));
    }

    /// Take everything Top Drawer keeps on this device away. The profile
    /// goes first: without it the device counts as new, whatever is left.
    pub fn erase(&self) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("This device could not be cleared: {e}.");
        match fs::remove_file(self.dir.join(PROFILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(fail(e)),
            _ => {}
        }
        for entry in fs::read_dir(&self.dir).map_err(fail)?.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.ends_with(".tds") || name.ends_with(".tds.new") {
                fs::remove_file(entry.path()).map_err(fail)?;
            }
        }
        self.discard_keys();
        Ok(())
    }

    pub fn has_profile(&self) -> bool {
        self.dir.join(PROFILE).exists()
    }

    pub fn load_profile(&self, key: &Key) -> Result<Profile, String> {
        let plain = self.open(PROFILE, key)?;
        from_cbor(&plain).ok_or_else(|| "The profile is damaged.".to_string())
    }

    pub fn save_profile(&self, key: &Key, profile: &Profile, entropy: &mut impl Entropy) -> Result<(), String> {
        self.write(PROFILE, &vault::seal(vault::STORE, b"", key, &to_cbor(profile), entropy))
    }

    pub fn load_space(&self, key: &Key, id: SpaceId) -> Result<Replica, String> {
        let plain = self.open(&space_file(id), key)?;
        Replica::load(&plain).ok_or_else(|| "A space on this device is damaged or from another version.".to_string())
    }

    pub fn save_space(&self, key: &Key, replica: &Replica, entropy: &mut impl Entropy) -> Result<(), String> {
        let sealed = vault::seal(vault::STORE, b"", key, &replica.save(), entropy);
        self.write(&space_file(replica.space()), &sealed)
    }

    /// Take a space off this device, with the files attached in it.
    pub fn delete_space(&self, id: SpaceId) -> Result<(), String> {
        fs::remove_file(self.dir.join(space_file(id))).map_err(|e| format!("The space could not be removed: {e}."))?;
        for blob in self.blobs(id) {
            self.delete_blob(id, blob);
        }
        Ok(())
    }

    // ---- attached files ---------------------------------------------------

    pub fn has_blob(&self, space: SpaceId, id: BlobId) -> bool {
        self.dir.join(blob_file(space, id)).exists()
    }

    pub fn read_blob(&self, key: &Key, space: SpaceId, id: BlobId) -> Option<Vec<u8>> {
        self.open(&blob_file(space, id), key).ok()
    }

    pub fn write_blob(&self, key: &Key, space: SpaceId, id: BlobId, bytes: &[u8], entropy: &mut impl Entropy) -> Result<(), String> {
        self.write(&blob_file(space, id), &vault::seal(vault::STORE, b"", key, bytes, entropy))
    }

    pub fn delete_blob(&self, space: SpaceId, id: BlobId) {
        let _ = fs::remove_file(self.dir.join(blob_file(space, id)));
    }

    /// The attached files held for a space.
    pub fn blobs(&self, space: SpaceId) -> Vec<BlobId> {
        let prefix = format!("file-{space}-");
        let Ok(listing) = fs::read_dir(&self.dir) else { return Vec::new() };
        listing
            .flatten()
            .filter_map(|e| e.file_name().to_string_lossy().strip_prefix(&prefix)?.strip_suffix(".tds")?.parse().ok())
            .collect()
    }

    /// Remove attached files that nothing in the space refers to any more.
    pub fn sweep(&self, replica: &Replica) {
        let live = replica.state().live_blobs();
        for id in self.blobs(replica.space()) {
            if !live.contains(&id) {
                self.delete_blob(replica.space(), id);
            }
        }
    }

    fn open(&self, name: &str, key: &Key) -> Result<Vec<u8>, String> {
        let sealed = self.read(name)?;
        vault::open(&sealed, vault::STORE, key).map_err(|e| format!("{name} cannot be opened: {e}."))
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        fs::read(self.dir.join(name)).map_err(|e| format!("{name} cannot be read: {e}."))
    }

    /// Written under another name and renamed, so the file is replaced
    /// completely or not at all.
    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("{name} cannot be saved: {e}.");
        fs::create_dir_all(&self.dir).map_err(fail)?;
        let tmp = self.dir.join(format!("{name}.new"));
        {
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut f = options.open(&tmp).map_err(fail)?;
            f.write_all(bytes).map_err(fail)?;
            f.sync_all().map_err(fail)?;
        }
        fs::rename(&tmp, self.dir.join(name)).map_err(fail)
    }
}

fn blob_file(space: SpaceId, id: BlobId) -> String {
    format!("file-{space}-{id}.tds")
}

/// One space's attached files, for the core to read when it makes a file
/// to send.
pub struct Shelf<'a> {
    pub store: &'a Store,
    pub key: &'a Key,
    pub space: SpaceId,
}

impl Blobs for Shelf<'_> {
    fn has(&self, id: &BlobId) -> bool {
        self.store.has_blob(self.space, *id)
    }
    fn get(&self, id: &BlobId) -> Option<Vec<u8>> {
        self.store.read_blob(self.key, self.space, *id)
    }
    fn put(&mut self, _: BlobId, _: &[u8]) {}
}

/// The same, for the core to put arriving files into.
pub struct Intake<'a, E: Entropy> {
    pub shelf: Shelf<'a>,
    pub entropy: &'a mut E,
}

impl<E: Entropy> Blobs for Intake<'_, E> {
    fn has(&self, id: &BlobId) -> bool {
        self.shelf.has(id)
    }
    fn get(&self, id: &BlobId) -> Option<Vec<u8>> {
        self.shelf.get(id)
    }
    fn put(&mut self, id: BlobId, bytes: &[u8]) {
        // One that cannot be written is still wanted, and is asked for again.
        let _ = self.shelf.store.write_blob(self.shelf.key, self.shelf.space, id, bytes, self.entropy);
    }
}

fn space_file(id: SpaceId) -> String {
    format!("{id}.tds")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A change of passphrase stopped at any point is finished by the next
    /// unlock, and never leaves a file that neither key opens.
    #[test]
    fn a_change_of_passphrase_that_was_interrupted() {
        let dir = std::env::temp_dir().join(format!("topdrawer-rekey-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = Store::new(&dir);
        let mut entropy = OsEntropy;
        let old = store.create_with_passphrase("the old one", &mut entropy).unwrap();
        let profile = Profile { version: 1, person: "Bob".into(), device: "Laptop".into(), spaces: vec![], joining: None, backup_key: None, moving: None, moved: None };
        store.save_profile(&old, &profile, &mut entropy).unwrap();
        let sealed = |key: &Key, entropy: &mut OsEntropy| vault::seal(vault::STORE, b"", key, b"a space", entropy);
        store.write("one.tds", &sealed(&old, &mut entropy)).unwrap();
        store.write("two.tds", &sealed(&old, &mut entropy)).unwrap();

        // Stopped straight after the key file is written: no data file moved.
        let begun = store.rekey_begin("the new one", &old, &mut entropy).unwrap();
        assert!(store.open_with_passphrase("the old one").is_err());
        // Or part way: one file is already under the new key.
        store.write("one.tds", &sealed(&begun.key, &mut entropy)).unwrap();

        // The next unlock sees the unfinished change and completes it.
        let again = store.open_with_passphrase("the new one").unwrap();
        assert!(again.key == begun.key && again.old.as_ref() == Some(&old));
        store.rekey_finish(&again, &mut entropy).unwrap();
        for name in ["one.tds", "two.tds", PROFILE] {
            let bytes = store.read(name).unwrap();
            assert!(vault::open(&bytes, vault::STORE, &again.key).is_ok(), "{name} under the new key");
            assert!(vault::open(&bytes, vault::STORE, &old).is_err(), "{name} no longer under the old key");
        }
        assert_eq!(store.load_profile(&again.key).unwrap().person, "Bob");
        // And the old key is gone from the key file.
        assert!(store.open_with_passphrase("the new one").unwrap().old.is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
