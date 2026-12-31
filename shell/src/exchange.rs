//! Bringing things in from other apps, and handing them back (SPEC.md §16).
//!
//! In:  Credential Exchange (FIDO CXF, JSON), 1Password's 1PUX, and the
//!      CSV list of logins that browsers and most password managers write.
//! Out: Credential Exchange, and the same CSV.
//!
//! All of these files are unencrypted. They are read in memory and nothing
//! of them is kept but the items. What cannot be taken is listed, never
//! dropped without a word.

use crate::code::{self, Algorithm, Otp};
use crate::template::template;
use crate::{cover, id_of, title, Open, Res};
use serde_json::{json, Map, Value as Json};
use std::collections::BTreeMap;
use topdrawer_core::crypto::{b64_decode, b64_encode};
use topdrawer_core::{Entropy, ItemId, Replica, Value};

const NOT_KNOWN: &str = "That file is not one Top Drawer can bring things in from. It reads Credential Exchange files, 1Password's .1pux, and the CSV list of passwords that browsers and password managers save.";
/// The name our own details travel under in a Credential Exchange file.
const OURS: &str = "uk.co.tinpot.topdrawer.item";
/// The name used before the app's identifier was settled; still read.
const OURS_BEFORE: &str = "dev.topdrawer.item";

/// One thing to bring in.
#[derive(Debug, Default)]
struct Entry {
    kind: String,
    fields: Vec<(String, Value)>,
}

impl Entry {
    fn new(kind: &str, title: &str) -> Entry {
        let mut e = Entry { kind: kind.into(), fields: Vec::new() };
        e.text("title", title);
        e
    }

    fn has(&self, name: &str) -> bool {
        self.fields.iter().any(|(n, _)| n == name)
    }

    /// Add a value, under another name if that one is taken.
    fn put(&mut self, name: &str, value: Value) {
        if value.display().trim().is_empty() {
            return;
        }
        let name = if name.trim().is_empty() { "Detail" } else { name.trim() };
        let mut free = name.to_string();
        let mut n = 2;
        while self.has(&free) {
            free = format!("{name} {n}");
            n += 1;
        }
        self.fields.push((free, value));
    }

    fn text(&mut self, name: &str, value: &str) {
        self.put(name, Value::Text(value.trim().into()));
    }

    fn secret(&mut self, name: &str, value: &str) {
        self.put(name, Value::Secret(value.into()));
    }

    fn date_or_text(&mut self, name: &str, value: &str) {
        let v = value.trim();
        self.put(name, if crate::day_number(v).is_some() { Value::Date(v.into()) } else { Value::Text(v.into()) });
    }

    fn note(&mut self, more: &str) {
        let more = more.trim_end();
        if more.trim().is_empty() {
            return;
        }
        match self.fields.iter_mut().find(|(n, _)| n == "notes") {
            Some((_, Value::Text(old))) => {
                old.push_str("\n\n");
                old.push_str(more);
            }
            _ => self.fields.push(("notes".into(), Value::Text(more.into()))),
        }
    }

}

#[derive(Default)]
struct Found {
    format: &'static str,
    from: Option<String>,
    entries: Vec<Entry>,
    /// What could not be taken: (title, why).
    skipped: Vec<(String, String)>,
}

impl Found {
    fn skip(&mut self, title: &str, why: &str) {
        self.skipped.push((title.to_string(), why.to_string()));
    }
}

pub(crate) fn call(
    command: &str,
    args: &Json,
    now: u64,
    open: &mut Open,
    store: &crate::store::Store,
    entropy: &mut impl Entropy,
) -> Option<Res<Json>> {
    Some(match command {
        "import_read" => read(args).map(|found| summary(&found, None)),
        "import" => import(args, now, open, store, entropy),
        "export" => export(args, now, open),
        _ => return None,
    })
}

