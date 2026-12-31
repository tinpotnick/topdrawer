//! Everything the Top Drawer app does short of drawing it.
//!
//! The interface, whatever it is written in, sends a command name and a JSON
//! value to [`Shell::call`] and gets a JSON value back. Private keys and the
//! store key stay on this side; secret field values cross only when the
//! interface asks for one by name.

mod backup;
mod code;
mod cover;
mod exchange;
mod files;
mod generate;
mod money;
mod moving;
mod people;
mod site;
mod store;
mod template;

pub use store::{Lock, OsEntropy};

use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use std::path::Path;
use store::{Profile, SpaceEntry, Store};
use template::{template, DUE_FIELDS, TEMPLATES};
use topdrawer_core::vault::Key;
use topdrawer_core::{Entropy, Field, Item, ItemId, Replica, ReplicaId, SpaceId, Value};

/// Items due within this many days are listed as coming up.
const MIN_PASSPHRASE: usize = 8;
/// The store locks itself when nothing has been asked of it for this long.
/// The interface has its own timers; this one holds even if the interface
/// has gone away and come back.
pub const IDLE_LOCK_MS: u64 = 5 * 60 * 1000;

type Res<T> = Result<T, String>;

pub struct Shell<E: Entropy> {
    store: Store,
    entropy: E,
    open: Option<Open>,
    last_used: u64,
}

struct Open {
    key: Key,
    profile: Profile,
    spaces: BTreeMap<SpaceId, Replica>,
}

impl<E: Entropy> Shell<E> {
    pub fn new(dir: &Path, entropy: E) -> Self {
        Shell { store: Store::new(dir), entropy, open: None, last_used: 0 }
    }

