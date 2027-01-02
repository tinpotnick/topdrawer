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
    // A category is listed with the item, and is never taken for its title.
    let filed = add(&mut again, &space, "login", &[("category", "text", " Insurance "), ("username", "text", "bob")]);
    let list = again.call("space", &json!({ "space": space, "today": TODAY }), NOW).unwrap();
    let row = list["items"].as_array().unwrap().iter().find(|i| i["id"] == filed.as_str()).unwrap();
    assert_eq!((row["category"].as_str(), row["title"].as_str()), (Some("Insurance"), Some("bob")));
    assert!(list["items"][0]["category"].is_null());
    // When it was last written, for listing by what changed last.
    assert!(list["items"][0]["changed"].as_u64().unwrap() >= NOW);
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
fn a_file_taken_in_names_the_items_it_touched() {
    let (a, b) = (Dir::new("touched-a"), Dir::new("touched-b"));
    let (mut bob, mut bobbette) = (a.shell(), b.shell());
    let space = setup_as(&mut bob, "Bob", "Laptop");
    setup_as(&mut bobbette, "Bobbette", "Phone");
    let tax = add(&mut bob, &space, "login", &[("title", "text", "Council tax"), ("password", "secret", "hunter2")]);
    let wifi = add(&mut bob, &space, "note", &[("title", "text", "Wifi")]);
    pair(&mut bob, &space, &mut bobbette, None);
    carry(&mut bobbette, &mut bob, &space);

    // Bob adds one, changes one and deletes one; her device says which.
    add(&mut bob, &space, "note", &[("title", "text", "Boiler")]);
    let set = json!([{ "name": "password", "kind": "secret", "value": "correct-battery" }]);
    bob.call("save_item", &json!({ "space": space, "item": tax, "set": set }), NOW).unwrap();
    bob.call("delete_item", &json!({ "space": space, "item": wifi }), NOW).unwrap();
    let got = carry(&mut bob, &mut bobbette, &space);
    let mut said: Vec<(String, String)> = got["items"].as_array().unwrap().iter().map(|i| (text(&i["title"]), text(&i["what"]))).collect();
    said.sort();
    let want: Vec<(String, String)> = [("Boiler", "added"), ("Council tax", "changed"), ("Wifi", "deleted")].iter().map(|(t, w)| (t.to_string(), w.to_string())).collect();
    assert_eq!(said, want);
    // No secret is among what is said.
    assert!(!got.to_string().contains("correct-battery"));

    // The same file again touches nothing.
    let file = bob.call("send", &json!({ "space": space }), NOW).unwrap();
    let again = bobbette.call("open_file", &json!({ "data": file["data"] }), NOW).unwrap();
    assert_eq!(again["items"].as_array().unwrap().len(), 0);
}

