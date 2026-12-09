//! Randomised simulation: several replicas edit, delete and sync encrypted
//! bundles over a network that loses, duplicates, delays and reorders them,
//! while devices join, restart, change keys and are removed. Whatever
//! happens, once bundles get through, every remaining member must hold the
//! same data.

mod common;
use common::Rng;
use std::collections::BTreeSet;
use topdrawer_core::*;

const FIELDS: [&str; 3] = ["title", "renewal", "password"];

/// A bundle that cannot be opened is fine if the protocol will make up for
/// it; anything else is a bug.
fn deliver(to: &mut Replica, file: &[u8], seed: u64) -> bool {
    use ReceiveError::*;
    match to.open(file) {
        Ok(_) => true,
        Err(Superseded(_) | NoKey(_) | UnknownSender(_) | Removed(_)) => false,
        Err(e) => panic!("seed {seed}: honest bundle refused: {e:?}"),
    }
}

/// `joiners` more devices join part-way through, and with `removals` the
/// founder removes devices as it goes. A removed device carries on, unaware.
/// With `folding`, devices fold away acknowledged ops whenever they like.
fn run(seed: u64, start: usize, steps: usize, joiners: usize, removals: bool, folding: bool) {
    let mut rng = Rng::seeded(seed);
    let mut reps = vec![Replica::found("person0", "device0", 0, &mut rng)];
    let join = |reps: &mut Vec<Replica>, now: u64, rng: &mut Rng| {
        // Through a random device that believes itself a member.
        let via = rng.below(reps.len());
        let i = reps.len();
        let joining = Joining::new(&format!("person{i}"), &format!("device{i}"), rng);
        // Sometimes it is another device of the same person.
        let person = if rng.chance(40) { reps[via].person(reps[via].id()) } else { None };
        let Ok(welcome) = reps[via].admit(joining.invite(), person, now, rng) else { return };
        let card = reps[via].card();
        reps.push(joining.accept(&card, &welcome).expect("an honest welcome opens"));
    };
    for _ in 1..start {
        join(&mut reps, 0, &mut rng);
    }
    let mut in_flight: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut opened = 0u64;
    let mut to_join = joiners;

    for step in 0..steps {
        let now = step as u64 + 1;
        let n = reps.len();
        let i = rng.below(n);
        match rng.below(22) {
            0..=7 => {
                let item = ItemId([rng.below(4) as u8; 16]);
                let field = FIELDS[rng.below(FIELDS.len())];
                reps[i].set_field(item, field, Value::Text(format!("v{step}")), now);
            }
            8 | 9 => {
                let item = ItemId([rng.below(4) as u8; 16]);
                reps[i].del_field(item, FIELDS[rng.below(FIELDS.len())], now);
            }
            10 | 11 => reps[i].del_item(ItemId([rng.below(4) as u8; 16]), now),
            12 => reps[i].set_type(ItemId([rng.below(4) as u8; 16]), "policy", now),
            13 if rng.chance(30) => reps[i].rekey(now, &mut rng),
            13 if rng.chance(30) => reps[i].rotate_box_key(now, &mut rng),
            13 if rng.chance(30) => {
                if let Some(p) = reps[i].person(reps[i].id()) {
                    reps[i].rename_person(p, &format!("renamed{step}"), now);
                }
            }
            13 => {
                let space = SpaceId([rng.below(2) as u8; 16]);
                reps[i].author(
                    OpBody::Keep { space, label: format!("backup{step}"), file: Blob(vec![step as u8; 40]) },
                    now,
                );
            }
            20 if to_join > 0 && rng.chance(25) => {
                to_join -= 1;
                join(&mut reps, now, &mut rng);
            }
            21 if removals && rng.chance(12) => {
                // Only the founder removes, so nobody removes it back. It
                // keeps at least one other member.
                let peers: Vec<ReplicaId> = reps[0].peers().into_iter().collect();
                if peers.len() > 1 {
                    reps[0].remove(peers[rng.below(peers.len())], now).unwrap();
                }
            }
            _ if n > 1 => {
                // Send: to everyone, or aimed at one replica.
                let to = (i + 1 + rng.below(n - 1)) % n;
                let file = if rng.chance(50) {
                    reps[i].seal(None, now, &mut rng)
                } else {
                    let target = BTreeSet::from([reps[to].id()]);
                    reps[i].seal(Some(&target), now, &mut rng)
                };
                if rng.chance(30) {
                    continue; // lost
                }
                if rng.chance(20) {
                    in_flight.push((to, file.clone())); // duplicated
                }
                in_flight.push((to, file));
            }
            _ => {}
        }
        // Deliver something, not necessarily the oldest.
        while !in_flight.is_empty() && rng.chance(40) {
            let (to, file) = in_flight.swap_remove(rng.below(in_flight.len()));
            opened += deliver(&mut reps[to], &file, seed) as u64;
        }
        if folding && rng.chance(15) {
            let j = rng.below(reps.len());
            reps[j].compact();
        }
        // Now and then a device is restarted from its saved state.
        if rng.chance(3) {
            let j = rng.below(reps.len());
            reps[j] = Replica::load(&reps[j].save()).expect("own save loads");
        }
    }

    // The network heals: everyone sends to everyone until it settles. The
    // founder is the judge of who is still a member.
    let n = reps.len();
    for round in 0..10 {
        for from in 0..n {
            let file = reps[from].seal(None, (steps + round) as u64 + 1, &mut rng);
            for to in (0..n).filter(|&to| to != from) {
                let ok = deliver(&mut reps[to], &file, seed);
                let both = reps[0].id() == reps[from].id() || reps[0].peers().contains(&reps[from].id());
                let both = both && (to == 0 || reps[0].peers().contains(&reps[to].id()));
                assert!(ok || !both || round < 8, "seed {seed}: members still unable to open bundles after settling");
            }
        }
    }

    let members = reps[0].peers();
    let live: Vec<&Replica> = reps.iter().filter(|r| r.id() == reps[0].id() || members.contains(&r.id())).collect();
    if !removals {
        assert_eq!(live.len(), reps.len(), "seed {seed}: someone who joined is missing");
    }
    let first = live[0];
    for r in &live {
        assert!(r.is_member(), "seed {seed}");
        assert_eq!(r.have(), first.have(), "seed {seed}: levels differ");
        assert_eq!(r.state(), first.state(), "seed {seed}: data differs");
        assert_eq!(r.pending_count(), 0, "seed {seed}: ops left waiting");
        assert_eq!(r.peers().len(), live.len() - 1, "seed {seed}: members disagree about who is in");
        assert_eq!(r.old_box_keys(), 0, "seed {seed}: a replaced box key was never dropped");
        for s in r.status() {
            assert_eq!(s.behind, 0, "seed {seed}: someone still looks behind");
            assert_eq!(s.have_of_theirs, s.theirs_reported, "seed {seed}");
        }
        // Once everything is acknowledged there is nothing left to send.
        assert!(r.bundle(None, 0).ops.is_empty(), "seed {seed}: still resending");
        // Rebuilding from the saved log gives the same data.
        let back = Replica::load(&r.save()).unwrap();
        assert_eq!(back.state(), r.state(), "seed {seed}: replay differs");
    }
    assert!(opened > 0 || steps < 20);

    // With everything acknowledged, every op can be folded away, and life
    // goes on afterwards.
    let ids: BTreeSet<ReplicaId> = live.iter().map(|r| r.id()).collect();
    let agreed = live[0].state().clone();
    let mut live: Vec<&mut Replica> = reps.iter_mut().filter(|r| ids.contains(&r.id())).collect();
    for r in &mut live {
        r.compact();
        assert_eq!(r.log_len(), 0, "seed {seed}: something could not be folded");
        assert_eq!(*r.state(), agreed, "seed {seed}: folding changed the data");
    }
    if live.len() > 1 {
        let now = (steps + 100) as u64;
        live[1].set_field(ItemId([9; 16]), "after", Value::Text("folding".into()), now);
        let file = live[1].seal(None, now, &mut rng);
        let expect = live[1].state().clone();
        for (i, r) in live.iter_mut().enumerate().filter(|(i, _)| *i != 1) {
            r.open(&file).unwrap_or_else(|e| panic!("seed {seed}: device {i} after folding: {e:?}"));
            assert_eq!(*r.state(), expect, "seed {seed}: data differs after folding");
        }
    }
}

#[test]
fn two_replicas_converge() {
    for seed in 1..=200 {
        run(seed, 2, 120, 0, false, seed % 2 == 0);
    }
}

#[test]
fn three_replicas_converge() {
    for seed in 1..=200 {
        run(seed, 3, 200, 0, false, seed % 2 == 0);
    }
}

#[test]
fn five_replicas_converge() {
    for seed in 1..=60 {
        run(seed, 5, 300, 0, false, seed % 2 == 0);
    }
}

#[test]
fn devices_joining_part_way_converge() {
    for seed in 1..=120 {
        run(seed, 2, 250, 3, false, seed % 2 == 0);
    }
}

#[test]
fn removals_part_way_leave_the_rest_in_agreement() {
    for seed in 1..=200 {
        run(seed, 4, 300, 2, true, seed % 2 == 0);
    }
}