    /// How the store is locked, or `None` before set-up.
    pub fn lock_kind(&self) -> Option<Lock> {
        // A key file without a profile is a set-up that never finished.
        if self.store.has_profile() { self.store.lock() } else { None }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    // ---- unlocking by the device's keystore ------------------------------
    //
    // These are for the platform layer to call directly. They are not
    // reachable through `call`, so the interface never handles a key.

    /// A new store key for the platform keystore to wrap.
    pub fn new_device_key(&mut self) -> Vec<u8> {
        Store::new_device_key(&mut self.entropy)
    }

    /// First run, with the store key held by the platform keystore: `raw` is
    /// the key from [`Shell::new_device_key`] and `wrapped` is what the
    /// keystore made of it.
    pub fn setup_with_device(&mut self, args: &Json, raw: &[u8], wrapped: &[u8], now: u64) -> Res<Json> {
        self.must_be_new()?;
        let key = Store::device_key(raw)?;
        check_setup(args)?;
        self.last_used = now;
        self.store.discard_keys();
        self.store.write_wrapped_key(wrapped)?;
        self.finish_setup(args, key, now)
    }

    /// The wrapped store key, for the platform keystore to unwrap.
    pub fn wrapped_key(&self) -> Res<Vec<u8>> {
        self.store.wrapped_key()
    }

    pub fn unlock_with_device(&mut self, raw: &[u8], now: u64) -> Res<Json> {
        let key = Store::device_key(raw)?;
        self.last_used = now;
        self.unlock(key)
    }

    // ---- commands --------------------------------------------------------

    /// Run one command from the interface. `now` is unix milliseconds.
    pub fn call(&mut self, command: &str, args: &Json, now: u64) -> Res<Json> {
        if now.saturating_sub(self.last_used) > IDLE_LOCK_MS {
            self.open = None;
        }
        self.last_used = now;
        match command {
            "status" => Ok(self.status()),
            "setup" => {
                self.must_be_new()?;
                check_setup(args)?;
                let passphrase = text(args, "passphrase")?;
                if passphrase.chars().count() < MIN_PASSPHRASE {
                    return Err(format!("Use a passphrase of at least {MIN_PASSPHRASE} characters."));
                }
                self.store.discard_keys();
                let key = self.store.create_with_passphrase(&passphrase, &mut self.entropy)?;
                self.finish_setup(args, key, now)
            }
            "unlock" => {
                let unlocked = self.store.open_with_passphrase(&text(args, "passphrase")?)?;
                // A change of passphrase that was stopped part way is finished
                // before anything is read.
                self.store.rekey_finish(&unlocked, &mut self.entropy)?;
                self.unlock(unlocked.key)
            }
            // A new passphrase, and with it a new key for everything stored
            // here, so that an old copy of the key file opens nothing.
            "change_passphrase" => {
                if self.open.is_none() {
                    return Err("Top Drawer is locked.".into());
                }
                if self.lock_kind() != Some(Lock::Passphrase) {
                    return Err("This device is unlocked by its own lock, not a passphrase.".into());
                }
                let fresh = text(args, "new")?;
                if fresh.chars().count() < MIN_PASSPHRASE {
                    return Err(format!("Use a passphrase of at least {MIN_PASSPHRASE} characters."));
                }
                let current = self.store.open_with_passphrase(&text(args, "current")?).map_err(|e| {
                    if e.contains("not right") { "The passphrase you use now is not right.".to_string() } else { e }
                })?;
                let unlocked = self.store.rekey_begin(&fresh, &current.key, &mut self.entropy)?;
                self.store.rekey_finish(&unlocked, &mut self.entropy)?;
                if let Some(open) = self.open.as_mut() {
                    open.key = unlocked.key;
                }
                Ok(json!({}))
            }
            "lock" => {
                self.open = None;
                Ok(self.status())
            }
            // Everything Top Drawer keeps here is taken away, and the device
            // is as it was before set-up. Only a device that has handed
            // everything to another is offered this (SPEC.md §7.8).
            "erase" => {
                let open = self.open.as_ref().ok_or("Top Drawer is locked.")?;
                if open.profile.moved.is_none() {
                    return Err("Only a device that has been moved to another can be cleared.".into());
                }
                self.store.erase()?;
                self.open = None;
                Ok(self.status())
            }
            _ => self.call_open(command, args, now),
        }
    }

    fn status(&self) -> Json {
        let state = match (&self.open, self.lock_kind()) {
            (Some(_), _) => "open",
            (None, Some(_)) => "locked",
            (None, None) => "new",
        };
        json!({ "state": state, "lock": self.lock_kind() })
    }

    fn must_be_new(&self) -> Res<()> {
        if self.lock_kind().is_some() {
            return Err("Top Drawer is already set up on this device.".into());
        }
        Ok(())
    }

    fn finish_setup(&mut self, args: &Json, key: Key, now: u64) -> Res<Json> {
        let person = text(args, "person")?;
        let device = text(args, "device")?;
        let replica = Replica::found(&person, &device, now, &mut self.entropy);
        let profile = Profile {
            version: 1,
            person,
            device,
            spaces: vec![SpaceEntry { id: replica.space(), name: text(args, "space")?, sent: 0, owed_files: 0, owed_changes: 0 }],
            joining: None,
            backup_key: None,
            moving: None,
            moved: None,
        };
        // The profile goes last: until it exists the device counts as new.
        self.store.save_space(&key, &replica, &mut self.entropy)?;
        self.store.save_profile(&key, &profile, &mut self.entropy)?;
        self.open = Some(Open { key, profile, spaces: BTreeMap::from([(replica.space(), replica)]) });
        Ok(self.status())
    }

    fn unlock(&mut self, key: Key) -> Res<Json> {
        let profile = self.store.load_profile(&key)?;
        let mut spaces = BTreeMap::new();
        for entry in &profile.spaces {
            spaces.insert(entry.id, self.store.load_space(&key, entry.id)?);
        }
        self.open = Some(Open { key, profile, spaces });
        Ok(self.status())
    }

    fn call_open(&mut self, command: &str, args: &Json, now: u64) -> Res<Json> {
        let Shell { store, entropy, open, .. } = self;
        let open = open.as_mut().ok_or("Top Drawer is locked.")?;
        let today = args.get("today").and_then(Json::as_str).and_then(day_number);
        match command {
            "overview" => Ok(open.overview(today)),
            "reminders" => Ok(open.reminders(today)),
            "space" => {
                let space = open.space(args)?;
                Ok(space_view(space, open.name(space.space()), today))
            }
            "item" => {
                let space = open.space(args)?;
                let (id, item) = live_item(space, args)?;
                let mut view = item_view(space, id, item, today);
                view["files"] = files::view(store, space, item);
                Ok(view)
            }
            "reveal" => {
                let space = open.space(args)?;
                let (_, item) = live_item(space, args)?;
                let field = text(args, "field")?;
                let value = item.value(&field).ok_or("That field has no value.")?;
                Ok(json!(value.display()))
            }
            // The web address kept in a field, for the browser to be asked
            // to open. Only what is stored can be opened, and only if it is
            // plainly a web address.
            "site" => {
                let space = open.space(args)?;
                let (_, item) = live_item(space, args)?;
                let value = item.value(&text(args, "field")?).ok_or("That field has no value.")?;
                let url = site::of(value).ok_or("That is not a web address.")?;
                Ok(json!({ "url": url }))
            }
            // The code a setup key gives at this moment. The key stays here.
            "code" => {
                let space = open.space(args)?;
                let (_, item) = live_item(space, args)?;
                let value = item.value(code::FIELD).ok_or("This has no verification code set up.")?;
                let otp = code::Otp::parse(&value.display())?;
                let (code, left) = otp.code(now);
                Ok(json!({ "code": code, "left": left, "period": otp.period }))
            }
            // Read a QR code out of a picture from the camera or a file.
            "generate" => generate::call(args, entropy),
            "read_code" => {
                let size = |name: &str| args.get(name).and_then(Json::as_u64).unwrap_or(0) as usize;
                let luma = args.get("data").and_then(Json::as_str).and_then(topdrawer_core::crypto::b64_decode).unwrap_or_default();
                Ok(json!(code::read_qr(size("width"), size("height"), &luma)))
            }
            "history" => {
                let space = open.space(args)?;
                let (_, item) = live_item(space, args)?;
                let name = text(args, "field")?;
                let field = item.field(&name).ok_or("That field has no history.")?;
                Ok(history_view(space, field, args.get("reveal").and_then(Json::as_bool).unwrap_or(false)))
            }
            "save_item" => {
                let id = open.space_mut(args)?.save_item(args, now, entropy)?;
                open.persist(store, entropy, id_of(args, "space")?)?;
                Ok(json!(id.to_string()))
            }
            "renew_item" => {
                let day = args.get("today").and_then(Json::as_str).filter(|d| day_number(d).is_some());
                let day = day.ok_or("Missing or malformed \"today\".")?.to_string();
                let space = open.space_mut(args)?;
                let (id, item) = live_item(space, args)?;
                let was_closed = cover::is_closed(item);
                // The marker goes first: what the fields held before it is
                // the term that has just ended.
                space.set_field(id, cover::RENEWED, Value::Date(day), now);
                if was_closed {
                    space.del_field(id, cover::CLOSED, now);
                    space.del_field(id, cover::CLOSED_WHY, now);
                }
                space.save_item(args, now, entropy)?;
                open.persist(store, entropy, id_of(args, "space")?)?;
                Ok(Json::Null)
            }
            "close_item" => {
                let day = args.get("today").and_then(Json::as_str).filter(|d| day_number(d).is_some());
                let day = day.ok_or("Missing or malformed \"today\".")?.to_string();
                let why = match args.get("why").and_then(Json::as_str) {
                    Some("replaced") => "replaced",
                    _ => "stopped",
                };
                let space = open.space_mut(args)?;
                let (id, _) = live_item(space, args)?;
                space.set_field(id, cover::CLOSED, Value::Date(day), now);
                space.set_field(id, cover::CLOSED_WHY, Value::Text(why.into()), now);
                open.persist(store, entropy, id_of(args, "space")?)?;
                Ok(Json::Null)
            }
            "reopen_item" => {
                let space = open.space_mut(args)?;
                let (id, item) = live_item(space, args)?;
                if cover::is_closed(item) {
                    space.del_field(id, cover::CLOSED, now);
                    space.del_field(id, cover::CLOSED_WHY, now);
                    open.persist(store, entropy, id_of(args, "space")?)?;
                }
                Ok(Json::Null)
            }
            // Kept at the top of the list, for everyone in the space: it is
            // a field of the item like any other, so it travels with it.
            "pin_item" => {
                let pinned = args.get("pinned").and_then(Json::as_bool).ok_or("Missing \"pinned\".")?;
                let space = open.space_mut(args)?;
                let (id, item) = live_item(space, args)?;
                if pinned != item.value(cover::PINNED).is_some() {
                    if pinned {
                        space.set_field(id, cover::PINNED, Value::Int(1), now);
                    } else {
                        space.del_field(id, cover::PINNED, now);
                    }
                    open.persist(store, entropy, id_of(args, "space")?)?;
                }
                Ok(Json::Null)
            }
            "delete_item" => {
                let space = open.space_mut(args)?;
                let (id, _) = live_item(space, args)?;
                space.del_item(id, now);
                open.persist(store, entropy, id_of(args, "space")?)?;
                store.sweep(open.space(args)?);
                Ok(Json::Null)
            }
            "move_item" => {
                let from: SpaceId = id_of(args, "space")?;
                let to: SpaceId = id_of(args, "to")?;
                if from == to {
                    return Err("It is already in that space.".into());
                }
                let (id, item) = live_item(open.space(args)?, args)?;
                let item = item.clone();
                let target = open.spaces.get_mut(&to).ok_or("No such space on this device.")?;
                let new_id = ItemId(entropy.bytes());
                if let Some(t) = item.item_type() {
                    target.set_type(new_id, t, now);
                }
                // A sign-in is pointed at only within a space (SPEC.md §14.4).
                for (name, field) in item.fields().filter(|(name, _)| *name != cover::ACCOUNT) {
                    if let Some(value) = field.value() {
                        target.set_field(new_id, name, value.clone(), now);
                    }
                }
                // Attached files go too, those that have arrived here.
                for (hash, file) in item.files() {
                    if let Some(bytes) = store.read_blob(&open.key, from, hash) {
                        store.write_blob(&open.key, to, hash, &bytes, entropy)?;
                        target.attach(new_id, hash, &file.name, file.size, &file.mime, now);
                    }
                }
                // The copy is saved before the original is deleted: stopping
                // half way leaves the item in both spaces, never in neither.
                open.persist(store, entropy, to)?;
                open.space_mut(args)?.del_item(id, now);
                open.persist(store, entropy, from)?;
                store.sweep(open.space(args)?);
                Ok(json!(new_id.to_string()))
            }
            "new_space" => {
                let name = text(args, "name")?;
                let replica = Replica::found(&open.profile.person, &open.profile.device, now, entropy);
                let id = replica.space();
                store.save_space(&open.key, &replica, entropy)?;
                open.spaces.insert(id, replica);
                open.profile.spaces.push(SpaceEntry { id, name, sent: 0, owed_files: 0, owed_changes: 0 });
                store.save_profile(&open.key, &open.profile, entropy)?;
                Ok(json!(id.to_string()))
            }
            "rename_space" => {
                let id: SpaceId = id_of(args, "space")?;
                let name = text(args, "name")?;
                let entry = open.profile.spaces.iter_mut().find(|s| s.id == id).ok_or("No such space on this device.")?;
                entry.name = name;
                store.save_profile(&open.key, &open.profile, entropy)?;
                Ok(Json::Null)
            }
            // Take this device's copy of a space away. A removed device is
            // never told it was removed (it can no longer read what the
            // others send), so this cannot wait for it to find out. The
            // others are not told either: to them this device is still in
            // the space until one of them removes it.
            "forget_space" => {
                let id: SpaceId = id_of(args, "space")?;
                open.space(args)?;
                if open.profile.spaces.len() < 2 {
                    return Err("This is the only space on this device.".into());
                }
                open.profile.spaces.retain(|s| s.id != id);
                store.save_profile(&open.key, &open.profile, entropy)?;
                open.spaces.remove(&id);
                store.delete_space(id)?;
                Ok(Json::Null)
            }
            other => match people::call(other, args, now, open, store, entropy) {
                Some(done) => done,
                None => match backup::call(other, args, now, open, store, entropy).or_else(|| moving::call(other, args, now, open, store, entropy)).or_else(|| files::call(other, args, now, open, store, entropy)) {
                    Some(done) => done,
                    None => exchange::call(other, args, now, open, store, entropy)
                        .unwrap_or_else(|| Err(format!("Unknown command \"{other}\"."))),
                },
            },
        }
    }
}

impl Open {
    fn space(&self, args: &Json) -> Res<&Replica> {
        self.spaces.get(&id_of(args, "space")?).ok_or_else(|| "No such space on this device.".into())
    }

