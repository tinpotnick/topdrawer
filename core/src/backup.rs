//! Backup files, restoring from one, and holding one for someone else
//! (SPEC.md §8).
//!
//! A backup is a [`vault`] file of kind `TDB1`. The part anyone can read:
//!
//! ```text
//! space    16  the space it is a backup of
//! made     8   unix milliseconds                        (big-endian)
//! changes  8   how many changes it holds, for comparing two backups
//! ```
//!
//! Inside: DEFLATE(CBOR(the data and its levels)). No private keys and no
//! ratchet state.

use crate::crypto::Entropy;
use crate::ids::Blob;
use crate::replica::{from_cbor, to_cbor, BackupRecord};
use crate::vault::{self, Key, VaultError};
use crate::{LevelVector, OpBody, Replica, ReplicaId, SpaceId, State};
use serde::{Deserialize, Serialize};

const INFO: usize = 16 + 8 + 8;
const MAX_BODY: usize = 256 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Contents {
    space: SpaceId,
    at: LevelVector,
    state: State,
}

/// What a backup file says about itself without being opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BackupInfo {
    pub space: SpaceId,
    pub made: u64,
    pub changes: u64,
}

/// Read the label on a backup file.
pub fn info(file: &[u8]) -> Option<BackupInfo> {
    let extra = vault::extra(file, vault::BACKUP).ok()?;
    if extra.len() != INFO {
        return None;
    }
    let be64 = |at: usize| u64::from_be_bytes(extra[at..at + 8].try_into().expect("8 bytes"));
    Some(BackupInfo { space: SpaceId(extra[..16].try_into().expect("16 bytes")), made: be64(16), changes: be64(24) })
}

/// A backup this space is holding for another one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KeptBackup {
    pub space: SpaceId,
    /// The device that put it here.
    pub by: ReplicaId,
    pub label: String,
    pub info: Option<BackupInfo>,
    pub bytes: usize,
    /// Other current members known to hold this copy.
    pub held_by: Vec<ReplicaId>,
    /// Current members not yet known to hold it.
    pub not_yet: Vec<ReplicaId>,
}

fn total(v: &LevelVector) -> u64 {
    v.iter().map(|(_, n)| n).sum()
}

impl Replica {
    /// Give this replica the key its backups are made with: derive it once
    /// from the recovery phrase, when the phrase is first shown.
    pub fn set_backup_key(&mut self, key: Key) {
        self.backup_key = Some(key);
    }

    pub fn backup_key(&self) -> Option<&Key> {
        self.backup_key.as_ref()
    }

    /// Make a backup file, and note where the user said it was going.
    /// `None` if no backup key has been set.
    pub fn backup(&mut self, destination: &str, now: u64, entropy: &mut impl Entropy) -> Option<Vec<u8>> {
        let key = self.backup_key.clone()?;
        let at = self.have();
        let mut label = Vec::with_capacity(INFO);
        label.extend_from_slice(&self.space.0);
        label.extend_from_slice(&now.to_be_bytes());
        label.extend_from_slice(&total(&at).to_be_bytes());
        // Backups held here for other spaces are theirs to back up.
        let contents = Contents { space: self.space, at: at.clone(), state: self.state.without_kept() };
        let plain = miniz_oxide::deflate::compress_to_vec(&to_cbor(&contents), 6);
        let file = vault::seal(vault::BACKUP, &label, &key, &plain, entropy);
        self.last_backup = Some(BackupRecord { made: now, destination: destination.into(), at });
        Some(file)
    }

    pub fn last_backup(&self) -> Option<&BackupRecord> {
        self.last_backup.as_ref()
    }

    /// How many changes have been made or received since the last backup.
    /// `None` if there has never been one.
    pub fn changes_since_backup(&self) -> Option<u64> {
        let last = self.last_backup.as_ref()?;
        Some(self.have().iter().map(|(r, n)| n.saturating_sub(last.at.get(r))).sum())
    }

    /// Start a new space from a backup file. Always a new space with this
    /// device as its first member, never a resumed identity: the old
    /// replicas' sequence numbers and key chains must not be reused. The
    /// same recovery phrase goes on protecting the new space's backups.
    pub fn restore(
        file: &[u8],
        phrase: &str,
        person: &str,
        device: &str,
        now: u64,
        entropy: &mut impl Entropy,
    ) -> Result<Replica, VaultError> {
        let (plain, key) = vault::open_with_passphrase(file, vault::BACKUP, phrase)?;
        let body = miniz_oxide::inflate::decompress_to_vec_with_limit(&plain, MAX_BODY)
            .map_err(|_| VaultError::WrongKeyOrDamaged)?;
        let mut contents: Contents = from_cbor(&body).ok_or(VaultError::WrongKeyOrDamaged)?;
        contents.state.resolve();

        let mut r = Replica::found(person, device, now, entropy);
        let carried = contents.state.carried_over();
        // New changes must be later than anything carried over.
        r.lamport = r.lamport.max(carried.max_lamport());
        r.state.merge_content(&carried);
        r.backup_key = Some(Key::from_passphrase(phrase, key.stretch(), entropy)?);
        Ok(r)
    }

    /// Put a backup file of another space into this one, so every member's
    /// device holds a copy. It replaces the one this device put here before
    /// for the same space. The members cannot read it.
    pub fn keep(&mut self, file: &[u8], label: &str, now: u64) -> Option<BackupInfo> {
        let info = info(file)?;
        self.author(OpBody::Keep { space: info.space, label: label.into(), file: Blob(file.to_vec()) }, now);
        Some(info)
    }

    /// Take back what this device put here for a space.
    pub fn withdraw(&mut self, space: SpaceId, now: u64) {
        self.author(OpBody::Keep { space, label: String::new(), file: Blob(Vec::new()) }, now);
    }

    /// Backups held in this space for others, newest first.
    pub fn kept(&self) -> Vec<KeptBackup> {
        let peers = self.peers();
        let mut out: Vec<KeptBackup> = self
            .state
            .kept()
            .map(|(space, by, k)| {
                let has = |p: &ReplicaId| *p == by || self.known.get(p).is_some_and(|kn| kn.vector.get(by) >= k.seq);
                let (held_by, not_yet) = peers.iter().copied().partition(has);
                KeptBackup {
                    space,
                    by,
                    label: k.label.clone(),
                    info: info(&k.file.0),
                    bytes: k.file.0.len(),
                    held_by,
                    not_yet,
                }
            })
            .collect();
        out.sort_by_key(|k| std::cmp::Reverse(k.info.map_or(0, |i| i.made)));
        out
    }

    /// The file itself, to hand back to its owner.
    pub fn kept_file(&self, space: SpaceId, by: ReplicaId) -> Option<&[u8]> {
        self.state.kept().find(|(s, b, _)| *s == space && *b == by).map(|(_, _, k)| k.file.0.as_slice())
    }
}
