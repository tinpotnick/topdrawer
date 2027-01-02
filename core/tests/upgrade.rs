//! What an earlier release left behind still works, and what this one
//! makes for a household that has not all updated can still be read by
//! the earlier release (SPEC.md §7.9).
//!
//! The files in `fixtures/0.1.5` were made by the code of release 0.1.5:
//! two devices' saved state after a few changes each way, a sync file not
//! yet opened, and a third device part way through joining.

mod common;
use common::Rng;
use topdrawer_core::*;

fn unhex(s: &str) -> Vec<u8> {
    let s = s.trim();
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/0.1.5/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Set `TOPDRAWER_FIXTURES_OUT` to a folder to have this release's side of
/// the exchange written there, for the earlier release's code to read.
fn keep(name: &str, bytes: &[u8]) {
    if let Ok(dir) = std::env::var("TOPDRAWER_FIXTURES_OUT") {
        std::fs::write(format!("{dir}/{name}"), hex(bytes)).unwrap();
    }
}

#[test]
fn a_household_from_the_release_before_carries_on_and_gains_the_second_key() {
    let mut e = Rng::seeded(78);
    let mut bob = Replica::load(&unhex(&fixture("bob.saved"))).expect("what 0.1.5 saved loads");
    let mut bet = Replica::load(&unhex(&fixture("bet.saved"))).expect("what 0.1.5 saved loads");
    assert!(!bob.has_kem() && !bet.has_kem());
    assert_eq!(bob.weak_peers(), vec![bet.id()]);

    // A file made before the update opens after it.
    bet.open(&unhex(&fixture("bob-to-bet.file"))).unwrap();
    assert_eq!(bet.state().items().count(), 3);

    // Bob's app is updated first. What it makes, Bobbette's older app must
    // still read: nothing in it is above the level that app speaks.
    bob.set_field(ItemId([4; 16]), "title", Value::Text("Gym".into()), 20);
    assert!(bob.bundle(None, 20).needs <= 2);
    let file = bob.seal(None, 20, &mut e);
    assert!(!bob.has_kem(), "not while the other app may be an old one");
    keep("bob-updated-to-bet.file", &file);
    bet.open(&file).unwrap();

    // The tablet's code was made by the older app. Bob lets it in.
    let invite = Invite::from_text(&fixture("invite.txt")).expect("the older form of code is read");
    assert!(invite.kem_key.is_none());
    let welcome = bob.admit(&invite, None, 21, &mut e).unwrap();
    assert!(bob.bundle(None, 21).needs <= 2);
    keep("welcome-for-tablet.file", &welcome);
    keep("bob-card.txt", bob.card().to_text().as_bytes());
    let joining = Joining::load(&unhex(&fixture("joining.saved"))).expect("a join begun on 0.1.5 loads");
    let mut tab = joining.accept(&bob.card(), &welcome).unwrap();

    // Now all three are updated and hear from each other.
    for round in 0..3u64 {
        let now = 30 + round * 10;
        let file = bet.seal(None, now, &mut e);
        bob.open(&file).unwrap();
        tab.open(&file).unwrap();
        let file = tab.seal(None, now + 1, &mut e);
        bob.open(&file).unwrap();
        bet.open(&file).unwrap();
        let file = bob.seal(None, now + 2, &mut e);
        bet.open(&file).unwrap();
        tab.open(&file).unwrap();
    }
    for r in [&bob, &bet, &tab] {
        assert!(r.has_kem() && r.weak_peers().is_empty());
        assert!(r.signs_both(), "each has announced its second signing key");
        assert_eq!(r.sealed_both_ways(), Some(true));
        assert_eq!(r.state().items().count(), 4);
    }
    assert_eq!(bob.state(), bet.state());
    assert_eq!(bob.state(), tab.state());
    // What is made from here on an app of the earlier release cannot take
    // in, and must say so, not call it damaged.
    bob.set_field(ItemId([5; 16]), "title", Value::Text("Dentist".into()), 70);
    keep("bob-after-all-updated.file", &bob.seal(None, 70, &mut e));
    keep("bob-card-after.txt", bob.card().to_text().as_bytes());
    // And it survives being saved.
    let again = Replica::load(&bob.save()).unwrap();
    assert!(again.has_kem());
    assert_eq!(again.state(), bob.state());
}