fn read(args: &Json) -> Res<Found> {
    let bytes = args.get("data").and_then(Json::as_str).and_then(b64_decode).ok_or(NOT_KNOWN)?;
    if crate::backup::is_backup(&bytes) {
        return Err("That is a Top Drawer backup. Open it under Backup instead.".into());
    }
    if bytes.starts_with(b"PK") {
        let files = unzip(&bytes).ok_or("That file could not be unpacked.")?;
        if let Some(data) = files.get("export.data") {
            return read_1pux(data, &files);
        }
        // Some apps wrap their Credential Exchange file in a zip.
        for data in files.values() {
            if let Ok(found) = read_cxf(data) {
                return Ok(found);
            }
        }
        return Err(NOT_KNOWN.into());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| NOT_KNOWN)?.trim_start_matches('\u{feff}');
    if text.trim_start().starts_with('{') {
        return read_cxf(text.as_bytes());
    }
    read_csv(text)
}

fn summary(found: &Found, done: Option<(usize, usize)>) -> Json {
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for e in &found.entries {
        *kinds.entry(e.kind.as_str()).or_default() += 1;
    }
    json!({
        "format": found.format,
        "from": found.from,
        "count": found.entries.len(),
        "kinds": kinds.into_iter().map(|(k, n)| json!({ "type": k, "label": template(Some(k)).map_or(k, |t| t.label), "count": n })).collect::<Vec<_>>(),
        "skipped": found.skipped.iter().map(|(t, w)| json!({ "title": t, "why": w })).collect::<Vec<_>>(),
        "added": done.map(|d| d.0),
        "already": done.map(|d| d.1),
    })
}

/// What makes two items the same thing for "already here": the type and
/// every detail that was brought in.
fn same(item: &topdrawer_core::Item, entry: &Entry) -> bool {
    item.item_type() == Some(entry.kind.as_str()) && entry.fields.iter().all(|(n, v)| item.value(n) == Some(v))
}

fn import(args: &Json, now: u64, open: &mut Open, store: &crate::store::Store, entropy: &mut impl Entropy) -> Res<Json> {
    let found = read(args)?;
    let space = open.space_mut(args)?;
    if !space.is_member() {
        return Err("This device has been removed from that space.".into());
    }
    let (mut added, mut already) = (0, 0);
    for entry in &found.entries {
        if space.state().items().any(|(_, item)| same(item, entry)) {
            already += 1;
            continue;
        }
        let id = ItemId(entropy.bytes());
        space.set_type(id, &entry.kind, now);
        for (name, value) in &entry.fields {
            space.set_field(id, name, value.clone(), now);
        }
        added += 1;
    }
    open.persist(store, entropy, id_of(args, "space")?)?;
    Ok(summary(&found, Some((added, already))))
}

// ---- CSV -------------------------------------------------------------------

/// What stands between the cells. Most apps write commas; some, and
/// spreadsheets in countries where the comma is the decimal mark, write
/// semicolons; a few write tabs or upright bars. It is whichever of those
/// the heading line has most of, outside quotes. A first line of `sep=;`,
/// which spreadsheets write to say so outright, is taken at its word.
fn csv_separator(text: &str) -> (char, &str) {
    const KNOWN: [char; 4] = [',', ';', '\t', '|'];
    let first = text.lines().next().unwrap_or("");
    if let Some(said) = first.trim().strip_prefix("sep=") {
        let mut chars = said.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            if KNOWN.contains(&c) {
                return (c, text[first.len()..].trim_start_matches(['\r', '\n']));
            }
        }
    }
    let mut counts = [0usize; 4];
    let mut quoted = false;
    for c in first.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted {
            if let Some(i) = KNOWN.iter().position(|k| *k == c) {
                counts[i] += 1;
            }
        }
    }
    // The comma wins a tie, as the usual one.
    let best = (0..4).rev().max_by_key(|&i| counts[i]).unwrap_or(0);
    (KNOWN[best], text)
}

fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let (sep, text) = csv_separator(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            other => cell.push(other),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    rows
}

