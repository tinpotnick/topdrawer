//! The app's logic, driven the way the interface drives it.

use serde_json::{json, Value as Json};
use std::path::PathBuf;
use topdrawer_shell::{Lock, OsEntropy, Shell};

const NOW: u64 = 1_796_800_000_000;
const TODAY: &str = "2026-12-09";

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("td-shell-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Dir(dir)
    }
    fn shell(&self) -> Shell<OsEntropy> {
        Shell::new(&self.0, OsEntropy)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup(shell: &mut Shell<OsEntropy>) -> String {
    let args = json!({ "person": "Bob", "device": "Laptop", "space": "Mine", "passphrase": "correct horse" });
    assert_eq!(shell.call("setup", &args, NOW).unwrap()["state"], "open");
    first_space(shell)
}

fn first_space(shell: &mut Shell<OsEntropy>) -> String {
    let overview = shell.call("overview", &json!({ "today": TODAY }), NOW).unwrap();
    overview["spaces"][0]["id"].as_str().unwrap().to_string()
}

fn add(shell: &mut Shell<OsEntropy>, space: &str, item_type: &str, fields: &[(&str, &str, &str)]) -> String {
    let set: Vec<Json> = fields.iter().map(|(n, k, v)| json!({ "name": n, "kind": k, "value": v })).collect();
    let id = shell.call("save_item", &json!({ "space": space, "type": item_type, "set": set }), NOW).unwrap();
    id.as_str().unwrap().to_string()
}

fn field<'a>(item: &'a Json, name: &str) -> &'a Json {
    item["fields"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap_or(&Json::Null)
}

#[test]
fn set_up_lock_and_unlock() {
    let dir = Dir::new("lock");
    let mut shell = dir.shell();
    assert_eq!(shell.call("status", &json!({}), NOW).unwrap(), json!({ "state": "new", "lock": null }));
    assert!(shell.call("overview", &json!({}), NOW).is_err());

    let short = json!({ "person": "Bob", "device": "Laptop", "space": "Mine", "passphrase": "short" });
    assert!(shell.call("setup", &short, NOW).unwrap_err().contains("at least"));
    let nameless = json!({ "person": " ", "device": "Laptop", "space": "Mine", "passphrase": "correct horse" });
    assert_eq!(shell.call("setup", &nameless, NOW).unwrap_err(), "Enter your name.");
    assert_eq!(shell.lock_kind(), None);

    let space = setup(&mut shell);
    add(&mut shell, &space, "note", &[("title", "text", "Bins"), ("notes", "text", "Tuesdays")]);
    assert!(shell.call("setup", &short, NOW).unwrap_err().contains("already set up"));

    assert_eq!(shell.call("lock", &json!({}), NOW).unwrap()["state"], "locked");
    assert_eq!(shell.call("space", &json!({ "space": space }), NOW).unwrap_err(), "Top Drawer is locked.");

    // A second start of the app: nothing in memory.
    let mut again = dir.shell();
    assert_eq!(again.lock_kind(), Some(Lock::Passphrase));
    assert_eq!(again.call("unlock", &json!({ "passphrase": "wrong horse!" }), NOW).unwrap_err(), "That passphrase is not right.");
    assert!(!again.is_open());
    assert_eq!(again.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap()["state"], "open");
    let list = again.call("space", &json!({ "space": space, "today": TODAY }), NOW).unwrap();
    assert_eq!(list["name"], "Mine");
    assert_eq!(list["items"][0]["title"], "Bins");
    assert_eq!(list["items"][0]["summary"], "Tuesdays");
}

#[test]
fn nothing_readable_is_left_on_disk() {
    let dir = Dir::new("disk");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    add(&mut shell, &space, "login", &[("title", "text", "Wombat Bank"), ("password", "secret", "hunter2-xyzzy")]);
    let mut files = 0;
    for entry in std::fs::read_dir(&dir.0).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        for plain in ["Wombat", "hunter2", "Bob", "Laptop", "Mine"] {
            assert!(!text.contains(plain), "{plain} is readable on disk");
        }
        files += 1;
    }
    assert_eq!(files, 3, "key, profile and one space");
}

#[test]
fn the_device_keystore_can_hold_the_key() {
    let dir = Dir::new("device");
    let mut shell = dir.shell();
    let raw = shell.new_device_key();
    // Stand-in for the platform keystore.
    let wrap = |bytes: &[u8]| bytes.iter().map(|b| b ^ 0x5a).collect::<Vec<u8>>();
    let args = json!({ "person": "Bob", "device": "Phone", "space": "Mine" });
    shell.setup_with_device(&args, &raw, &wrap(&raw), NOW).unwrap();
    let space = first_space(&mut shell);
    add(&mut shell, &space, "note", &[("title", "text", "Bins")]);

    let mut again = dir.shell();
    assert_eq!(again.lock_kind(), Some(Lock::Device));
    assert_eq!(again.call("status", &json!({}), NOW).unwrap(), json!({ "state": "locked", "lock": "device" }));
    assert!(again.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).is_err());
    let other = again.new_device_key();
    assert!(again.unlock_with_device(&other, NOW).is_err());
    assert!(!again.is_open());
    let unwrapped = wrap(&again.wrapped_key().unwrap());
    again.unlock_with_device(&unwrapped, NOW).unwrap();
    assert_eq!(again.call("space", &json!({ "space": space }), NOW).unwrap()["items"][0]["title"], "Bins");
}

