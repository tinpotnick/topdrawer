//! Folding ops away, backups, restoring, and keeping a backup for someone
//! else (SPEC.md §5.6, §8).

mod common;
use common::{join, Rng};
use topdrawer_core::vault::{self, Key, Stretch, VaultError};
use topdrawer_core::*;

const QUICK: Stretch = Stretch { memory_kib: 64, passes: 1, lanes: 1 };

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

fn world() -> World {
    let mut e = Rng::seeded(31);
    let mut bob = Replica::found("Bob", "phone", 1, &mut e);
    bob.set_field(iid(1), "title", text("Car insurance"), 2);
    bob.set_field(iid(1), "password", Value::Secret("hunter2-hunter2".into()), 2);
    bob.set_field(iid(1), "password", Value::Secret("second-password".into()), 3);
    let bet = join(&mut bob, "Bobbette", "phone", 4, &mut e);
    let mut w = World { e, bob, bet };
    w.sync(5);
    w
}

impl World {
    fn sync(&mut self, now: u64) {
        for _ in 0..2 {
            self.bet.open(&self.bob.seal(None, now, &mut self.e)).unwrap();
            self.bob.open(&self.bet.seal(None, now, &mut self.e)).unwrap();
        }
    }
}

#[test]
fn acknowledged_ops_are_folded_away_and_nothing_changes() {
    let mut w = world();
    let before = w.bob.state().clone();
    let held = w.bob.log_len();
    assert!(held >= 5);
    w.bob.set_field(iid(2), "note", text("not yet acknowledged"), 10);

    assert_eq!(w.bob.compact(), held);
    assert_eq!(w.bob.log_len(), 1, "an op she has not acknowledged is kept to send");
    assert_eq!(w.bob.compact(), 0);
    assert_eq!(w.bob.have().get(w.bob.id()), held as u64 + 1 - w.bob.have().get(w.bet.id()));
    assert_eq!(w.bob.state().item(iid(1)), before.item(iid(1)), "history included");
    assert_eq!(w.bob.state().item(iid(1)).unwrap().field("password").unwrap().history().count(), 2);

    // Sync carries on exactly as before, and survives a restart.
    let mut bob = Replica::load(&w.bob.save()).unwrap();
    assert_eq!(bob.state(), w.bob.state());
    let file = bob.seal(None, 11, &mut w.e);
    let receipt = w.bet.open(&file).unwrap();
    assert_eq!((receipt.applied_total(), receipt.snapshot), (1, false));
    // An old copy of something folded away is recognised as already held.
    assert_eq!(w.bet.state(), bob.state());
    w.bet.compact();
    w.bet.set_field(iid(2), "note", text("her reply"), 12);
    bob.open(&w.bet.seal(None, 13, &mut w.e)).unwrap();
    assert_eq!(bob.state(), w.bet.state());
}

#[test]
fn a_newcomer_after_folding_still_checks_who_the_members_are() {
    let mut w = world();
    w.bob.compact();
    w.bet.compact();
    assert_eq!(w.bet.log_len(), 0);

    // She admits a tablet. Its welcome is a snapshot, yet it knows the
    // founder and his keys, and can verify what he sends.
    let mut tab = join(&mut w.bet, "Bobbette", "tablet", 20, &mut w.e);
    assert_eq!(tab.label(w.bob.id()), Some(("Bob", "phone")));
    assert_eq!(tab.state().item(iid(1)), w.bet.state().item(iid(1)));
    assert_eq!(tab.state().replicas[&w.bob.id()].sign_key, w.bob.card().sign_key);
    w.bob.open(&w.bet.seal(None, 21, &mut w.e)).unwrap();
    w.bob.set_field(iid(3), "note", text("for the tablet"), 22);
    tab.open(&w.bob.seal(None, 23, &mut w.e)).unwrap();
    assert_eq!(tab.state().item(iid(3)).unwrap().value("note"), Some(&text("for the tablet")));
    // The tablet has announced its second signing key; once Bob has the
    // tablet's first file the two hold the same.
    w.bob.open(&tab.seal(None, 24, &mut w.e)).unwrap();
    assert_eq!(tab.state(), w.bob.state());
}