#[test]
fn pairing_and_passing_changes() {
    let (a, b) = (Dir::new("pair-a"), Dir::new("pair-b"));
    let (mut bob, mut bobbette) = (a.shell(), b.shell());
    let space = setup_as(&mut bob, "Bob", "Laptop");
    setup_as(&mut bobbette, "Bobbette", "Phone");
    add(&mut bob, &space, "login", &[("title", "text", "Council tax"), ("password", "secret", "hunter2")]);
    assert!(bob.call("send", &json!({ "space": space }), NOW).unwrap_err().contains("Nobody else"));

    // The codes are QR codes of a size a phone can read. The joining code
    // holds an ML-KEM key, so it is the finer of the two (SPEC.md §7.9).
    let invite = bobbette.call("join_start", &json!({}), NOW).unwrap();
    let rows = invite["qr"].as_array().unwrap();
    assert!(rows.len() <= 133, "invite QR is {} modules wide", rows.len());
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
    assert_eq!(bob.call("overview", &json!({}), NOW).unwrap()["spaces"][0]["waiting"], json!(["Bobbette (Phone)"]));
    carry(&mut bob, &mut bobbette, &space);
    assert_eq!(bobbette.call("space", &json!({ "space": space }), NOW).unwrap()["items"].as_array().unwrap().len(), 2);
    // Bob learns she has it from her next file.
    assert_eq!(carry(&mut bobbette, &mut bob, &space)["first"], false);
    assert_eq!(bob.call("overview", &json!({}), NOW).unwrap()["spaces"][0]["to_send"], 0);
    assert_eq!(bob.call("overview", &json!({}), NOW).unwrap()["spaces"][0]["waiting"], json!([]));
    assert_eq!(bob.call("overview", &json!({}), NOW).unwrap()["spaces"][0]["unconfirmed"], 0);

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
    assert_eq!((field["kind"].as_str(), field["label"].as_str(), field["value"].is_null()), (Some("code"), Some("Verification code"), true));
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

fn b64(bytes: &[u8]) -> String {
    topdrawer_core::crypto::b64_encode(bytes)
}

/// A zip with its files stored as they are, as a test stand-in for an
/// export file.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let at = out.len() as u32;
        let head = |sig: &[u8], extra: &[u8]| {
            let mut h = sig.to_vec();
            h.extend_from_slice(extra);
            h.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]); // flags, stored, time, date
            h.extend_from_slice(&[0; 4]); // checksum, not looked at
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&[0, 0]);
            h
        };
        out.extend(head(b"PK\x03\x04", &[20, 0]));
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend(head(b"PK\x01\x02", &[20, 0, 20, 0]));
        central.extend_from_slice(&[0; 10]); // comment, disk, attributes
        central.extend_from_slice(&at.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

fn titles(shell: &mut Shell<OsEntropy>, space: &str) -> Vec<String> {
    let list = shell.call("space", &json!({ "space": space, "today": TODAY }), NOW).unwrap();
    let mut out: Vec<String> = list["items"].as_array().unwrap().iter().map(|i| text(&i["title"])).collect();
    out.sort();
    out
}

fn find(shell: &mut Shell<OsEntropy>, space: &str, title: &str) -> (String, Json) {
    let list = shell.call("space", &json!({ "space": space, "today": TODAY }), NOW).unwrap();
    let id = text(&list["items"].as_array().unwrap().iter().find(|i| i["title"] == title).unwrap_or_else(|| panic!("no item {title}"))["id"]);
    let item = shell.call("item", &json!({ "space": space, "item": id, "today": TODAY }), NOW).unwrap();
    (id, item)
}

#[test]
fn a_list_of_passwords_in_and_out() {
    let dir = Dir::new("csv");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let csv = "name,url,username,password,note\nCouncil,https://council.example/login,bob@example.com,\"hunter2, really\",\"Bins on\nTuesday\"\n,https://shop.example/account,bob,pw2,\n";
    let seen = shell.call("import_read", &json!({ "data": b64(csv.as_bytes()) }), NOW).unwrap();
    assert_eq!((seen["format"].as_str(), seen["count"].as_u64()), (Some("CSV"), Some(2)));
    assert_eq!(seen["kinds"], json!([{ "type": "login", "label": "Login", "count": 2 }]));
    assert_eq!(titles(&mut shell, &space), Vec::<String>::new(), "looking changes nothing");

    let done = shell.call("import", &json!({ "space": space, "data": b64(csv.as_bytes()) }), NOW).unwrap();
    assert_eq!((done["added"].as_u64(), done["already"].as_u64()), (Some(2), Some(0)));
    assert_eq!(titles(&mut shell, &space), ["Council", "shop.example"]);
    let (id, item) = find(&mut shell, &space, "Council");
    assert_eq!(field(&item, "username")["value"], "bob@example.com");
    assert_eq!(field(&item, "notes")["value"], "Bins on\nTuesday");
    assert_eq!(field(&item, "password")["kind"], "secret");
    assert_eq!(shell.call("reveal", &json!({ "space": space, "item": id, "field": "password" }), NOW).unwrap(), "hunter2, really");
    // The same file again adds nothing.
    let again = shell.call("import", &json!({ "space": space, "data": b64(csv.as_bytes()) }), NOW).unwrap();
    assert_eq!((again["added"].as_u64(), again["already"].as_u64()), (Some(0), Some(2)));

    // Out again in the same layout; anything that is not a login is counted as left.
    add(&mut shell, &space, "note", &[("title", "text", "=A note")]);
    // Semicolons between the cells are read as well as commas.
    let semi = "Title;Website;Login;Password\nGas board;https://gas.example;bob;\"semi;colon\"\n";
    let seen = shell.call("import_read", &json!({ "data": b64(semi.as_bytes()) }), NOW).unwrap();
    assert_eq!((seen["format"].as_str(), seen["count"].as_u64()), (Some("CSV"), Some(1)));

    let out = shell.call("export", &json!({ "space": space, "format": "csv" }), NOW).unwrap();
    assert_eq!((out["count"].as_u64(), out["left"].as_u64(), out["ending"].as_str()), (Some(2), Some(1), Some("csv")));
    let text_out = String::from_utf8(topdrawer_core::crypto::b64_decode(out["data"].as_str().unwrap()).unwrap()).unwrap();
    assert!(text_out.starts_with("name,url,username,password,note\n"));
    assert!(text_out.contains("Council,https://council.example/login,bob@example.com,\"hunter2, really\",\"Bins on\nTuesday\"\n"));

    // Files that are something else say so.
    assert!(shell.call("import_read", &json!({ "data": b64(b"just,some,words\n1,2,3\n") }), NOW).unwrap_err().contains("not one Top Drawer can bring"));
    assert!(shell.call("import_read", &json!({ "data": b64(b"{\"hello\":1}") }), NOW).is_err());
}

#[test]
fn everything_leaves_and_comes_back_by_credential_exchange() {
    let (a, b) = (Dir::new("cxf-a"), Dir::new("cxf-b"));
    let (mut bob, mut other) = (a.shell(), b.shell());
    let space = setup(&mut bob);
    add(&mut bob, &space, "login", &[
        ("title", "text", "Bank"), ("url", "url", "https://bank.example"), ("username", "text", "bob"),
        ("password", "secret", "hunter2-hunter2"), ("otp", "code", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"),
        ("notes", "text", "Ask for Sam"), ("Memorable word", "secret", "walrus"),
    ]);
    add(&mut bob, &space, "policy", &[("title", "text", "Car insurance"), ("provider", "text", "Numbat Direct"), ("renewal", "date", "2027-01-20"), ("remind", "int", "60")]);
    add(&mut bob, &space, "identity", &[("title", "text", "Passport"), ("holder", "text", "Bob"), ("number", "text", "123456789"), ("expires", "date", "2031-05-01")]);
    add(&mut bob, &space, "note", &[("title", "text", "Boiler"), ("notes", "text", "Press reset twice")]);

    let out = bob.call("export", &json!({ "format": "cxf" }), NOW).unwrap();
    assert_eq!((out["count"].as_u64(), out["left"].as_u64()), (Some(4), Some(0)));
    let doc: Json = serde_json::from_slice(&topdrawer_core::crypto::b64_decode(out["data"].as_str().unwrap()).unwrap()).unwrap();
    // The parts another app reads are where the standard puts them.
    assert_eq!(doc["version"], json!({ "major": 1, "minor": 0 }));
    assert_eq!(doc["exporterDisplayName"], "Top Drawer");
    let items = doc["accounts"][0]["items"].as_array().unwrap();
    let bank = items.iter().find(|i| i["title"] == "Bank").unwrap();
    assert_eq!(bank["scope"]["urls"], json!(["https://bank.example"]));
    let cred = |t: &str| bank["credentials"].as_array().unwrap().iter().find(|c| c["type"] == t).unwrap().clone();
    assert_eq!(cred("basic-auth")["password"], json!({ "fieldType": "concealed-string", "value": "hunter2-hunter2", "label": "Password" }));
    assert_eq!(cred("totp")["secret"], "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
    assert_eq!((cred("totp")["period"].as_u64(), cred("totp")["digits"].as_u64(), cred("totp")["algorithm"].as_str()), (Some(30), Some(6), Some("sha1")));
    assert_eq!(cred("note")["content"]["value"], "Ask for Sam");
    let passport = items.iter().find(|i| i["title"] == "Passport").unwrap();
    assert_eq!(passport["credentials"][0]["type"], "identity-document");
    assert_eq!(passport["credentials"][0]["expiryDate"], json!({ "fieldType": "date", "value": "2031-05-01", "label": "Expires" }));

    // Into another Top Drawer: the same things, of the same types.
    let there = setup(&mut other);
    let done = other.call("import", &json!({ "space": there, "data": out["data"] }), NOW).unwrap();
    assert_eq!((done["format"].as_str(), done["from"].as_str(), done["added"].as_u64()), (Some("Credential Exchange"), Some("Top Drawer"), Some(4)));
    assert_eq!(done["skipped"], json!([]));
    assert_eq!(titles(&mut other, &there), ["Bank", "Boiler", "Car insurance", "Passport"]);
    let (id, bank) = find(&mut other, &there, "Bank");
    assert_eq!(bank["type"], "login");
    assert_eq!((field(&bank, "url")["kind"].as_str(), field(&bank, "otp")["kind"].as_str()), (Some("url"), Some("code")));
    assert_eq!(field(&bank, "notes")["value"], "Ask for Sam");
    assert_eq!(other.call("reveal", &json!({ "space": there, "item": id, "field": "Memorable word" }), NOW).unwrap(), "walrus");
    let bank_a = find(&mut bob, &space, "Bank").0;
    let code_a = bob.call("code", &json!({ "space": space, "item": bank_a }), NOW).unwrap();
    assert_eq!(other.call("code", &json!({ "space": there, "item": id }), NOW).unwrap(), code_a);
    let (_, car) = find(&mut other, &there, "Car insurance");
    assert_eq!((car["type"].as_str(), car["due"]["date"].as_str(), car["remind"].as_i64()), (Some("policy"), Some("2027-01-20"), Some(60)));
    assert_eq!(field(&car, "provider")["value"], "Numbat Direct");
    let (_, passport) = find(&mut other, &there, "Passport");
    assert_eq!((passport["type"].as_str(), field(&passport, "number")["value"].as_str(), field(&passport, "expires")["kind"].as_str()), (Some("identity"), Some("123456789"), Some("date")));
}

#[test]
fn from_another_apps_credential_exchange_file() {
    let dir = Dir::new("cxf-in");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let doc = json!({
        "version": { "major": 1, "minor": 0 }, "exporterRpId": "other.example", "exporterDisplayName": "Other App", "timestamp": 1705228800,
        "accounts": [{ "id": "DZSXp7iBQY-Fg-OofakQtQ", "username": "jane", "email": "jane@example.com", "collections": [], "items": [
            { "id": "9OF-QjVDQo2Wp2xWPw6ZhA", "title": "GitHub", "scope": { "urls": ["https://github.com"], "androidApps": [] }, "credentials": [
                { "type": "basic-auth", "username": { "fieldType": "string", "value": "jane" }, "password": { "fieldType": "concealed-string", "value": "pw" } },
                { "type": "totp", "secret": "GEZDGNBVGY3TQOJQ", "period": 30, "digits": 6, "algorithm": "sha1", "issuer": "GitHub" },
                { "type": "passkey", "credentialId": "AAAA", "rpId": "github.com" }] },
            { "id": "AAAAAAAAAAAAAAAAAAAAAA", "title": "Visa", "credentials": [
                { "type": "credit-card", "number": { "fieldType": "concealed-string", "value": "4111111111111111" }, "fullName": { "fieldType": "string", "value": "Jane Smith" }, "expiryDate": { "fieldType": "year-month", "value": "2029-04" } }] },
            { "id": "BBBBBBBBBBBBBBBBBBBBBB", "title": "Only a passkey", "credentials": [{ "type": "passkey", "rpId": "x.example" }] },
            { "id": "CCCCCCCCCCCCCCCCCCCCCC", "title": "Passport", "credentials": [
                { "type": "passport", "passportNumber": { "fieldType": "string", "value": "X123" }, "fullName": { "fieldType": "string", "value": "Jane Smith" }, "expiryDate": { "fieldType": "date", "value": "2030-02-01" }, "nationality": { "fieldType": "string", "value": "British" } }] }
        ] }]
    });
    let done = shell.call("import", &json!({ "space": space, "data": b64(doc.to_string().as_bytes()) }), NOW).unwrap();
    assert_eq!((done["from"].as_str(), done["added"].as_u64()), (Some("Other App"), Some(3)));
    // What could not come is said, by name.
    let skipped: Vec<(&str, bool)> = done["skipped"].as_array().unwrap().iter().map(|s| (s["title"].as_str().unwrap(), s["why"].as_str().unwrap().contains("passkey"))).collect();
    assert_eq!(skipped, [("GitHub", true), ("Only a passkey", true)]);
    assert_eq!(titles(&mut shell, &space), ["GitHub", "Passport", "Visa"]);
    let (id, visa) = find(&mut shell, &space, "Visa");
    assert_eq!((visa["type"].as_str(), field(&visa, "Card number")["kind"].as_str(), field(&visa, "Expires")["value"].as_str()), (Some("note"), Some("secret"), Some("2029-04")));
    assert_eq!(shell.call("reveal", &json!({ "space": space, "item": id, "field": "Card number" }), NOW).unwrap(), "4111111111111111");
    let (_, passport) = find(&mut shell, &space, "Passport");
    assert_eq!((passport["type"].as_str(), passport["due"]["date"].as_str(), field(&passport, "holder")["value"].as_str()), (Some("identity"), Some("2030-02-01"), Some("Jane Smith")));
    assert_eq!(field(&passport, "Nationality")["value"], "British");
    let (_, github) = find(&mut shell, &space, "GitHub");
    assert_eq!(field(&github, "otp")["kind"], "code");
}

#[test]
fn from_1password() {
    let dir = Dir::new("1pux");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let data = json!({ "accounts": [{ "attrs": { "name": "Bob" }, "vaults": [{ "attrs": { "name": "Personal" }, "items": [
        { "uuid": "a", "state": "active", "categoryUuid": "001",
          "overview": { "title": "Dropbox", "url": "https://www.dropbox.com/", "urls": [{ "label": "", "url": "https://www.dropbox.com/" }] },
          "details": { "loginFields": [
              { "value": "bob@example.com", "name": "email", "fieldType": "E", "designation": "username" },
              { "value": "most-secure", "name": "password", "fieldType": "P", "designation": "password" }],
            "notesPlain": "A note.",
            "sections": [{ "title": "Security", "name": "s1", "fields": [
              { "title": "PIN", "id": "x", "value": { "concealed": "12345" } },
              { "title": "one-time password", "id": "y", "value": { "totp": "otpauth://totp/Dropbox:bob?secret=GEZDGNBVGY3TQOJQ&issuer=Dropbox" } },
              { "title": "member since", "id": "z", "value": { "monthYear": 201903 } },
              { "title": "empty", "id": "e", "value": { "string": "" } }] }] } },
        { "uuid": "b", "state": "active", "categoryUuid": "106", "overview": { "title": "Passport" },
          "details": { "sections": [{ "title": "", "fields": [
              { "title": "full name", "value": { "string": "Bob Example" } },
              { "title": "number", "value": { "string": "P998877" } },
              { "title": "expiry date", "value": { "date": 1924992000 } }] }] } },
        { "uuid": "c", "state": "active", "categoryUuid": "003", "overview": { "title": "Alarm" }, "details": { "notesPlain": "Code is in the drawer" } },
        { "uuid": "d", "state": "archived", "categoryUuid": "001", "overview": { "title": "Old thing" }, "details": {} },
        { "uuid": "e", "state": "active", "categoryUuid": "006", "overview": { "title": "Scan of deeds" }, "details": { "documentAttributes": { "fileName": "deeds.pdf", "documentId": "q" } } }
    ] }] }] });
    let file = zip(&[("export.attributes", br#"{"version":3}"#), ("export.data", data.to_string().as_bytes()), ("files/q___deeds.pdf", b"%PDF")]);
    let done = shell.call("import", &json!({ "space": space, "data": b64(&file) }), NOW).unwrap();
    assert_eq!((done["format"].as_str(), done["added"].as_u64()), (Some("1Password"), Some(3)));
    let skipped: Vec<&str> = done["skipped"].as_array().unwrap().iter().map(|s| s["title"].as_str().unwrap()).collect();
    assert_eq!(skipped, ["Old thing", "Scan of deeds"]);
    assert_eq!(titles(&mut shell, &space), ["Alarm", "Dropbox", "Passport"]);
    let (id, dropbox) = find(&mut shell, &space, "Dropbox");
    assert_eq!((dropbox["type"].as_str(), field(&dropbox, "username")["value"].as_str(), field(&dropbox, "url")["value"].as_str()), (Some("login"), Some("bob@example.com"), Some("https://www.dropbox.com/")));
    assert_eq!((field(&dropbox, "otp")["kind"].as_str(), field(&dropbox, "PIN")["kind"].as_str(), field(&dropbox, "member since")["value"].as_str()), (Some("code"), Some("secret"), Some("2019-03")));
    assert_eq!(field(&dropbox, "notes")["value"], "A note.");
    assert!(field(&dropbox, "empty").is_null());
    assert_eq!(shell.call("reveal", &json!({ "space": space, "item": id, "field": "password" }), NOW).unwrap(), "most-secure");
    let (_, passport) = find(&mut shell, &space, "Passport");
    assert_eq!((passport["type"].as_str(), field(&passport, "holder")["value"].as_str(), field(&passport, "number")["value"].as_str(), passport["due"]["date"].as_str()), (Some("identity"), Some("Bob Example"), Some("P998877"), Some("2031-01-01")));
}

#[test]
fn making_a_password() {
    let dir = Dir::new("generate");
    let mut shell = dir.shell();
    setup(&mut shell);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..40 {
        let made = text(&shell.call("generate", &json!({ "kind": "random", "length": 16 }), NOW).unwrap());
        assert_eq!(made.len(), 16);
        assert!(made.chars().any(|c| c.is_ascii_lowercase()) && made.chars().any(|c| c.is_ascii_uppercase()));
        assert!(made.chars().any(|c| c.is_ascii_digit()) && made.chars().any(|c| !c.is_ascii_alphanumeric()));
        assert!(!made.contains(['l', 'I', 'O', '0', '1']), "look-alikes are left out: {made}");
        seen.insert(made);
    }
    assert_eq!(seen.len(), 40);
    let plain = text(&shell.call("generate", &json!({ "kind": "random", "length": 12, "symbols": false }), NOW).unwrap());
    assert!(plain.chars().all(|c| c.is_ascii_alphanumeric()));

    let phrase = text(&shell.call("generate", &json!({ "kind": "words", "words": 5, "dressed": false }), NOW).unwrap());
    assert_eq!(phrase.split('-').count(), 5);
    assert!(phrase.chars().all(|c| c.is_ascii_lowercase() || c == '-'));
    let dressed = text(&shell.call("generate", &json!({ "kind": "words", "words": 4 }), NOW).unwrap());
    let parts: Vec<&str> = dressed.split('-').collect();
    assert_eq!(parts.len(), 5);
    assert!(parts[0].chars().next().unwrap().is_ascii_uppercase());
    assert!(parts[4].len() == 2 && parts[4].chars().all(|c| c.is_ascii_digit()));

    assert!(shell.call("generate", &json!({ "kind": "random", "length": 4 }), NOW).is_err());
    assert!(shell.call("generate", &json!({ "kind": "words", "words": 1 }), NOW).is_err());
}

#[test]
fn what_subscriptions_come_to() {
    let dir = Dir::new("money");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    add(&mut shell, &space, "subscription", &[("title", "text", "Films"), ("cost", "money", " 9.99"), ("every", "text", "month")]);
    let tidy = add(&mut shell, &space, "subscription", &[("title", "text", "Breakdown cover"), ("cost", "money", "£120.00"), ("every", "text", "year")]);
    add(&mut shell, &space, "subscription", &[("title", "text", "Music"), ("cost", "money", "£11"), ("every", "text", "month")]);
    add(&mut shell, &space, "subscription", &[("title", "text", "Gym"), ("cost", "money", "£30")]);
    add(&mut shell, &space, "subscription", &[("title", "text", "Old style"), ("cost", "text", "£5 a month"), ("every", "text", "month")]);
    let gone = add(&mut shell, &space, "subscription", &[("title", "text", "Magazine"), ("cost", "money", "£4"), ("every", "text", "month")]);
    shell.call("close_item", &json!({ "space": space, "item": gone, "today": TODAY, "why": "stopped" }), NOW).unwrap();

    let item = shell.call("item", &json!({ "space": space, "item": tidy }), NOW).unwrap();
    assert_eq!((field(&item, "cost")["kind"].as_str(), field(&item, "cost")["value"].as_str()), (Some("money"), Some("£120")));
    let bad = json!({ "space": space, "type": "subscription", "set": [{ "name": "cost", "kind": "money", "value": "a tenner" }] });
    assert!(shell.call("save_item", &bad, NOW).unwrap_err().contains("not an amount"));

    let list = shell.call("space", &json!({ "space": space, "today": TODAY }), NOW).unwrap();
    let row = list["items"].as_array().unwrap().iter().find(|i| i["title"] == "Music").unwrap();
    assert_eq!(row["summary"], "£11 a month");
    let subs = &list["subscriptions"];
    // Films has no currency mark, so it is counted with the pounds.
    assert_eq!(subs["totals"], json!([{ "monthly": "£30.99", "yearly": "£371.88" }]));
    let counted: Vec<&str> = subs["counted"].as_array().unwrap().iter().map(|c| c["title"].as_str().unwrap()).collect();
    assert_eq!(counted, ["Breakdown cover", "Films", "Music"]);
    assert_eq!(subs["counted"][0]["monthly"], "£10");
    assert_eq!(subs["missed"], json!([
        { "id": subs["missed"][0]["id"], "title": "Gym", "why": "It does not say how often it is paid" },
        { "id": subs["missed"][1]["id"], "title": "Old style", "why": "The cost is not just an amount" },
    ]));
}

/// Two paired devices that have each heard from the other.
fn paired(name: &str) -> (Dir, Dir, Shell<OsEntropy>, Shell<OsEntropy>, String) {
    let (a, b) = (Dir::new(&format!("{name}-a")), Dir::new(&format!("{name}-b")));
    let (mut bob, mut bobbette) = (a.shell(), b.shell());
    let space = setup_as(&mut bob, "Bob", "Laptop");
    setup_as(&mut bobbette, "Bobbette", "Phone");
    pair(&mut bob, &space, &mut bobbette, None);
    carry(&mut bobbette, &mut bob, &space);
    carry(&mut bob, &mut bobbette, &space);
    (a, b, bob, bobbette, space)
}

/// What the overview says about one space.
fn space_of(shell: &mut Shell<OsEntropy>, space: &str) -> Json {
    let overview = shell.call("overview", &json!({}), NOW).unwrap();
    overview["spaces"].as_array().unwrap().iter().find(|s| s["id"] == space).unwrap().clone()
}

/// Found in use: after sending, the sender went on being told to send
/// until a file came back, and the receiver was told to send too.
#[test]
fn sending_is_asked_for_once() {
    let (_a, _b, mut bob, mut bobbette, space) = paired("once");
    assert_eq!(space_of(&mut bob, &space)["to_send"], 0);
    add(&mut bob, &space, "note", &[("title", "text", "Bins"), ("body", "text", "Tuesday")]);
    let before = space_of(&mut bob, &space);
    assert_eq!((before["to_send"].as_u64(), before["waiting"].clone()), (Some(3), json!(["Bobbette (Phone)"])));

    // Once the file is made he is not asked again, though he cannot yet
    // know she has it. That is still recorded, for a file that goes astray.
    let file = bob.call("send", &json!({ "space": space }), NOW).unwrap();
    let sent = space_of(&mut bob, &space);
    assert_eq!((sent["to_send"].as_u64(), sent["unconfirmed"].as_u64()), (Some(0), Some(3)));
    // It survives a restart.
    let mut bob = _a.shell();
    bob.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap();
    assert_eq!(space_of(&mut bob, &space)["to_send"], 0);

    // Taking it in gives her nothing of her own to send.
    bobbette.call("open_file", &json!({ "data": file["data"] }), NOW).unwrap();
    assert_eq!(space_of(&mut bobbette, &space)["to_send"], 0);

    // A further change is asked for by itself, not with the unconfirmed three.
    add(&mut bob, &space, "note", &[("title", "text", "Milk")]);
    assert_eq!(space_of(&mut bob, &space)["to_send"], 2);
    // Her reply confirms the first three; the new ones are still to send.
    carry(&mut bobbette, &mut bob, &space);
    let after = space_of(&mut bob, &space);
    assert_eq!((after["to_send"].as_u64(), after["unconfirmed"].as_u64()), (Some(2), Some(2)));
}

/// A device that only ever receives never tells the sender what arrived,
/// so the sender's files repeat everything. After three files it is asked.
#[test]
fn a_device_that_only_receives_is_asked_to_reply() {
    let (_a, _b, mut bob, mut bobbette, space) = paired("reply");
    for (n, title) in ["One", "Two", "Three"].iter().enumerate() {
        assert_eq!(space_of(&mut bobbette, &space)["owes"], Json::Null, "before file {n}");
        add(&mut bob, &space, "note", &[("title", "text", title)]);
        carry(&mut bob, &mut bobbette, &space);
    }
    assert_eq!(space_of(&mut bobbette, &space)["owes"]["files"], 3);
    // The same file again brings nothing new and is not counted.
    carry(&mut bob, &mut bobbette, &space);
    assert_eq!(space_of(&mut bobbette, &space)["owes"]["files"], 3);
    // Any file she makes settles it, and tells him she is up to date.
    carry(&mut bobbette, &mut bob, &space);
    assert_eq!(space_of(&mut bobbette, &space)["owes"], Json::Null);
    assert_eq!(space_of(&mut bob, &space)["unconfirmed"], 0);

    // Many changes in one file are enough without waiting for three files.
    for n in 0..20 {
        add(&mut bob, &space, "note", &[("title", "text", &format!("Note {n}")), ("body", "text", "x")]);
    }
    carry(&mut bob, &mut bobbette, &space);
    assert_eq!(space_of(&mut bobbette, &space)["owes"]["files"], 1);
}

/// Found in use: a computer offered to open files it had made itself, and
/// backups. A file found in Downloads is looked at before it is offered.
#[test]
fn only_a_file_this_device_is_waiting_for_is_offered() {
    let (_a, _b, mut bob, mut bobbette, space) = paired("offer");
    let peek = |s: &mut Shell<OsEntropy>, data: &Json| s.call("peek_file", &json!({ "data": data }), NOW).unwrap();
    add(&mut bob, &space, "note", &[("title", "text", "Bins")]);
    let file = bob.call("send", &json!({ "space": space }), NOW).unwrap();
    assert_eq!(peek(&mut bob, &file["data"]), json!({ "kind": "changes", "mine": true, "wanted": false }));
    assert_eq!(peek(&mut bobbette, &file["data"]), json!({ "kind": "changes", "mine": false, "wanted": true }));
    // Looking changes nothing: it can still be taken in afterwards.
    assert_eq!(bobbette.call("open_file", &json!({ "data": file["data"] }), NOW).unwrap()["changes"], 2);

    // A backup is never offered, even to the device that made it.
    let words = bob.call("words_new", &json!({}), NOW).unwrap();
    bob.call("words_set", &json!({ "words": words["words"] }), NOW).unwrap();
    let backup = bob.call("backup", &json!({ "where": "a drawer" }), NOW).unwrap();
    assert_eq!(peek(&mut bob, &backup["data"]), json!({ "kind": "backup", "wanted": false }));

    // Nor a file from someone who is in no space here, nor one that is not ours.
    let (_c, mut carol) = { let d = Dir::new("offer-c"); let s = d.shell(); (d, s) };
    setup_as(&mut carol, "Carol", "Tablet");
    assert_eq!(peek(&mut carol, &file["data"])["wanted"], false);
    assert_eq!(peek(&mut bob, &json!("bm90IG91cnM=")), json!({ "kind": "other", "wanted": false }));

    // A welcome is wanted only while a join is under way.
    let (_d, mut dave) = { let d = Dir::new("offer-d"); let s = d.shell(); (d, s) };
    setup_as(&mut dave, "Dave", "Phone");
    let invite = dave.call("join_start", &json!({}), NOW).unwrap();
    bob.call("admit_read", &json!({ "space": space, "code": invite["code"] }), NOW).unwrap();
    let admitted = bob.call("admit", &json!({ "space": space, "code": invite["code"], "person": null }), NOW).unwrap();
    assert_eq!(peek(&mut dave, &admitted["welcome"]), json!({ "kind": "welcome", "wanted": true }));
    assert_eq!(peek(&mut carol, &admitted["welcome"]), json!({ "kind": "welcome", "wanted": false }));
}

/// A new passphrase comes with a new key for everything stored, so a copy
/// of the key file taken earlier opens nothing that is here now.
#[test]
fn changing_the_passphrase() {
    let dir = Dir::new("passphrase");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let item = add(&mut shell, &space, "login", &[("title", "text", "Bank"), ("password", "secret", "hunter2")]);
    let taken = std::fs::read(dir.0.join("key.tdk")).unwrap();
    let before = std::fs::read(dir.0.join("profile.tds")).unwrap();

    let change = |s: &mut Shell<OsEntropy>, current: &str, new: &str| s.call("change_passphrase", &json!({ "current": current, "new": new }), NOW);
    assert!(change(&mut shell, "wrong horse", "a better passphrase").unwrap_err().contains("you use now is not right"));
    assert!(change(&mut shell, "correct horse", "short").unwrap_err().contains("at least 8"));
    change(&mut shell, "correct horse", "a better passphrase").unwrap();

    // Still open, and what is saved from now on is under the new key.
    add(&mut shell, &space, "note", &[("title", "text", "After")]);
    assert_ne!(std::fs::read(dir.0.join("profile.tds")).unwrap(), before);

    // After a restart only the new passphrase unlocks, and everything is there.
    let mut shell = dir.shell();
    assert!(shell.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap_err().contains("not right"));
    shell.call("unlock", &json!({ "passphrase": "a better passphrase" }), NOW).unwrap();
    assert_eq!(shell.call("space", &json!({ "space": space }), NOW).unwrap()["items"].as_array().unwrap().len(), 2);
    assert_eq!(shell.call("reveal", &json!({ "space": space, "item": item, "field": "password" }), NOW).unwrap(), "hunter2");
    // Locked, it cannot be changed.
    shell.call("lock", &json!({}), NOW).unwrap();
    assert!(change(&mut shell, "a better passphrase", "yet another one").unwrap_err().contains("locked"));

    // Someone who copied the key file earlier and knows the old passphrase
    // puts their copy back: it unwraps the old key, which opens nothing now.
    std::fs::write(dir.0.join("key.tdk"), &taken).unwrap();
    let mut thief = dir.shell();
    assert!(thief.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap_err().contains("cannot be opened"));
}

/// Found in use: a file with the right first four letters and nothing
/// real after them was refused with "format version 244". What is said
/// about a file that cannot be read has no numbers or jargon in it.
#[test]
fn a_file_that_only_looks_like_ours_is_refused_in_plain_words() {
    let dir = Dir::new("lookalike");
    let mut shell = dir.shell();
    setup(&mut shell);
    let mut bytes = b"TDR1".to_vec();
    bytes.extend((0..4092u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8 | 0x80));
    let data = b64(&bytes);
    let said = shell.call("open_file", &json!({ "data": data }), NOW).unwrap_err();
    assert!(said.contains("damaged") && !said.contains("version 2") && !said.contains("bundle"), "{said}");
    assert_eq!(shell.call("peek_file", &json!({ "data": data }), NOW).unwrap()["wanted"], false);
}

/// Only an address that is kept in an item can be handed to the browser,
/// and only if it is plainly a web address.
#[test]
fn a_web_address_in_an_item_can_be_opened_and_nothing_else() {
    let dir = Dir::new("site");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let id = add(&mut shell, &space, "login", &[
        ("title", "text", "Shop"),
        ("url", "url", "shop.example/account"),
        ("username", "text", "bob"),
        ("password", "secret", "https://not.this.example"),
        ("notes", "text", "https://help.shop.example"),
    ]);
    let item = shell.call("item", &json!({ "space": space, "item": id }), NOW).unwrap();
    assert_eq!(field(&item, "url")["site"], true);
    assert_eq!(field(&item, "notes")["site"], true);
    assert_eq!(field(&item, "username")["site"], false);
    assert_eq!(field(&item, "password")["site"], false);
    let ask = |shell: &mut Shell<OsEntropy>, name: &str| shell.call("site", &json!({ "space": space, "item": id, "field": name }), NOW);
    assert_eq!(ask(&mut shell, "url").unwrap()["url"], "https://shop.example/account");
    assert_eq!(ask(&mut shell, "username").unwrap_err(), "That is not a web address.");
    assert_eq!(ask(&mut shell, "password").unwrap_err(), "That is not a web address.");

    // A policy and a subscription have somewhere to keep one too.
    for kind in ["policy", "subscription"] {
        let id = add(&mut shell, &space, kind, &[("title", "text", "Cover"), ("url", "url", "insurer.example")]);
        let item = shell.call("item", &json!({ "space": space, "item": id }), NOW).unwrap();
        assert_eq!(field(&item, "url")["label"], "Web address");
        assert_eq!(field(&item, "url")["site"], true);
    }
    shell.call("lock", &json!({}), NOW).unwrap();
    assert_eq!(ask(&mut shell, "url").unwrap_err(), "Top Drawer is locked.");
}

/// Pinned items come first in the list, for everyone in the space.
#[test]
fn pinned_items_come_first_for_everyone() {
    let (dir_b, dir_a) = (Dir::new("pin-bob"), Dir::new("pin-alice"));
    let (mut bob, mut alice) = (dir_b.shell(), dir_a.shell());
    let space = setup_as(&mut bob, "Bob", "Phone");
    setup_as(&mut alice, "Alice", "Phone");
    add(&mut bob, &space, "login", &[("title", "text", "Apples")]);
    let car = add(&mut bob, &space, "policy", &[("title", "text", "Car insurance")]);
    let zoo = add(&mut bob, &space, "note", &[("title", "text", "Zoo pass")]);
    let titles = |shell: &mut Shell<OsEntropy>| -> Vec<(String, bool)> {
        let list = shell.call("space", &json!({ "space": space }), NOW).unwrap();
        list["items"].as_array().unwrap().iter().map(|i| (text(&i["title"]), i["pinned"].as_bool().unwrap())).collect()
    };
    let pin = |shell: &mut Shell<OsEntropy>, item: &str, pinned: bool| {
        shell.call("pin_item", &json!({ "space": space, "item": item, "pinned": pinned }), NOW).unwrap();
    };
    pin(&mut bob, &zoo, true);
    pin(&mut bob, &car, true);
    let pinned_first = vec![("Car insurance".to_string(), true), ("Zoo pass".to_string(), true), ("Apples".to_string(), false)];
    assert_eq!(titles(&mut bob), pinned_first);
    let item = bob.call("item", &json!({ "space": space, "item": car }), NOW).unwrap();
    assert_eq!(item["pinned"], true);
    // It is not one of the item's details.
    assert!(item["fields"].as_array().unwrap().iter().all(|f| f["name"] != "pinned"));

    // The other person sees the same order once the file has crossed.
    pair(&mut bob, &space, &mut alice, None);
    assert_eq!(titles(&mut alice), pinned_first);

    // Unpinned by one, unpinned for both.
    pin(&mut alice, &zoo, false);
    carry(&mut alice, &mut bob, &space);
    assert_eq!(titles(&mut bob)[1], ("Apples".to_string(), false));

    // Something no longer needed goes to Old, and is not pinned there.
    bob.call("close_item", &json!({ "space": space, "item": car, "today": "2026-12-21" }), NOW).unwrap();
    let list = bob.call("space", &json!({ "space": space }), NOW).unwrap();
    assert_eq!(list["old"][0]["pinned"], false);
    assert!(titles(&mut bob).iter().all(|(_, pinned)| !pinned));
}

/// Exports made before the app's identifier was settled carry the old name
/// for our own tag. They still come back as the same types.
#[test]
fn an_export_made_under_the_old_identifier_still_comes_back() {
    let (a, b) = (Dir::new("cxf-old-a"), Dir::new("cxf-old-b"));
    let (mut bob, mut other) = (a.shell(), b.shell());
    let space = setup(&mut bob);
    add(&mut bob, &space, "policy", &[("title", "text", "Car insurance"), ("provider", "text", "Numbat Direct")]);
    let out = bob.call("export", &json!({ "format": "cxf" }), NOW).unwrap();
    let bytes = topdrawer_core::crypto::b64_decode(out["data"].as_str().unwrap()).unwrap();
    let now_named = String::from_utf8(bytes).unwrap();
    assert!(now_named.contains("uk.co.tinpot.topdrawer.item"));
    let as_before = now_named.replace("uk.co.tinpot.topdrawer.item", "dev.topdrawer.item");
    let there = setup(&mut other);
    other.call("import", &json!({ "space": there, "data": b64(as_before.as_bytes()) }), NOW).unwrap();
    let (_, car) = find(&mut other, &there, "Car insurance");
    assert_eq!(car["type"], "policy");
    assert_eq!(field(&car, "provider")["value"], "Numbat Direct");
}

/// Found in use: a key file kept as several thousand characters of text in
/// a secret detail. The store has to open again after it.
#[test]
fn a_very_long_detail_is_kept_and_the_store_opens_again() {
    let dir = Dir::new("long");
    let mut shell = dir.shell();
    let space = setup(&mut shell);
    let long: String = (0..6000).map(|i| char::from(b'A' + (i % 26) as u8)).collect();
    let id = add(&mut shell, &space, "note", &[("title", "text", "Upload key"), ("Key file", "secret", &long), ("Password", "secret", "made-up-word")]);
    shell.call("lock", &json!({}), NOW).unwrap();
    let mut again = dir.shell();
    assert_eq!(again.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap()["state"], "open");
    assert_eq!(again.call("reveal", &json!({ "space": space, "item": id, "field": "Key file" }), NOW).unwrap(), long);

    // It crosses to another device in a file, and that device opens again too.
    let other_dir = Dir::new("long-other");
    let mut other = other_dir.shell();
    setup_as(&mut other, "Alice", "Phone");
    pair(&mut again, &space, &mut other, None);
    let find_it = |shell: &mut Shell<OsEntropy>| find(shell, &space, "Upload key").0;
    let there = find_it(&mut other);
    assert_eq!(other.call("reveal", &json!({ "space": space, "item": there, "field": "Key file" }), NOW).unwrap(), long);
    let longer = format!("{long}{long}");
    again.call("save_item", &json!({ "space": space, "item": id, "set": [{ "name": "Key file", "kind": "secret", "value": longer }] }), NOW).unwrap();
    carry(&mut again, &mut other, &space);
    assert_eq!(other.call("reveal", &json!({ "space": space, "item": there, "field": "Key file" }), NOW).unwrap(), longer);
    other.call("lock", &json!({}), NOW).unwrap();
    let mut other_again = other_dir.shell();
    assert_eq!(other_again.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap()["state"], "open");
}

/// A new phone takes over from an old device: one code each way and one
/// file bring every space across, and the others accept the new device
/// from its own first file, with nothing sent by the old one.
#[test]
fn moving_everything_to_a_new_device() {
    let (_a, _b, mut old, mut bobbette, shared) = paired("move");
    let c = Dir::new("move-c");
    let mut new = c.shell();
    setup_as(&mut new, "Bob", "New phone");

    // A space of his own, and something in the shared one she has not had.
    let own = text(&old.call("new_space", &json!({ "name": "Work" }), NOW).unwrap());
    add(&mut old, &own, "note", &[("title", "text", "Door code"), ("notes", "secret", "4471")]);
    add(&mut old, &shared, "note", &[("title", "text", "Not yet sent")]);
    assert_eq!(old.call("erase", &json!({}), NOW).unwrap_err(), "Only a device that has been moved to another can be cleared.");

    // The new device shows a code. It is not one for joining a single space.
    let code = new.call("move_start", &json!({}), NOW).unwrap();
    assert!(text(&code["code"]).starts_with("TDMOVE:2:"));
    let side = code["qr"].as_array().unwrap().len();
    assert!(side <= 133, "the code is {side} squares across");
    assert_eq!(new.call("overview", &json!({}), NOW).unwrap()["moving"]["code"], code["code"]);
    assert!(old.call("admit_read", &json!({ "space": shared, "code": code["code"] }), NOW).is_err());
    let joining = new.call("join_start", &json!({}), NOW).unwrap();
    assert!(old.call("move_read", &json!({ "code": joining["code"] }), NOW).unwrap_err().contains("joining one space"));
    new.call("join_cancel", &json!({}), NOW).unwrap();

    // The old device says what will go, then makes the file and its code.
    let read = old.call("move_read", &json!({ "code": code["code"] }), NOW).unwrap();
    assert_eq!(read["device"], "New phone");
    assert_eq!(read["spaces"], json!([{ "name": "Mine", "shared": true }, { "name": "Work", "shared": false }]));
    let made = old.call("move_make", &json!({ "code": code["code"] }), NOW).unwrap();
    assert_eq!(made["spaces"], 2);
    assert_eq!(old.call("overview", &json!({}), NOW).unwrap()["moved"]["device"], "New phone");
    let peek = new.call("peek_file", &json!({ "data": made["data"] }), NOW).unwrap();
    assert_eq!(peek, json!({ "kind": "move", "wanted": true }));
    assert_eq!(bobbette.call("peek_file", &json!({ "data": made["data"] }), NOW).unwrap()["wanted"], false);

    // The file is not opened until the old device's code has been scanned,
    // and only the file made with that code will do.
    assert!(new.call("open_file", &json!({ "data": made["data"] }), NOW).unwrap_err().contains("Scan the code the old device shows"));
    assert!(new.call("move_check", &json!({ "code": code["code"] }), NOW).unwrap_err().contains("this device shows"));
    let again = old.call("move_make", &json!({ "code": code["code"] }), NOW).unwrap();
    new.call("move_check", &json!({ "code": made["code"] }), NOW).unwrap();
    assert!(new.call("open_file", &json!({ "data": again["data"] }), NOW).unwrap_err().contains("not the file the old device made"));
    assert!(bobbette.call("open_file", &json!({ "data": made["data"] }), NOW).unwrap_err().contains("not waiting"));

    let got = new.call("open_file", &json!({ "data": made["data"] }), NOW).unwrap();
    assert_eq!(got["kind"], "move");
    assert_eq!(got["from"], json!({ "person": "Bob", "device": "Laptop" }));
    assert_eq!(got["spaces"].as_array().unwrap().len(), 2);

    // Everything is there, under the old device's names; the empty space
    // the new device started with has made way.
    let overview = new.call("overview", &json!({}), NOW).unwrap();
    let names: Vec<String> = overview["spaces"].as_array().unwrap().iter().map(|s| text(&s["name"])).collect();
    assert_eq!(names, ["Mine", "Work"]);
    assert_eq!(overview["moving"], Json::Null);
    assert_eq!(titles(&mut new, &own), ["Door code"]);
    assert!(titles(&mut new, &shared).contains(&"Not yet sent".to_string()));
    // The space that was his alone is his alone again: the old device is out.
    assert_eq!(space_of(&mut new, &own)["devices"], 1);
    assert_eq!(space_of(&mut new, &shared)["devices"], 2);
    assert!(space_of(&mut new, &shared)["to_send"].as_u64().unwrap() > 0, "the others are still to be told");
    // It survives a lock.
    new.call("lock", &json!({}), NOW).unwrap();
    new.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap();
    assert_eq!(titles(&mut new, &own), ["Door code"]);

    // She has heard nothing of the new phone, and opens its file all the same.
    let told = carry(&mut new, &mut bobbette, &shared);
    assert_eq!(told["kind"], "changes");
    assert_eq!(told["removed"].as_array().unwrap().len(), 1);
    assert!(titles(&mut bobbette, &shared).contains(&"Not yet sent".to_string()));
    let members = bobbette.call("members", &json!({ "space": shared }), NOW).unwrap();
    let bob = members["people"].as_array().unwrap().iter().find(|p| p["name"] == "Bob").unwrap();
    assert_eq!(bob["devices"].as_array().unwrap().len(), 1);
    assert_eq!(bob["devices"][0]["device"], "New phone");
    assert_eq!(members["removed"][0]["device"], "Laptop");
    // And the two carry on as before.
    add(&mut bobbette, &shared, "note", &[("title", "text", "From her")]);
    carry(&mut bobbette, &mut new, &shared);
    assert!(titles(&mut new, &shared).contains(&"From her".to_string()));
    // What the old device sends now is refused.
    let late = old.call("send", &json!({ "space": shared }), NOW).unwrap();
    assert!(bobbette.call("open_file", &json!({ "data": late["data"] }), NOW).unwrap_err().contains("removed"));

    // The old device is cleared, and is as it was before set-up.
    assert_eq!(old.call("erase", &json!({}), NOW).unwrap()["state"], "new");
    assert_eq!(a_fresh_look(&_a), "new");
}

fn a_fresh_look(dir: &Dir) -> String {
    text(&dir.shell().call("status", &json!({}), NOW).unwrap()["state"])
}

/// The file never reached the new device: the old one carries on, and the
/// device it let in is taken out again.
#[test]
fn a_move_that_did_not_happen_is_undone() {
    let (_a, _b, mut old, mut bobbette, shared) = paired("unmove");
    let c = Dir::new("unmove-c");
    let mut new = c.shell();
    setup_as(&mut new, "Bob", "New phone");
    let code = new.call("move_start", &json!({}), NOW).unwrap();
    old.call("move_make", &json!({ "code": code["code"] }), NOW).unwrap();
    assert_eq!(space_of(&mut old, &shared)["devices"], 3);

    old.call("move_undo", &json!({}), NOW).unwrap();
    assert_eq!(old.call("overview", &json!({}), NOW).unwrap()["moved"], Json::Null);
    assert_eq!(space_of(&mut old, &shared)["devices"], 2);
    assert!(old.call("erase", &json!({}), NOW).is_err());
    // The other person's device agrees, and the old one is still in.
    carry(&mut old, &mut bobbette, &shared);
    assert_eq!(space_of(&mut bobbette, &shared)["devices"], 2);
    add(&mut bobbette, &shared, "note", &[("title", "text", "Still here")]);
    carry(&mut bobbette, &mut old, &shared);
    assert!(titles(&mut old, &shared).contains(&"Still here".to_string()));
}

fn attach(shell: &mut Shell<OsEntropy>, space: &str, item: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<String, String> {
    let args = json!({ "space": space, "item": item, "name": name, "mime": mime, "data": b64(bytes) });
    shell.call("attach", &args, NOW).map(|done| text(&done["id"]))
}

fn files_of(shell: &mut Shell<OsEntropy>, space: &str, item: &str) -> Vec<Json> {
    shell.call("item", &json!({ "space": space, "item": item }), NOW).unwrap()["files"].as_array().unwrap().clone()
}

fn file_bytes(shell: &mut Shell<OsEntropy>, space: &str, item: &str, file: &str) -> Result<Vec<u8>, String> {
    let got = shell.call("attached", &json!({ "space": space, "item": item, "file": file }), NOW)?;
    Ok(topdrawer_core::crypto::b64_decode(got["data"].as_str().unwrap()).unwrap())
}

/// A file attached to an item is kept sealed on the device, goes to the
/// others with the next file sent, and goes from both when it is taken off.
#[test]
fn a_file_attached_to_an_item_reaches_the_others() {
    let (a, _b, mut bob, mut bobbette, space) = paired("attach");
    let item = add(&mut bob, &space, "note", &[("title", "text", "Passport")]);
    let scan: Vec<u8> = (0..40_000u32).map(|n| (n * 31 % 251) as u8).collect();

    assert!(attach(&mut bob, &space, &item, "empty.jpg", "image/jpeg", b"").unwrap_err().contains("empty"));
    let huge = vec![0u8; 10 * 1024 * 1024 + 1];
    assert!(attach(&mut bob, &space, &item, "huge.pdf", "application/pdf", &huge).unwrap_err().contains("10 MB"));
    let file = attach(&mut bob, &space, &item, "../scans/passport.jpg", "image/jpeg", &scan).unwrap();
    assert!(attach(&mut bob, &space, &item, "again.jpg", "image/jpeg", &scan).unwrap_err().contains("already attached"));

    let listed = files_of(&mut bob, &space, &item);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["name"], "passport.jpg", "only the name, not where it came from");
    assert_eq!((listed[0]["size"].as_u64(), &listed[0]["picture"], &listed[0]["here"]), (Some(40_000), &json!(true), &json!(true)));
    assert_eq!(file_bytes(&mut bob, &space, &item, &file).unwrap(), scan);

    // On the device it is a sealed file: the bytes are not to be found.
    let on_disk: Vec<_> = std::fs::read_dir(&a.0).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("file-")).collect();
    assert_eq!(on_disk.len(), 1);
    let sealed = std::fs::read(on_disk[0].path()).unwrap();
    assert!(!sealed.windows(64).any(|w| w == &scan[..64]));

    // It survives a lock, and a change of passphrase.
    bob.call("lock", &json!({}), NOW).unwrap();
    bob.call("unlock", &json!({ "passphrase": "correct horse" }), NOW).unwrap();
    bob.call("change_passphrase", &json!({ "current": "correct horse", "new": "battery staple" }), NOW).unwrap();
    assert_eq!(file_bytes(&mut bob, &space, &item, &file).unwrap(), scan);

    // It goes with the next file, and she can open it.
    let got = carry(&mut bob, &mut bobbette, &space);
    assert_eq!((got["files"].as_u64(), got["files_missing"].as_u64()), (Some(1), Some(0)));
    assert_eq!(file_bytes(&mut bobbette, &space, &item, &file).unwrap(), scan);
    assert_eq!(files_of(&mut bobbette, &space, &item)[0]["here"], true);

    // A document is not a picture: another app will be asked to show it.
    let pdf = attach(&mut bobbette, &space, &item, "policy.pdf", "application/pdf", b"%PDF-1.4 made up").unwrap();
    carry(&mut bobbette, &mut bob, &space);
    let listed = files_of(&mut bob, &space, &item);
    assert_eq!(listed.iter().map(|f| text(&f["name"])).collect::<Vec<_>>(), ["passport.jpg", "policy.pdf"]);
    assert_eq!(listed[1]["picture"], false);
    assert_eq!(file_bytes(&mut bob, &space, &item, &pdf).unwrap(), b"%PDF-1.4 made up");

    // Taken off, it goes from both devices, bytes and all.
    bob.call("detach", &json!({ "space": space, "item": item, "file": file }), NOW).unwrap();
    assert_eq!(files_of(&mut bob, &space, &item).len(), 1);
    assert!(file_bytes(&mut bob, &space, &item, &file).unwrap_err().contains("no longer attached"));
    carry(&mut bob, &mut bobbette, &space);
    assert_eq!(files_of(&mut bobbette, &space, &item).len(), 1);
    let left = |dir: &Dir| std::fs::read_dir(&dir.0).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("file-")).count();
    assert_eq!((left(&a), left(&_b)), (1, 1));
    // Deleting the item takes its files too.
    bob.call("delete_item", &json!({ "space": space, "item": item }), NOW).unwrap();
    assert_eq!(left(&a), 0);
}

/// A device that joins later has the item at once and the file after one
/// exchange: its first file says what it lacks.
#[test]
fn a_device_that_joins_later_is_sent_the_files_it_lacks() {
    let (a, c) = (Dir::new("late-a"), Dir::new("late-c"));
    let (mut bob, mut tablet) = (a.shell(), c.shell());
    let space = setup_as(&mut bob, "Bob", "Laptop");
    setup_as(&mut tablet, "Bob", "Tablet");
    let item = add(&mut bob, &space, "note", &[("title", "text", "Passport")]);
    let file = attach(&mut bob, &space, &item, "passport.jpg", "image/jpeg", b"a made-up scan").unwrap();

    pair(&mut bob, &space, &mut tablet, None);
    assert_eq!(files_of(&mut tablet, &space, &item)[0]["here"], false);
    assert!(file_bytes(&mut tablet, &space, &item, &file).unwrap_err().contains("has not arrived"));
    carry(&mut tablet, &mut bob, &space);
    let got = carry(&mut bob, &mut tablet, &space);
    assert_eq!(got["files"], 1);
    assert_eq!(file_bytes(&mut tablet, &space, &item, &file).unwrap(), b"a made-up scan");
}

/// Attached files are in a backup, go with a move to a new device, and
/// follow an item to another space.
#[test]
fn attached_files_are_backed_up_moved_and_follow_their_item() {
    let (a, b, c) = (Dir::new("keepf-a"), Dir::new("keepf-b"), Dir::new("keepf-c"));
    let (mut bob, mut fresh, mut new) = (a.shell(), b.shell(), c.shell());
    let space = setup_as(&mut bob, "Bob", "Laptop");
    let item = add(&mut bob, &space, "note", &[("title", "text", "Passport")]);
    let file = attach(&mut bob, &space, &item, "passport.jpg", "image/jpeg", b"a made-up scan").unwrap();

    // To another space and back in a backup.
    let other = text(&bob.call("new_space", &json!({ "name": "Papers" }), NOW).unwrap());
    let moved = text(&bob.call("move_item", &json!({ "space": space, "item": item, "to": other }), NOW).unwrap());
    assert_eq!(file_bytes(&mut bob, &other, &moved, &file).unwrap(), b"a made-up scan");
    assert!(std::fs::read_dir(&a.0).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(&format!("file-{space}"))));

    let words = text(&bob.call("words_new", &json!({}), NOW).unwrap()["words"]);
    bob.call("words_set", &json!({ "words": words }), NOW).unwrap();
    let backup = bob.call("backup", &json!({ "where": "a stick" }), NOW).unwrap();
    setup_as(&mut fresh, "Bob", "Spare");
    let found = fresh.call("restore_read", &json!({ "data": backup["data"], "words": words }), NOW).unwrap();
    let ids: Vec<Json> = found.as_array().unwrap().iter().map(|s| s["id"].clone()).collect();
    let made = fresh.call("restore", &json!({ "data": backup["data"], "words": words, "spaces": ids }), NOW).unwrap();
    let back = made.as_array().unwrap().iter().map(text).find(|id| !titles(&mut fresh, id).is_empty()).unwrap();
    assert_eq!(file_bytes(&mut fresh, &back, &moved, &file).unwrap(), b"a made-up scan");

    // And across to a new device.
    setup_as(&mut new, "Bob", "New phone");
    let code = new.call("move_start", &json!({}), NOW).unwrap();
    let file_made = bob.call("move_make", &json!({ "code": code["code"] }), NOW).unwrap();
    new.call("move_check", &json!({ "code": file_made["code"] }), NOW).unwrap();
    new.call("open_file", &json!({ "data": file_made["data"] }), NOW).unwrap();
    assert_eq!(file_bytes(&mut new, &other, &moved, &file).unwrap(), b"a made-up scan");
}

/// A device that showed the longer code is known to be up to date before
/// anything has been heard from it, and keys pass to it under both locks
/// from the start (SPEC.md §7.9). What happens with a device from before
/// is tested in the core, which can make one.
#[test]
fn a_device_just_let_in_is_known_to_be_up_to_date() {
    let (a, c) = (Dir::new("older-a"), Dir::new("older-c"));
    let (mut bob, mut tablet) = (a.shell(), c.shell());
    let space = setup_as(&mut bob, "Bob", "Laptop");
    setup_as(&mut tablet, "Bob", "Tablet");
    assert_eq!(space_of(&mut bob, &space)["older"], json!([]));
    assert_eq!(bob.call("members", &json!({ "space": space }), NOW).unwrap()["both_locks"], Json::Null);
    let invite = tablet.call("join_start", &json!({}), NOW).unwrap();
    assert!(text(&invite["code"]).starts_with("TDJOIN:2:"));
    // The code holds a much longer key than it used to; it must still be
    // a square a phone can read off a screen.
    let side = invite["qr"].as_array().unwrap().len();
    assert!(side <= 133, "the joining code is {side} squares across");
    tablet.call("join_cancel", &json!({}), NOW).ok();
    pair(&mut bob, &space, &mut tablet, None);
    assert_eq!(space_of(&mut bob, &space)["older"], json!([]));
    for shell in [&mut bob, &mut tablet] {
        let members = shell.call("members", &json!({ "space": space }), NOW).unwrap();
        let devices: Vec<Json> = members["people"].as_array().unwrap().iter().flat_map(|p| p["devices"].as_array().unwrap().clone()).collect();
        assert_eq!(devices.iter().map(|d| d["older"].clone()).collect::<Vec<_>>(), [json!(false), json!(false)]);
        assert_eq!(members["both_locks"], json!(true));
    }
    carry(&mut tablet, &mut bob, &space);
    carry(&mut bob, &mut tablet, &space);
    assert_eq!(bob.call("members", &json!({ "space": space }), NOW).unwrap()["both_locks"], json!(true));
}
