//! The sync logic, one behaviour at a time, on bundle contents before
//! encryption. `wire.rs` covers the encrypted form.

mod common;
use common::{join, Rng};
use std::collections::BTreeSet;
use topdrawer_core::*;

fn iid(n: u8) -> ItemId {
    ItemId([n; 16])
}
fn text(s: &str) -> Value {
    Value::Text(s.into())
}
fn only(r: &Replica) -> BTreeSet<ReplicaId> {
    BTreeSet::from([r.id()])
}

/// Bob founds a space and admits Bobbette; she has acknowledged.
/// Bob holds two ops of his own (founding, admitting her); she has none.
fn pair() -> (Replica, Replica) {
    let mut e = Rng::seeded(7);
    let mut bob = Replica::found("Bob", "phone", 1, &mut e);
    let bet = join(&mut bob, "Bobbette", "phone", 2, &mut e);
    bob.receive(&bet.bundle(None, 3)).unwrap();
    (bob, bet)
}

fn status_of(r: &Replica, peer: &Replica) -> PeerStatus {
    r.status().into_iter().find(|s| s.replica == peer.id()).unwrap()
}

#[test]
fn change_travels_and_is_acknowledged() {
    let (mut bob, mut bet) = pair();
    bob.set_field(iid(1), "renewal", Value::Date("2027-03-01".into()), 10);

    let s = status_of(&bob, &bet);
    assert_eq!((s.has_of_mine, s.mine_total, s.behind), (2, 3, 1));

    let receipt = bet.receive(&bob.bundle(None, 11)).unwrap();
    assert_eq!(receipt.applied_total(), 1);
    assert_eq!(bet.state().item(iid(1)).unwrap().value("renewal"), Some(&Value::Date("2027-03-01".into())));

    // Bob only learns she has it from her acknowledgement.
    assert_eq!(status_of(&bob, &bet).behind, 1);
    let ack = bet.bundle(None, 12);
    assert!(ack.ops.is_empty(), "nothing outstanding, so a pure ack");
    bob.receive(&ack).unwrap();
    let s = status_of(&bob, &bet);
    assert_eq!((s.has_of_mine, s.behind, s.heard), (3, 0, Some(12)));
}

#[test]
fn members_are_labelled_from_their_invites() {
    let (bob, bet) = pair();
    assert_eq!(bob.label(bet.id()), Some(("Bobbette", "phone")));
    assert_eq!(bet.label(bob.id()), Some(("Bob", "phone")));
    assert_eq!(bet.state().replicas[&bet.id()].sign_key, bet.card().sign_key);
}

#[test]
fn lost_bundle_is_covered_by_the_next_one() {
    let (mut bob, mut bet) = pair();
    bob.set_field(iid(1), "a", text("1"), 10);
    let _lost = bob.bundle(None, 11);
    bob.set_field(iid(1), "b", text("2"), 12);
    let second = bob.bundle(None, 13);
    assert_eq!(second.ops.len(), 2, "unacknowledged op is sent again");
    bet.receive(&second).unwrap();
    assert_eq!(bet.have(), bob.have());
    assert_eq!(bet.state(), bob.state());
}

#[test]
fn duplicates_and_old_bundles_change_nothing() {
    let (mut bob, mut bet) = pair();
    bob.set_field(iid(1), "a", text("1"), 10);
    let first = bob.bundle(None, 11);
    bob.set_field(iid(1), "a", text("2"), 12);
    let second = bob.bundle(None, 13);

    bet.receive(&second).unwrap();
    let before = (bet.have(), bet.state().clone());
    let again = bet.receive(&second).unwrap();
    assert_eq!((again.applied_total(), again.duplicates), (0, 2));
    let old = bet.receive(&first).unwrap();
    assert_eq!(old.applied_total(), 0);
    assert_eq!(old.sender_lacks, 0, "an old bundle does not make the sender look behind");
    assert_eq!(before, (bet.have(), bet.state().clone()));
}

