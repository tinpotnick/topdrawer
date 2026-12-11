//! Making a new password (SPEC.md §17): random characters, or random words.
//!
//! Every choice is drawn from the operating system's random source, with
//! each character or word equally likely.

use crate::Res;
use serde_json::{json, Value as Json};
use topdrawer_core::{vault, Entropy};

// No l, I, O, 0 or 1: they are misread when a password is copied by eye.
const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
const DIGITS: &[u8] = b"23456789";
// Ones that nearly every website accepts.
const SYMBOLS: &[u8] = b"!@#$%&*-_=+?";

/// A number below `n`, each equally likely.
fn below(n: usize, entropy: &mut impl Entropy) -> usize {
    debug_assert!(n > 0 && n <= 256);
    let limit = 256 - 256 % n;
    loop {
        let [b] = entropy.bytes::<1>();
        if (b as usize) < limit {
            return b as usize % n;
        }
    }
}

fn random(length: usize, symbols: bool, entropy: &mut impl Entropy) -> String {
    let mut classes = vec![LOWER, UPPER, DIGITS];
    if symbols {
        classes.push(SYMBOLS);
    }
    let all: Vec<u8> = classes.concat();
    loop {
        let made: Vec<u8> = (0..length).map(|_| all[below(all.len(), entropy)]).collect();
        // Websites ask for one of each. Drawing again until that is so keeps
        // every allowed password equally likely.
        if classes.iter().all(|class| made.iter().any(|c| class.contains(c))) {
            return String::from_utf8(made).expect("ASCII");
        }
    }
}

fn words(count: usize, dressed: bool, entropy: &mut impl Entropy) -> String {
    let phrase = vault::new_phrase(count, entropy);
    let mut out = phrase.replace(' ', "-");
    if dressed {
        // For websites that insist on a capital and a number. The strength
        // is in the words; this adds a little and satisfies the rule.
        let mut chars = out.chars();
        out = match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => out,
        };
        out.push('-');
        out.push((b'0' + below(10, entropy) as u8) as char);
        out.push((b'0' + below(10, entropy) as u8) as char);
    }
    out
}

pub(crate) fn call(args: &Json, entropy: &mut impl Entropy) -> Res<Json> {
    let number = |name: &str, default: u64| args.get(name).and_then(Json::as_u64).unwrap_or(default) as usize;
    let flag = |name: &str, default: bool| args.get(name).and_then(Json::as_bool).unwrap_or(default);
    let made = match args.get("kind").and_then(Json::as_str).unwrap_or("random") {
        "random" => {
            let length = number("length", 20);
            if !(8..=64).contains(&length) {
                return Err("Choose a length from 8 to 64.".into());
            }
            random(length, flag("symbols", true), entropy)
        }
        "words" => {
            let count = number("words", 4);
            if !(3..=8).contains(&count) {
                return Err("Choose from 3 to 8 words.".into());
            }
            words(count, flag("dressed", true), entropy)
        }
        _ => return Err("Unknown kind of password.".into()),
    };
    Ok(json!(made))
}
