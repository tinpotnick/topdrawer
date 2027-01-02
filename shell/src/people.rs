//! Other devices: pairing (SPEC.md §7.4), who is in a space, and the files
//! that pass between them.
//!
//! Files cross to the interface as base64url text. They are sealed before
//! they get there, so the interface handles nothing it could read.

use crate::store::{Intake, PendingJoin, Shelf, SpaceEntry, Store};
use crate::{id_of, text, who, Open, Res};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use topdrawer_core::crypto::{b64_decode, b64_encode};
use topdrawer_core::wire::{self, Kind};
use topdrawer_core::{Card, Entropy, Invite, Joining, PersonId, ReceiveError, Replica, ReplicaId};

/// Run `command` if it is one of this module's; `None` if it is not.
pub(crate) fn call(
    command: &str,
    args: &Json,
    now: u64,
    open: &mut Open,
    store: &Store,
    entropy: &mut impl Entropy,
) -> Option<Res<Json>> {
    Some(match command {
        "join_start" => join_start(args, open, store, entropy),
        "join_card" => join_card(args, open, store, entropy),
        "join_cancel" => {
            open.profile.joining = None;
            store.save_profile(&open.key, &open.profile, entropy).map(|()| Json::Null)
        }
        "admit_read" => admit_read(args, open),
        "admit" => admit(args, now, open, store, entropy),
        "members" => open.space(args).map(|space| members_view(space, open.name(space.space()))),
        "remove_device" => remove_device(args, now, open, store, entropy),
        "send" => send(args, now, open, store, entropy),
        "open_file" => open_file(args, now, open, store, entropy),
        "peek_file" => Ok(peek_file(args, open)),
        _ => return None,
    })
}

// ---- joining a space -------------------------------------------------------

/// Show this device's invite, making one if none is waiting.
fn join_start(args: &Json, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let fresh = args.get("fresh").and_then(Json::as_bool).unwrap_or(false);
    if open.profile.joining.is_none() || fresh {
        let joining = Joining::new(&open.profile.person, &open.profile.device, entropy);
        open.profile.joining = Some(PendingJoin { joining, card: None });
        store.save_profile(&open.key, &open.profile, entropy)?;
    }
    Ok(join_view(open))
}

pub(crate) fn join_view(open: &Open) -> Json {
    let Some(pending) = &open.profile.joining else { return Json::Null };
    let code = pending.joining.invite().to_text();
    json!({
        "qr": qr(&code),
        "code": code,
        "from": pending.card.as_ref().map(|c| json!({ "person": c.person, "device": c.device })),
    })
}

/// Take in the member's card, scanned off their screen.
fn join_card(args: &Json, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let code = text(args, "code")?;
    let card = Card::from_text(&code).ok_or_else(|| {
        if Invite::from_text(&code).is_some() {
            "That is a joining code, like this device's own. Scan the code the other device shows after it has scanned yours.".to_string()
        } else {
            "That is not a Top Drawer code.".to_string()
        }
    })?;
    if open.spaces.contains_key(&card.space) {
        return Err("This device is already in that space.".into());
    }
    let pending = open.profile.joining.as_mut().ok_or("Start joining before scanning the other device's code.")?;
    pending.card = Some(card);
    store.save_profile(&open.key, &open.profile, entropy)?;
    Ok(join_view(open))
}

// ---- letting a device in ---------------------------------------------------

fn invite(args: &Json) -> Res<Invite> {
    let code = text(args, "code")?;
    Invite::from_text(&code).ok_or_else(|| {
        if Card::from_text(&code).is_some() {
            "That code is for a device that is joining to scan. Scan the code shown on the device you are adding.".to_string()
        } else {
            "That is not a Top Drawer code.".to_string()
        }
    })
}