#[test]
fn gap_waits_then_fills() {
    let (mut bob, mut bet) = pair();
    bob.set_field(iid(1), "a", text("1"), 10);
    bob.set_field(iid(1), "b", text("2"), 11);
    let mut full = bob.bundle(None, 12);
    let mut ahead = full.clone();
    ahead.ops.remove(0); // only the later op arrives

    let r = bet.receive(&ahead).unwrap();
    assert_eq!((r.applied_total(), r.waiting), (0, 1));
    assert!(bet.state().item(iid(1)).is_none(), "an op with a missing predecessor is not applied");
    let s = status_of(&bet, &bob);
    assert!(s.theirs_reported > s.have_of_theirs, "she can see she is behind");

    full.ops.truncate(1);
    let r = bet.receive(&full).unwrap();
    assert_eq!((r.applied_total(), r.waiting), (2, 0));
    assert_eq!(bet.state(), bob.state());
}

#[test]
fn concurrent_edit_keeps_the_loser_until_resolved() {
    let (mut bob, mut bet) = pair();
    bob.set_field(iid(1), "password", Value::Secret("first".into()), 10);
    bet.receive(&bob.bundle(None, 11)).unwrap();
    bob.receive(&bet.bundle(None, 12)).unwrap();

    // Both change it without seeing the other's change.
    bob.set_field(iid(1), "password", Value::Secret("bobs".into()), 20);
    bet.set_field(iid(1), "password", Value::Secret("bets".into()), 20);
    bet.receive(&bob.bundle(None, 21)).unwrap();
    bob.receive(&bet.bundle(None, 22)).unwrap();

    assert_eq!(bob.state(), bet.state(), "both pick the same winner");
    let field = bob.state().item(iid(1)).unwrap().field("password").unwrap();
    // Same lamport on both sides; the higher replica id wins the tie.
    let (win, lose) = if bet.id() > bob.id() { ("bets", "bobs") } else { ("bobs", "bets") };
    assert_eq!(field.value(), Some(&Value::Secret(win.into())));
    let lost: Vec<_> = field.conflicts().iter().map(|w| w.value.clone()).collect();
    assert_eq!(lost, vec![Some(Value::Secret(lose.into()))]);
    assert_eq!(field.history().count(), 3);

    // Writing again, having seen both, settles it.
    bob.set_field(iid(1), "password", Value::Secret("agreed".into()), 30);
    bet.receive(&bob.bundle(None, 31)).unwrap();
    let field = bet.state().item(iid(1)).unwrap().field("password").unwrap();
    assert_eq!(field.value(), Some(&Value::Secret("agreed".into())));
    assert!(field.conflicts().is_empty());
    assert_eq!(field.history().count(), 4, "nothing is thrown away");
}

#[test]
fn sequential_overwrite_is_not_a_conflict() {
    let (mut bob, mut bet) = pair();
    bob.set_field(iid(1), "a", text("1"), 10);
    bet.receive(&bob.bundle(None, 11)).unwrap();
    bet.set_field(iid(1), "a", text("2"), 12);
    bob.receive(&bet.bundle(None, 13)).unwrap();
    let field = bob.state().item(iid(1)).unwrap().field("a").unwrap();
    assert_eq!(field.value(), Some(&text("2")));
    assert!(field.conflicts().is_empty());
}

#[test]
fn unseen_edit_brings_a_deleted_item_back() {
    let (mut bob, mut bet) = pair();
    bob.set_field(iid(1), "title", text("Car insurance"), 10);
    bet.receive(&bob.bundle(None, 11)).unwrap();
    bob.receive(&bet.bundle(None, 12)).unwrap();

    bob.del_item(iid(1), 20);
    bet.set_field(iid(1), "renewal", Value::Date("2027-03-01".into()), 20);
    assert!(bob.state().item(iid(1)).unwrap().is_deleted());

    bet.receive(&bob.bundle(None, 21)).unwrap();
    bob.receive(&bet.bundle(None, 22)).unwrap();
    assert_eq!(bob.state(), bet.state());
    let item = bob.state().item(iid(1)).unwrap();
    assert!(!item.is_deleted(), "her edit was not seen by the deleter");
    assert!(item.was_ever_deleted());
    assert_eq!(item.value("title"), Some(&text("Car insurance")));

    // Deleting again, now having seen everything, sticks.
    bob.del_item(iid(1), 30);
    bet.receive(&bob.bundle(None, 31)).unwrap();
    assert!(bet.state().item(iid(1)).unwrap().is_deleted());
    assert_eq!(bet.state().items().count(), 0);
}

