//! Backups (SPEC.md §8): the recovery words, one file holding every space
//! on this device, restoring from it, and copies kept by other people.
//!
//! The core makes one backup file per space. Here they travel together:
//!
//! ```text
//! "TDA1"                 an archive
//! count   4              how many files follow            (big-endian)
//! then, for each:  length 4, the file
//! ```
//!
//! The first file is the names this device gives its spaces, sealed under
//! the same key (kind `TDN1`); then the core's backups (`TDB1`); then each
//! attached file, sealed under the same key (kind `TDF1`), with the space
//! and the file's hash as its bound-in extra.
//! A single `TDB1` file, such as one handed back by someone who kept it, is
//! accepted wherever an archive is.

use crate::people::qr;
use crate::store::{SpaceEntry, Store};
use crate::{id_of, who, Open, Res};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use topdrawer_core::backup::info;
use topdrawer_core::crypto::{b64_decode, b64_encode};
use topdrawer_core::vault::{self, Key, Stretch, VaultError};
use topdrawer_core::{Entropy, Replica, ReplicaId, SpaceId};

const ARCHIVE: [u8; 4] = *b"TDA1";
const NAMES: [u8; 4] = *b"TDN1";
const FILE: [u8; 4] = *b"TDF1";
const WORDS: usize = 5;
const WRONG_WORDS: &str = "Those are not the words this backup was made with.";
const NOT_A_BACKUP: &str = "That is not a Top Drawer backup.";

pub(crate) fn call(
    command: &str,
    args: &Json,
    now: u64,
    open: &mut Open,
    store: &Store,
    entropy: &mut impl Entropy,
) -> Option<Res<Json>> {
    Some(match command {
        // Shown once. Nothing is kept until `words_set` says they are written down.
        "words_new" => {
            let words = vault::new_phrase(WORDS, entropy);
            Ok(json!({ "qr": qr(&words), "words": words }))
        }
        "words_set" => words_set(args, open, store, entropy),
        "words_check" => words_check(args, open),
        "backup" => backup(args, now, open, store, entropy),
        "restore_read" => restore_read(args, open),
        "restore" => restore(args, now, open, store, entropy),
        "keep" => keep(args, now, open, store, entropy),
        "kept" => kept(args, open),
        "kept_file" => kept_file(args, open),
        "withdraw" => withdraw(args, now, open, store, entropy),
        _ => return None,
    })
}

pub(crate) fn is_backup(bytes: &[u8]) -> bool {
    bytes.starts_with(&ARCHIVE) || vault::is(bytes, vault::BACKUP)
}

fn total(replica: &Replica) -> u64 {
    replica.have().iter().map(|(_, n)| n).sum()
}

/// For the overview: whether there are recovery words, and how stale the
/// newest backup is.
pub(crate) fn status(open: &Open) -> Json {
    let mut behind = 0;
    let mut newest: Option<(u64, &str)> = None;
    for replica in open.spaces.values() {
        behind += replica.changes_since_backup().unwrap_or_else(|| total(replica));
        if let Some(last) = replica.last_backup() {
            if newest.is_none_or(|(made, _)| last.made > made) {
                newest = Some((last.made, &last.destination));
            }
        }
    }
    json!({
        "words": open.profile.backup_key.is_some(),
        "made": newest.map(|n| n.0),
        "where": newest.map(|n| n.1).filter(|w| !w.is_empty()),
        "behind": behind,
    })
}

fn words(args: &Json) -> Res<String> {
    let words = args.get("words").and_then(Json::as_str).unwrap_or_default().trim().to_string();
    if words.is_empty() {
        return Err("Type the recovery words.".into());
    }
    if !vault::phrase_words_known(&words) {
        return Err("One of those is not a word Top Drawer uses. Check the spelling.".into());
    }
    Ok(words)
}

fn words_set(args: &Json, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let words = words(args)?;
    if words.split_whitespace().count() != WORDS {
        return Err(format!("There should be {WORDS} words."));
    }
    let key = Key::from_passphrase(&words, Stretch::BACKUP, entropy).map_err(|e| e.to_string())?;
    open.profile.backup_key = Some(key);
    store.save_profile(&open.key, &open.profile, entropy)?;
    Ok(Json::Null)
}