/// Who an invite is from, and whose device it could be.
fn admit_read(args: &Json, open: &Open) -> Res<Json> {
    let space = open.space(args)?;
    let invite = invite(args)?;
    let me = space.person(space.id());
    let mut people: Vec<Json> = space
        .state()
        .people
        .iter()
        .filter(|(id, _)| space.state().replicas.values().any(|i| i.person == **id && i.removed.is_none()))
        .map(|(id, name)| json!({ "id": id.to_string(), "name": name, "you": Some(*id) == me }))
        .collect();
    people.sort_by_key(|p| p["you"] != true);
    Ok(json!({
        "person": invite.person,
        "device": invite.device,
        "already": space.state().replicas.contains_key(&invite.replica),
        "people": people,
    }))
}

/// Admit the device and make what it needs: this device's card to scan, and
/// the welcome file to send it.
fn admit(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let invite = invite(args)?;
    let person: Option<PersonId> = match args.get("person").and_then(Json::as_str) {
        Some(id) => Some(id.parse().map_err(|_| "That is not a person in this space.")?),
        None => None,
    };
    let space = open.space_mut(args)?;
    if let Some(id) = person {
        if !space.state().people.contains_key(&id) {
            return Err("That is not a person in this space.".into());
        }
    }
    let welcome = space.admit(&invite, person, now, entropy).map_err(say)?;
    let code = space.card().to_text();
    // Saved before the welcome leaves: it was sealed with this state.
    open.persist(store, entropy, id_of(args, "space")?)?;
    Ok(json!({
        "qr": qr(&code),
        "code": code,
        "welcome": b64_encode(&welcome),
        "to": { "person": invite.person, "device": invite.device },
    }))
}

fn remove_device(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let replica: ReplicaId = id_of(args, "replica")?;
    open.space_mut(args)?.remove(replica, now).map_err(say)?;
    open.persist(store, entropy, id_of(args, "space")?)?;
    Ok(Json::Null)
}

// ---- files in and out ------------------------------------------------------

/// Make the file that carries this device's changes to everyone else.
fn send(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let key = open.key.clone();
    let space = open.space_mut(args)?;
    if !space.is_member() {
        return Err("This device has been removed from the space.".into());
    }
    if space.peers().is_empty() {
        return Err("Nobody else is in this space yet.".into());
    }
    let shelf = Shelf { store, key: &key, space: space.space() };
    let bundle = space.seal_with(None, now, entropy, &shelf);
    let made = own_changes(space);
    // The key chain has moved on: that is saved before the file goes anywhere.
    let id = id_of(args, "space")?;
    open.persist(store, entropy, id)?;
    // From here on, only what is made after this file counts as "to send".
    if let Some(entry) = open.profile.spaces.iter_mut().find(|e| e.id == id) {
        entry.sent = made;
        // The file also tells the others what this device has received.
        entry.owed_files = 0;
        entry.owed_changes = 0;
        store.save_profile(&open.key, &open.profile, entropy)?;
    }
    Ok(json!({ "data": b64_encode(&bundle) }))
}

/// Say what a file is without taking it in, and whether it is one this
/// device is waiting for: changes from another device in a space that is
/// here, or the welcome for a join that is under way. A file this device
/// made itself, a backup, and anything else are not.
fn peek_file(args: &Json, open: &Open) -> Json {
    let not = |kind: &str| json!({ "kind": kind, "wanted": false });
    let Some(raw) = args.get("data").and_then(Json::as_str).and_then(b64_decode) else { return not("other") };
    if crate::backup::is_backup(&raw) {
        return not("backup");
    }
    let Some(bytes) = wire::from_any(&raw) else { return not("other") };
    match wire::kind(&bytes) {
        Some(Kind::Welcome) => json!({ "kind": "welcome", "wanted": open.profile.joining.is_some() }),
        Some(Kind::Move) => json!({ "kind": "move", "wanted": open.profile.moving.is_some() }),
        Some(Kind::Bundle) => {
            let Some(sender) = wire::inspect(&bytes).map(|v| v.sender) else { return not("other") };
            let mine = open.spaces.values().any(|r| r.id() == sender);
            let known = open.spaces.values().any(|r| r.peers().contains(&sender));
            json!({ "kind": "changes", "mine": mine, "wanted": known && !mine })
        }
        None => not("other"),
    }
}