#[test]
fn third_replica_relays_and_is_introduced_by_its_admitter() {
    let (mut phone, mut bet) = pair();
    let mut e = Rng::seeded(8);
    let everything = |r: &Replica| r.bundle(Some(&BTreeSet::new()), 0).ops;
    let before = everything(&phone);
    let mut tablet = join(&mut phone, "Bob", "tablet", 5, &mut e);
    let admission = everything(&phone).into_iter().find(|op| !before.contains(op)).unwrap();
    tablet.set_field(iid(7), "note", text("from the tablet"), 6);

    // The tablet only ever talks to Bob's phone.
    phone.receive(&tablet.bundle(None, 7)).unwrap();
    let relayed = phone.bundle(Some(&only(&bet)), 8);

    // Her copy of the tablet's op is useless until the phone's op admitting
    // the tablet has been seen: it is set aside, not trusted.
    let mut orphan = relayed.clone();
    orphan.ops.retain(|s| *s != admission);
    let mut early = bet.clone();
    let r = early.receive(&orphan).unwrap();
    // Two ops of the tablet's: the announcement of its second signing
    // key, and the note.
    assert_eq!((r.applied_total(), r.unknown_author), (0, 2));
    assert!(early.state().item(iid(7)).is_none());

    bet.receive(&relayed).unwrap();
    assert_eq!(bet.state().item(iid(7)).unwrap().value("note"), Some(&text("from the tablet")));
    assert_eq!(bet.label(tablet.id()), Some(("Bob", "tablet")));

    // Her acknowledgement of the tablet's op flows back the same way.
    phone.receive(&bet.bundle(None, 9)).unwrap();
    tablet.receive(&phone.bundle(Some(&only(&tablet)), 10)).unwrap();
    let s = status_of(&tablet, &bet);
    assert_eq!((s.has_of_mine, s.mine_total), (2, 2));
    assert_eq!(s.heard, None, "known second-hand, never heard from directly");
}

#[test]
fn a_replica_is_not_sent_its_own_ops() {
    let (mut bob, mut bet) = pair();
    bet.set_field(iid(2), "x", text("hers"), 9);
    bob.receive(&bet.bundle(None, 9)).unwrap();
    bob.set_field(iid(1), "a", text("1"), 10);
    // She has not heard that he has her op, but she is never sent it back.
    assert_eq!(bob.bundle(Some(&only(&bet)), 11).ops.len(), 1);
}

#[test]
fn tampered_and_forged_ops_are_rejected_whole() {
    let (mut bob, mut bet) = pair();
    bob.set_field(iid(1), "a", text("1"), 10);
    bob.set_field(iid(1), "b", text("2"), 11);
    let good = bob.bundle(None, 12);
    let before = (bet.have(), bet.state().clone());

    let mut wrong_space = good.clone();
    wrong_space.space = SpaceId([8; 16]);
    assert_eq!(bet.receive(&wrong_space), Err(ReceiveError::WrongSpace));

    // Second op altered in transit: the first must not be applied either.
    let mut altered = good.clone();
    let n = altered.ops[1].bytes.0.len();
    altered.ops[1].bytes.0[n - 1] ^= 1;
    assert!(bet.receive(&altered).is_err());

    let mut resigned = good.clone();
    resigned.ops[1].sig.0[0] ^= 1;
    assert!(matches!(bet.receive(&resigned), Err(ReceiveError::BadSignature { .. })));

    // An op signed by someone else in the author's name.
    let mut e = Rng::seeded(99);
    let mut eve = Replica::found("Eve", "laptop", 1, &mut e);
    eve.set_field(iid(1), "a", text("evil"), 10);
    let mut planted = good.clone();
    planted.ops.extend(eve.bundle(None, 12).ops);
    let r = bet.receive(&planted).unwrap();
    assert_eq!(r.unknown_author, 2, "ops from a replica nobody admitted are never applied");
    assert_eq!(bet.state().item(iid(1)).unwrap().value("a"), Some(&text("1")));

    let mut stranger = eve.bundle(None, 13);
    stranger.space = bob.space();
    assert_eq!(bob.receive(&stranger), Err(ReceiveError::UnknownSender(eve.id())));
    assert_eq!(bob.receive(&bob.bundle(None, 13)), Err(ReceiveError::OwnBundle));
    let _ = before;
}