#[test]
fn items_are_added_shown_and_edited() {
    let dir = Dir::new("items");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let id = add(
        &mut shell,
        &space,
        "policy",
        &[
            ("title", "text", "  Car insurance "),
            ("provider", "text", "Wombat Mutual"),
            ("renewal", "date", "2026-12-21"),
            ("premium", "text", ""),
            ("Excess", "text", "£250"),
        ],
    );
    let at = json!({ "space": space, "item": id, "today": TODAY });
    let item = shell.call("item", &at, NOW).unwrap();
    assert_eq!(item["title"], "Car insurance");
    let names: Vec<&str> = item["fields"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["title", "provider", "renewal", "Excess"], "the type's order, then the rest; blanks left out");
    assert_eq!(field(&item, "renewal")["label"], "Renewal date");
    assert_eq!(field(&item, "renewal")["days"], 12);
    assert_eq!(field(&item, "Excess")["label"], "Excess");
    assert_eq!(field(&item, "provider")["changed"]["by"]["you"], true);

    // Change one field, clear another, leave the rest alone.
    let edit = json!({
        "space": space, "item": id, "type": "policy",
        "set": [
            { "name": "title", "kind": "text", "value": "Car insurance" },
            { "name": "provider", "kind": "text", "value": "Numbat Direct" },
            { "name": "Excess", "kind": "text", "value": "" },
        ],
    });
    shell.call("save_item", &edit, NOW + 1000).unwrap();
    let item = shell.call("item", &at, NOW).unwrap();
    assert_eq!(field(&item, "provider")["value"], "Numbat Direct");
    assert_eq!(field(&item, "provider")["edits"], 2);
    assert_eq!(field(&item, "title")["edits"], 1, "an unchanged field is not written again");
    assert_eq!(field(&item, "Excess"), &Json::Null);
    assert_eq!(field(&item, "renewal")["value"], "2026-12-21");

    let history = shell.call("history", &json!({ "space": space, "item": id, "field": "provider" }), NOW).unwrap();
    assert_eq!(history[0]["value"], "Numbat Direct");
    assert_eq!(history[0]["current"], true);
    assert_eq!(history[1]["value"], "Wombat Mutual");

    for (kind, bad) in [("date", "2026-02-30"), ("date", "soon"), ("int", "seven"), ("colour", "red")] {
        let edit = json!({ "space": space, "item": id, "set": [{ "name": "x", "kind": kind, "value": bad }] });
        assert!(shell.call("save_item", &edit, NOW).is_err(), "{kind} {bad}");
    }
    assert!(shell.call("save_item", &json!({ "space": space, "type": "note", "set": [] }), NOW).is_err());

    shell.call("delete_item", &at, NOW).unwrap();
    assert!(shell.call("item", &at, NOW).is_err());
    assert!(shell.call("save_item", &edit, NOW).is_err(), "a deleted item is not quietly brought back");
    assert_eq!(shell.call("space", &json!({ "space": space }), NOW).unwrap()["items"], json!([]));
}

#[test]
fn secrets_cross_only_when_asked_for() {
    let dir = Dir::new("secrets");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let id = add(
        &mut shell,
        &space,
        "login",
        &[("title", "text", "Wombat Bank"), ("username", "text", "bob"), ("password", "secret", "hunter2")],
    );
    let at = json!({ "space": space, "item": id });
    let everything = [
        shell.call("overview", &json!({ "today": TODAY }), NOW).unwrap(),
        shell.call("space", &json!({ "space": space }), NOW).unwrap(),
        shell.call("item", &at, NOW).unwrap(),
        shell.call("history", &json!({ "space": space, "item": id, "field": "password" }), NOW).unwrap(),
    ];
    for view in &everything {
        assert!(!view.to_string().contains("hunter2"));
    }
    assert_eq!(field(&everything[2], "password")["kind"], "secret");
    assert_eq!(everything[3][0]["hidden"], true);
    assert_eq!(everything[1]["items"][0]["summary"], "bob");

    let reveal = json!({ "space": space, "item": id, "field": "password" });
    assert_eq!(shell.call("reveal", &reveal, NOW).unwrap(), "hunter2");

    // Saving the item without naming the password leaves it alone.
    let edit = json!({ "space": space, "item": id, "set": [{ "name": "username", "kind": "text", "value": "bobby" }] });
    shell.call("save_item", &edit, NOW).unwrap();
    assert_eq!(shell.call("reveal", &reveal, NOW).unwrap(), "hunter2");

    let edit = json!({ "space": space, "item": id, "set": [{ "name": "password", "kind": "secret", "value": "correct-battery" }] });
    shell.call("save_item", &edit, NOW).unwrap();
    let shown = json!({ "space": space, "item": id, "field": "password", "reveal": true });
    let history = shell.call("history", &shown, NOW).unwrap();
    assert_eq!(history[0]["value"], "correct-battery");
    assert_eq!(history[1]["value"], "hunter2");
}

