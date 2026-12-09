//! The data, derived from a set of ops (SPEC.md §4.3).
//!
//! Every `apply` only inserts into sets and maps keyed by op identity, so the
//! result depends on which ops were applied and not on the order.

use crate::{ItemId, LevelVector, Op, OpBody, PersonId, PublicKey, ReplicaId, Stamp, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct State {
    items: BTreeMap<ItemId, Item>,
    /// Every admission and removal seen, valid or not.
    member_ops: BTreeMap<Stamp, MemberOp>,
    /// Each replica's newest replacement box key, by its own seq.
    box_keys: BTreeMap<ReplicaId, (u64, PublicKey)>,
    renames: BTreeMap<PersonId, (Stamp, String)>,
    /// Everyone ever validly admitted, removed members included. Worked out
    /// from `member_ops`.
    pub replicas: BTreeMap<ReplicaId, ReplicaInfo>,
    pub people: BTreeMap<PersonId, String>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct MemberOp {
    author: ReplicaId,
    seq: u64,
    wall: u64,
    change: Change,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Change {
    Admit { founder: bool, replica: ReplicaId, info: ReplicaInfo, name: String },
    Remove { replica: ReplicaId, upto: u64 },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReplicaInfo {
    pub person: PersonId,
    pub device: String,
    pub sign_key: PublicKey,
    pub box_key: PublicKey,
    pub removed: Option<Removal>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Removal {
    pub by: ReplicaId,
    /// The removed replica's admissions and removals numbered above this do
    /// not count.
    pub upto: u64,
    pub wall: u64,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Item {
    types: BTreeMap<Stamp, String>,
    fields: BTreeMap<String, Field>,
    /// What each deleter had seen when they deleted.
    deletes: BTreeMap<Stamp, LevelVector>,
    /// Identity of every op that wrote content to this item.
    content: BTreeSet<(ReplicaId, u64)>,
}

/// Every write a field has received. The newest is the value; the rest is
/// history.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Field {
    writes: BTreeMap<Stamp, Write>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Write {
    pub stamp: Stamp,
    pub wall: u64,
    /// `None` means the field was removed.
    pub value: Option<Value>,
    pub prev: Vec<Stamp>,
}

impl State {
    pub fn apply(&mut self, op: &Op) {
        let stamp = op.stamp();
        match &op.body {
            OpBody::SetField { item, field, value, prev } => {
                self.write(op, *item, field, Some(value.clone()), prev);
            }
            OpBody::DelField { item, field, prev } => {
                self.write(op, *item, field, None, prev);
            }
            OpBody::SetType { item, item_type } => {
                let it = self.items.entry(*item).or_default();
                it.types.insert(stamp, item_type.clone());
                it.content.insert((op.replica, op.seq));
            }
            OpBody::DelItem { item, seen } => {
                self.items.entry(*item).or_default().deletes.insert(stamp, seen.clone());
            }
            OpBody::Genesis { sign_key, box_key, person, name, device, .. } => {
                self.member(op, Change::Admit {
                    founder: true,
                    replica: op.replica,
                    info: ReplicaInfo { person: *person, device: device.clone(), sign_key: *sign_key, box_key: *box_key, removed: None },
                    name: name.clone(),
                });
            }
            OpBody::AddReplica { replica, sign_key, box_key, person, name, device } => {
                self.member(op, Change::Admit {
                    founder: false,
                    replica: *replica,
                    info: ReplicaInfo { person: *person, device: device.clone(), sign_key: *sign_key, box_key: *box_key, removed: None },
                    name: name.clone(),
                });
            }
            OpBody::DelReplica { replica, upto } => {
                self.member(op, Change::Remove { replica: *replica, upto: *upto });
            }
            OpBody::SetBoxKey { box_key } => {
                let newest = self.box_keys.get(&op.replica).map_or(true, |&(seq, _)| op.seq > seq);
                if newest {
                    self.box_keys.insert(op.replica, (op.seq, *box_key));
                    self.resolve();
                }
            }
            OpBody::SetPerson { person, name } => {
                let newest = self.renames.get(person).map_or(true, |(s, _)| stamp > *s);
                if newest {
                    self.renames.insert(*person, (stamp, name.clone()));
                    self.resolve();
                }
            }
        }
    }

    fn member(&mut self, op: &Op, change: Change) {
        self.member_ops.insert(op.stamp(), MemberOp { author: op.replica, seq: op.seq, wall: op.wall, change });
        self.resolve();
    }

    /// Work out who is a member (SPEC.md §4.2, "who is a member").
    ///
    /// An admission or removal counts when its author was validly admitted
    /// and no removal that counts was made of that author with an `upto`
    /// below the op's seq. So once a device is removed, nothing it does
    /// about membership afterwards counts, whatever clock it claims.
    ///
    /// Two devices removing each other at once each cancel the other under
    /// that rule, so one has to give way: the removal by the device that
    /// has been in the space longest stands.
    fn resolve(&mut self) {
        let ops: Vec<(Stamp, &MemberOp)> = self.member_ops.iter().map(|(s, op)| (*s, op)).collect();
        // None: not yet known. The founding op always counts.
        let mut counts: Vec<Option<bool>> = ops
            .iter()
            .map(|(_, op)| matches!(op.change, Change::Admit { founder: true, .. }).then_some(true))
            .collect();
        loop {
            let mut progress = false;
            for i in 0..ops.len() {
                if counts[i].is_some() {
                    continue;
                }
                let op = ops[i].1;
                // Some(x): certain. None: depends on an op not yet settled.
                let mut admitted = Some(false);
                let mut cut = Some(false);
                for (j, (_, other)) in ops.iter().enumerate() {
                    let about = match &other.change {
                        Change::Admit { replica, .. } if *replica == op.author => &mut admitted,
                        Change::Remove { replica, upto } if *replica == op.author && op.seq > *upto => &mut cut,
                        _ => continue,
                    };
                    match counts[j] {
                        Some(true) => *about = Some(true),
                        None if *about == Some(false) => *about = None,
                        _ => {}
                    }
                }
                let verdict = match (admitted, cut) {
                    (Some(false), _) | (_, Some(true)) => Some(false),
                    (Some(true), Some(false)) => Some(true),
                    _ => None,
                };
                if verdict.is_some() {
                    counts[i] = verdict;
                    progress = true;
                }
            }
            if progress {
                continue;
            }
            // What is left is removals that depend on each other. The one
            // by the most senior author stands; then go round again.
            let seniority = |r: ReplicaId| {
                ops.iter()
                    .zip(&counts)
                    .filter_map(|((stamp, op), c)| match &op.change {
                        Change::Admit { replica, founder, .. } if *replica == r && *c == Some(true) => {
                            Some((!*founder, *stamp))
                        }
                        _ => None,
                    })
                    .min()
            };
            let pick = (0..ops.len())
                .filter(|&i| counts[i].is_none() && matches!(ops[i].1.change, Change::Remove { .. }))
                .filter_map(|i| seniority(ops[i].1.author).map(|rank| (rank, ops[i].1.seq, i)))
                .min();
            match pick {
                Some((_, _, i)) => counts[i] = Some(true),
                None => break,
            }
        }

        let mut replicas: BTreeMap<ReplicaId, ReplicaInfo> = BTreeMap::new();
        let mut people = BTreeMap::new();
        let standing = || ops.iter().zip(&counts).filter(|(_, c)| **c == Some(true)).map(|((_, op), _)| *op);
        // The first admission of a replica is the one that describes it.
        for op in standing() {
            if let Change::Admit { replica, info, name, .. } = &op.change {
                if !replicas.contains_key(replica) {
                    replicas.insert(*replica, info.clone());
                    people.entry(info.person).or_insert_with(|| name.clone());
                }
            }
        }
        for op in standing() {
            if let Change::Remove { replica, upto } = &op.change {
                if let Some(target) = replicas.get_mut(replica) {
                    match &mut target.removed {
                        Some(first) => first.upto = first.upto.min(*upto),
                        None => target.removed = Some(Removal { by: op.author, upto: *upto, wall: op.wall }),
                    }
                }
            }
        }
        for (r, (_, key)) in &self.box_keys {
            if let Some(info) = replicas.get_mut(r) {
                info.box_key = *key;
            }
        }
        for (p, (_, name)) in &self.renames {
            if let Some(held) = people.get_mut(p) {
                *held = name.clone();
            }
        }
        self.replicas = replicas;
        self.people = people;
    }

    fn write(&mut self, op: &Op, item: ItemId, field: &str, value: Option<Value>, prev: &[Stamp]) {
        let it = self.items.entry(item).or_default();
        it.content.insert((op.replica, op.seq));
        it.fields.entry(field.to_string()).or_default().writes.insert(
            op.stamp(),
            Write { stamp: op.stamp(), wall: op.wall, value, prev: prev.to_vec() },
        );
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.items.get(&id)
    }

    /// Items that are not deleted.
    pub fn items(&self) -> impl Iterator<Item = (ItemId, &Item)> {
        self.items.iter().filter(|(_, it)| !it.is_deleted()).map(|(&id, it)| (id, it))
    }

    /// Every item, deleted ones included.
    pub fn all_items(&self) -> impl Iterator<Item = (ItemId, &Item)> {
        self.items.iter().map(|(&id, it)| (id, it))
    }
}

impl Item {
    /// Deleted when someone has deleted it and every content op was seen by
    /// at least one deleter. An unseen edit therefore brings the item back.
    pub fn is_deleted(&self) -> bool {
        !self.deletes.is_empty()
            && self
                .content
                .iter()
                .all(|&(r, seq)| self.deletes.values().any(|seen| seen.covers(r, seq)))
    }

    pub fn was_ever_deleted(&self) -> bool {
        !self.deletes.is_empty()
    }

    pub fn item_type(&self) -> Option<&str> {
        self.types.values().next_back().map(String::as_str)
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.get(name)
    }

    pub fn value(&self, name: &str) -> Option<&Value> {
        self.fields.get(name).and_then(Field::value)
    }

    /// Fields that currently have a value.
    pub fn fields(&self) -> impl Iterator<Item = (&str, &Field)> {
        self.fields.iter().filter(|(_, f)| f.value().is_some()).map(|(k, f)| (k.as_str(), f))
    }
}

impl Field {
    /// The winning write: highest stamp.
    pub fn winner(&self) -> Option<&Write> {
        self.writes.values().next_back()
    }

    pub fn value(&self) -> Option<&Value> {
        self.winner().and_then(|w| w.value.as_ref())
    }

    /// Writes that no later write has replaced. More than one means
    /// concurrent edits.
    pub fn heads(&self) -> Vec<Stamp> {
        let replaced: BTreeSet<Stamp> =
            self.writes.values().flat_map(|w| w.prev.iter().copied()).collect();
        self.writes.keys().filter(|s| !replaced.contains(s)).copied().collect()
    }

    /// Concurrent edits that lost and hold a different value from the winner.
    pub fn conflicts(&self) -> Vec<&Write> {
        let Some(winner) = self.winner() else { return Vec::new() };
        self.heads()
            .into_iter()
            .filter(|s| *s != winner.stamp)
            .filter_map(|s| self.writes.get(&s))
            .filter(|w| w.value != winner.value)
            .collect()
    }

    /// Every write, oldest first.
    pub fn history(&self) -> impl Iterator<Item = &Write> {
        self.writes.values()
    }
}