/// Found by the randomised tests: a snapshot carries the content of
/// everyone its sender accepts. A device that knows better must not keep
/// what came from someone who was let in by a device already removed.
#[test]
fn a_snapshot_does_not_bring_in_what_an_unadmitted_device_wrote() {
    let mut w = world();
    let mut cat = join(&mut w.bob, "Cat", "phone", 6, &mut w.e);
    for _ in 0..2 {
        for r in [&mut w.bet, &mut cat] {
            r.open(&w.bob.seal(None, 7, &mut w.e)).unwrap();
            w.bob.open(&r.seal(None, 7, &mut w.e)).unwrap();
        }
    }

    // Bob removes Cat, and then lets a tablet in: it knows of the removal.
    // Bobbette and Cat have not heard.
    w.bob.remove(cat.id(), 8).unwrap();
    let mut tab = join(&mut w.bob, "Bob", "tablet", 9, &mut w.e);

    // Cat, none the wiser, lets Dan in, and Dan writes something.
    let mut dan = join(&mut cat, "Dan", "phone", 10, &mut w.e);
    dan.set_field(iid(7), "title", text("Slipped in"), 11);
    w.bet.open(&cat.seal(None, 12, &mut w.e)).unwrap();
    w.bet.open(&dan.seal(None, 12, &mut w.e)).unwrap();
    w.bet.set_field(iid(5), "title", text("Boiler service"), 13);
    assert_eq!(w.bet.state().item(iid(7)).unwrap().value("title"), Some(&text("Slipped in")));

    // What Bobbette sends carries a snapshot: her data as she holds it,
    // Dan's change included.
    let mut bundle = w.bet.bundle(None, 14);
    bundle.snapshot = Some(Snapshot { base: Default::default(), content: w.bet.state().clone(), certs: Vec::new() });
    let receipt = tab.receive(&bundle).unwrap();
    assert!(receipt.snapshot);
    assert_eq!(tab.state().item(iid(5)).unwrap().value("title"), Some(&text("Boiler service")));
    assert!(tab.state().item(iid(7)).is_none(), "what Dan wrote came along in the snapshot and was kept");
    assert_eq!(tab.label(dan.id()), None);

    // And it ends up holding what Bob holds, who never took Dan's change.
    w.bob.receive(&w.bet.bundle(None, 15)).unwrap();
    tab.open(&w.bob.seal(None, 16, &mut w.e)).unwrap();
    w.bob.open(&tab.seal(None, 17, &mut w.e)).unwrap();
    assert!(w.bob.state().item(iid(7)).is_none());
    assert_eq!(tab.state().items().count(), w.bob.state().items().count());
}

#[test]
fn a_device_too_far_behind_is_sent_a_snapshot() {
    let mut w = world();
    // Bob admits a tablet. Bobbette has not heard, and writes something.
    let mut tab = join(&mut w.bob, "Bob", "tablet", 10, &mut w.e);
    w.bet.set_field(iid(5), "title", text("Boiler service"), 11);
    w.bob.open(&w.bet.seal(None, 12, &mut w.e)).unwrap();

    // She happens to open a bundle Bob aimed at the tablet. It tells her he
    // has her change, but not that the tablet exists, so she folds it away.
    let aimed = std::collections::BTreeSet::from([tab.id()]);
    w.bet.open(&w.bob.seal(Some(&aimed), 13, &mut w.e)).unwrap();
    assert!(!w.bet.peers().contains(&tab.id()));
    assert!(w.bet.compact() > 0);
    assert_eq!(w.bet.log_len(), 0);

    // When she does hear of the tablet, she can no longer send it that
    // change as an op, so her bundle carries a snapshot instead.
    w.bet.open(&w.bob.seal(None, 14, &mut w.e)).unwrap();
    assert!(tab.state().item(iid(5)).is_none());
    let receipt = tab.open(&w.bet.seal(None, 15, &mut w.e)).unwrap();
    assert!(receipt.snapshot);
    assert_eq!(tab.state().item(iid(5)).unwrap().value("title"), Some(&text("Boiler service")));
    assert_eq!(tab.have().get(w.bet.id()), w.bet.have().get(w.bet.id()));

    // Once the tablet has acknowledged, bundles go back to carrying ops.
    w.bet.open(&tab.seal(None, 16, &mut w.e)).unwrap();
    w.bet.set_field(iid(5), "renewal", Value::Date("2027-01-01".into()), 17);
    let receipt = tab.open(&w.bet.seal(None, 18, &mut w.e)).unwrap();
    assert_eq!((receipt.snapshot, receipt.applied_total()), (false, 1));
    w.bob.open(&w.bet.seal(None, 19, &mut w.e)).unwrap();
    tab.open(&w.bob.seal(None, 20, &mut w.e)).unwrap();
    assert_eq!(tab.state(), w.bet.state());
}