#[test]
fn several_spaces_and_moving_between_them() {
    let dir = Dir::new("spaces");
    let mut shell = dir.shell();
    let mine = setup(&mut shell);
    let home = shell.call("new_space", &json!({ "name": "Home" }), NOW).unwrap().as_str().unwrap().to_string();
    assert_ne!(mine, home);
    let id = add(
        &mut shell,
        &mine,
        "login",
        &[("title", "text", "Council tax"), ("password", "secret", "hunter2"), ("Account", "text", "12345")],
    );
    add(&mut shell, &home, "note", &[("title", "text", "Bins")]);

    let moved = shell.call("move_item", &json!({ "space": mine, "item": id, "to": home }), NOW).unwrap();
    let moved = moved.as_str().unwrap();
    assert_ne!(moved, id, "it is a new item in the other space");
    assert!(shell.call("move_item", &json!({ "space": home, "item": moved, "to": home }), NOW).is_err());
    shell.call("rename_space", &json!({ "space": home, "name": "Household" }), NOW).unwrap();

    // All of it survives a restart.
    let mut again = dir.shell();
    again.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap();
    let overview = again.call("overview", &json!({ "today": TODAY }), NOW).unwrap();
    let spaces: Vec<(&str, u64)> = overview["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["name"].as_str().unwrap(), s["items"].as_u64().unwrap()))
        .collect();
    assert_eq!(spaces, [("Mine", 0), ("Household", 2)]);
    let item = again.call("item", &json!({ "space": home, "item": moved }), NOW).unwrap();
    assert_eq!(item["type"], "login");
    assert_eq!(field(&item, "Account")["value"], "12345");
    assert_eq!(again.call("reveal", &json!({ "space": home, "item": moved, "field": "password" }), NOW).unwrap(), "hunter2");
    assert!(again.call("item", &json!({ "space": mine, "item": id }), NOW).is_err());
}

#[test]
fn what_is_coming_up() {
    let dir = Dir::new("due");
    let mut shell = dir.shell();
    let mine = setup(&mut shell);
    let home = shell.call("new_space", &json!({ "name": "Home" }), NOW).unwrap().as_str().unwrap().to_string();
    add(&mut shell, &home, "policy", &[("title", "text", "Car insurance"), ("renewal", "date", "2026-12-21")]);
    add(&mut shell, &home, "policy", &[("title", "text", "Boiler cover"), ("renewal", "date", "2027-06-01")]);
    add(&mut shell, &mine, "identity", &[("title", "text", "Passport"), ("issued", "date", "2016-11-30"), ("expires", "date", "2026-11-30")]);
    add(&mut shell, &mine, "note", &[("title", "text", "MOT"), ("due", "date", "2026-12-09")]);

    let overview = shell.call("overview", &json!({ "today": TODAY }), NOW).unwrap();
    let coming: Vec<(&str, i64, &str)> = overview["coming_up"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["title"].as_str().unwrap(), c["due"]["days"].as_i64().unwrap(), c["space_name"].as_str().unwrap()))
        .collect();
    assert_eq!(coming, [("Passport", -9, "Mine"), ("MOT", 0, "Mine"), ("Car insurance", 12, "Home")]);

    let list = shell.call("space", &json!({ "space": home, "today": TODAY }), NOW).unwrap();
    assert_eq!(list["items"][0]["title"], "Boiler cover");
    assert_eq!(list["items"][0]["due"]["days"], 174);
}

#[test]
fn it_locks_itself_when_left_alone() {
    let dir = Dir::new("idle");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let list = json!({ "space": space });
    let minute = 60_000;
    // Used every few minutes, it stays open however long that goes on.
    for n in 1..=4 {
        assert!(shell.call("space", &list, NOW + n * 4 * minute).is_ok());
    }
    let last = NOW + 16 * minute;
    assert!(shell.call("space", &list, last + topdrawer_shell::IDLE_LOCK_MS).is_ok());
    let later = last + 2 * topdrawer_shell::IDLE_LOCK_MS + 1;
    assert_eq!(shell.call("space", &list, later).unwrap_err(), "Top Drawer is locked.");
    assert_eq!(shell.call("status", &json!({}), later).unwrap()["state"], "locked");
    shell.call("unlock", &json!({ "passphrase": "correct horse" }), later).unwrap();
    assert!(shell.call("space", &list, later + minute).is_ok());
}

// ---- two devices -----------------------------------------------------------

fn setup_as(shell: &mut Shell<OsEntropy>, person: &str, device: &str) -> String {
    let args = json!({ "person": person, "device": device, "space": "Mine", "passphrase": "correct horse" });
    shell.call("setup", &args, NOW).unwrap();
    first_space(shell)
}

fn text(value: &Json) -> String {
    value.as_str().unwrap().to_string()
}

/// Bob lets Bobbette into `space`. Returns her id for the space.
fn pair(bob: &mut Shell<OsEntropy>, space: &str, other: &mut Shell<OsEntropy>, person: Option<&str>) -> String {
    let invite = other.call("join_start", &json!({}), NOW).unwrap();
    let read = bob.call("admit_read", &json!({ "space": space, "code": invite["code"] }), NOW).unwrap();
    assert_eq!(read["already"], false);
    let admitted = bob.call("admit", &json!({ "space": space, "code": invite["code"], "person": person }), NOW).unwrap();
    other.call("join_card", &json!({ "code": admitted["code"] }), NOW).unwrap();
    let joined = other.call("open_file", &json!({ "data": admitted["welcome"] }), NOW).unwrap();
    assert_eq!(joined["kind"], "welcome");
    assert_eq!(joined["space"], space);
    text(&joined["space"])
}

/// Carry one file from `from` to `to`.
fn carry(from: &mut Shell<OsEntropy>, to: &mut Shell<OsEntropy>, space: &str) -> Json {
    let file = from.call("send", &json!({ "space": space }), NOW).unwrap();
    to.call("open_file", &json!({ "data": file["data"] }), NOW).unwrap()
}

