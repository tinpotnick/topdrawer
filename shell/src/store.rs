//! The files on the device and the key that locks them.
//!
//! ```text
//! key.tdk       the store key, sealed under a passphrase            (or)
//! key.dev       the store key, wrapped by the platform keystore
//! profile.tds   who this is, and the spaces in display order
//! <space>.tds   one replica: its keys, log and state
//! ```
//!
//! Every `.tds` file is a sealed file (SPEC.md §8.2) under the store key.
//! The store key is random; the passphrase or the keystore only unwraps it,
//! so changing how the device unlocks never rewrites the data.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use topdrawer_core::vault::{self, Key, Stretch};
use topdrawer_core::{Card, Entropy, Joining, Replica, SpaceId};

/// The store key sealed under a passphrase.
const KEY_FILE: [u8; 4] = *b"TDK1";
const PASSPHRASE_KEY: &str = "key.tdk";
const DEVICE_KEY: &str = "key.dev";
const PROFILE: &str = "profile.tds";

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
    ciborium::from_reader(bytes).ok()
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

    pub fn open_with_passphrase(&self, passphrase: &str) -> Result<Key, String> {
        let sealed = self.read(PASSPHRASE_KEY)?;
        let (plain, _) = vault::open_with_passphrase(&sealed, KEY_FILE, passphrase).map_err(|e| match e {
            vault::VaultError::WrongKeyOrDamaged => "That passphrase is not right.".to_string(),
            other => format!("The key file cannot be read: {other}."),
        })?;
        from_cbor(&plain).ok_or_else(|| "The key file is damaged.".to_string())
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

    /// Take a space off this device.
    pub fn delete_space(&self, id: SpaceId) -> Result<(), String> {
        fs::remove_file(self.dir.join(space_file(id))).map_err(|e| format!("The space could not be removed: {e}."))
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

fn space_file(id: SpaceId) -> String {
    format!("{id}.tds")
}