fn csv_cell(text: &str) -> String {
    // A leading =, +, - or @ would be run as a formula by a spreadsheet.
    let guarded = if text.starts_with(['=', '+', '-', '@', '\t']) { format!("'{text}") } else { text.to_string() };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

fn read_csv(text: &str) -> Res<Found> {
    let rows = csv_rows(text);
    let head: Vec<String> = rows.first().ok_or(NOT_KNOWN)?.iter().map(|h| h.trim().to_lowercase().replace([' ', '-'], "_")).collect();
    let col = |names: &[&str]| head.iter().position(|h| names.contains(&h.as_str()));
    let title = col(&["name", "title", "account", "item_name"]);
    let url = col(&["url", "website", "login_uri", "web_site", "uri", "urls"]);
    let user = col(&["username", "login", "user", "login_username", "user_name", "email"]);
    let pass = col(&["password", "login_password", "pass"]);
    let note = col(&["note", "notes", "comment", "comments", "extra"]);
    let otp = col(&["totp", "otpauth", "login_totp", "otp", "otp_auth", "two_factor"]);
    let pass = pass.ok_or(NOT_KNOWN)?;
    if title.is_none() && url.is_none() && user.is_none() {
        return Err(NOT_KNOWN.into());
    }
    let mut found = Found { format: "CSV", ..Found::default() };
    for row in &rows[1..] {
        let get = |i: Option<usize>| i.and_then(|i| row.get(i)).map(String::as_str).unwrap_or("").trim();
        let address = get(url);
        let name = match get(title) {
            "" => address.trim_start_matches("https://").trim_start_matches("http://").split('/').next().unwrap_or("").to_string(),
            t => t.to_string(),
        };
        let name = if name.is_empty() { "Untitled".to_string() } else { name };
        let mut e = Entry::new("login", &name);
        if !address.is_empty() {
            e.put("url", Value::Url(address.into()));
        }
        e.text("username", get(user));
        e.secret("password", row.get(pass).map(String::as_str).unwrap_or(""));
        if !get(otp).is_empty() {
            match Otp::parse(get(otp)) {
                Ok(o) => e.secret(code::FIELD, &o.address()),
                Err(_) => found.skip(&name, "Its verification code could not be read; the rest was taken."),
            }
        }
        e.note(get(note));
        if e.fields.len() > 1 {
            found.entries.push(e);
        }
    }
    Ok(found)
}

// ---- Credential Exchange ---------------------------------------------------

fn s<'a>(v: &'a Json, key: &str) -> &'a str {
    v.get(key).and_then(Json::as_str).unwrap_or("")
}

/// The value of an editable field: `{ "fieldType": …, "value": … }`.
fn ef<'a>(v: &'a Json, key: &str) -> &'a str {
    v.get(key).map(|f| s(f, "value")).unwrap_or("")
}