#[test]
fn pairing_and_passing_changes() {
    let (a, b) = (Dir::new("pair-a"), Dir::new("pair-b"));
    let (mut bob, mut bobbette) = (a.shell(), b.shell());
    let space = setup_as(&mut bob, "Bob", "Laptop");
    setup_as(&mut bobbette, "Bobbette", "Phone");
    add(&mut bob, &space, "login", &[("title", "text", "Council tax"), ("password", "secret", "hunter2")]);
    assert!(bob.call("send", &json!({ "space": space }), NOW).unwrap_err().contains("Nobody else"));

    // The codes are QR codes of a size a phone reads easily.
    let invite = bobbette.call("join_start", &json!({}), NOW).unwrap();
    let rows = invite["qr"].as_array().unwrap();
    assert!(rows.len() <= 57, "invite QR is {} modules wide", rows.len());
    assert!(rows.iter().all(|r| r.as_str().unwrap().len() == rows.len()));
    // Asking again shows the same invite; it survives a lock.
    assert_eq!(bobbette.call("join_start", &json!({}), NOW).unwrap()["code"], invite["code"]);
    assert_eq!(bobbette.call("overview", &json!({}), NOW).unwrap()["joining"]["code"], invite["code"]);

    // Each code is refused where the other belongs.
    assert!(bobbette.call("join_card", &json!({ "code": invite["code"] }), NOW).unwrap_err().contains("joining code"));
    assert!(bob.call("admit_read", &json!({ "space": space, "code": "hello" }), NOW).unwrap_err().contains("not a Top Drawer code"));

    pair(&mut bob, &space, &mut bobbette, None);
    let overview = bobbette.call("overview", &json!({ "today": TODAY }), NOW).unwrap();
    assert!(overview["joining"].is_null());
    let joined = &overview["spaces"][1];
    assert_eq!((joined["name"].as_str(), joined["items"].as_u64(), joined["people"].as_u64()), (Some("With Bob"), Some(1), Some(2)));

    // She has what Bob had, secret included.
    let list = bobbette.call("space", &json!({ "space": space }), NOW).unwrap();
    let item = text(&list["items"][0]["id"]);
    assert_eq!(bobbette.call("reveal", &json!({ "space": space, "item": item, "field": "password" }), NOW).unwrap(), "hunter2");

    // Her first file back lets Bob read her; then changes go both ways.
    let set = json!([{ "name": "password", "kind": "secret", "value": "correct-battery" }]);
    bobbette.call("save_item", &json!({ "space": space, "item": item, "set": set }), NOW + 1000).unwrap();
    let got = carry(&mut bobbette, &mut bob, &space);
    assert_eq!((got["kind"].as_str(), got["from"]["person"].as_str()), (Some("changes"), Some("Bobbette")));
    assert_eq!(got["first"], true);
    assert!(got["changes"].as_u64().unwrap() >= 1);
    assert_eq!(bob.call("reveal", &json!({ "space": space, "item": item, "field": "password" }), NOW).unwrap(), "correct-battery");

    add(&mut bob, &space, "note", &[("title", "text", "Bins"), ("body", "text", "Tuesday")]);
    // One change for each field written, and one for the type.
    assert_eq!(bob.call("overview", &json!({}), NOW).unwrap()["spaces"][0]["to_send"], 3);
    carry(&mut bob, &mut bobbette, &space);
    assert_eq!(bobbette.call("space", &json!({ "space": space }), NOW).unwrap()["items"].as_array().unwrap().len(), 2);
    // Bob learns she has it from her next file.
    assert_eq!(carry(&mut bobbette, &mut bob, &space)["first"], false);
    assert_eq!(bob.call("overview", &json!({}), NOW).unwrap()["spaces"][0]["to_send"], 0);

    // All of it is still there after a restart.
    let mut bobbette = b.shell();
    bobbette.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap();
    assert_eq!(bobbette.call("space", &json!({ "space": space }), NOW).unwrap()["items"].as_array().unwrap().len(), 2);

    // A file for a space this device is not in, and a file that is not ours.
    let (c, mut carol) = { let d = Dir::new("pair-c"); let s = d.shell(); (d, s) };
    setup_as(&mut carol, "Carol", "Tablet");
    let file = bob.call("send", &json!({ "space": space }), NOW).unwrap();
    assert!(carol.call("open_file", &json!({ "data": file["data"] }), NOW).unwrap_err().contains("not on this device"));
    assert!(carol.call("open_file", &json!({ "data": "aGVsbG8" }), NOW).unwrap_err().contains("not a Top Drawer file"));
    drop(c);
}