/// Whether these are the words in use: to check they were written down
/// correctly, and to show the emergency sheet again.
fn words_check(args: &Json, open: &Open) -> Res<Json> {
    let words = words(args)?;
    let key = open.profile.backup_key.as_ref().ok_or("This device has no recovery words yet.")?;
    if !key.matches(&words) {
        return Err("Those are not this device's recovery words.".into());
    }
    Ok(json!({ "qr": qr(&words) }))
}

fn key(open: &Open) -> Res<Key> {
    open.profile.backup_key.clone().ok_or_else(|| "Choose your recovery words first.".to_string())
}

/// One file holding every space on this device.
fn backup(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let key = key(open)?;
    let place = args.get("where").and_then(Json::as_str).unwrap_or_default().trim().to_string();
    let mut names: Vec<(String, String)> = Vec::new();
    let mut files: BTreeMap<SpaceId, Vec<u8>> = BTreeMap::new();
    for entry in &open.profile.spaces {
        let Some(replica) = open.spaces.get_mut(&entry.id) else { continue };
        replica.set_backup_key(key.clone());
        let file = replica.backup(&place, now, entropy).ok_or("The backup could not be made.")?;
        names.push((entry.id.to_string(), entry.name.clone()));
        files.insert(entry.id, file);
    }
    // Copies this device has put in other people's keeping are renewed too.
    let mut renew: Vec<(SpaceId, SpaceId, String)> = Vec::new();
    for (holder, replica) in &open.spaces {
        for k in replica.kept().into_iter().filter(|k| k.by == replica.id() && files.contains_key(&k.space)) {
            renew.push((*holder, k.space, k.label));
        }
    }
    for (holder, of, label) in renew {
        if let Some(replica) = open.spaces.get_mut(&holder).filter(|r| r.is_member()) {
            replica.keep(&files[&of], &label, now);
        }
    }
    for id in open.spaces.keys() {
        open.persist(store, entropy, *id)?;
    }

    let mut plain = Vec::new();
    ciborium::into_writer(&names, &mut plain).expect("writing to memory cannot fail");
    let mut parts = vec![vault::seal(NAMES, b"", &key, &plain, entropy)];
    parts.extend(open.profile.spaces.iter().filter_map(|e| files.remove(&e.id)));
    // What is attached, those files that have arrived here.
    for entry in &open.profile.spaces {
        let Some(replica) = open.spaces.get(&entry.id) else { continue };
        for hash in replica.state().live_blobs() {
            if let Some(bytes) = store.read_blob(&open.key, entry.id, hash) {
                let mut extra = entry.id.0.to_vec();
                extra.extend_from_slice(&hash.0);
                parts.push(vault::seal(FILE, &extra, &key, &bytes, entropy));
            }
        }
    }
    let mut archive = ARCHIVE.to_vec();
    archive.extend_from_slice(&(parts.len() as u32).to_be_bytes());
    for part in parts {
        archive.extend_from_slice(&(part.len() as u32).to_be_bytes());
        archive.extend_from_slice(&part);
    }
    Ok(json!({ "data": b64_encode(&archive), "spaces": names.len() }))
}

/// The attached files in an archive.
fn attached(bytes: &[u8]) -> Vec<&[u8]> {
    let Some(mut rest) = bytes.strip_prefix(&ARCHIVE) else { return Vec::new() };
    let mut take = |n: usize| -> Option<&[u8]> {
        let (head, tail) = rest.split_at_checked(n)?;
        rest = tail;
        Some(head)
    };
    let mut found = Vec::new();
    let Some(count) = take(4).and_then(|c| c.try_into().ok()).map(u32::from_be_bytes) else { return found };
    for _ in 0..count {
        let Some(part) = take(4).and_then(|l| l.try_into().ok()).map(u32::from_be_bytes).and_then(|len| take(len as usize)) else { break };
        if vault::is(part, FILE) {
            found.push(part);
        }
    }
    found
}

