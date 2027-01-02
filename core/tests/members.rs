//! Who is in the space: pairing, people and their devices, removal, and
//! replacing box keys (SPEC.md §4.2, §7.4, §7.5).

mod common;
use common::{join, Rng};
use topdrawer_core::wire::{self, Kind};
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
    tab: Replica,
}

/// Bob's phone founds; Bobbette's phone and Bob's tablet join through it.
/// Everyone has heard from everyone.
fn world() -> World {
    let mut e = Rng::seeded(21);
    let mut bob = Replica::found("Bob", "phone", 1, &mut e);
    let bet = join(&mut bob, "Bobbette", "phone", 2, &mut e);
    let tab = join(&mut bob, "Bob", "tablet", 3, &mut e);
    let mut w = World { e, bob, bet, tab };
    w.settle(4);
    w
}

impl World {
    /// Everyone sends to everyone, twice round.
    fn settle(&mut self, now: u64) {
        for _ in 0..2 {
            let b = self.bob.seal(None, now, &mut self.e);
            let _ = self.bet.open(&b);
            let _ = self.tab.open(&b);
            let b = self.bet.seal(None, now, &mut self.e);
            let _ = self.bob.open(&b);
            let _ = self.tab.open(&b);
            let b = self.tab.seal(None, now, &mut self.e);
            let _ = self.bob.open(&b);
            let _ = self.bet.open(&b);
        }
    }
}

#[test]
fn welcome_opens_only_for_the_invited_device_and_the_scanned_member() {
    let mut e = Rng::seeded(1);
    let mut bob = Replica::found("Bob", "phone", 1, &mut e);
    bob.set_field(iid(1), "password", Value::Secret("hunter2-hunter2".into()), 2);
    let bet = Joining::new("Bobbette", "phone", &mut e);
    let welcome = bob.admit(bet.invite(), None, 3, &mut e).unwrap();
    assert_eq!(wire::kind(&welcome), Some(Kind::Welcome));
    assert!(!welcome.windows(7).any(|w| w == b"hunter2"));

    // Someone else who gets hold of the file.
    let eve = Joining::new("Eve", "laptop", &mut e);
    assert_eq!(eve.accept(&bob.card(), &welcome).err(), Some(ReceiveError::NotThisWelcome));
    let mut readdressed = welcome.clone();
    readdressed[29..45].copy_from_slice(&eve.invite().replica.0);
    assert_eq!(eve.accept(&bob.card(), &readdressed).err(), Some(ReceiveError::Forged));

    // A welcome from someone other than the member whose code was scanned.
    let mut mallory = Replica::found("Mallory", "pc", 1, &mut e);
    let fake = mallory.admit(bet.invite(), None, 3, &mut e).unwrap();
    assert_eq!(bet.accept(&bob.card(), &fake).err(), Some(ReceiveError::WrongSpace));
    let mut lying_card = bob.card();
    lying_card.sign_key = mallory.card().sign_key;
    assert_eq!(bet.accept(&lying_card, &welcome).err(), Some(ReceiveError::Forged));

    // Any damage at all.
    for i in 0..welcome.len() {
        let mut bad = welcome.clone();
        bad[i] ^= 0x01;
        assert!(bet.accept(&bob.card(), &bad).is_err(), "byte {i} altered but accepted");
    }

    let mut joined = bet.accept(&bob.card(), &welcome).unwrap();
    assert!(joined.is_member());
    // It holds all he holds, and one thing of its own: the announcement
    // of its second signing key, which he gets with its first file.
    assert_eq!(joined.state().items().collect::<Vec<_>>(), bob.state().items().collect::<Vec<_>>());
    assert_eq!(joined.have().get(bob.id()), bob.have().get(bob.id()));
    assert_eq!(joined.have().get(joined.id()), 1);
    assert!(joined.signs_both());
    let mut bob_later = bob.clone();
    bob_later.open(&joined.clone().seal(None, 4, &mut e)).unwrap();
    assert_eq!(joined.state(), bob_later.state());
    // A welcome is not a bundle, and a bundle is not a welcome.
    assert_eq!(joined.open(&welcome), Err(ReceiveError::NotABundle));
    let bundle = bob.seal(None, 4, &mut e);
    assert_eq!(bet.accept(&bob.card(), &bundle).err(), Some(ReceiveError::NotABundle));
    joined.open(&bundle).unwrap();
}