#[test]
fn members_and_removing_a_device() {
    let (a, b, c) = (Dir::new("mem-a"), Dir::new("mem-b"), Dir::new("mem-c"));
    let (mut laptop, mut phone, mut bobbette) = (a.shell(), b.shell(), c.shell());
    let space = setup_as(&mut laptop, "Bob", "Laptop");
    setup_as(&mut phone, "Bob", "Phone");
    setup_as(&mut bobbette, "Bobbette", "Phone");

    // Bob's phone is another device of Bob's; Bobbette is someone new.
    let me = laptop.call("members", &json!({ "space": space }), NOW).unwrap();
    let bob_id = text(&me["people"][0]["id"]);
    pair(&mut laptop, &space, &mut phone, Some(&bob_id));
    pair(&mut laptop, &space, &mut bobbette, None);

    let members = laptop.call("members", &json!({ "space": space }), NOW).unwrap();
    let people = members["people"].as_array().unwrap();
    assert_eq!(people.len(), 2);
    assert_eq!((people[0]["name"].as_str(), people[0]["you"].as_bool()), (Some("Bob"), Some(true)));
    let devices: Vec<_> = people[0]["devices"].as_array().unwrap().iter().map(|d| (d["device"].as_str().unwrap(), d["you"] == true)).collect();
    assert_eq!(devices, [("Laptop", true), ("Phone", false)]);
    assert_eq!(people[1]["name"], "Bobbette");
    assert!(people[1]["devices"][0]["heard"].is_null());

    // Everyone hears from everyone.
    for _ in 0..2 {
        carry(&mut phone, &mut laptop, &space);
        carry(&mut bobbette, &mut laptop, &space);
        let file = laptop.call("send", &json!({ "space": space }), NOW).unwrap();
        phone.call("open_file", &json!({ "data": file["data"] }), NOW).unwrap();
        bobbette.call("open_file", &json!({ "data": file["data"] }), NOW).unwrap();
    }
    let members = laptop.call("members", &json!({ "space": space }), NOW).unwrap();
    assert_eq!(members["people"][1]["devices"][0]["heard"], NOW);

    // The phone is lost. It cannot remove itself; the laptop removes it.
    let phone_id = text(&members["people"][0]["devices"][1]["id"]);
    let laptop_id = text(&members["people"][0]["devices"][0]["id"]);
    assert!(laptop.call("remove_device", &json!({ "space": space, "replica": laptop_id }), NOW).unwrap_err().contains("cannot remove itself"));
    laptop.call("remove_device", &json!({ "space": space, "replica": phone_id }), NOW).unwrap();
    let members = laptop.call("members", &json!({ "space": space }), NOW).unwrap();
    assert_eq!(members["people"][0]["devices"].as_array().unwrap().len(), 1);
    assert_eq!((members["removed"][0]["device"].as_str(), members["removed"][0]["by"]["you"].as_bool()), (Some("Phone"), Some(true)));

    // What the laptop writes next reaches Bobbette and not the phone.
    add(&mut laptop, &space, "note", &[("title", "text", "New alarm code"), ("body", "text", "4471")]);
    let file = laptop.call("send", &json!({ "space": space }), NOW).unwrap();
    let got = bobbette.call("open_file", &json!({ "data": file["data"] }), NOW).unwrap();
    assert_eq!(got["removed"][0]["device"], "Phone");
    assert!(phone.call("open_file", &json!({ "data": file["data"] }), NOW).is_err());
    // And the laptop takes nothing more from it.
    add(&mut phone, &space, "note", &[("title", "text", "From the thief")]);
    let file = phone.call("send", &json!({ "space": space }), NOW).unwrap();
    assert!(laptop.call("open_file", &json!({ "data": file["data"] }), NOW).unwrap_err().contains("removed"));
}

fn coming(shell: &mut Shell<OsEntropy>, today: &str) -> Vec<String> {
    let overview = shell.call("overview", &json!({ "today": today }), NOW).unwrap();
    overview["coming_up"].as_array().unwrap().iter().map(|c| format!("{} {}", c["title"].as_str().unwrap(), c["due"]["level"].as_str().unwrap())).collect()
}

#[test]
fn reminders_start_when_the_item_says() {
    let dir = Dir::new("remind");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    // A policy starts reminding a month before unless told otherwise.
    add(&mut shell, &space, "policy", &[("title", "text", "House"), ("renewal", "date", "2027-01-20")]);
    add(&mut shell, &space, "policy", &[("title", "text", "Car"), ("renewal", "date", "2027-01-20"), ("remind", "int", "60")]);
    add(&mut shell, &space, "policy", &[("title", "text", "Pet"), ("renewal", "date", "2027-01-20"), ("remind", "int", "7")]);

    assert_eq!(coming(&mut shell, "2026-12-09"), ["Car quiet"]);
    assert_eq!(coming(&mut shell, "2026-12-25"), ["Car quiet", "House quiet"]);
    assert_eq!(coming(&mut shell, "2027-01-08"), ["Car soon", "House soon"]);
    // A week's notice is amber from the start: there is no quiet stage left.
    assert_eq!(coming(&mut shell, "2027-01-14"), ["Car soon", "House soon", "Pet soon"]);
    assert_eq!(coming(&mut shell, "2027-01-21"), ["Car late", "House late", "Pet late"]);
    // Overdue never goes away by itself.
    assert_eq!(coming(&mut shell, "2028-06-01").len(), 3);
}

