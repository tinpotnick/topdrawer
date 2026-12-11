//! Amounts of money (SPEC.md §14.5): reading one as typed, and adding up
//! what a space's subscriptions come to.
//!
//! An amount is kept as text in a tidy form, such as `£9.99`, so devices
//! that know nothing of money still show it properly.

use crate::{cover, template, title, Res};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use topdrawer_core::{Item, Replica, Value};

/// An amount: its currency mark as typed (`£`, `$`, `kr`, or nothing) and
/// the sum in hundredths.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Money {
    pub mark: String,
    pub cents: i64,
}

impl Money {
    /// Read an amount and nothing else: `£9.99`, `9.99`, `1,200`, `9,99 €`.
    pub fn parse(raw: &str) -> Option<Money> {
        let raw = raw.trim();
        let start = raw.find(|c: char| c.is_ascii_digit())?;
        let end = raw.rfind(|c: char| c.is_ascii_digit())? + 1;
        let (before, number, after) = (raw[..start].trim(), &raw[start..end], raw[end..].trim());
        let mark = match (before.is_empty(), after.is_empty()) {
            (true, true) => "",
            (false, true) => before,
            (true, false) => after,
            (false, false) => return None,
        };
        if mark.chars().count() > 3 || mark.chars().any(|c| c.is_whitespace() || c.is_ascii_digit() || "-+.,".contains(c)) {
            return None;
        }
        // The last dot or comma is the decimal point if one or two digits
        // follow it; any other is there to group thousands.
        let (whole, part) = match number.rfind(['.', ',']) {
            Some(at) if number.len() - at - 1 <= 2 => (&number[..at], &number[at + 1..]),
            _ => (number, ""),
        };
        // One mark cannot do both jobs: "9.999.9" is not an amount.
        if whole.len() < number.len() && whole.contains(&number[whole.len()..whole.len() + 1]) {
            return None;
        }
        let mut digits = String::new();
        for group in whole.split(['.', ',']).enumerate() {
            let ok = match group {
                (0, g) => !g.is_empty() && (g.len() <= 3 || !whole.contains(['.', ','])),
                (_, g) => g.len() == 3,
            };
            if !ok || !group.1.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.push_str(group.1);
        }
        if digits.len() > 9 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let part = match part.len() {
            0 => 0,
            1 => part.parse::<i64>().ok()? * 10,
            _ => part.parse::<i64>().ok()?,
        };
        Some(Money { mark: mark.to_string(), cents: digits.parse::<i64>().ok()? * 100 + part })
    }

    /// The tidy form that is kept and shown: `£1,200` or `£9.99`.
    pub fn show(&self) -> String {
        let whole = (self.cents / 100).to_string();
        let mut grouped = String::new();
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(c);
        }
        let part = match self.cents % 100 {
            0 => String::new(),
            p => format!(".{p:02}"),
        };
        // A mark made of letters goes after the number: `99 kr`.
        if self.mark.chars().all(char::is_alphabetic) && !self.mark.is_empty() {
            format!("{grouped}{part} {}", self.mark)
        } else {
            format!("{}{grouped}{part}", self.mark)
        }
    }
}

pub fn parse_value(name: &str, raw: &str) -> Res<Value> {
    let money = Money::parse(raw).ok_or_else(|| format!("\"{raw}\" is not an amount. Type just the amount, such as 9.99 ({name})."))?;
    Ok(Value::Text(money.show()))
}

/// How often a subscription is paid, in words for the list.
pub fn every(item: &Item) -> Option<&'static str> {
    match item.value("every")?.display().as_str() {
        "month" => Some("a month"),
        "year" => Some("a year"),
        _ => None,
    }
}

/// What the subscriptions in a space come to. Ones that have been stopped
/// are left out; ones without an amount or without "Paid" set are named, so
/// the total never looks more complete than it is.
pub fn subscriptions(space: &Replica) -> Json {
    let mut totals: BTreeMap<String, i64> = BTreeMap::new();
    let mut counted = Vec::new();
    let mut missed = Vec::new();
    for (id, item) in space.state().items() {
        if item.item_type() != Some("subscription") || cover::is_closed(item) {
            continue;
        }
        let cost = item.value("cost").map(|v| v.display());
        let money = cost.as_deref().and_then(Money::parse);
        match (money, every(item)) {
            (Some(money), Some(every)) => {
                // In hundredths a year, so twelve monthly payments and one
                // yearly one add up without rounding.
                let yearly = if every == "a month" { money.cents * 12 } else { money.cents };
                *totals.entry(money.mark.clone()).or_default() += yearly;
                counted.push((title(item).to_lowercase(), json!({
                    "id": id.to_string(),
                    "title": title(item),
                    "cost": format!("{} {every}", money.show()),
                    "monthly": Money { mark: money.mark, cents: (yearly + 6) / 12 }.show(),
                })));
            }
            (money, _) => missed.push((title(item).to_lowercase(), json!({
                "id": id.to_string(),
                "title": title(item),
                "why": match (cost.is_some(), money.is_some()) {
                    (false, _) => "No cost set",
                    (true, false) => "The cost is not just an amount",
                    (true, true) => "It does not say how often it is paid",
                },
            }))),
        }
    }
    // An amount typed without a mark is taken to be in the household's
    // currency when the space uses only one.
    if totals.len() == 2 {
        if let Some(bare) = totals.remove("") {
            *totals.values_mut().next().expect("one left") += bare;
        }
    }
    counted.sort_by(|a, b| a.0.cmp(&b.0));
    missed.sort_by(|a, b| a.0.cmp(&b.0));
    let totals: Vec<Json> = totals
        .into_iter()
        .map(|(mark, yearly)| json!({
            "monthly": Money { mark: mark.clone(), cents: (yearly + 6) / 12 }.show(),
            "yearly": Money { mark, cents: yearly }.show(),
        }))
        .collect();
    json!({
        "totals": totals,
        "counted": counted.into_iter().map(|c| c.1).collect::<Vec<_>>(),
        "missed": missed.into_iter().map(|c| c.1).collect::<Vec<_>>(),
    })
}

/// Whether the type's form says this field holds an amount.
pub fn is_money(item_type: Option<&str>, name: &str) -> bool {
    template(item_type).is_some_and(|t| t.fields.iter().any(|f| f.name == name && f.kind == "money"))
}

#[cfg(test)]
mod tests {
    use super::Money;

    #[test]
    fn amounts_as_typed() {
        let show = |raw: &str| Money::parse(raw).map(|m| m.show());
        assert_eq!(show("£9.99").as_deref(), Some("£9.99"));
        assert_eq!(show(" 9.99 ").as_deref(), Some("9.99"));
        assert_eq!(show("£10").as_deref(), Some("£10"));
        assert_eq!(show("£10.5").as_deref(), Some("£10.50"));
        assert_eq!(show("$1,200").as_deref(), Some("$1,200"));
        assert_eq!(show("1200.00").as_deref(), Some("1,200"));
        assert_eq!(show("9,99 €").as_deref(), Some("€9.99"));
        assert_eq!(show("1.234,50€").as_deref(), Some("€1,234.50"));
        assert_eq!(show("99kr").as_deref(), Some("99 kr"));
        assert_eq!(show("CHF 12").as_deref(), Some("12 CHF"));
        for bad in ["", "free", "£9.99 a month", "about 10", "£", "9.999.9", "1,2,3", "-5", "£5 $"] {
            assert_eq!(show(bad), None, "{bad}");
        }
    }
}