    fn space_mut(&mut self, args: &Json) -> Res<&mut Replica> {
        self.spaces.get_mut(&id_of(args, "space")?).ok_or_else(|| "No such space on this device.".into())
    }

    fn name(&self, id: SpaceId) -> &str {
        self.profile.spaces.iter().find(|s| s.id == id).map_or("", |s| s.name.as_str())
    }

    fn persist(&self, store: &Store, entropy: &mut impl Entropy, id: SpaceId) -> Res<()> {
        let replica = self.spaces.get(&id).ok_or("No such space on this device.")?;
        store.save_space(&self.key, replica, entropy)
    }

    fn overview(&self, today: Option<i64>) -> Json {
        let mut spaces = Vec::new();
        let mut coming = Vec::new();
        for entry in &self.profile.spaces {
            let Some(replica) = self.spaces.get(&entry.id) else { continue };
            let members = replica.state().replicas.values().filter(|i| i.removed.is_none()).count();
            let people: std::collections::BTreeSet<_> =
                replica.state().replicas.values().filter(|i| i.removed.is_none()).map(|i| i.person).collect();
            spaces.push(json!({
                "id": entry.id.to_string(),
                "name": entry.name,
                "items": replica.state().items().filter(|(_, item)| !cover::is_closed(item)).count(),
                "devices": members,
                "people": people.len(),
                // False once this device has learned it was removed.
                "member": replica.is_member(),
                // Made here since the last file was made, and still wanted.
                "to_send": people::to_send(replica, entry.sent),
                // The most any one device is not yet known to have.
                "unconfirmed": people::unconfirmed(replica),
                // Set when a file is owed just to say what has arrived.
                "owes": people::owes(replica, entry),
                "waiting": people::waiting(replica),
                "older": people::older(replica),
            }));
            for (id, item) in replica.state().items() {
                if let Some(due) = due(item, today).filter(|d| d.level != "none") {
                    coming.push((due.days, title(item), json!({
                        "space": entry.id.to_string(),
                        "space_name": entry.name,
                        "id": id.to_string(),
                        "title": title(item),
                        "type": item.item_type(),
                        "due": due.json(),
                    })));
                }
            }
        }
        coming.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        json!({
            "person": self.profile.person,
            "device": self.profile.device,
            "spaces": spaces,
            "coming_up": coming.into_iter().map(|c| c.2).collect::<Vec<_>>(),
            "templates": TEMPLATES,
            "joining": people::join_view(self),
            "moving": moving::view(self),
            "moved": moving::moved_view(self),
            "backup": backup::status(self),
        })
    }
}

impl Open {
    /// What a phone should be told to say, and when, with the app shut
    /// (SPEC.md §14.6). Titles and dates only: never a field's value.
    fn reminders(&self, today: Option<i64>) -> Json {
        let mut all = Vec::new();
        for entry in &self.profile.spaces {
            let Some(replica) = self.spaces.get(&entry.id) else { continue };
            for (id, item) in replica.state().items() {
                let Some(due) = due(item, today) else { continue };
                for (before, from_now) in cover::notices(due.days, cover::remind_days(item)) {
                    all.push((from_now, json!({
                        "key": format!("{id}:{before}"),
                        "title": title(item),
                        "field": due.field,
                        "before": before,
                        "from_now": from_now,
                    })));
                }
            }
        }
        // The soonest first; a phone keeps only so many.
        all.sort_by_key(|n| n.0);
        json!(all.into_iter().take(60).map(|n| n.1).collect::<Vec<_>>())
    }
}

trait SaveItem {
    fn save_item(&mut self, args: &Json, now: u64, entropy: &mut impl Entropy) -> Res<ItemId>;
}

impl SaveItem for Replica {
    /// Create an item or change one. `set` lists fields to write, `remove`
    /// fields to take away; a field named in neither is left alone, which
    /// is how a secret the interface never saw stays as it is.
    fn save_item(&mut self, args: &Json, now: u64, entropy: &mut impl Entropy) -> Res<ItemId> {
        let mut set = Vec::new();
        let mut remove: Vec<String> = Vec::new();
        for entry in args.get("set").and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default() {
            let name = text(entry, "name")?;
            let raw = entry.get("value").and_then(Json::as_str).unwrap_or_default();
            let long = entry.get("long").and_then(Json::as_bool).unwrap_or(false);
            let raw = if long { raw.trim_end() } else { raw.trim() };
            if raw.is_empty() {
                remove.push(name);
            } else {
                let kind = entry.get("kind").and_then(Json::as_str).unwrap_or("text");
                set.push((name.clone(), parse_value(&name, kind, raw)?));
            }
        }
        for name in args.get("remove").and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default() {
            remove.push(name.as_str().ok_or("A field to remove needs a name.")?.to_string());
        }
        let item_type = args.get("type").and_then(Json::as_str).filter(|t| !t.is_empty());

        let id = match args.get("item").and_then(Json::as_str) {
            Some(text) => {
                let id: ItemId = text.parse().map_err(|_| "That is not an item.")?;
                if !self.state().item(id).is_some_and(|it| !it.is_deleted()) {
                    return Err("That item has been deleted.".into());
                }
                id
            }
            None => {
                if set.is_empty() {
                    return Err("Fill in at least one field.".into());
                }
                ItemId(entropy.bytes())
            }
        };

        let current = self.state().item(id).cloned().unwrap_or_default();
        if let Some(t) = item_type {
            if current.item_type() != Some(t) {
                self.set_type(id, t, now);
            }
        }
        for (name, value) in set {
            if current.value(&name) != Some(&value) {
                self.set_field(id, &name, value, now);
            }
        }
        for name in remove {
            if current.value(&name).is_some() {
                self.del_field(id, &name, now);
            }
        }
        Ok(id)
    }
}

// ---- reading arguments ---------------------------------------------------

fn text(args: &Json, name: &str) -> Res<String> {
    let value = args.get(name).and_then(Json::as_str).map(str::trim).unwrap_or_default();
    if value.is_empty() {
        return Err(match name {
            "person" => "Enter your name.".into(),
            "device" => "Give this device a name.".into(),
            "space" | "name" => "Give the space a name.".into(),
            "passphrase" => "Enter a passphrase.".into(),
            other => format!("Missing \"{other}\"."),
        });
    }
    Ok(value.to_string())
}

fn id_of<T: std::str::FromStr>(args: &Json, name: &str) -> Res<T> {
    args.get(name)
        .and_then(Json::as_str)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("Missing or malformed \"{name}\"."))
}