#[test]
fn renewing_in_place_and_closing() {
    let dir = Dir::new("renew");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let car = add(&mut shell, &space, "policy", &[
        ("title", "text", "Car insurance"), ("provider", "text", "Kestrel"), ("number", "text", "K-1"),
        ("renewal", "date", "2026-12-20"), ("premium", "text", "£400"), ("covers", "text", "The Golf"),
    ]);
    let at = json!({ "space": space, "item": car, "today": TODAY });
    let item = shell.call("item", &at, NOW).unwrap();
    assert_eq!(item["closing"], "renew");
    assert_eq!(item["due"]["level"], "soon");
    assert_eq!(item["previous"], json!([]));

    // Renewed with a different provider: same item, new term, old one kept.
    let set = json!([
        { "name": "provider", "kind": "text", "value": "Harbour" }, { "name": "number", "kind": "text", "value": "H-9" },
        { "name": "renewal", "kind": "date", "value": "2027-12-20" }, { "name": "premium", "kind": "text", "value": "£350" },
    ]);
    shell.call("renew_item", &json!({ "space": space, "item": car, "today": TODAY, "set": set }), NOW + 1000).unwrap();
    let item = shell.call("item", &at, NOW).unwrap();
    assert_eq!(field(&item, "provider")["value"], "Harbour");
    assert_eq!(field(&item, "covers")["value"], "The Golf");
    assert_eq!(item["due"]["level"], "none");
    assert!(field(&item, "renewed").is_null(), "the marker is not shown as a detail");
    let old = &item["previous"][0]["fields"];
    let was = |name: &str| old.as_array().unwrap().iter().find(|f| f["name"] == name).map(|f| f["value"].clone());
    assert_eq!(was("provider"), Some(json!("Kestrel")));
    assert_eq!(was("renewal"), Some(json!("2026-12-20")));
    assert_eq!(was("premium"), Some(json!("£400")));
    assert_eq!(was("covers"), None, "what it covers is not part of a term");
    assert!(coming(&mut shell, TODAY).is_empty());

    // A second renewal adds a second old term, newest first.
    let set = json!([{ "name": "renewal", "kind": "date", "value": "2028-12-20" }]);
    shell.call("renew_item", &json!({ "space": space, "item": car, "today": "2027-12-01", "set": set }), NOW + 2000).unwrap();
    let item = shell.call("item", &at, NOW).unwrap();
    assert_eq!(item["previous"].as_array().unwrap().len(), 2);
    assert_eq!(item["previous"][0]["fields"].as_array().unwrap().iter().find(|f| f["name"] == "renewal").unwrap()["value"], "2027-12-20");

    // Closing: out of the list and the reminders, kept under "old".
    let tv = add(&mut shell, &space, "policy", &[("title", "text", "TV licence"), ("renewal", "date", "2026-12-01")]);
    assert_eq!(coming(&mut shell, TODAY), ["TV licence late"]);
    shell.call("close_item", &json!({ "space": space, "item": tv, "today": TODAY, "why": "stopped" }), NOW).unwrap();
    assert!(coming(&mut shell, TODAY).is_empty());
    let list = shell.call("space", &json!({ "space": space, "today": TODAY }), NOW).unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["old"][0]["title"], "TV licence");
    assert_eq!(list["old"][0]["closed"], json!({ "date": TODAY, "why": "stopped" }));
    let closed = shell.call("item", &json!({ "space": space, "item": tv, "today": TODAY }), NOW).unwrap();
    assert!(closed["due"].is_null());

    // It survives a lock, and can be reopened.
    shell.call("lock", &json!({}), NOW).unwrap();
    shell.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap();
    shell.call("reopen_item", &json!({ "space": space, "item": tv }), NOW).unwrap();
    assert_eq!(coming(&mut shell, TODAY), ["TV licence late"]);
    // Renewing a closed item reopens it.
    shell.call("close_item", &json!({ "space": space, "item": tv, "today": TODAY, "why": "replaced" }), NOW).unwrap();
    let set = json!([{ "name": "renewal", "kind": "date", "value": "2027-12-01" }]);
    shell.call("renew_item", &json!({ "space": space, "item": tv, "today": TODAY, "set": set }), NOW).unwrap();
    let list = shell.call("space", &json!({ "space": space, "today": TODAY }), NOW).unwrap();
    assert_eq!(list["old"], json!([]));
}

#[test]
fn a_sign_in_is_its_own_item() {
    let dir = Dir::new("account");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let other = shell.call("new_space", &json!({ "name": "Home" }), NOW).unwrap().as_str().unwrap().to_string();
    let login = add(&mut shell, &space, "login", &[("title", "text", "Kestrel"), ("username", "text", "bob@example.com"), ("password", "secret", "hunter2-hunter2")]);
    let car = add(&mut shell, &space, "policy", &[("title", "text", "Car insurance"), ("account", "text", &login)]);
    let house = add(&mut shell, &space, "policy", &[("title", "text", "House insurance"), ("account", "text", &login)]);

    let item = shell.call("item", &json!({ "space": space, "item": car, "today": TODAY }), NOW).unwrap();
    assert_eq!(item["account"]["title"], "Kestrel");
    assert_eq!(item["account"]["username"], "bob@example.com");
    assert_eq!(item["account"]["password"], true);
    assert!(field(&item, "account").is_null(), "the pointer is not shown as a detail");
    assert!(!item.to_string().contains("hunter2"));
    let used = shell.call("item", &json!({ "space": space, "item": login, "today": TODAY }), NOW).unwrap()["used_by"].clone();
    assert_eq!(used.as_array().unwrap().len(), 2);

    // Moved to another space, the policy no longer points at it.
    let moved = shell.call("move_item", &json!({ "space": space, "item": car, "to": other }), NOW).unwrap();
    let item = shell.call("item", &json!({ "space": other, "item": moved, "today": TODAY }), NOW).unwrap();
    assert!(item["account"].is_null());

    // The sign-in outlives a closed policy, and a deleted sign-in leaves the policy whole.
    shell.call("close_item", &json!({ "space": space, "item": house, "today": TODAY }), NOW).unwrap();
    let kept = shell.call("item", &json!({ "space": space, "item": login, "today": TODAY }), NOW).unwrap();
    assert_eq!(kept["title"], "Kestrel");
    shell.call("delete_item", &json!({ "space": space, "item": login }), NOW).unwrap();
    let item = shell.call("item", &json!({ "space": space, "item": house, "today": TODAY }), NOW).unwrap();
    assert!(item["account"].is_null());
    assert_eq!(item["title"], "House insurance");
}

#[test]
fn what_the_phone_is_told_to_say() {
    let dir = Dir::new("notices");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    // Renews 42 days after TODAY, reminding from 30 days before.
    let car = add(&mut shell, &space, "policy", &[("title", "text", "Car"), ("renewal", "date", "2027-01-20"), ("password", "secret", "hunter2-hunter2")]);
    let said = shell.call("reminders", &json!({ "today": TODAY }), NOW).unwrap();
    let when: Vec<(i64, i64)> = said.as_array().unwrap().iter().map(|n| (n["before"].as_i64().unwrap(), n["from_now"].as_i64().unwrap())).collect();
    assert_eq!(when, [(30, 12), (14, 28), (0, 42), (-7, 49)]);
    assert_eq!(said[0]["title"], "Car");
    assert!(!said.to_string().contains("hunter2"));

    // With a week's notice there is no fortnight warning; once closed, nothing.
    shell.call("save_item", &json!({ "space": space, "item": car, "set": [{ "name": "remind", "kind": "int", "value": "7" }] }), NOW).unwrap();
    let said = shell.call("reminders", &json!({ "today": TODAY }), NOW).unwrap();
    assert_eq!(said.as_array().unwrap().iter().map(|n| n["before"].as_i64().unwrap()).collect::<Vec<_>>(), [7, 0, -7]);
    // Overdue: only the week-after nudge is still to come.
    let said = shell.call("reminders", &json!({ "today": "2027-01-22" }), NOW).unwrap();
    assert_eq!(said.as_array().unwrap().len(), 1);
    shell.call("close_item", &json!({ "space": space, "item": car, "today": TODAY }), NOW).unwrap();
    assert_eq!(shell.call("reminders", &json!({ "today": TODAY }), NOW).unwrap(), json!([]));
}

