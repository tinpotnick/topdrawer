//! The bundle as a file: encryption, signatures, the key ratchet.

mod common;
use common::{join, Rng};
use topdrawer_core::wire::{self, REKEY_BUNDLES, REKEY_MS};
use topdrawer_core::*;

fn iid(n: u8) -> ItemId {
    ItemId([n; 16])
}
fn text(s: &str) -> Value {
    Value::Text(s.into())
}

struct World {
    e: Rng,
    bob: Replica,
    bet: Replica,
}

/// Bob founds, admits Bobbette, and they exchange one bundle each way.
fn world() -> World {
    let mut e = Rng::seeded(3);
    let mut bob = Replica::found("Bob", "phone", 1, &mut e);
    let mut bet = join(&mut bob, "Bobbette", "phone", 2, &mut e);
    let b = bob.seal(None, 2, &mut e);
    bet.open(&b).unwrap();
    let b = bet.seal(None, 3, &mut e);
    bob.open(&b).unwrap();
    World { e, bob, bet }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn sealed_bundle_round_trips_and_hides_its_contents() {
    let mut w = world();
    w.bob.set_field(iid(1), "password", Value::Secret("hunter2-hunter2".into()), 10);
    w.bob.set_field(iid(1), "title", text("Aviva account"), 10);
    let file = w.bob.seal(None, 11, &mut w.e);

    assert!(!contains(&file, b"hunter2"));
    assert!(!contains(&file, b"Aviva"));
    assert!(!contains(&file, b"Bob"));
    assert!(contains(&w.bob.save(), b"hunter2"), "sanity: the search would find it");

    let receipt = w.bet.open(&file).unwrap();
    assert_eq!(receipt.applied_total(), 2);
    assert_eq!(w.bet.state(), w.bob.state());

    // Text form carries the same bytes.
    w.bob.set_field(iid(1), "note", text("x"), 12);
    let file = w.bob.seal(None, 13, &mut w.e);
    let armoured = wire::to_text(&file);
    assert!(armoured.starts_with("topdrawer:1:"));
    assert_eq!(wire::from_any(armoured.as_bytes()).unwrap(), file);
    assert_eq!(wire::from_any(format!("  {armoured}\n").as_bytes()).unwrap(), file);
    assert_eq!(wire::from_any(&file).unwrap(), file);
    assert!(wire::from_any(b"hello").is_none());
    w.bet.open(&wire::from_any(armoured.as_bytes()).unwrap()).unwrap();
    assert_eq!(w.bet.state(), w.bob.state());
}

#[test]
fn any_single_changed_byte_is_detected() {
    let mut w = world();
    w.bob.set_field(iid(1), "a", text("1"), 10);
    let file = w.bob.seal(None, 11, &mut w.e);
    let before = w.bet.save();
    for i in 0..file.len() {
        let mut bad = file.clone();
        bad[i] ^= 0x01;
        assert!(w.bet.open(&bad).is_err(), "byte {i} altered but accepted");
        assert_eq!(w.bet.save(), before, "byte {i}: a rejected bundle changed something");
    }
    assert!(w.bet.open(&file[..file.len() - 1]).is_err());
    assert!(w.bet.open(&[]).is_err());
    w.bet.open(&file).unwrap();
}

#[test]
fn outsiders_cannot_open_bundles() {
    let mut w = world();
    w.bob.set_field(iid(1), "a", text("1"), 10);
    let file = w.bob.seal(None, 11, &mut w.e);

    let mut other_space = Replica::found("Mallory", "pc", 1, &mut w.e);
    assert_eq!(other_space.open(&file), Err(ReceiveError::WrongSpace));

    // A new chain is handed to members only.
    w.bob.rekey(12, &mut w.e);
    let file = w.bob.seal(None, 13, &mut w.e);
    assert_eq!(wire::inspect(&file).unwrap().keys_for, vec![w.bet.id()]);

    // And members will not accept anything an outsider sends.
    let hers = other_space.seal(None, 14, &mut w.e);
    assert_eq!(w.bob.open(&hers), Err(ReceiveError::WrongSpace));
}

#[test]
fn old_bundles_cannot_be_opened_once_passed() {
    let mut w = world();
    w.bob.set_field(iid(1), "a", text("1"), 10);
    let first = w.bob.seal(None, 11, &mut w.e);
    w.bob.set_field(iid(1), "b", text("2"), 12);
    let second = w.bob.seal(None, 13, &mut w.e);

    // Someone copies her device before she opens anything.
    let mut thief_before = Replica::load(&w.bet.save()).unwrap();

    w.bet.open(&second).unwrap();
    assert_eq!(w.bet.state(), w.bob.state(), "the later bundle carried everything");
    assert_eq!(w.bet.open(&first), Err(ReceiveError::Superseded(w.bob.id())));
    assert_eq!(w.bet.open(&second), Err(ReceiveError::Superseded(w.bob.id())));

    // A copy of her device taken now cannot read either file…
    let mut thief_after = Replica::load(&w.bet.save()).unwrap();
    assert!(thief_after.open(&first).is_err());
    assert!(thief_after.open(&second).is_err());
    // …whereas the earlier copy could. That is the point of the ratchet.
    assert!(thief_before.open(&first).is_ok());
}

#[test]
fn chain_key_is_handed_over_until_acknowledged() {
    let mut w = world();
    let keys = |file: &[u8]| wire::inspect(file).unwrap().keys_for.len();

    // After one exchange each way, Bob has heard that she holds his chain.
    let file = w.bob.seal(None, 10, &mut w.e);
    assert_eq!(keys(&file), 0);
    w.bet.open(&file).unwrap();

    w.bob.rekey(11, &mut w.e);
    let lost = w.bob.seal(None, 12, &mut w.e);
    assert_eq!(keys(&lost), 1);
    let next = w.bob.seal(None, 13, &mut w.e);
    assert_eq!(keys(&next), 1, "no acknowledgement yet, so the key is offered again");
    let seen = wire::inspect(&next).unwrap();
    assert_eq!((seen.generation, seen.counter), (2, 1));

    w.bet.open(&next).unwrap();
    assert_eq!(w.bet.open(&lost), Err(ReceiveError::Superseded(w.bob.id())));
    let ack = w.bet.seal(None, 14, &mut w.e);
    w.bob.open(&ack).unwrap();
    assert_eq!(keys(&w.bob.seal(None, 15, &mut w.e)), 0);
}

#[test]
fn bundles_from_an_abandoned_chain_are_refused() {
    let mut w = world();
    w.bob.set_field(iid(1), "a", text("1"), 10);
    let old_chain = w.bob.seal(None, 11, &mut w.e);
    w.bob.rekey(12, &mut w.e);
    let new_chain = w.bob.seal(None, 13, &mut w.e);
    w.bet.open(&new_chain).unwrap();
    assert_eq!(w.bet.open(&old_chain), Err(ReceiveError::Superseded(w.bob.id())));
    assert_eq!(w.bet.state(), w.bob.state());
}

#[test]
fn chain_is_replaced_by_count_and_by_age() {
    let mut w = world();
    let generation = |file: &[u8]| wire::inspect(file).unwrap().generation;

    let mut last = Vec::new();
    for _ in 0..REKEY_BUNDLES + 5 {
        last = w.bob.seal(None, 10, &mut w.e);
    }
    assert_eq!(generation(&last), 2, "a fresh chain after {REKEY_BUNDLES} bundles");
    w.bet.open(&last).unwrap();

    let aged = w.bob.seal(None, 10 + REKEY_MS, &mut w.e);
    assert_eq!(generation(&aged), 3, "and after thirty days");
    w.bet.open(&aged).unwrap();
}

#[test]
fn skipping_many_bundles_still_opens() {
    let mut w = world();
    let mut last = Vec::new();
    for i in 0..60 {
        w.bob.set_field(iid(1), "n", Value::Int(i), 10);
        last = w.bob.seal(None, 10, &mut w.e);
    }
    w.bet.open(&last).unwrap();
    assert_eq!(w.bet.state(), w.bob.state());
}

#[test]
fn newcomer_reaches_members_it_has_not_met() {
    let mut w = world();
    // She sends something before anyone has told her about the tablet.
    w.bet.set_field(iid(8), "note", text("written before the tablet existed"), 19);
    let unaware = w.bet.seal(None, 19, &mut w.e);
    w.bob.open(&unaware).unwrap();

    let mut tablet = join(&mut w.bob, "Bob", "tablet", 20, &mut w.e);
    assert_eq!(tablet.state(), w.bob.state(), "the welcome carried everything");

    // The welcome also passed on where her key chain had got to, so the
    // tablet can open a bundle she made without knowing it existed.
    w.bet.set_field(iid(8), "note", text("still unaware"), 21);
    let blind = w.bet.seal(None, 21, &mut w.e);
    assert!(!wire::inspect(&blind).unwrap().keys_for.contains(&tablet.id()));
    tablet.open(&blind).unwrap();
    assert_eq!(tablet.state().item(iid(8)).unwrap().value("note"), Some(&text("still unaware")));

    // The welcome told the tablet about her, so its first bundle has a key
    // for her. She cannot use it until she has heard the tablet was admitted.
    tablet.set_field(iid(7), "note", text("from the tablet"), 22);
    let early = tablet.seal(None, 22, &mut w.e);
    assert_eq!(wire::inspect(&early).unwrap().keys_for.len(), 2);
    assert_eq!(w.bet.open(&early), Err(ReceiveError::UnknownSender(tablet.id())));
    let from_phone = w.bob.seal(None, 23, &mut w.e);
    w.bet.open(&from_phone).unwrap();
    w.bet.open(&early).unwrap();
    assert_eq!(w.bet.state().item(iid(7)).unwrap().value("note"), Some(&text("from the tablet")));
}

#[test]
fn ratchet_state_survives_save_and_load() {
    let mut w = world();
    w.bob.set_field(iid(1), "a", text("1"), 10);
    let mut bob = Replica::load(&w.bob.save()).unwrap();
    let mut bet = Replica::load(&w.bet.save()).unwrap();
    let file = bob.seal(None, 11, &mut w.e);
    assert_eq!(wire::inspect(&file).unwrap().keys_for.len(), 0);
    bet.open(&file).unwrap();
    assert_eq!(bet.state(), bob.state());
}
