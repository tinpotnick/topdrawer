//! Keeping things covered (SPEC.md §14): reminders, closing a date that has
//! come due, renewing in place, and the sign-in a policy points at.
//!
//! All of it is ordinary fields with reserved names, so it merges like any
//! other edit and an older version of the app loses nothing.

use crate::template::{template, DEFAULT_REMIND};
use crate::{kind, title};
use serde_json::{json, Value as Json};
use topdrawer_core::{Item, ItemId, Replica, Value};

/// The day an item was closed, and why (`stopped` or `replaced`).
pub const CLOSED: &str = "closed";
pub const CLOSED_WHY: &str = "closed_why";
/// Written each time an item is renewed; marks where one term ends.
pub const RENEWED: &str = "renewed";
/// The id of the login item, in the same space, that holds the sign-in.
pub const ACCOUNT: &str = "account";
pub const REMIND: &str = "remind";
/// Present on an item kept at the top of its space's list.
pub const PINNED: &str = "pinned";
/// The category a person has put the item in. An ordinary field, shown
/// and edited like any other.
pub const CATEGORY: &str = "category";

/// Fields the interface never lists among an item's details.
pub const HIDDEN: &[&str] = &[CLOSED, CLOSED_WHY, RENEWED, ACCOUNT, PINNED];

pub fn is_closed(item: &Item) -> bool {
    item.value(CLOSED).is_some()
}

/// Pinned to the top of the list. Something closed is in Old, not pinned.
pub fn is_pinned(item: &Item) -> bool {
    item.value(PINNED).is_some() && !is_closed(item)
}

pub fn closed(item: &Item) -> Json {
    match item.value(CLOSED) {
        Some(day) => json!({
            "date": day.display(),
            "why": item.value(CLOSED_WHY).map(Value::display),
        }),
        None => Json::Null,
    }
}

/// How many days before a date reminding starts for this item.
pub fn remind_days(item: &Item) -> i64 {
    match item.value(REMIND) {
        Some(Value::Int(days)) => (*days).clamp(1, 730),
        _ => template(item.item_type()).map_or(DEFAULT_REMIND, |t| t.remind),
    }
}

/// How loudly a date asks for attention: not yet, quietly, soon, or late.
pub fn level(days: i64, remind: i64) -> &'static str {
    if days < 0 {
        "late"
    } else if days <= remind.min(14) {
        "soon"
    } else if days <= remind {
        "quiet"
    } else {
        "none"
    }
}

/// The days on which a phone should speak up about a date that is `days`
/// away: when reminding starts, a fortnight before, on the day, and a week
/// after if nothing was done. Each is (days before the date, days from now);
/// today and the past are left out, since the app itself shows those.
pub fn notices(days: i64, remind: i64) -> Vec<(i64, i64)> {
    let mut before = vec![remind, 14, 0, -7];
    before.retain(|b| *b <= remind);
    before.dedup();
    before.into_iter().map(|b| (b, days - b)).filter(|(_, from_now)| *from_now > 0).collect()
}

/// The terms an item had before each renewal, newest first.
pub fn previous(item: &Item) -> Vec<Json> {
    let Some(marker) = item.field(RENEWED) else { return Vec::new() };
    let Some(known) = template(item.item_type()) else { return Vec::new() };
    let mut terms: Vec<Json> = Vec::new();
    for renewal in marker.history().filter(|w| w.value.is_some()) {
        let fields: Vec<Json> = known
            .fields
            .iter()
            .filter(|f| f.term)
            .filter_map(|f| {
                // What the field held just before this renewal.
                let before = item.field(f.name)?.history().filter(|w| w.stamp < renewal.stamp).last()?;
                let value = before.value.as_ref().filter(|v| !v.is_secret())?;
                Some(json!({ "name": f.name, "label": f.label, "kind": kind(value), "value": value.display() }))
            })
            .collect();
        // Two devices renewing at once leave two markers and one old term.
        if !fields.is_empty() && terms.last().map(|t| &t["fields"]) != Some(&json!(fields)) {
            terms.push(json!({ "ended": renewal.wall, "fields": fields }));
        }
    }
    terms.reverse();
    terms
}

/// The sign-in an item points at, if it is still in this space.
pub fn account(space: &Replica, item: &Item) -> Json {
    let Some(Value::Text(text)) = item.value(ACCOUNT) else { return Json::Null };
    let Ok(id) = text.parse::<ItemId>() else { return Json::Null };
    match space.state().item(id) {
        Some(login) if !login.is_deleted() => json!({
            "id": text,
            "title": title(login),
            "username": login.value("username").map(Value::display),
            "url": login.value("url").map(Value::display),
            "password": login.value("password").is_some(),
        }),
        _ => Json::Null,
    }
}

/// The items in this space whose sign-in is `id`.
pub fn used_by(space: &Replica, id: ItemId) -> Vec<Json> {
    let wanted = Value::Text(id.to_string());
    space
        .state()
        .items()
        .filter(|(_, item)| item.value(ACCOUNT) == Some(&wanted))
        .map(|(user, item)| json!({ "id": user.to_string(), "title": title(item), "closed": is_closed(item) }))
        .collect()
}
