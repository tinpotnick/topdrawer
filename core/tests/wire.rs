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
    assert_eq!(
        tablet.state().items().collect::<Vec<_>>(),
        w.bob.state().items().collect::<Vec<_>>(),
        "the welcome carried everything"
    );
    assert_eq!(tablet.peers(), std::collections::BTreeSet::from([w.bob.id(), w.bet.id()]));

    // The welcome also passed on where her key chain had got to, so the
    // tablet can open a bundle she made without knowing it existed.
    w.bet.set_field(iid(8), "note", text("still unaware"), 21);
    let blind = w.bet.seal(None, 21, &mut w.e);
    assert!(!wire::inspect(&blind).unwrap().keys_for.contains(&tablet.id()));
    tablet.open(&blind).unwrap();
    assert_eq!(tablet.state().item(iid(8)).unwrap().value("note"), Some(&text("still unaware")));

    // The welcome told the tablet about her, so its first bundle has a key
    // for her. It also carries the op that let the tablet in, signed by a
    // member she knows, so she can open it without waiting to be told by
    // someone else: that is what lets a device take over from one that is
    // gone (SPEC.md §7.8).
    tablet.set_field(iid(7), "note", text("from the tablet"), 22);
    let early = tablet.seal(None, 22, &mut w.e);
    assert_eq!(wire::inspect(&early).unwrap().keys_for.len(), 2);
    w.bet.open(&early).unwrap();
    assert!(w.bet.peers().contains(&tablet.id()));
    assert_eq!(w.bet.state().item(iid(7)).unwrap().value("note"), Some(&text("from the tablet")));
}

#[test]
fn a_stranger_is_not_heard_out_by_claiming_to_have_been_let_in() {
    let mut w = world();
    // A device nobody admitted, with its own key, makes a file addressed to
    // the space and to her. She has no reason to believe any of it.
    let mut e = Rng::seeded(77);
    let mut eve = Replica::found("Eve", "laptop", 1, &mut e);
    eve.set_field(iid(1), "note", text("evil"), 10);
    let before = w.bet.state().clone();
    let mut theirs = eve.bundle(None, 12);
    theirs.space = w.bet.space();
    assert_eq!(w.bet.receive(&theirs), Err(ReceiveError::UnknownSender(eve.id())));
    assert_eq!(w.bet.state(), &before);

    // A device let in by Bob, whose file has been altered on the way.
    let mut tablet = join(&mut w.bob, "Bob", "tablet", 20, &mut w.e);
    tablet.set_field(iid(7), "note", text("from the tablet"), 22);
    let mut file = tablet.seal(None, 22, &mut w.e);
    let last = file.len() - 1;
    file[last] ^= 1;
    assert_eq!(w.bet.open(&file), Err(ReceiveError::UnknownSender(tablet.id())));
    assert_eq!(w.bet.state(), &before);
    assert!(!w.bet.peers().contains(&tablet.id()));
}