fn label_of(key: &str) -> String {
    // "passportNumber" → "Passport number"
    let mut out = String::new();
    for (i, c) in key.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else if i == 0 {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn put_editable(e: &mut Entry, name: &str, field: &Json) {
    let value = s(field, "value");
    match s(field, "fieldType") {
        "concealed-string" => e.secret(name, value),
        "date" => e.date_or_text(name, value),
        _ => e.text(name, value),
    }
}

fn cxf_totp(c: &Json) -> Option<Otp> {
    let raw = s(c, "secret");
    // Base32 is what authenticators use; some writers give base64url.
    let mut otp = Otp::parse(raw).ok().or_else(|| {
        b64_decode(raw).filter(|b| b.len() >= 5).map(|secret| Otp {
            secret,
            digits: 6,
            period: 30,
            algorithm: Algorithm::Sha1,
            issuer: None,
            account: None,
        })
    })?;
    otp.digits = c.get("digits").and_then(Json::as_u64).filter(|d| (6..=8).contains(d)).unwrap_or(6) as u32;
    otp.period = c.get("period").and_then(Json::as_u64).filter(|p| (5..=300).contains(p)).unwrap_or(30);
    otp.algorithm = Algorithm::named(s(c, "algorithm")).unwrap_or(Algorithm::Sha1);
    otp.issuer = Some(s(c, "issuer").to_string()).filter(|i| !i.is_empty());
    otp.account = Some(s(c, "username").to_string()).filter(|i| !i.is_empty());
    Some(otp)
}

fn read_cxf(bytes: &[u8]) -> Res<Found> {
    let doc: Json = serde_json::from_slice(bytes).map_err(|_| NOT_KNOWN)?;
    let accounts = doc.get("accounts").and_then(Json::as_array).ok_or(NOT_KNOWN)?;
    if doc.get("version").and_then(|v| v.get("major")).and_then(Json::as_u64).is_none() {
        return Err(NOT_KNOWN.into());
    }
    let mut found = Found {
        format: "Credential Exchange",
        from: Some(s(&doc, "exporterDisplayName").to_string()).filter(|n| !n.is_empty()),
        ..Found::default()
    };
    for item in accounts.iter().flat_map(|a| a.get("items").and_then(Json::as_array).into_iter().flatten()) {
        let name = match s(item, "title") {
            "" => "Untitled",
            t => t,
        };
        let empty = Vec::new();
        let creds = item.get("credentials").and_then(Json::as_array).unwrap_or(&empty);
        let types: Vec<&str> = creds.iter().map(|c| s(c, "type")).collect();
        let ours = item.get("extensions").and_then(Json::as_array).and_then(|x| x.iter().find(|x| [OURS, OURS_BEFORE].contains(&s(x, "name"))));
        let kind = match ours {
            Some(x) if template(Some(s(x, "type"))).is_some() => s(x, "type"),
            _ if types.iter().any(|t| ["basic-auth", "totp"].contains(t)) => "login",
            _ if types.iter().any(|t| ["passport", "drivers-license", "identity-document"].contains(t)) => "identity",
            _ => "note",
        };
        let mut e = Entry::new(kind, name);
        if let Some(url) = item.get("scope").and_then(|sc| sc.get("urls")).and_then(Json::as_array).and_then(|u| u.first()).and_then(Json::as_str) {
            if kind == "login" {
                e.put("url", Value::Url(url.into()));
            }
        }
        let mut took = false;
        for c in creds {
            let before = e.fields.len();
            match s(c, "type") {
                "basic-auth" => {
                    e.text("username", ef(c, "username"));
                    e.secret("password", ef(c, "password"));
                }
                "totp" => match cxf_totp(c) {
                    Some(otp) => e.secret(code::FIELD, &otp.address()),
                    None => found.skip(name, "Its verification code could not be read."),
                },
                "note" => e.note(ef(c, "content")),
                "passport" | "drivers-license" | "identity-document" => {
                    for (key, field) in c.as_object().into_iter().flatten().filter(|(k, _)| *k != "type") {
                        let to = match key.as_str() {
                            "fullName" => "holder".to_string(),
                            "passportNumber" | "licenseNumber" | "documentNumber" => "number".to_string(),
                            "issueDate" => "issued".to_string(),
                            "expiryDate" => "expires".to_string(),
                            other => label_of(other),
                        };
                        put_editable(&mut e, &to, field);
                    }
                }
                "custom-fields" => {
                    for field in c.get("fields").and_then(Json::as_array).into_iter().flatten() {
                        // Our own exports keep each detail's name in its id.
                        let own = ours.and_then(|_| b64_decode(s(field, "id"))).and_then(|b| String::from_utf8(b).ok());
                        let named = own.unwrap_or_else(|| s(field, "label").to_string());
                        match (named.as_str(), s(field, "fieldType")) {
                            ("notes", _) => e.note(s(field, "value")),
                            (n, "number") if s(field, "value").parse::<i64>().is_ok() && ours.is_some() => {
                                e.put(n, Value::Int(s(field, "value").parse().unwrap_or(0)));
                            }
                            (n, _) => put_editable(&mut e, n, field),
                        }
                    }
                }
                "credit-card" | "wifi" | "api-key" | "address" | "person-name" => {
                    for (key, field) in c.as_object().into_iter().flatten().filter(|(k, _)| *k != "type") {
                        let to = match (s(c, "type"), key.as_str()) {
                            ("credit-card", "number") => "Card number".to_string(),
                            ("credit-card", "fullName") => "Name on card".to_string(),
                            ("credit-card", "verificationNumber") => "Security code".to_string(),
                            ("credit-card", "expiryDate") => "Expires".to_string(),
                            ("wifi", "ssid") => "Network name".to_string(),
                            ("wifi", "passphrase") => "Password".to_string(),
                            (_, "tel") => "Phone".to_string(),
                            (_, other) => label_of(other),
                        };
                        put_editable(&mut e, &to, field);
                    }
                }
                "passkey" => found.skip(name, "A passkey. Top Drawer cannot hold passkeys, so it stays in the app it came from."),
                "ssh-key" => found.skip(name, "An SSH key, which Top Drawer does not hold."),
                "file" => found.skip(name, "An attached file. Importing does not bring files across; attach it here afterwards."),
                "generated-password" | "item-reference" => {}
                other => found.skip(name, &format!("A kind of detail Top Drawer does not know (\"{other}\").")),
            }
            took |= e.fields.len() > before;
        }
        if took {
            found.entries.push(e);
        }
    }
    Ok(found)
}

fn editable(kind: &str, value: &str, label: &str) -> Json {
    json!({ "fieldType": kind, "value": value, "label": label })
}

fn cxf_item(id: ItemId, item: &topdrawer_core::Item) -> Json {
    let kind = item.item_type().unwrap_or("note");
    let known = template(Some(kind));
    let get = |name: &str| item.value(name).map(Value::display).unwrap_or_default();
    let mut creds: Vec<Json> = Vec::new();
    let mut used: Vec<&str> = vec!["title"];
    let mut urls: Vec<String> = Vec::new();
    match kind {
        "login" => {
            let mut basic = Map::new();
            basic.insert("type".into(), json!("basic-auth"));
            if item.value("username").is_some() {
                basic.insert("username".into(), editable("string", &get("username"), "Username"));
            }
            if item.value("password").is_some() {
                basic.insert("password".into(), editable("concealed-string", &get("password"), "Password"));
            }
            if basic.len() > 1 {
                creds.push(Json::Object(basic));
            }
            if let Ok(otp) = Otp::parse(&get(code::FIELD)) {
                let mut t = json!({ "type": "totp", "secret": code::base32_encode(&otp.secret), "period": otp.period, "digits": otp.digits, "algorithm": otp.algorithm.name() });
                if let Some(i) = &otp.issuer {
                    t["issuer"] = json!(i);
                }
                let who = otp.account.clone().or_else(|| item.value("username").map(Value::display));
                if let Some(w) = who {
                    t["username"] = json!(w);
                }
                creds.push(t);
                used.push(code::FIELD);
            }
            if item.value("url").is_some() {
                urls.push(get("url"));
            }
            used.extend(["username", "password", "url"]);
        }
        "identity" => {
            let mut doc = Map::new();
            doc.insert("type".into(), json!("identity-document"));
            for (ours, theirs, kind, label) in [
                ("number", "documentNumber", "string", "Number"),
                ("holder", "fullName", "string", "Whose it is"),
                ("issued", "issueDate", "date", "Issued"),
                ("expires", "expiryDate", "date", "Expires"),
            ] {
                if item.value(ours).is_some() {
                    doc.insert(theirs.into(), editable(kind, &get(ours), label));
                    used.push(ours);
                }
            }
            if doc.len() > 1 {
                creds.push(Json::Object(doc));
            }
        }
        _ => {}
    }
    if item.value("notes").is_some() {
        creds.push(json!({ "type": "note", "content": editable("string", &get("notes"), "Notes") }));
        used.push("notes");
    }
    // Everything else goes as named details, so nothing is left behind.
    let rest: Vec<Json> = item
        .fields()
        .filter(|(name, _)| !used.contains(name) && *name != cover::RENEWED && *name != cover::ACCOUNT && *name != cover::PINNED)
        .filter_map(|(name, field)| {
            let value = field.value()?;
            let label = known.and_then(|t| t.fields.iter().find(|f| f.name == name)).map_or(name, |f| f.label);
            let kind = match value {
                Value::Secret(_) => "concealed-string",
                Value::Date(_) => "date",
                Value::Int(_) => "number",
                _ => "string",
            };
            let mut f = editable(kind, &value.display(), label);
            f["id"] = json!(b64_encode(name.as_bytes()));
            Some(f)
        })
        .collect();
    if !rest.is_empty() {
        creds.push(json!({ "type": "custom-fields", "label": "More details", "fields": rest }));
    }
    let mut out = json!({
        "id": b64_encode(&id.0),
        "title": title(item),
        "credentials": creds,
        "extensions": [{ "name": OURS, "type": kind }],
    });
    if !urls.is_empty() {
        out["scope"] = json!({ "urls": urls, "androidApps": [] });
    }
    out
}

fn export(args: &Json, now: u64, open: &Open) -> Res<Json> {
    let only = args.get("space").and_then(Json::as_str).filter(|s| !s.is_empty());
    let spaces: Vec<(&str, &Replica)> = open
        .profile
        .spaces
        .iter()
        .filter(|e| only.is_none_or(|o| o == e.id.to_string()))
        .filter_map(|e| Some((e.name.as_str(), open.spaces.get(&e.id)?)))
        .collect();
    if spaces.is_empty() {
        return Err("No such space on this device.".into());
    }
    let count: usize = spaces.iter().map(|(_, r)| r.state().items().count()).sum();
    match args.get("format").and_then(Json::as_str).unwrap_or("cxf") {
        "cxf" => {
            let accounts: Vec<Json> = spaces
                .iter()
                .map(|(name, replica)| {
                    json!({
                        "id": b64_encode(&replica.space().0),
                        "username": name,
                        "email": "",
                        "fullName": open.profile.person,
                        "collections": [],
                        "items": replica.state().items().map(|(id, item)| cxf_item(id, item)).collect::<Vec<_>>(),
                    })
                })
                .collect();
            let doc = json!({
                "version": { "major": 1, "minor": 0 },
                "exporterRpId": "topdrawer.invalid",
                "exporterDisplayName": "Top Drawer",
                "timestamp": now / 1000,
                "accounts": accounts,
            });
            let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
            Ok(json!({ "data": b64_encode(text.as_bytes()), "ending": "cxf.json", "count": count, "left": 0 }))
        }
        "csv" => {
            let mut out = String::from("name,url,username,password,note\n");
            let mut logins = 0;
            for (_, replica) in &spaces {
                for (_, item) in replica.state().items().filter(|(_, i)| i.item_type() == Some("login")) {
                    let get = |name: &str| item.value(name).map(Value::display).unwrap_or_default();
                    let row = [title(item), get("url"), get("username"), get("password"), get("notes")];
                    out.push_str(&row.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
                    out.push('\n');
                    logins += 1;
                }
            }
            // A list of logins has no place for anything else: say how much stays.
            Ok(json!({ "data": b64_encode(out.as_bytes()), "ending": "csv", "count": logins, "left": count - logins }))
        }
        _ => Err("Unknown kind of file to make.".into()),
    }
}

// ---- 1Password's 1PUX ------------------------------------------------------

/// The files in a zip, by name. Enough of the format for an export file:
/// stored or deflated entries, no encryption, no zip64.
fn unzip(bytes: &[u8]) -> Option<BTreeMap<String, Vec<u8>>> {
    const MOST: usize = 256 * 1024 * 1024;
    let u16_at = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize);
    let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    let end = (0..=bytes.len().checked_sub(22)?).rev().find(|&i| bytes[i..].starts_with(b"PK\x05\x06"))?;
    let count = u16_at(end + 10)?;
    let mut at = u32_at(end + 16)?;
    let mut out = BTreeMap::new();
    let mut total = 0;
    for _ in 0..count {
        if !bytes.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (method, packed, size) = (u16_at(at + 10)?, u32_at(at + 20)?, u32_at(at + 24)?);
        let (name_len, extra_len, comment_len, local) = (u16_at(at + 28)?, u16_at(at + 30)?, u16_at(at + 32)?, u32_at(at + 42)?);
        let name = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name_len)?).into_owned();
        at += 46 + name_len + extra_len + comment_len;
        // Only the lists are wanted; attachments are left where they are.
        if !(name == "export.data" || name == "export.attributes" || name.ends_with(".json") || name.ends_with(".cxf")) {
            out.insert(name, Vec::new());
            continue;
        }
        let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let data = bytes.get(start..start + packed)?;
        total += size;
        if total > MOST {
            return None;
        }
        let plain = match method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, MOST).ok()?,
            _ => return None,
        };
        out.insert(name, plain);
    }
    Some(out)
}