/// Take in a file from another device: a welcome, or changes.
fn open_file(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    const NOT_OURS: &str = "That is not a Top Drawer file.";
    let data = args.get("data").and_then(Json::as_str).ok_or(NOT_OURS)?;
    let raw = b64_decode(data).ok_or(NOT_OURS)?;
    if crate::backup::is_backup(&raw) {
        // Opening one needs the recovery words; the interface asks for them.
        return Ok(json!({ "kind": "backup" }));
    }
    let bytes = wire::from_any(&raw).ok_or(NOT_OURS)?;
    match wire::kind(&bytes) {
        Some(Kind::Welcome) => {
            let pending = open
                .profile
                .joining
                .as_ref()
                .ok_or("This file lets a device into a space, but this device is not waiting to join one.")?;
            let card = pending.card.as_ref().ok_or("Scan the other device's code before opening the file it sent.")?;
            let replica = pending.joining.accept(card, &bytes).map_err(say)?;
            let id = replica.space();
            if open.spaces.contains_key(&id) {
                return Err("This device is already in that space.".into());
            }
            let name = format!("With {}", card.person);
            let from = json!({ "person": card.person, "device": card.device });
            store.save_space(&open.key, &replica, entropy)?;
            open.spaces.insert(id, replica);
            open.profile.spaces.push(SpaceEntry { id, name: name.clone(), sent: 0, owed_files: 0, owed_changes: 0 });
            // The pairing key has done its job and goes with this.
            open.profile.joining = None;
            store.save_profile(&open.key, &open.profile, entropy)?;
            Ok(json!({ "kind": "welcome", "space": id.to_string(), "name": name, "from": from }))
        }
        Some(Kind::Move) => crate::moving::take(&bytes, now, open, store, entropy),
        Some(Kind::Bundle) => {
            let sender = wire::inspect(&bytes).map(|v| v.sender);
            for (id, replica) in open.spaces.iter_mut() {
                let first = replica.status().iter().any(|s| Some(s.replica) == sender && s.heard.is_none());
                // Kept to say afterwards which items the file touched.
                let before: std::collections::BTreeMap<_, _> = replica.state().all_items().map(|(i, it)| (i, it.clone())).collect();
                let mut intake = Intake { shelf: Shelf { store, key: &open.key, space: *id }, entropy: &mut *entropy };
                let receipt = match replica.open_with(&bytes, &mut intake) {
                    Err(ReceiveError::WrongSpace) => continue,
                    Err(e) => return Err(say(e)),
                    Ok(receipt) => receipt,
                };
                store.save_space(&open.key, replica, entropy)?;
                store.sweep(replica);
                if receipt.applied_total() > 0 {
                    if let Some(entry) = open.profile.spaces.iter_mut().find(|s| s.id == *id) {
                        entry.owed_files += 1;
                        entry.owed_changes += receipt.applied_total() as u64;
                        store.save_profile(&open.key, &open.profile, entropy)?;
                    }
                }
                let name = open.profile.spaces.iter().find(|s| s.id == *id).map_or("", |s| s.name.as_str());
                return Ok(json!({
                    "kind": "changes",
                    "space": id.to_string(),
                    "name": name,
                    "from": receipt.sender.map(|r| who(replica, r)),
                    "changes": receipt.applied_total(),
                    // The items it added, changed or deleted, by name.
                    "items": touched(&before, replica),
                    // Attached files that came with it, and those still to come.
                    "files": receipt.files,
                    "files_missing": crate::files::missing(store, replica),
                    // Nothing had been heard from the sender before this.
                    "first": first,
                    "waiting": receipt.waiting + receipt.unknown_author,
                    "removed": receipt.removed.iter().map(|r| who(replica, *r)).collect::<Vec<_>>(),
                    "member": replica.is_member(),
                }));
            }
            Err("This file is for a space that is not on this device.".into())
        }
        None => Err(NOT_OURS.into()),
    }
}