#[test]
fn a_move_file_opens_only_for_the_device_that_showed_the_code() {
    let mut w = world();
    let new = Joining::new("Bob", "New phone", &mut w.e);
    let other = Joining::new("Eve", "Phone", &mut w.e);
    let file = wire::seal_move(new.invite(), b"everything", &mut w.e);
    assert_eq!(wire::kind(&file), Some(wire::Kind::Move));
    assert!(!contains(&file, b"everything"));
    assert_eq!(new.open_move(&file).unwrap(), b"everything");
    assert!(other.open_move(&file).is_err());
    // The check the old device shows changes with any byte of the file.
    let mut altered = file.clone();
    let last = altered.len() - 1;
    altered[last] ^= 1;
    assert_ne!(wire::move_check(&file), wire::move_check(&altered));
    assert!(new.open_move(&altered).is_err());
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

/// Attached files kept in memory, as a caller would keep them on disk.
#[derive(Default)]
struct Shelf(std::collections::BTreeMap<BlobId, Vec<u8>>);

impl Blobs for Shelf {
    fn has(&self, id: &BlobId) -> bool {
        self.0.contains_key(id)
    }
    fn get(&self, id: &BlobId) -> Option<Vec<u8>> {
        self.0.get(id).cloned()
    }
    fn put(&mut self, id: BlobId, bytes: &[u8]) {
        self.0.insert(id, bytes.to_vec());
    }
}

fn keep(shelf: &mut Shelf, bytes: &[u8]) -> BlobId {
    let id = BlobId(crypto::sha256(&[bytes]));
    shelf.put(id, bytes);
    id
}

#[test]
fn an_attached_file_goes_once_with_its_op_and_again_when_asked_for() {
    let mut w = world();
    let (mut bobs, mut hers, mut tablets) = (Shelf::default(), Shelf::default(), Shelf::default());
    let scan = vec![7u8; 50_000];
    let id = keep(&mut bobs, &scan);
    w.bob.set_field(iid(1), "title", text("Passport"), 30);
    w.bob.attach(iid(1), id, "passport.jpg", scan.len() as u64, "image/jpeg", 30);

    // It rides in the next file, and is hidden like everything else.
    let first = w.bob.seal_with(None, 31, &mut w.e, &bobs);
    assert!(first.len() < 5_000, "fifty thousand equal bytes compress, and are encrypted");
    let receipt = w.bet.open_with(&first, &mut hers).unwrap();
    assert_eq!(receipt.files, 1);
    assert_eq!(hers.get(&id), Some(scan.clone()));
    let attached: Vec<_> = w.bet.state().item(iid(1)).unwrap().files().collect();
    assert_eq!(attached.len(), 1);
    assert_eq!((attached[0].0, attached[0].1.name.as_str(), attached[0].1.size), (id, "passport.jpg", 50_000));

    // Not sent a second time unasked, though the op is until she replies.
    let second = w.bob.seal_with(None, 32, &mut w.e, &bobs);
    let mut nowhere = Shelf::default();
    let mut copy = w.bet.clone();
    assert_eq!(copy.open_with(&second, &mut nowhere).unwrap().files, 0);

    // A device that joins later has the item but not the file. Its first
    // file says so, and the next one it is sent brings it.
    let mut tablet = join(&mut w.bob, "Bob", "tablet", 33, &mut w.e);
    assert_eq!(tablet.state().live_blobs().len(), 1);
    let asking = tablet.seal_with(None, 34, &mut w.e, &tablets);
    assert_eq!(w.bob.open_with(&asking, &mut bobs).unwrap().files, 0);
    let answer = w.bob.seal_with(None, 35, &mut w.e, &bobs);
    assert_eq!(tablet.open_with(&answer, &mut tablets).unwrap().files, 1);
    assert_eq!(tablets.get(&id), Some(scan));
    // Asked for once is sent once.
    let after = w.bob.seal_with(None, 36, &mut w.e, &bobs);
    assert_eq!(tablet.open_with(&after, &mut Shelf::default()).unwrap().files, 0);
}

#[test]
fn a_file_taken_off_stays_if_someone_attached_it_again_unseen() {
    let mut w = world();
    let (mut bobs, mut hers) = (Shelf::default(), Shelf::default());
    let id = keep(&mut bobs, b"the policy");
    w.bob.set_field(iid(1), "title", text("Car"), 30);
    w.bob.attach(iid(1), id, "policy.pdf", 10, "application/pdf", 30);
    let f = w.bob.seal_with(None, 31, &mut w.e, &bobs);
    w.bet.open_with(&f, &mut hers).unwrap();

    // He takes it off; she, not having heard, attaches the same file again.
    w.bob.detach(iid(1), id, 40);
    assert_eq!(w.bob.state().item(iid(1)).unwrap().files().count(), 0);
    assert!(w.bob.state().live_blobs().is_empty());
    w.bet.attach(iid(1), id, "policy (signed).pdf", 10, "application/pdf", 41);
    let (a, b) = (w.bob.seal_with(None, 42, &mut w.e, &bobs), w.bet.seal_with(None, 42, &mut w.e, &hers));
    w.bet.open_with(&a, &mut hers).unwrap();
    w.bob.open_with(&b, &mut bobs).unwrap();
    assert_eq!(w.bob.state(), w.bet.state());
    let kept: Vec<_> = w.bob.state().item(iid(1)).unwrap().files().map(|(_, a)| a.name.clone()).collect();
    assert_eq!(kept, ["policy (signed).pdf"]);

    // Taken off by someone who has seen every attaching, it is gone for both.
    w.bet.detach(iid(1), id, 50);
    let c = w.bet.seal_with(None, 51, &mut w.e, &hers);
    w.bob.open_with(&c, &mut bobs).unwrap();
    assert_eq!(w.bob.state().item(iid(1)).unwrap().files().count(), 0);
    assert_eq!(w.bob.state(), w.bet.state());
}

#[test]
fn bytes_that_are_not_what_the_hash_says_are_not_kept() {
    let mut w = world();
    let (mut bobs, mut hers) = (Shelf::default(), Shelf::default());
    let id = BlobId(crypto::sha256(&[b"the real file"]));
    // His shelf holds something else under that name.
    bobs.put(id, b"something else");
    w.bob.set_field(iid(1), "title", text("Car"), 30);
    w.bob.attach(iid(1), id, "policy.pdf", 13, "application/pdf", 30);
    let f = w.bob.seal_with(None, 31, &mut w.e, &bobs);
    assert_eq!(w.bet.open_with(&f, &mut hers).unwrap().files, 0);
    assert!(hers.0.is_empty());
    // And a file nothing refers to is not kept either.
    let stray = keep(&mut bobs, b"nothing points here");
    let _ = stray;
    assert_eq!(w.bet.state().live_blobs().len(), 1);
}

#[test]
fn a_file_says_what_it_needs_and_a_newer_one_is_refused_whole() {
    let mut w = world();
    // Each has heard from the other, so each knows the other is up to date.
    assert!(w.bob.older_peers().is_empty() && w.bet.older_peers().is_empty());
    w.bob.set_field(iid(1), "title", text("Car"), 30);
    assert_eq!(w.bob.bundle(None, 31).needs, 1, "nothing here is beyond the first release");
    w.bob.attach(iid(1), BlobId([9; 32]), "policy.pdf", 10, "application/pdf", 32);
    let bundle = w.bob.bundle(None, 33);
    assert_eq!((bundle.speaks, bundle.needs), (LEVEL, 2));

    // Something from a later app than this one: refused, and said to be so.
    let before = w.bet.state().clone();
    let mut later = bundle.clone();
    later.needs = LEVEL + 1;
    assert_eq!(w.bet.receive(&later), Err(ReceiveError::Newer(LEVEL + 1)));
    assert_eq!(w.bet.state(), &before);
    // The same contents at a level this app speaks go in.
    w.bet.receive(&bundle).unwrap();

    // A device whose key has its ML-KEM half can only be running an app
    // that speaks level 3, whatever an old file from it says. (What an app
    // from before levels counts as is tested beside the key handover, in
    // the core's own tests of `wire`.)
    let mut old = w.bet.bundle(None, 34);
    old.speaks = 0;
    w.bob.receive(&old).unwrap();
    assert_eq!(w.bob.speaks(w.bet.id()), 3);

    // The same goes for a device just let in, before it has been heard from.
    let tablet = join(&mut w.bob, "Bob", "tablet", 36, &mut w.e);
    assert_eq!(w.bob.speaks(tablet.id()), 3);
    assert!(w.bob.older_peers().is_empty());
}