#[test]
fn a_snapshot_cannot_say_who_the_members_are() {
    let mut w = world();
    // Bobbette, misbehaving, sends a snapshot whose data claims a stranger
    // founded the space and adds an item in passing.
    let mut mallory = Replica::found("Mallory", "pc", 1, &mut w.e);
    mallory.set_field(iid(8), "note", text("slipped in"), 2);
    let mut bundle = w.bet.bundle(None, 10);
    bundle.snapshot = Some(Snapshot {
        base: Default::default(),
        content: mallory.state().clone(),
        certs: Vec::new(),
    });
    w.bob.receive(&bundle).unwrap();
    // The item is taken on her word, as any edit of hers would be…
    assert!(w.bob.state().item(iid(8)).is_some());
    // …but nobody has become a member by it.
    assert!(!w.bob.state().replicas.contains_key(&mallory.id()));
    assert_eq!(w.bob.peers().len(), 1);
    assert_eq!(
        w.bob.open(&mallory.seal(None, 11, &mut w.e)),
        Err(ReceiveError::WrongSpace)
    );

    // Membership ops in a snapshot must carry their author's signature:
    // here, an admission in Bob's name with the signature spoiled.
    let mut tab = join(&mut w.bob, "Bob", "tablet", 11, &mut w.e);
    w.bet.open(&w.bob.seal(None, 11, &mut w.e)).unwrap();
    let eve = Joining::new("Eve", "laptop", &mut w.e);
    let admission = {
        let mut other = w.bob.clone();
        let before = other.bundle(Some(&Default::default()), 0).ops;
        other.admit(eve.invite(), None, 12, &mut w.e).unwrap();
        let after = other.bundle(Some(&Default::default()), 0).ops;
        let mut op = after.into_iter().find(|o| !before.contains(o)).unwrap();
        op.sig.0[3] ^= 1;
        op
    };
    let mut forged = w.bet.bundle(None, 13);
    let base = std::collections::BTreeMap::from([(w.bob.id(), Mark { seq: 1000, lamport: 1000 })]);
    forged.snapshot = Some(Snapshot { base, content: State::default(), certs: vec![admission] });
    let before = tab.save();
    assert!(matches!(tab.receive(&forged), Err(ReceiveError::BadSignature { .. })));
    assert_eq!(tab.save(), before, "a refused bundle changes nothing");
}

#[test]
fn backup_restores_into_a_new_space() {
    let mut w = world();
    let phrase = vault::new_phrase(5, &mut w.e);
    assert!(w.bob.backup("nowhere", 20, &mut w.e).is_none(), "no key set yet");
    assert_eq!(w.bob.changes_since_backup(), None);
    w.bob.set_backup_key(Key::from_passphrase(&phrase, QUICK, &mut w.e).unwrap());
    assert!(w.bob.backup_key().unwrap().matches(&phrase));

    let file = w.bob.backup("Google Drive", 20, &mut w.e).unwrap();
    assert!(!file.windows(7).any(|x| x == b"hunter2") && !file.windows(3).any(|x| x == b"Car"));
    let label = backup::info(&file).unwrap();
    assert_eq!((label.space, label.made), (w.bob.space(), 20));
    assert_eq!(w.bob.changes_since_backup(), Some(0));
    assert_eq!(w.bob.last_backup().unwrap().destination, "Google Drive");
    w.bob.set_field(iid(2), "note", text("after the backup"), 21);
    w.bob.set_field(iid(2), "more", text("x"), 21);
    assert_eq!(w.bob.changes_since_backup(), Some(2));
    // Where the backup went survives a restart, and so does its key.
    let back = Replica::load(&w.bob.save()).unwrap();
    assert_eq!(back.last_backup(), w.bob.last_backup());
    assert!(back.backup_key().unwrap().matches(&phrase));

    // Both phones are lost. A new one restores from the file and the phrase.
    assert_eq!(
        Replica::restore(&file, "wrong words entirely", "Bob", "new phone", 30, &mut w.e).err(),
        Some(VaultError::WrongKeyOrDamaged)
    );
    let mut new = Replica::restore(&file, &phrase.to_uppercase(), "Bob", "new phone", 30, &mut w.e).unwrap();
    assert_ne!(new.space(), w.bob.space(), "always a new space");
    assert_ne!(new.id(), w.bob.id());
    assert_eq!(new.peers().len(), 0);
    let item = new.state().item(iid(1)).unwrap();
    assert_eq!(item.value("password"), Some(&Value::Secret("second-password".into())));
    assert_eq!(item.field("password").unwrap().history().count(), 2, "history comes too");
    assert!(new.state().item(iid(2)).is_none(), "made after the backup");
    // The history still says who wrote it, though they are not members.
    let author = item.field("password").unwrap().winner().unwrap().stamp.replica;
    assert_eq!(new.label(author), Some(("Bob", "phone")));

    // New edits win over what was carried over, and a new partner gets it all.
    new.set_field(iid(1), "password", Value::Secret("third".into()), 31);
    assert_eq!(new.state().item(iid(1)).unwrap().value("password"), Some(&Value::Secret("third".into())));
    let mut partner = join(&mut new, "Bobbette", "new phone", 32, &mut w.e);
    assert_eq!(partner.state().item(iid(1)), new.state().item(iid(1)));
    assert_eq!(partner.label(author), Some(("Bob", "phone")));
    partner.set_field(iid(1), "title", text("Car insurance (renewed)"), 33);
    new.open(&partner.seal(None, 34, &mut w.e)).unwrap();
    assert_eq!(new.state(), partner.state());
    // The same phrase protects the new space's backups.
    let again = new.backup("USB stick", 35, &mut w.e).unwrap();
    assert!(Replica::restore(&again, &phrase, "Bob", "another", 36, &mut w.e).is_ok());
}

