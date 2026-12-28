//! Files attached to items (SPEC.md §5.7, §19): a scan of a policy, a photo
//! of a passport. Each is kept as a sealed file of its own beside the
//! space's, and travels in the files that pass between devices.

use crate::store::Store;
use crate::{id_of, text, Open, Res};
use serde_json::{json, Value as Json};
use topdrawer_core::crypto::{b64_decode, b64_encode, sha256};
use topdrawer_core::{BlobId, Entropy, Item, ItemId, Replica};

/// The largest file that can be attached.
pub(crate) const MAX_FILE: usize = 10 * 1024 * 1024;
/// The most files on one item.
const MAX_FILES: usize = 20;

pub(crate) fn call(
    command: &str,
    args: &Json,
    now: u64,
    open: &mut Open,
    store: &Store,
    entropy: &mut impl Entropy,
) -> Option<Res<Json>> {
    Some(match command {
        "attach" => attach(args, now, open, store, entropy),
        "attached" => attached(args, open, store),
        "detach" => detach(args, now, open, store, entropy),
        _ => return None,
    })
}

/// The files on an item, as the interface is shown them.
pub(crate) fn view(store: &Store, space: &Replica, item: &Item) -> Json {
    let list: Vec<Json> = item
        .files()
        .map(|(hash, file)| {
            json!({
                "id": hash.to_string(),
                "name": file.name,
                "size": file.size,
                "picture": is_picture(&file.mime),
                "at": file.wall,
                // False until its bytes have arrived from another device.
                "here": store.has_blob(space.space(), hash),
            })
        })
        .collect();
    json!(list)
}

/// How many attached files this device knows of and does not yet hold.
pub(crate) fn missing(store: &Store, space: &Replica) -> usize {
    space.state().live_blobs().iter().filter(|id| !store.has_blob(space.space(), **id)).count()
}

/// Pictures the app shows itself. Anything else is opened by another app.
fn is_picture(mime: &str) -> bool {
    matches!(mime, "image/jpeg" | "image/png" | "image/webp" | "image/gif")
}

/// A file name that is only a name: no folders, nothing unprintable.
fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let kept: String = last.chars().filter(|c| !c.is_control()).take(120).collect();
    let kept = kept.trim().trim_start_matches('.').to_string();
    if kept.is_empty() { "file".to_string() } else { kept }
}

fn clean_mime(mime: &str) -> String {
    let ok = mime.len() <= 100
        && mime.contains('/')
        && mime.chars().all(|c| c.is_ascii_alphanumeric() || "/.+-".contains(c));
    if ok { mime.to_ascii_lowercase() } else { "application/octet-stream".to_string() }
}

fn live<'a>(space: &'a Replica, args: &Json) -> Res<(ItemId, &'a Item)> {
    let id: ItemId = id_of(args, "item")?;
    let item = space.state().item(id).filter(|i| !i.is_deleted()).ok_or("That item is no longer here.")?;
    Ok((id, item))
}

fn attach(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let bytes = args.get("data").and_then(Json::as_str).and_then(b64_decode).ok_or("That file could not be read.")?;
    if bytes.is_empty() {
        return Err("That file is empty.".into());
    }
    if bytes.len() > MAX_FILE {
        return Err(format!("That file is too large. The most Top Drawer will attach is {} MB.", MAX_FILE / (1024 * 1024)));
    }
    let name = clean_name(&text(args, "name")?);
    let mime = clean_mime(args.get("mime").and_then(Json::as_str).unwrap_or_default());
    let hash = BlobId(sha256(&[&bytes]));
    let space_id = id_of(args, "space")?;
    let space = open.space_mut(args)?;
    if !space.is_member() {
        return Err("This device has been removed from the space.".into());
    }
    let (id, item) = live(space, args)?;
    if item.files().any(|(held, _)| held == hash) {
        return Err("That file is already attached here.".into());
    }
    if item.files().count() >= MAX_FILES {
        return Err(format!("An item can have {MAX_FILES} files at most."));
    }
    // The bytes first: an attached file that is not here would be asked of
    // the others, who do not have it either.
    store.write_blob(&open.key, space_id, hash, &bytes, entropy)?;
    let space = open.space_mut(args)?;
    space.attach(id, hash, &name, bytes.len() as u64, &mime, now);
    open.persist(store, entropy, space_id)?;
    Ok(json!({ "id": hash.to_string(), "name": name, "size": bytes.len() }))
}

/// The file itself, for the app to show or to hand to another app.
fn attached(args: &Json, open: &Open, store: &Store) -> Res<Json> {
    let space = open.space(args)?;
    let (_, item) = live(space, args)?;
    let hash: BlobId = id_of(args, "file")?;
    let (_, file) = item.files().find(|(held, _)| *held == hash).ok_or("That file is no longer attached.")?;
    let bytes = store
        .read_blob(&open.key, space.space(), hash)
        .ok_or("This file has not arrived on this device yet. It comes with a file from someone who has it; send them one first, so their device knows to include it.")?;
    Ok(json!({
        "name": file.name,
        "mime": file.mime,
        "picture": is_picture(&file.mime),
        "data": b64_encode(&bytes),
    }))
}

fn detach(args: &Json, now: u64, open: &mut Open, store: &Store, entropy: &mut impl Entropy) -> Res<Json> {
    let hash: BlobId = id_of(args, "file")?;
    let space_id = id_of(args, "space")?;
    let space = open.space_mut(args)?;
    let (id, item) = live(space, args)?;
    if !item.files().any(|(held, _)| held == hash) {
        return Ok(Json::Null);
    }
    space.detach(id, hash, now);
    open.persist(store, entropy, space_id)?;
    store.sweep(open.space(args)?);
    Ok(Json::Null)
}