fn check_setup(args: &Json) -> Res<()> {
    text(args, "person")?;
    text(args, "device")?;
    text(args, "space")?;
    Ok(())
}

fn live_item<'a>(space: &'a Replica, args: &Json) -> Res<(ItemId, &'a Item)> {
    let id: ItemId = id_of(args, "item")?;
    match space.state().item(id) {
        Some(item) if !item.is_deleted() => Ok((id, item)),
        _ => Err("That item has been deleted.".into()),
    }
}

fn parse_value(name: &str, kind: &str, raw: &str) -> Res<Value> {
    Ok(match kind {
        "text" => Value::Text(raw.into()),
        "secret" => Value::Secret(raw.into()),
        // A setup key for verification codes, kept in the form other apps take.
        "code" => Value::Secret(code::Otp::parse(raw)?.address()),
        "url" => Value::Url(raw.into()),
        "date" => {
            day_number(raw).ok_or_else(|| format!("\"{raw}\" is not a date ({name})."))?;
            Value::Date(raw.into())
        }
        "money" => money::parse_value(name, raw)?,
        "int" => Value::Int(raw.parse().map_err(|_| format!("\"{raw}\" is not a whole number ({name})."))?),
        other => return Err(format!("Unknown kind of field \"{other}\".")),
    })
}