/// Which items are not as they were before a file was taken in.
fn touched(before: &std::collections::BTreeMap<topdrawer_core::ItemId, topdrawer_core::Item>, replica: &Replica) -> Vec<Json> {
    let mut out = Vec::new();
    for (id, now) in replica.state().all_items() {
        let was = before.get(&id);
        if was == Some(now) {
            continue;
        }
        let was_live = was.is_some_and(|it| !it.is_deleted());
        let what = match (was_live, !now.is_deleted()) {
            (false, true) => "added",
            (true, true) => "changed",
            (true, false) => "deleted",
            (false, false) => continue,
        };
        // A deleted item is named as it was while it could be read.
        let named = if what == "deleted" { was.unwrap_or(now) } else { now };
        out.push(json!({ "id": id.to_string(), "title": crate::title(named), "what": what }));
    }
    out
}

// ---- what the interface is shown -------------------------------------------

/// After this many files with something new, or this many changes, taken
/// in without a file going back, the person is asked to send one.
const OWE_AFTER_FILES: u32 = 3;
const OWE_AFTER_CHANGES: u64 = 50;

/// Whether it is time to send a file just so the others know what has
/// arrived here, and what has been taken in since the last one.
pub(crate) fn owes(space: &Replica, entry: &crate::store::SpaceEntry) -> Json {
    let due = entry.owed_files >= OWE_AFTER_FILES || entry.owed_changes >= OWE_AFTER_CHANGES;
    if !due || !space.is_member() || space.peers().is_empty() {
        return Json::Null;
    }
    json!({ "files": entry.owed_files, "changes": entry.owed_changes })
}

/// How many changes this device has made in the space.
fn own_changes(space: &Replica) -> u64 {
    space.status().first().map_or(0, |s| s.mine_total)
}

/// The most changes any one other device is not yet known to have. It
/// falls only when a file comes back from that device.
pub(crate) fn unconfirmed(space: &Replica) -> u64 {
    space.status().iter().map(|s| s.behind).max().unwrap_or(0)
}

/// Changes made on this device since it last made a file to send, that
/// some other device still lacks. This is what prompts sending: a file
/// that has been sent is not asked for again just because no reply has
/// come, and passing on other devices' changes is not asked for either.
pub(crate) fn to_send(space: &Replica, sent: u64) -> u64 {
    own_changes(space).saturating_sub(sent).min(unconfirmed(space))
}

/// The other devices not known to have a Top Drawer that takes attached
/// files (format level 2), by name: they would refuse a file with one.
pub(crate) fn older(space: &Replica) -> Vec<String> {
    space.peers_below(2).into_iter().map(|r| who(space, r)).map(|w| format!("{} ({})", w["person"].as_str().unwrap_or_default(), w["device"].as_str().unwrap_or_default())).collect()
}

/// The other devices that are still to be sent something, by name.
pub(crate) fn waiting(space: &Replica) -> Vec<String> {
    space.status().iter().filter(|s| s.behind > 0).map(|s| format!("{} ({})", s.person, s.device)).collect()
}