fn date_from_unix(seconds: i64) -> String {
    // Howard Hinnant's civil-from-days.
    let z = seconds.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

/// One detail in a 1Password section: `{ "title": …, "value": { kind: v } }`.
fn put_1p_field(e: &mut Entry, found: &mut Found, item_title: &str, field: &Json) {
    let name = match s(field, "title") {
        "" => "Detail",
        t => t,
    };
    let Some((kind, value)) = field.get("value").and_then(Json::as_object).and_then(|v| v.iter().next()) else { return };
    let text = match value {
        Json::String(t) => t.clone(),
        Json::Number(n) => n.to_string(),
        Json::Object(o) => o.values().filter_map(Json::as_str).filter(|v| !v.is_empty()).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    };
    if text.trim().is_empty() {
        return;
    }
    let lower = name.to_lowercase();
    match kind.as_str() {
        "totp" => match Otp::parse(&text) {
            Ok(otp) if !e.has(code::FIELD) && e.kind == "login" => e.secret(code::FIELD, &otp.address()),
            Ok(otp) => e.secret(name, &otp.address()),
            Err(_) => found.skip(item_title, "Its verification code could not be read; the rest was taken."),
        },
        "concealed" => e.secret(name, &text),
        "date" => {
            let day = value.as_i64().map(date_from_unix).unwrap_or(text);
            let to = match (e.kind.as_str(), lower.as_str()) {
                ("identity", l) if l.contains("expir") && !e.has("expires") => "expires",
                ("identity", l) if l.contains("issue") && !e.has("issued") => "issued",
                _ => name,
            };
            e.date_or_text(to, &day);
        }
        "monthYear" => {
            let shown = match value.as_u64() {
                Some(n) if n > 9999 => format!("{:04}-{:02}", n / 100, n % 100),
                _ => text,
            };
            e.text(name, &shown);
        }
        "url" => e.put(name, Value::Url(text)),
        "file" => found.skip(item_title, "An attached file. Importing does not bring files across; attach it here afterwards."),
        _ => {
            let to = match (e.kind.as_str(), lower.as_str()) {
                ("identity", "number") if !e.has("number") => "number",
                ("identity", "full name") if !e.has("holder") => "holder",
                _ => name,
            };
            e.text(to, &text);
        }
    }
}

fn read_1pux(data: &[u8], files: &BTreeMap<String, Vec<u8>>) -> Res<Found> {
    let doc: Json = serde_json::from_slice(data).map_err(|_| "That 1Password file could not be read.")?;
    let accounts = doc.get("accounts").and_then(Json::as_array).ok_or("That 1Password file could not be read.")?;
    let mut found = Found { format: "1Password", from: Some("1Password".into()), ..Found::default() };
    let attached = files.keys().filter(|n| n.starts_with("files/") && n.len() > 6).count();
    for vault in accounts.iter().flat_map(|a| a.get("vaults").and_then(Json::as_array).into_iter().flatten()) {
        for item in vault.get("items").and_then(Json::as_array).into_iter().flatten() {
            let (overview, details) = (&item["overview"], &item["details"]);
            let name = match s(overview, "title") {
                "" => "Untitled",
                t => t,
            };
            if s(item, "state") == "archived" {
                found.skip(name, "Archived in 1Password, so left out.");
                continue;
            }
            let logins: Vec<&Json> = details.get("loginFields").and_then(Json::as_array).into_iter().flatten().collect();
            let has_login = logins.iter().any(|f| !s(f, "value").is_empty() && !s(f, "designation").is_empty());
            let kind = match s(item, "categoryUuid") {
                "001" | "005" => "login",
                "103" | "106" => "identity",
                "006" => {
                    found.skip(name, "A document. Importing does not bring files across; attach it here afterwards.");
                    continue;
                }
                _ if has_login => "login",
                _ => "note",
            };
            let mut e = Entry::new(kind, name);
            if kind == "login" {
                let url = match s(overview, "url") {
                    "" => overview.get("urls").and_then(Json::as_array).and_then(|u| u.first()).map(|u| s(u, "url")).unwrap_or(""),
                    u => u,
                };
                if !url.is_empty() {
                    e.put("url", Value::Url(url.into()));
                }
            }
            for f in &logins {
                match s(f, "designation") {
                    "username" => e.text("username", s(f, "value")),
                    "password" => e.secret("password", s(f, "value")),
                    _ => {}
                }
            }
            // The "Password" category keeps its one value apart.
            if !e.has("password") && !s(details, "password").is_empty() {
                e.secret("password", s(details, "password"));
            }
            for section in details.get("sections").and_then(Json::as_array).into_iter().flatten() {
                for field in section.get("fields").and_then(Json::as_array).into_iter().flatten() {
                    put_1p_field(&mut e, &mut found, name, field);
                }
            }
            e.note(s(details, "notesPlain"));
            if details.get("documentAttributes").is_some_and(|d| !d.is_null()) {
                found.skip(name, "Its attached file. Importing does not bring files across; the rest was taken.");
            }
            if e.fields.len() > 1 {
                found.entries.push(e);
            } else {
                found.skip(name, "Nothing in it that Top Drawer could take.");
            }
        }
    }
    if attached > 0 && !found.skipped.iter().any(|(_, w)| w.contains("attach") || w.contains("document")) {
        found.skip("Attached files", &format!("{attached} attached files. Importing does not bring files across; attach them here afterwards."));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_with_quotes_and_line_breaks() {
        let rows = csv_rows("name,url,username,password,note\r\n\"Bank, the\",https://b.example,bob,\"pa\"\"ss,word\",\"line one\nline two\"\n\n");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1], ["Bank, the", "https://b.example", "bob", "pa\"ss,word", "line one\nline two"]);
        assert_eq!(csv_cell("pa\"ss,word"), "\"pa\"\"ss,word\"");
        assert_eq!(csv_cell("=1+1"), "'=1+1");
    }

    // Found in use: one provider's file had semicolons between the cells,
    // and was refused as not a file Top Drawer could read.
    #[test]
    fn csv_with_other_separators() {
        let want = [vec!["name", "url", "username", "password"], vec!["Bank, the", "https://b.example", "bob", "pa;ss|word"]];
        for sep in [";", "\t", "|", ","] {
            let text = format!("name{sep}url{sep}username{sep}password\r\n\"Bank, the\"{sep}https://b.example{sep}bob{sep}\"pa;ss|word\"\n");
            assert_eq!(csv_rows(&text), want, "separator {sep:?}");
        }
        // A spreadsheet's own first line saying which it is.
        assert_eq!(csv_rows("sep=;\r\nname;password\nBank;a,b\n"), [vec!["name", "password"], vec!["Bank", "a,b"]]);
        // A comma inside a quoted heading does not make it a comma file.
        assert_eq!(csv_rows("\"name, full\";password\nBank;pw\n")[1], ["Bank", "pw"]);
        // One column is still read.
        assert_eq!(csv_rows("password\npw\n"), [vec!["password"], vec!["pw"]]);
    }

    #[test]
    fn dates() {
        assert_eq!(date_from_unix(0), "1970-01-01");
        assert_eq!(date_from_unix(1_614_298_956), "2021-02-26");
        assert_eq!(label_of("passportNumber"), "Passport number");
    }
}