#[test]
fn a_person_can_have_several_devices_and_be_renamed() {
    let mut e = Rng::seeded(2);
    let mut phone = Replica::found("Bob", "phone", 1, &mut e);
    let mut bet = join(&mut phone, "Bobbette", "phone", 2, &mut e);
    let bob = phone.person(phone.id()).unwrap();

    // Bob adds his own tablet: same person, whatever name the tablet typed.
    let joining = Joining::new("Robert", "tablet", &mut e);
    let welcome = phone.admit(joining.invite(), Some(bob), 3, &mut e).unwrap();
    let tablet = joining.accept(&phone.card(), &welcome).unwrap();
    assert_eq!(tablet.person(tablet.id()), Some(bob));
    assert_eq!(tablet.label(tablet.id()), Some(("Bob", "tablet")));
    assert_ne!(phone.person(bet.id()), Some(bob));
    assert_eq!(phone.state().people.len(), 2);

    bet.open(&phone.seal(None, 4, &mut e)).unwrap();
    bet.rename_person(bob, "Robert", 5);
    phone.open(&bet.seal(None, 6, &mut e)).unwrap();
    assert_eq!(phone.label(phone.id()), Some(("Robert", "phone")));
    assert_eq!(phone.label(tablet.id()), Some(("Robert", "tablet")));
    assert_eq!(phone.card().person, "Robert");
}

#[test]
fn a_removed_device_is_shut_out() {
    let mut w = world();
    w.tab.set_field(iid(1), "note", text("written before removal"), 10);
    w.settle(11);
    let generation = |file: &[u8]| wire::inspect(file).unwrap().generation;
    let before = generation(&w.bet.seal(None, 12, &mut w.e));

    // The tablet is lost. Bob removes it from his phone.
    assert_eq!(w.bob.remove(w.bob.id(), 20), Err(ReceiveError::CannotRemoveSelf));
    w.bob.remove(w.tab.id(), 20).unwrap();
    assert_eq!(w.bob.peers().len(), 1);
    assert!(w.bob.state().replicas[&w.tab.id()].removed.is_some());
    assert_eq!(w.bob.label(w.tab.id()), Some(("Bob", "tablet")), "history can still name it");
    w.bob.set_field(iid(2), "password", Value::Secret("changed after the loss".into()), 21);

    // His next bundle is on a new chain, with no key for the tablet.
    let file = w.bob.seal(None, 22, &mut w.e);
    assert_eq!(wire::inspect(&file).unwrap().keys_for, vec![w.bet.id()]);
    assert_eq!(w.tab.open(&file), Err(ReceiveError::NoKey(w.bob.id())));

    // Bobbette learns of it from that bundle, and changes her chain too.
    let receipt = w.bet.open(&file).unwrap();
    assert_eq!(receipt.removed, vec![w.tab.id()]);
    let hers = w.bet.seal(None, 23, &mut w.e);
    assert_eq!(generation(&hers), before + 1);
    assert_eq!(wire::inspect(&hers).unwrap().keys_for, vec![w.bob.id()]);
    assert_eq!(w.tab.open(&hers), Err(ReceiveError::NoKey(w.bet.id())));
    w.bob.open(&hers).unwrap();

    // Nothing more is accepted from the tablet, and it cannot come back.
    w.tab.set_field(iid(1), "note", text("written after removal"), 24);
    let late = w.tab.seal(None, 25, &mut w.e);
    assert_eq!(w.bob.open(&late), Err(ReceiveError::Removed(w.tab.id())));
    assert_eq!(w.bet.open(&late), Err(ReceiveError::Removed(w.tab.id())));
    assert_eq!(w.bet.remove(w.tab.id(), 26), Ok(()), "removing twice is harmless");
    assert_eq!(w.bet.state(), w.bob.state());

    // What it wrote while a member is still there, and so is what it holds.
    assert_eq!(w.bob.state().item(iid(1)).unwrap().value("note"), Some(&text("written before removal")));
    assert!(w.tab.state().item(iid(2)).is_none());
    assert!(w.tab.state().item(iid(1)).is_some());

    // Removal survives a restart.
    let mut back = Replica::load(&w.bet.save()).unwrap();
    assert_eq!(back.open(&late), Err(ReceiveError::Removed(w.tab.id())));
}