#[test]
fn two_different_ops_with_one_identity_are_refused() {
    let (bob, mut bet) = pair();
    let (mut bob_a, mut bob_b) = (bob.clone(), bob);
    bob_a.set_field(iid(1), "a", text("one"), 10);
    bob_b.set_field(iid(1), "a", text("two"), 10);
    bet.receive(&bob_a.bundle(None, 11)).unwrap();
    assert!(matches!(bet.receive(&bob_b.bundle(None, 11)), Err(ReceiveError::Conflict { .. })));
}

#[test]
fn nobody_is_admitted_twice_under_different_keys() {
    let (mut bob, bet) = pair();
    let mut e = Rng::seeded(5);
    let mut fake = Joining::new("Bobbette", "phone", &mut e).invite().clone();
    fake.replica = bet.id();
    assert_eq!(bob.admit(&fake, None, 9, &mut e), Err(ReceiveError::KeyMismatch(bet.id())));
    assert_eq!(bob.have().get(bob.id()), 2);

    // Admitting the same invite again is harmless, and makes a new welcome.
    let tablet = Joining::new("Bob", "tablet", &mut e);
    let first = bob.admit(tablet.invite(), None, 10, &mut e).unwrap();
    let second = bob.admit(tablet.invite(), None, 11, &mut e).unwrap();
    assert_eq!(bob.have().get(bob.id()), 3);
    assert_ne!(first, second);
    assert!(tablet.accept(&bob.card(), &second).is_ok());
}

#[test]
fn founder_is_verified_from_the_space_id_alone() {
    // The tablet joined through Bobbette, so it never scanned Bob's card.
    let (mut bob, mut bet) = pair();
    let mut e = Rng::seeded(11);
    let mut tablet = join(&mut bet, "Bobbette", "tablet", 5, &mut e);
    assert_eq!(tablet.label(bob.id()), Some(("Bob", "phone")));
    bob.receive(&bet.bundle(None, 7)).unwrap();
    assert_eq!(bob.label(tablet.id()), Some(("Bobbette", "tablet")));

    // A founding op for some other space proves nothing here.
    let other = Replica::found("Mallory", "pc", 1, &mut e);
    let mut planted = bet.bundle(None, 8);
    planted.ops = other.bundle(None, 8).ops;
    let r = tablet.receive(&planted).unwrap();
    assert_eq!((r.applied_total(), r.unknown_author), (0, 1));
}

#[test]
fn save_and_load_round_trips() {
    let (mut bob, mut bet) = pair();
    bob.set_field(iid(1), "a", text("1"), 10);
    bob.set_field(iid(1), "b", text("2"), 11);
    let mut ahead = bob.bundle(None, 12);
    ahead.ops.remove(0);
    bet.receive(&ahead).unwrap(); // leaves one op waiting

    let back = Replica::load(&bet.save()).unwrap();
    assert_eq!(back.have(), bet.have());
    assert_eq!(back.state(), bet.state());
    assert_eq!(back.pending_count(), 1);
    assert_eq!(back.status(), bet.status());
    assert!(Replica::load(b"junk").is_none());

    let card = Card::from_text(&bob.card().to_text()).unwrap();
    assert_eq!(card, bob.card());
    assert!(Card::from_text("tdcard:1:AAAA").is_none());
    let mut e = Rng::seeded(4);
    let joining = Joining::new("Bob", "tablet", &mut e);
    assert_eq!(Invite::from_text(&joining.invite().to_text()).as_ref(), Some(joining.invite()));
    assert!(Invite::from_text(&bob.card().to_text()).is_none());
    assert_eq!(Joining::load(&joining.save()).unwrap().invite(), joining.invite());
}