#[test]
fn a_backup_can_be_kept_by_the_other_members() {
    let mut w = world();
    // Bob's private space, on the same phone.
    let mut private = Replica::found("Bob", "phone", 1, &mut w.e);
    private.set_field(iid(7), "pin", Value::Secret("4321".into()), 2);
    let phrase = "correct horse battery staple also";
    private.set_backup_key(Key::from_passphrase(phrase, QUICK, &mut w.e).unwrap());
    let first = private.backup("Bobbette", 10, &mut w.e).unwrap();

    assert!(w.bob.keep(b"not a backup", "x", 11).is_none());
    w.bob.keep(&first, "Bob's private things", 11).unwrap();
    let kept = &w.bob.kept()[0];
    assert_eq!((kept.space, kept.by, kept.label.as_str()), (private.space(), w.bob.id(), "Bob's private things"));
    assert_eq!((kept.held_by.clone(), kept.not_yet.clone()), (vec![], vec![w.bet.id()]));

    // It travels with ordinary sync, and he can see she has it.
    w.sync(12);
    assert_eq!(w.bob.kept()[0].held_by, vec![w.bet.id()]);
    let hers = &w.bet.kept()[0];
    assert_eq!((hers.label.as_str(), hers.info.unwrap().made), ("Bob's private things", 10));

    // A newer backup replaces it; she keeps only the newest.
    private.set_field(iid(7), "pin", Value::Secret("9999".into()), 20);
    let second = private.backup("Bobbette", 21, &mut w.e).unwrap();
    w.bob.keep(&second, "Bob's private things", 22).unwrap();
    w.sync(23);
    assert_eq!(w.bet.kept().len(), 1);
    assert_eq!(w.bet.kept()[0].info.unwrap().made, 21);
    w.bet.compact();
    assert!(!w.bet.save().windows(first.len()).any(|x| x == first.as_slice()), "the old one is gone");

    // Bob loses his phone. She hands the file back; only his phrase opens it.
    let returned = w.bet.kept_file(private.space(), w.bob.id()).unwrap().to_vec();
    assert_eq!(returned, second);
    assert!(Replica::restore(&returned, "bobbette guessing words at random", "B", "p", 30, &mut w.e).is_err());
    let restored = Replica::restore(&returned, phrase, "Bob", "new phone", 30, &mut w.e).unwrap();
    assert_eq!(restored.state().item(iid(7)).unwrap().value("pin"), Some(&Value::Secret("9999".into())));

    // A backup of the shared space does not swallow the backups it holds.
    w.bet.set_backup_key(Key::from_passphrase("her own phrase", QUICK, &mut w.e).unwrap());
    let shared = w.bet.backup("drive", 31, &mut w.e).unwrap();
    let from_shared = Replica::restore(&shared, "her own phrase", "Bobbette", "p", 32, &mut w.e).unwrap();
    assert!(from_shared.kept().is_empty());

    // And it can be taken back.
    w.bob.withdraw(private.space(), 40);
    w.sync(41);
    assert!(w.bet.kept().is_empty() && w.bob.kept().is_empty());
    let without = w.bet.backup("drive", 42, &mut w.e).unwrap();
    assert!(shared.len().abs_diff(without.len()) < second.len() / 2, "the held backup was never inside hers");
}