fn members_view(space: &Replica, name: &str) -> Json {
    let me = space.id();
    let mine = space.person(me);
    let status: BTreeMap<ReplicaId, _> = space.status().into_iter().map(|s| (s.replica, s)).collect();
    let state = space.state();
    let mut people = Vec::new();
    let mut removed = Vec::new();
    for (person, person_name) in &state.people {
        let mut devices = Vec::new();
        for (id, info) in state.replicas.iter().filter(|(_, i)| i.person == *person) {
            if let Some(removal) = &info.removed {
                removed.push((removal.wall, json!({
                    "id": id.to_string(),
                    "person": person_name,
                    "device": info.device,
                    "you": *id == me,
                    "at": removal.wall,
                    "by": who(space, removal.by),
                })));
                continue;
            }
            let peer = status.get(id);
            devices.push((*id != me, info.device.to_lowercase(), json!({
                "id": id.to_string(),
                "device": info.device,
                "you": *id == me,
                // When a file from it was last opened here.
                "heard": peer.and_then(|s| s.heard),
                // Not known to have a Top Drawer as new as this one.
                "older": *id != me && space.speaks(*id) < topdrawer_core::LEVEL,
                // Changes held here that it is not known to have.
                "to_send": peer.map_or(0, |s| s.behind),
            })));
        }
        if devices.is_empty() {
            continue;
        }
        devices.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        people.push((Some(*person) != mine, person_name.to_lowercase(), json!({
            "id": person.to_string(),
            "name": person_name,
            "you": Some(*person) == mine,
            "devices": devices.into_iter().map(|d| d.2).collect::<Vec<_>>(),
        })));
    }
    people.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    removed.sort_by_key(|r| std::cmp::Reverse(r.0));
    json!({
        "space": space.space().to_string(),
        "name": name,
        "member": space.is_member(),
        // Whether keys pass between these devices under both locks
        // (SPEC.md §7.9). Null where the space is on this device only.
        "both_locks": space.sealed_both_ways(),
        "people": people.into_iter().map(|p| p.2).collect::<Vec<_>>(),
        "removed": removed.into_iter().map(|r| r.1).collect::<Vec<_>>(),
    })
}

/// A QR code as rows of `1` (dark) and `0`, without the quiet border.
/// Lowest error correction: it is read off a clean screen, and fewer,
/// larger squares are easier for a camera.
pub(crate) fn qr(text: &str) -> Json {
    use qrcode::{Color, EcLevel, QrCode};
    let Ok(code) = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L) else { return Json::Null };
    let rows: Vec<String> = code
        .to_colors()
        .chunks(code.width())
        .map(|row| row.iter().map(|c| if *c == Color::Dark { '1' } else { '0' }).collect())
        .collect();
    json!(rows)
}

/// Why a file was refused, in plain words. The core's own reasons are for
/// developers; none of them reaches the screen.
pub(crate) fn say(error: ReceiveError) -> String {
    use ReceiveError::*;
    match error {
        NotABundle => "This is not a Top Drawer file, or it has been damaged on the way.",
        // A real newer file is possible one day; a damaged or made-up file
        // is far more likely, so both are said.
        UnsupportedVersion(_) => "This file cannot be read. It was either damaged on the way, or made by a newer Top Drawer than this one.",
        WrongSpace => "This file is for a space that is not on this device.",
        OwnBundle => "This file was made by this device. It is for the other devices in the space.",
        UnknownSender(_) => "This file is from a device this one has not heard of, and nothing in it shows that someone in the space let it in.",
        Superseded(_) => "This file is older than one already opened from the same device. Nothing in it is new.",
        NoKey(_) => "This file cannot be opened yet. An earlier file from the same device has to be opened first.",
        TooFarAhead(_) => "Too many files from that device have been missed to catch up. Ask for the space to be shared with this device again.",
        Forged | BadOp { .. } | BadSignature { .. } | Conflict { .. } | KeyMismatch(_) => {
            "This file did not pass its checks: it has been damaged or altered. Nothing was taken from it."
        }
        Removed(_) => "This file is from a device that has been removed from the space.",
        NotAMember => "This device is no longer in that space.",
        CannotRemoveSelf => "A device cannot remove itself.",
        NotThisWelcome => "This file was made for a different device, or by someone other than the person whose code was read.",
        Newer(_) => "This file was made by a newer version of Top Drawer and holds something this version cannot take in. Update Top Drawer on this device, then open the file again. Nothing in it has been lost.",
    }
    .to_string()
}