// ---- what the interface is shown -----------------------------------------

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Text(_) => "text",
        Value::Secret(_) => "secret",
        Value::Date(_) => "date",
        Value::Int(_) => "int",
        Value::Url(_) => "url",
    }
}

fn title(item: &Item) -> String {
    item.value("title")
        .or_else(|| item.fields().filter(|(name, _)| *name != cover::CATEGORY).find_map(|(_, f)| f.value().filter(|v| matches!(v, Value::Text(_)))))
        .map(|v| first_line(&v.display()))
        .unwrap_or_else(|| "Untitled".into())
}

fn first_line(text: &str) -> String {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().trim().to_string()
}

fn summary(item: &Item) -> Option<String> {
    let field = template(item.item_type())?.summary;
    match item.value(field)? {
        Value::Secret(_) => None,
        other => {
            let line = first_line(&other.display());
            // "£9.99 a month", when the cost is an amount and "Paid" is set.
            let paid = money::every(item).filter(|_| field == "cost" && money::Money::parse(&line).is_some());
            Some(paid.map_or(line.clone(), |every| format!("{line} {every}"))).filter(|s| !s.is_empty())
        }
    }
}

struct Due<'a> {
    field: &'a str,
    date: String,
    days: i64,
    /// `none` until reminding starts, then `quiet`, `soon`, `late`.
    level: &'static str,
}