/// The backups in a file, and the sealed names if it is an archive.
fn parts(bytes: &[u8]) -> Option<(Option<&[u8]>, Vec<&[u8]>)> {
    if vault::is(bytes, vault::BACKUP) {
        return Some((None, vec![bytes]));
    }
    let mut rest = bytes.strip_prefix(&ARCHIVE)?;
    let mut take = |n: usize| -> Option<&[u8]> {
        let (head, tail) = rest.split_at_checked(n)?;
        rest = tail;
        Some(head)
    };
    let count = u32::from_be_bytes(take(4)?.try_into().ok()?);
    let mut all = Vec::new();
    for _ in 0..count {
        let len = u32::from_be_bytes(take(4)?.try_into().ok()?) as usize;
        all.push(take(len)?);
    }
    let names = *all.first()?;
    let files: Vec<&[u8]> = all[1..].iter().copied().filter(|f| vault::is(f, vault::BACKUP)).collect();
    (!files.is_empty()).then_some((Some(names), files))
}

fn wrong(e: VaultError) -> String {
    match e {
        VaultError::WrongKeyOrDamaged => WRONG_WORDS.to_string(),
        other => format!("The backup cannot be read: {other}."),
    }
}

/// The names in an archive; also proves the words are right.
fn names(sealed: Option<&[u8]>, first: &[u8], words: &str) -> Res<BTreeMap<String, String>> {
    match sealed {
        Some(sealed) => {
            let (plain, _) = vault::open_with_passphrase(sealed, NAMES, words).map_err(wrong)?;
            let list: Vec<(String, String)> = topdrawer_core::from_cbor(&plain).ok_or(NOT_A_BACKUP)?;
            Ok(list.into_iter().collect())
        }
        None => {
            vault::open_with_passphrase(first, vault::BACKUP, words).map_err(wrong)?;
            Ok(BTreeMap::new())
        }
    }
}

fn file(args: &Json) -> Res<Vec<u8>> {
    args.get("data").and_then(Json::as_str).and_then(b64_decode).filter(|b| is_backup(b)).ok_or_else(|| NOT_A_BACKUP.to_string())
}

/// What a backup holds, once the words open it.
fn restore_read(args: &Json, open: &Open) -> Res<Json> {
    let bytes = file(args)?;
    let words = words(args)?;
    let (sealed, files) = parts(&bytes).ok_or(NOT_A_BACKUP)?;
    let names = names(sealed, files[0], &words)?;
    let list: Vec<Json> = files
        .iter()
        .filter_map(|f| info(f))
        .map(|i| {
            json!({
                "id": i.space.to_string(),
                "name": names.get(&i.space.to_string()),
                "made": i.made,
                "changes": i.changes,
                // Still on this device: restoring would make a second copy.
                "here": open.spaces.contains_key(&i.space),
            })
        })
        .collect();
    Ok(json!(list))
}

/// Each chosen space comes back as a new space with this device as its only
/// member (SPEC.md §8.2); the people it was shared with must be let in again.
fn restore(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let bytes = file(args)?;
    let words = words(args)?;
    let (sealed, files) = parts(&bytes).ok_or(NOT_A_BACKUP)?;
    let names = names(sealed, files[0], &words)?;
    let wanted: Vec<&str> =
        args.get("spaces").and_then(Json::as_array).map(|a| a.iter().filter_map(Json::as_str).collect()).unwrap_or_default();
    // The key the words give, to open the attached files without working
    // it out again for each.
    let key = sealed.and_then(|s| vault::open_with_passphrase(s, NAMES, &words).ok()).map(|(_, key)| key);
    let attached = attached(&bytes);
    let mut made = Vec::new();
    for f in files {
        let Some(old) = info(f).map(|i| i.space.to_string()) else { continue };
        if !wanted.contains(&old.as_str()) {
            continue;
        }
        let replica = Replica::restore(f, &words, &open.profile.person, &open.profile.device, now, entropy).map_err(wrong)?;
        let mut name = names.get(&old).cloned().unwrap_or_else(|| "Restored".to_string());
        // A new device starts with one empty space. If the backup has one
        // of the same name, it takes that one's place.
        let empty = |id: &SpaceId| open.spaces.get(id).is_some_and(|r| r.peers().is_empty() && r.state().items().next().is_none());
        if let Some(same) = open.profile.spaces.iter().find(|s| s.name == name).map(|s| s.id) {
            if empty(&same) {
                open.profile.spaces.retain(|s| s.id != same);
                open.spaces.remove(&same);
                store.delete_space(same)?;
            } else {
                name.push_str(" (restored)");
            }
        }
        // The same words go on protecting this device's backups.
        if open.profile.backup_key.is_none() {
            open.profile.backup_key = replica.backup_key().cloned();
        }
        let id = replica.space();
        store.save_space(&open.key, &replica, entropy)?;
        if let (Some(key), Ok(was)) = (&key, old.parse::<SpaceId>()) {
            let live = replica.state().live_blobs();
            for part in &attached {
                let Ok(extra) = vault::extra(part, FILE) else { continue };
                let Some(hash) = extra.strip_prefix(&was.0[..]).and_then(|h| <[u8; 32]>::try_from(h).ok()).map(topdrawer_core::BlobId) else { continue };
                if !live.contains(&hash) {
                    continue;
                }
                if let Ok(file) = vault::open(part, FILE, key) {
                    store.write_blob(&open.key, id, hash, &file, entropy)?;
                }
            }
        }
        open.spaces.insert(id, replica);
        open.profile.spaces.push(SpaceEntry { id, name, sent: 0, owed_files: 0, owed_changes: 0 });
        made.push(id.to_string());
    }
    if made.is_empty() {
        return Err("Choose at least one space to bring back.".into());
    }
    store.save_profile(&open.key, &open.profile, entropy)?;
    Ok(json!(made))
}