#[test]
fn backing_up_and_restoring() {
    let (a, b) = (Dir::new("backup-a"), Dir::new("backup-b"));
    let (mut bob, mut fresh) = (a.shell(), b.shell());
    let mine = setup(&mut bob);
    let home = text(&bob.call("new_space", &json!({ "name": "Home" }), NOW).unwrap());
    add(&mut bob, &mine, "login", &[("title", "text", "Bank"), ("password", "secret", "hunter2-hunter2")]);
    add(&mut bob, &home, "policy", &[("title", "text", "Car insurance"), ("renewal", "date", "2027-01-20")]);

    // No backup without words, and the words are not kept until written down.
    assert!(bob.call("backup", &json!({}), NOW).unwrap_err().contains("recovery words"));
    let status = bob.call("overview", &json!({}), NOW).unwrap()["backup"].clone();
    assert_eq!(status["words"], false);
    assert!(status["behind"].as_u64().unwrap() > 0);
    let shown = bob.call("words_new", &json!({}), NOW).unwrap();
    let words = text(&shown["words"]);
    assert_eq!(words.split(' ').count(), 5);
    assert!(shown["qr"].as_array().unwrap().len() > 20);
    assert_eq!(bob.call("overview", &json!({}), NOW).unwrap()["backup"]["words"], false);
    assert!(bob.call("words_set", &json!({ "words": "correct horse battery staple zzzz" }), NOW).unwrap_err().contains("not a word"));
    bob.call("words_set", &json!({ "words": words }), NOW).unwrap();
    // Case and spacing do not matter when checking them.
    bob.call("words_check", &json!({ "words": format!("  {}  ", words.to_uppercase()) }), NOW).unwrap();
    assert!(bob.call("words_check", &json!({ "words": "abacus abdomen abdominal abide abiding" }), NOW).unwrap_err().contains("not this device"));

    // One file for everything; the device remembers when and where.
    let made = bob.call("backup", &json!({ "where": "the USB stick" }), NOW + 5).unwrap();
    assert_eq!(made["spaces"], 2);
    let status = bob.call("overview", &json!({}), NOW).unwrap()["backup"].clone();
    assert_eq!(status, json!({ "words": true, "made": NOW + 5, "where": "the USB stick", "behind": 0 }));
    add(&mut bob, &home, "note", &[("title", "text", "Later")]);
    assert!(bob.call("overview", &json!({}), NOW).unwrap()["backup"]["behind"].as_u64().unwrap() > 0);
    // It survives a lock.
    bob.call("lock", &json!({}), NOW).unwrap();
    bob.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap();
    assert_eq!(bob.call("overview", &json!({}), NOW).unwrap()["backup"]["where"], "the USB stick");

    // Opened like any file, it says it is a backup and asks for the words.
    setup_as(&mut fresh, "Bob", "New phone");
    assert_eq!(fresh.call("open_file", &json!({ "data": made["data"] }), NOW).unwrap(), json!({ "kind": "backup" }));
    let wrong = json!({ "data": made["data"], "words": "abacus abdomen abdominal abide abiding" });
    assert!(fresh.call("restore_read", &wrong, NOW).unwrap_err().contains("not the words"));
    let found = fresh.call("restore_read", &json!({ "data": made["data"], "words": words }), NOW).unwrap();
    let names: Vec<&str> = found.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Mine", "Home"]);
    assert_eq!(found[0]["here"], false);
    assert!(!made["data"].as_str().unwrap().contains("Home"));

    // Each comes back as a new space, named as it was, with its contents.
    let ids: Vec<Json> = found.as_array().unwrap().iter().map(|s| s["id"].clone()).collect();
    assert!(fresh.call("restore", &json!({ "data": made["data"], "words": words, "spaces": [] }), NOW).unwrap_err().contains("at least one"));
    let back = fresh.call("restore", &json!({ "data": made["data"], "words": words, "spaces": ids }), NOW + 10).unwrap();
    let overview = fresh.call("overview", &json!({ "today": TODAY }), NOW).unwrap();
    let spaces: Vec<&str> = overview["spaces"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    // The new device's own empty "Mine" has made way for the one restored.
    assert_eq!(spaces, ["Mine", "Home"]);
    assert_ne!(back[1], json!(home), "a restored space is a new space");
    // Restored again, they sit beside the ones now in use.
    add(&mut fresh, back[0].as_str().unwrap(), "note", &[("title", "text", "Since")]);
    fresh.call("restore", &json!({ "data": made["data"], "words": words, "spaces": [ids[0]] }), NOW + 11).unwrap();
    let again = fresh.call("overview", &json!({}), NOW).unwrap();
    assert_eq!(again["spaces"][2]["name"], "Mine (restored)");
    let list = fresh.call("space", &json!({ "space": back[1], "today": TODAY }), NOW).unwrap();
    assert_eq!(list["items"][0]["title"], "Car insurance");
    let bank = fresh.call("space", &json!({ "space": back[0], "today": TODAY }), NOW).unwrap()["items"][0]["id"].clone();
    assert_eq!(fresh.call("reveal", &json!({ "space": back[0], "item": bank, "field": "password" }), NOW).unwrap(), "hunter2-hunter2");
    // The same words now protect the new device's backups.
    assert_eq!(overview["backup"]["words"], true);
    fresh.call("words_check", &json!({ "words": words }), NOW).unwrap();
}

#[test]
fn a_backup_kept_by_the_other_person() {
    let (a, b) = (Dir::new("keep-a"), Dir::new("keep-b"));
    let (mut bob, mut bobbette) = (a.shell(), b.shell());
    let mine = setup_as(&mut bob, "Bob", "Laptop");
    setup_as(&mut bobbette, "Bobbette", "Phone");
    let home = text(&bob.call("new_space", &json!({ "name": "Home" }), NOW).unwrap());
    add(&mut bob, &mine, "note", &[("title", "text", "Private thing")]);
    assert!(bob.call("keep", &json!({ "space": home }), NOW).unwrap_err().contains("recovery words"));
    let words = text(&bob.call("words_new", &json!({}), NOW).unwrap()["words"]);
    bob.call("words_set", &json!({ "words": words }), NOW).unwrap();
    assert!(bob.call("keep", &json!({ "space": home }), NOW).unwrap_err().contains("Nobody else"));
    pair(&mut bob, &home, &mut bobbette, None);
    carry(&mut bobbette, &mut bob, &home);

    // Bob's private space goes into Home for Bobbette's phone to hold.
    assert_eq!(bob.call("keep", &json!({ "space": home }), NOW + 1).unwrap(), 1);
    let kept = bob.call("kept", &json!({ "space": home }), NOW).unwrap();
    assert_eq!(kept[0]["label"], "Mine");
    assert_eq!(kept[0]["mine"], true);
    assert_eq!((kept[0]["held"].as_u64(), kept[0]["waiting"].as_u64()), (Some(0), Some(1)));
    carry(&mut bob, &mut bobbette, &home);
    carry(&mut bobbette, &mut bob, &home);
    let kept = bob.call("kept", &json!({ "space": home }), NOW).unwrap();
    assert_eq!((kept[0]["held"].as_u64(), kept[0]["waiting"].as_u64()), (Some(1), Some(0)));

    // She can hand it back, cannot read it, and it restores with his words.
    let hers = bobbette.call("kept", &json!({ "space": home }), NOW).unwrap();
    assert_eq!(hers[0]["mine"], false);
    assert_eq!(hers[0]["by"]["person"], "Bob");
    let file = bobbette.call("kept_file", &json!({ "space": home, "of": hers[0]["of"], "by": hers[0]["by_id"] }), NOW).unwrap();
    let found = bobbette.call("restore_read", &json!({ "data": file["data"], "words": words }), NOW).unwrap();
    assert_eq!(found[0]["id"], json!(mine));
    assert!(found[0]["name"].is_null(), "a single backup does not carry its name");
    let back = bobbette.call("restore", &json!({ "data": file["data"], "words": words, "spaces": [mine] }), NOW).unwrap();
    let list = bobbette.call("space", &json!({ "space": back[0], "today": TODAY }), NOW).unwrap();
    assert_eq!(list["items"][0]["title"], "Private thing");

    // Taken back, it goes.
    bob.call("withdraw", &json!({ "space": home, "of": mine }), NOW + 2).unwrap();
    assert_eq!(bob.call("kept", &json!({ "space": home }), NOW).unwrap(), json!([]));

    // A device can take its copy of a space away, but not its last one.
    bobbette.call("forget_space", &json!({ "space": home }), NOW).unwrap();
    assert!(bobbette.call("forget_space", &json!({ "space": home }), NOW).is_err());
    let left = bobbette.call("overview", &json!({}), NOW).unwrap();
    assert!(left["spaces"].as_array().unwrap().iter().all(|s| s["id"] != json!(home)));
    bobbette.call("lock", &json!({}), NOW).unwrap();
    bobbette.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap();
}

#[test]
fn one_time_codes() {
    let dir = Dir::new("otp");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let id = add(&mut shell, &space, "login", &[("title", "text", "Bank"), ("otp", "code", "gezd gnbv gy3t qojq gezd gnbv gy3t qojq")]);
    // The key is never shown with the item; the code is asked for.
    let item = shell.call("item", &json!({ "space": space, "item": id }), NOW).unwrap();
    let field = item["fields"].as_array().unwrap().iter().find(|f| f["name"] == "otp").unwrap();
    assert_eq!((field["kind"].as_str(), field["label"].as_str(), field["value"].is_null()), (Some("code"), Some("One-time code"), true));
    let got = shell.call("code", &json!({ "space": space, "item": id }), NOW).unwrap();
    assert_eq!(got["code"].as_str().unwrap().len(), 6);
    assert_eq!(got["period"], 30);
    assert_eq!(got["left"].as_u64().unwrap(), 30 - (NOW / 1000) % 30);
    // It is kept in the form other apps take.
    let kept = shell.call("reveal", &json!({ "space": space, "item": id, "field": "otp" }), NOW).unwrap();
    assert_eq!(kept, "otpauth://totp/?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
    let bad = json!({ "space": space, "item": id, "set": [{ "name": "otp", "kind": "code", "value": "not a key!" }] });
    assert!(shell.call("save_item", &bad, NOW).unwrap_err().contains("setup key"));
    assert_eq!(shell.call("read_code", &json!({ "width": 2, "height": 2, "data": "AAAAAA" }), NOW).unwrap(), Json::Null);
}