impl Due<'_> {
    fn json(&self) -> Json {
        json!({ "field": self.field, "date": self.date, "days": self.days, "level": self.level })
    }
}

/// The soonest of an item's countdown dates. A closed item has none.
fn due(item: &Item, today: Option<i64>) -> Option<Due<'_>> {
    let today = today?;
    if cover::is_closed(item) {
        return None;
    }
    let remind = cover::remind_days(item);
    item.fields()
        .filter(|(name, _)| DUE_FIELDS.contains(name))
        .filter_map(|(name, f)| match f.value()? {
            Value::Date(d) => {
                let days = day_number(d)? - today;
                Some(Due { field: name, date: d.clone(), days, level: cover::level(days, remind) })
            }
            _ => None,
        })
        .min_by_key(|d| d.days)
}

fn who(space: &Replica, replica: ReplicaId) -> Json {
    if replica == space.id() {
        return json!({ "you": true });
    }
    match space.label(replica) {
        Some((person, device)) => json!({ "person": person, "device": device }),
        None => json!({ "person": "Someone unknown", "device": replica.short() }),
    }
}

fn space_view(space: &Replica, name: &str, today: Option<i64>) -> Json {
    let mut items: Vec<((bool, String), bool, Json)> = space
        .state()
        .items()
        .map(|(id, item)| {
            let title = title(item);
            let view = json!({
                "closed": cover::closed(item),
                "id": id.to_string(),
                "type": item.item_type(),
                "title": title,
                "summary": summary(item),
                "due": due(item, today).map(|d| d.json()),
                "conflict": item.fields().any(|(_, f)| !f.conflicts().is_empty()),
                "pinned": cover::is_pinned(item),
                // The category it has been put in, if any.
                "category": item.value(cover::CATEGORY).map(|v| first_line(&v.display())).filter(|c| !c.is_empty()),
                // When any of it was last written, by the clock of the
                // device that wrote it: for listing by what changed last.
                "changed": item.fields().flat_map(|(_, f)| f.history().map(|w| w.wall)).max().unwrap_or(0),
            });
            ((!cover::is_pinned(item), title.to_lowercase()), cover::is_closed(item), view)
        })
        .collect();
    // Pinned first, then by title.
    items.sort_by(|a, b| a.0.cmp(&b.0));
    let (old, items): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| i.1);
    json!({
        "id": space.space().to_string(),
        "name": name,
        "items": items.into_iter().map(|i| i.2).collect::<Vec<_>>(),
        // Closed: no longer needed, or replaced by another item.
        "old": old.into_iter().map(|i| i.2).collect::<Vec<_>>(),
        "subscriptions": money::subscriptions(space),
    })
}