#[test]
fn a_removed_devices_last_edits_count_only_if_they_arrive_first() {
    let mut w = world();
    w.bob.remove(w.tab.id(), 20).unwrap();
    // The tablet, unaware, makes an edit and sends it to Bobbette, who has
    // not heard about the removal yet.
    w.tab.set_field(iid(1), "note", text("last words"), 21);
    let last = w.tab.seal(None, 22, &mut w.e);
    assert_eq!(w.bob.open(&last), Err(ReceiveError::Removed(w.tab.id())));
    w.bet.open(&last).unwrap();

    // She then hears of the removal, and passes the edit on to Bob.
    w.bet.open(&w.bob.seal(None, 23, &mut w.e)).unwrap();
    w.bob.open(&w.bet.seal(None, 24, &mut w.e)).unwrap();
    assert_eq!(w.bob.state().item(iid(1)).unwrap().value("note"), Some(&text("last words")));
    assert_eq!(w.bob.state(), w.bet.state());
    assert_eq!(w.bob.have(), w.bet.have());
}

#[test]
fn a_removed_device_cannot_let_anyone_in() {
    let mut w = world();
    w.bob.remove(w.tab.id(), 20).unwrap();

    // Whoever holds the tablet keeps it busy, then admits a device of their
    // own, and both talk to Bobbette before she hears of the removal.
    for i in 0..5 {
        w.tab.set_field(iid(1), "n", Value::Int(i), 21);
    }
    let mut eve = join(&mut w.tab, "Eve", "laptop", 22, &mut w.e);
    eve.set_field(iid(9), "note", text("planted"), 23);
    w.bet.open(&w.tab.seal(None, 24, &mut w.e)).unwrap();
    w.bet.open(&eve.seal(None, 24, &mut w.e)).unwrap();
    assert!(w.bet.peers().contains(&eve.id()));
    assert!(w.bet.state().item(iid(9)).is_some());

    // Once she does, the admission no longer counts and Eve's changes go.
    let receipt = w.bet.open(&w.bob.seal(None, 25, &mut w.e)).unwrap();
    assert_eq!(receipt.removed, vec![w.tab.id()]);
    assert!(!w.bet.peers().contains(&eve.id()));
    assert!(w.bet.state().item(iid(9)).is_none());
    assert_eq!(w.bet.have().get(eve.id()), 0);
    let hers = w.bet.seal(None, 26, &mut w.e);
    assert_eq!(wire::inspect(&hers).unwrap().keys_for, vec![w.bob.id()]);
    assert_eq!(eve.open(&hers), Err(ReceiveError::NoKey(w.bet.id())));
    assert_eq!(w.bet.open(&eve.seal(None, 27, &mut w.e)), Err(ReceiveError::UnknownSender(eve.id())));

    // Bob never accepts Eve at all, and the two phones agree.
    w.bob.open(&hers).unwrap();
    assert!(!w.bob.peers().contains(&eve.id()));
    assert_eq!(w.bob.state(), w.bet.state());
    assert_eq!(w.bob.have(), w.bet.have());
    // The tablet's own edits did arrive first, so they stay.
    assert_eq!(w.bob.state().item(iid(1)).unwrap().value("n"), Some(&Value::Int(4)));
    let back = Replica::load(&w.bet.save()).unwrap();
    assert_eq!(back.state(), w.bet.state());
}

