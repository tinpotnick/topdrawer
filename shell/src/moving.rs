//! Moving to a new device (SPEC.md §7.8): everything on this device, every
//! space, handed to the device that takes over from it.
//!
//! The new device shows a code; the old one scans it, lets the new one into
//! every space as another device of the same person, and makes one file of
//! the welcomes. It then shows a code of its own, which ties that file to
//! its screen. The new device scans it, opens the file, and removes the old
//! device from every space.

use crate::people::{qr, say};
use crate::store::{Moved, PendingMove, SpaceEntry, Store};
use crate::{text, Open, Res};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use topdrawer_core::crypto::{b64_decode, b64_encode, sha256};
use topdrawer_core::vault::Key;
use topdrawer_core::wire;
use topdrawer_core::{Blob, BlobId, Card, Entropy, Invite, Joining, Replica, SpaceId};

/// The word the new device's code starts with (`TDMOVE:2:…`): an invite,
/// under another name so that it is not taken for a code to join a space.
const SHOWN_BY_NEW: &str = "move";
const SHOWN_BY_OLD: &str = "tdfrom:1:";

/// What the file holds, once opened.
#[derive(Serialize, Deserialize)]
struct Contents {
    person: String,
    device: String,
    /// The key the old device's backups were made with, so the same
    /// recovery words go on working.
    backup_key: Option<Key>,
    spaces: Vec<Part>,
}

#[derive(Serialize, Deserialize)]
struct Part {
    /// The old device's own name for the space.
    name: String,
    /// Who the welcome is from: what a joining device would have scanned.
    card: Card,
    welcome: Blob,
    /// The files attached in the space, those the old device holds.
    #[serde(default)]
    files: Vec<(BlobId, Blob)>,
}

pub(crate) fn call(
    command: &str,
    args: &Json,
    now: u64,
    open: &mut Open,
    store: &Store,
    entropy: &mut impl Entropy,
) -> Option<Res<Json>> {
    Some(match command {
        "move_start" => start(args, open, store, entropy),
        "move_check" => check(args, open, store, entropy),
        "move_cancel" => {
            open.profile.moving = None;
            store.save_profile(&open.key, &open.profile, entropy).map(|()| Json::Null)
        }
        "move_read" => read(args, open),
        "move_make" => make(args, now, open, store, entropy),
        "move_undo" => undo(now, open, store, entropy),
        _ => return None,
    })
}

// ---- on the new device -----------------------------------------------------

/// Show this device's code, making one if none is waiting.
fn start(args: &Json, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let fresh = args.get("fresh").and_then(Json::as_bool).unwrap_or(false);
    if open.profile.moving.is_none() || fresh {
        let joining = Joining::new(&open.profile.person, &open.profile.device, entropy);
        open.profile.moving = Some(PendingMove { joining, check: None });
        store.save_profile(&open.key, &open.profile, entropy)?;
    }
    Ok(view(open))
}

pub(crate) fn view(open: &Open) -> Json {
    let Some(pending) = &open.profile.moving else { return Json::Null };
    let code = pending.joining.invite().to_text_as(SHOWN_BY_NEW);
    json!({ "qr": qr(&code), "code": code, "scanned": pending.check.is_some() })
}

/// Take in the code the old device shows once it has made the file.
fn check(args: &Json, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let code = text(args, "code")?;
    let sum = code.trim().strip_prefix(SHOWN_BY_OLD).and_then(b64_decode).filter(|s| s.len() == 32).ok_or_else(|| {
        if Invite::from_text_as(SHOWN_BY_NEW, &code).is_some() {
            "That is the code this device shows. Scan the one the old device shows after it has scanned this one."
        } else {
            "That is not the code the old device shows. On the old device, choose “Move to a new device” and scan this device’s code first."
        }
    })?;
    let pending = open.profile.moving.as_mut().ok_or("Start the move on this device before scanning the old device’s code.")?;
    pending.check = Some(sum);
    store.save_profile(&open.key, &open.profile, entropy)?;
    Ok(view(open))
}

/// Open the file from the old device: every space arrives, and the old
/// device is removed from each.
pub(crate) fn take(file: &[u8], now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let pending = open
        .profile
        .moving
        .as_ref()
        .ok_or("This file moves everything from another device to a new one, but this device is not waiting for one. Choose “Move to a new device” here first.")?;
    let sum = pending.check.as_ref().ok_or("Scan the code the old device shows before opening its file.")?;
    if wire::move_check(file).as_slice() != sum.as_slice() {
        return Err("This is not the file the old device made when it showed its code. Nothing was taken from it.".into());
    }
    let plain = pending.joining.open_move(file).map_err(say)?;
    let contents: Contents = topdrawer_core::from_cbor(&plain).ok_or("This file cannot be read. Nothing was taken from it.")?;

    // Everything is opened before anything is kept: all of it or none.
    let mut arrived: Vec<(String, Replica, &[(BlobId, Blob)])> = Vec::new();
    let mut already = Vec::new();
    for part in &contents.spaces {
        if open.spaces.contains_key(&part.card.space) {
            already.push(part.name.clone());
            continue;
        }
        let mut replica = pending.joining.accept(&part.card, &part.welcome.0).map_err(say)?;
        // This device takes the old one's place. The others hear of both
        // from the first file this device sends them.
        replica.remove(part.card.replica, now).map_err(say)?;
        arrived.push((part.name.clone(), replica, &part.files));
    }
    if arrived.is_empty() {
        return Err("Everything in this file is already on this device.".into());
    }

    // A new device starts with one empty space. It makes way.
    let empty: Vec<SpaceId> = open
        .spaces
        .iter()
        .filter(|(_, r)| r.peers().is_empty() && r.state().items().next().is_none())
        .map(|(id, _)| *id)
        .collect();
    open.profile.spaces.retain(|s| !empty.contains(&s.id));
    for id in &empty {
        open.spaces.remove(id);
    }

    let mut list = Vec::new();
    for (mut name, replica, files) in arrived {
        if open.profile.spaces.iter().any(|s| s.name == name) {
            name.push_str(" (moved)");
        }
        let id = replica.space();
        store.save_space(&open.key, &replica, entropy)?;
        let live = replica.state().live_blobs();
        for (hash, bytes) in files {
            if live.contains(hash) && sha256(&[&bytes.0]) == hash.0 {
                store.write_blob(&open.key, id, *hash, &bytes.0, entropy)?;
            }
        }
        list.push(json!({ "id": id.to_string(), "name": name, "shared": !replica.peers().is_empty() }));
        open.spaces.insert(id, replica);
        open.profile.spaces.push(SpaceEntry { id, name, sent: 0, owed_files: 0, owed_changes: 0 });
    }
    if open.profile.backup_key.is_none() {
        open.profile.backup_key = contents.backup_key;
    }
    // The pairing key has done its job and goes with this.
    open.profile.moving = None;
    store.save_profile(&open.key, &open.profile, entropy)?;
    for id in empty {
        let _ = store.delete_space(id);
    }
    Ok(json!({
        "kind": "move",
        "space": list[0]["id"],
        "from": { "person": contents.person, "device": contents.device },
        "spaces": list,
        "already": already,
    }))
}