fn item_view(space: &Replica, id: ItemId, item: &Item, today: Option<i64>) -> Json {
    let known = template(item.item_type());
    let position = |name: &str| known.and_then(|t| t.fields.iter().position(|f| f.name == name));
    let mut fields: Vec<(&str, &Field)> = item.fields().collect();
    // The type's own fields in its order, then anything else by name.
    fields.sort_by_key(|(name, _)| (position(name).unwrap_or(usize::MAX), *name));

    let fields: Vec<Json> = fields
        .into_iter()
        .filter(|(name, _)| !cover::HIDDEN.contains(name))
        .filter_map(|(name, field)| {
            let value = field.value()?;
            let winner = field.winner()?;
            let described = position(name).and_then(|i| known.map(|t| t.fields[i]));
            let days = match value {
                Value::Date(d) if DUE_FIELDS.contains(&name) => today.and_then(|t| Some(day_number(d)? - t)),
                _ => None,
            };
            Some(json!({
                "name": name,
                "label": described.map_or(name, |f| f.label),
                "kind": if name == code::FIELD && value.is_secret() {
                    "code"
                } else if matches!(value, Value::Text(_)) && money::is_money(item.item_type(), name) {
                    "money"
                } else {
                    kind(value)
                },
                "long": described.is_some_and(|f| f.long) || value.display().contains('\n'),
                // A secret is sent only when asked for by name ("reveal").
                "value": if value.is_secret() { Json::Null } else { json!(value.display()) },
                "days": days,
                // Whether the browser can be asked to open it ("site").
                "site": site::of(value).is_some(),
                "changed": { "by": who(space, winner.stamp.replica), "at": winner.wall },
                "edits": field.history().count(),
                "conflicts": field.conflicts().len(),
            }))
        })
        .collect();

    json!({
        "id": id.to_string(),
        "space": space.space().to_string(),
        "type": item.item_type(),
        "title": title(item),
        "fields": fields,
        "due": due(item, today).map(|d| d.json()),
        "closing": known.map_or("", |t| t.closing),
        "remind": cover::remind_days(item),
        "closed": cover::closed(item),
        "pinned": cover::is_pinned(item),
        "previous": cover::previous(item),
        "account": cover::account(space, item),
        "used_by": cover::used_by(space, id),
    })
}