#[test]
fn two_devices_removing_each_other_ends_one_way_for_everyone() {
    // Bob's phone and Bobbette's phone each remove the other, unseen. The
    // tablet hears one side first, then the other.
    for bob_first in [true, false] {
        let mut w = world();
        w.bob.remove(w.bet.id(), 20).unwrap();
        w.bet.remove(w.bob.id(), 20).unwrap();
        let from_bob = w.bob.seal(None, 21, &mut w.e);
        let from_bet = w.bet.seal(None, 21, &mut w.e);
        let gone = |r: &Replica, id: ReplicaId| r.state().replicas[&id].removed.is_some();

        if bob_first {
            w.tab.open(&from_bob).unwrap();
            assert_eq!(w.tab.open(&from_bet), Err(ReceiveError::Removed(w.bet.id())));
        } else {
            w.tab.open(&from_bet).unwrap();
            assert!(gone(&w.tab, w.bob.id()), "it has heard only her side");
            w.tab.open(&from_bob).unwrap();
        }
        // Bob's phone has been in the space longest, so its removal stands.
        assert!(gone(&w.tab, w.bet.id()) && !gone(&w.tab, w.bob.id()), "bob first: {bob_first}");
        w.bob.open(&w.tab.seal(None, 22, &mut w.e)).unwrap();
        w.tab.open(&w.bob.seal(None, 23, &mut w.e)).unwrap();
        assert_eq!(w.tab.state(), w.bob.state());
        assert_eq!(w.tab.open(&w.bet.seal(None, 24, &mut w.e)), Err(ReceiveError::Removed(w.bet.id())));
        // Bob's phone is unmoved by her side of it.
        assert_eq!(w.bob.open(&from_bet), Err(ReceiveError::Removed(w.bet.id())));
        assert!(w.bob.is_member());
    }
}

#[test]
fn a_newer_device_cannot_undo_its_removal_by_hitting_back() {
    let mut w = world();
    // Bobbette removes the tablet, which joined after her. Whoever holds
    // the tablet removes her in return and tells Bob first.
    w.bet.remove(w.tab.id(), 20).unwrap();
    w.tab.remove(w.bet.id(), 21).unwrap();
    let spite = w.tab.seal(None, 22, &mut w.e);
    w.bob.open(&spite).unwrap();
    assert!(w.bob.state().replicas[&w.bet.id()].removed.is_some(), "knowing no better, Bob believes it");

    // Then he hears from her, and the tablet's removal falls away.
    w.bob.open(&w.bet.seal(None, 23, &mut w.e)).unwrap();
    assert_eq!(w.bob.peers().into_iter().collect::<Vec<_>>(), vec![w.bet.id()]);
    w.bet.open(&w.bob.seal(None, 24, &mut w.e)).unwrap();
    assert_eq!(w.bet.open(&spite), Err(ReceiveError::Removed(w.tab.id())));
    assert_eq!(w.bob.state(), w.bet.state());
    assert!(w.bet.is_member() && w.bob.is_member());
    assert_eq!(w.bob.open(&w.tab.seal(None, 25, &mut w.e)), Err(ReceiveError::Removed(w.tab.id())));
}

#[test]
fn box_keys_are_replaced_without_losing_a_key_in_flight() {
    let mut w = world();
    let old = w.bet.state().replicas[&w.bet.id()].box_key;

    // Bob starts a new chain and seals its key to the box key he knows,
    // while she replaces that box key without having seen his bundle.
    w.bob.rekey(10, &mut w.e);
    w.bob.set_field(iid(1), "a", text("1"), 10);
    let crossed = w.bob.seal(None, 11, &mut w.e);
    w.bet.rotate_box_key(11, &mut w.e);
    let new = w.bet.state().replicas[&w.bet.id()].box_key;
    assert_ne!(new, old);
    assert_eq!(w.bet.old_box_keys(), 1);
    w.bet.open(&crossed).unwrap();
    assert_eq!(w.bet.state().item(iid(1)).unwrap().value("a"), Some(&text("1")));

    // Once everyone has acknowledged the change, the old key is destroyed.
    w.settle(12);
    assert_eq!(w.bet.old_box_keys(), 0);
    assert_eq!(w.bob.state().replicas[&w.bet.id()].box_key, new);
    assert!(Replica::load(&w.bet.save()).unwrap().open(&crossed).is_err());

    // And keys now reach her under the new one.
    w.tab.rekey(13, &mut w.e);
    w.tab.set_field(iid(1), "b", text("2"), 13);
    let file = w.tab.seal(None, 14, &mut w.e);
    w.bet.open(&file).unwrap();
    assert_eq!(w.bet.state().item(iid(1)).unwrap().value("b"), Some(&text("2")));
}