// ---- on the old device -----------------------------------------------------

fn invite(args: &Json) -> Res<Invite> {
    let code = text(args, "code")?;
    let code = code.trim();
    Invite::from_text_as(SHOWN_BY_NEW, code).ok_or_else(|| {
        if Invite::from_text(code).is_some() {
            "That code is for joining one space. On the new device, choose “Move to a new device” and scan the code it shows then.".to_string()
        } else {
            "That is not the code a new device shows. On the new device, choose “Move to a new device”.".to_string()
        }
    })
}

/// The spaces that would go, and those that cannot.
fn sorted(open: &Open) -> (Vec<&SpaceEntry>, Vec<&SpaceEntry>) {
    open.profile.spaces.iter().partition(|e| open.spaces.get(&e.id).is_some_and(Replica::is_member))
}

/// What would be moved, and to which device.
fn read(args: &Json, open: &Open) -> Res<Json> {
    let invite = invite(args)?;
    let (going, staying) = sorted(open);
    Ok(json!({
        "person": invite.person,
        "device": invite.device,
        "spaces": going.iter().map(|e| json!({
            "name": e.name,
            "shared": open.spaces.get(&e.id).is_some_and(|r| !r.peers().is_empty()),
        })).collect::<Vec<_>>(),
        // This device has been removed from these, so it cannot let another in.
        "left": staying.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
    }))
}

/// Let the new device into every space and make the one file it needs.
fn make(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let invite = invite(args)?;
    let going: Vec<(SpaceId, String)> = sorted(open).0.into_iter().map(|e| (e.id, e.name.clone())).collect();
    if going.is_empty() {
        return Err("There is nothing on this device that can be moved.".into());
    }
    let mut parts = Vec::new();
    for (id, name) in &going {
        let space = open.spaces.get_mut(id).ok_or("No such space on this device.")?;
        // Another device of the same person, in every space.
        let me = space.person(space.id());
        let welcome = space.admit(&invite, me, now, entropy).map_err(say)?;
        let files = space
            .state()
            .live_blobs()
            .into_iter()
            .filter_map(|hash| store.read_blob(&open.key, *id, hash).map(|bytes| (hash, Blob(bytes))))
            .collect();
        parts.push(Part { name: name.clone(), card: space.card(), welcome: Blob(welcome), files });
        // Saved before the welcome leaves: it was sealed with this state.
        open.persist(store, entropy, *id)?;
    }
    let contents = Contents {
        person: open.profile.person.clone(),
        device: open.profile.device.clone(),
        backup_key: open.profile.backup_key.clone(),
        spaces: parts,
    };
    let mut plain = Vec::new();
    ciborium::into_writer(&contents, &mut plain).expect("writing to memory cannot fail");
    let file = wire::seal_move(&invite, &plain, entropy);
    let code = format!("{SHOWN_BY_OLD}{}", b64_encode(&wire::move_check(&file)));

    open.profile.moved = Some(Moved { device: invite.device.clone(), replica: invite.replica, at: now });
    store.save_profile(&open.key, &open.profile, entropy)?;
    Ok(json!({
        "qr": qr(&code),
        "code": code,
        "data": b64_encode(&file),
        "to": { "person": invite.person, "device": invite.device },
        "spaces": going.len(),
    }))
}

pub(crate) fn moved_view(open: &Open) -> Json {
    match &open.profile.moved {
        Some(moved) => json!({ "device": moved.device, "at": moved.at }),
        None => Json::Null,
    }
}

/// The move did not happen: the device that was let in is taken out again,
/// so the file made for it is of no use, and this device carries on.
fn undo(now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let Some(moved) = open.profile.moved.clone() else { return Ok(Json::Null) };
    let ids: Vec<SpaceId> = open.spaces.keys().copied().collect();
    for id in ids {
        let Some(space) = open.spaces.get_mut(&id) else { continue };
        let there = space.state().replicas.get(&moved.replica).is_some_and(|i| i.removed.is_none());
        if space.is_member() && there {
            space.remove(moved.replica, now).map_err(say)?;
            open.persist(store, entropy, id)?;
        }
    }
    open.profile.moved = None;
    store.save_profile(&open.key, &open.profile, entropy)?;
    Ok(Json::Null)
}