fn history_view(space: &Replica, field: &Field, reveal: bool) -> Json {
    let current = field.winner().map(|w| w.stamp);
    let losers: Vec<_> = field.conflicts().into_iter().map(|w| w.stamp).collect();
    let mut writes: Vec<Json> = field
        .history()
        .map(|w| {
            let value = match &w.value {
                None => Json::Null,
                Some(v) if v.is_secret() && !reveal => Json::Null,
                Some(v) => json!(v.display()),
            };
            json!({
                "value": value,
                "removed": w.value.is_none(),
                "hidden": w.value.as_ref().is_some_and(|v| v.is_secret()) && !reveal,
                "kind": w.value.as_ref().map(kind),
                "by": who(space, w.stamp.replica),
                "at": w.wall,
                "current": Some(w.stamp) == current,
                // Written without sight of the current value, and differs.
                "conflict": losers.contains(&w.stamp),
            })
        })
        .collect();
    writes.reverse();
    json!(writes)
}

/// Days since 1 January 1970 for a `YYYY-MM-DD` date, or `None` if it is
/// not a real date.
fn day_number(date: &str) -> Option<i64> {
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit()).then(|| s.parse::<i64>().ok()).flatten();
    let (y, m, d) = (digits(&date[..4])?, digits(&date[5..7])?, digits(&date[8..])?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&m) || d < 1 || d > month_days[(m - 1) as usize] {
        return None;
    }
    // Howard Hinnant's days-from-civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[cfg(test)]
mod tests {
    use super::day_number;

    #[test]
    fn day_numbers() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2000-03-01"), Some(11_017));
        assert_eq!(day_number("2026-12-09"), Some(20_796));
        assert_eq!(day_number("2024-02-29").map(|d| d - day_number("2024-02-28").unwrap()), Some(1));
        for bad in ["2025-02-29", "2026-13-01", "2026-00-10", "2026-1-01", "26-01-01", "2026-04-31", "next week"] {
            assert_eq!(day_number(bad), None, "{bad}");
        }
    }
}