// ---- copies kept by the other people in a space (SPEC.md §8.3) ------------

/// Put a backup of each space that is on this device alone into a shared
/// space, where the others' devices will hold it. They cannot read it.
fn keep(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let key = key(open)?;
    let holder: SpaceId = id_of(args, "space")?;
    let holder_name = open.name(holder).to_string();
    if !open.space(args)?.is_member() || open.space(args)?.peers().is_empty() {
        return Err("Nobody else is in this space to keep a copy.".into());
    }
    let alone: Vec<(SpaceId, String)> = open
        .profile
        .spaces
        .iter()
        .filter(|e| e.id != holder && open.spaces.get(&e.id).is_some_and(|r| r.peers().is_empty()))
        .map(|e| (e.id, e.name.clone()))
        .collect();
    if alone.is_empty() {
        return Err("Everything on this device is already shared with someone, so their devices have it.".into());
    }
    let mut files = Vec::new();
    for (id, name) in &alone {
        let replica = open.spaces.get_mut(id).ok_or("No such space on this device.")?;
        replica.set_backup_key(key.clone());
        let file = replica.backup(&format!("the others in {holder_name}"), now, entropy).ok_or("The backup could not be made.")?;
        files.push((file, name.clone()));
        open.persist(store, entropy, *id)?;
    }
    let replica = open.space_mut(args)?;
    for (file, name) in &files {
        replica.keep(file, name, now);
    }
    open.persist(store, entropy, holder)?;
    Ok(json!(alone.len()))
}

fn kept(args: &Json, open: &Open) -> Res<Json> {
    let space = open.space(args)?;
    let list: Vec<Json> = space
        .kept()
        .into_iter()
        .map(|k| {
            json!({
                "of": k.space.to_string(),
                "by": who(space, k.by),
                "by_id": k.by.to_string(),
                "mine": k.by == space.id(),
                "label": k.label,
                "made": k.info.map(|i| i.made),
                "bytes": k.bytes,
                "held": k.held_by.len(),
                "waiting": k.not_yet.len(),
            })
        })
        .collect();
    Ok(json!(list))
}

/// The file itself, to hand back to whoever it belongs to.
fn kept_file(args: &Json, open: &Open) -> Res<Json> {
    let space = open.space(args)?;
    let of: SpaceId = id_of(args, "of")?;
    let by: ReplicaId = id_of(args, "by")?;
    let file = space.kept_file(of, by).ok_or("That backup is no longer kept here.")?;
    Ok(json!({ "data": b64_encode(file) }))
}

fn withdraw(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let of: SpaceId = id_of(args, "of")?;
    open.space_mut(args)?.withdraw(of, now);
    open.persist(store, entropy, id_of(args, "space")?)?;
    Ok(Json::Null)
}
