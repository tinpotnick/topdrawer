//! The data, derived from a set of ops (SPEC.md §4.3).
//!
//! Every `apply` only inserts into sets and maps keyed by op identity, so the
//! result depends on which ops were applied and not on the order, and
//! applying an op twice changes nothing.

use crate::ids::Blob;
use crate::{BlobId, DsaKey, ItemId, KemKey, KeyHash, LevelVector, Op, OpBody, PersonId, PublicKey, ReplicaId, SpaceId, Stamp, Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct State {
    items: BTreeMap<ItemId, Item>,
    /// Every admission and removal seen, valid or not.
    member_ops: BTreeMap<Stamp, MemberOp>,
    /// Each replica's newest replacement box key, by its own seq.
    box_keys: BTreeMap<ReplicaId, (u64, PublicKey)>,
    /// The ML-KEM half that went with that replacement, where it had one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    kem_keys: BTreeMap<ReplicaId, KemKey>,
    /// Each replica's announced ML-DSA key, with the seq of the op that
    /// announced it. Only its first announcement counts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sign_keys: BTreeMap<ReplicaId, (u64, DsaKey)>,
    renames: BTreeMap<PersonId, BTreeMap<Stamp, String>>,
    /// Backups of other spaces held here for safe keeping: the newest from
    /// each device that put one in (SPEC.md §8.3).
    kept: BTreeMap<(SpaceId, ReplicaId), Kept>,
    /// Names for the authors of history carried over from a restored
    /// backup, who are not members of this space.
    former: BTreeMap<ReplicaId, (String, String)>,
    /// Everyone ever validly admitted, removed members included. Worked out
    /// from `member_ops`, never stored or sent.
    #[serde(skip)]
    pub replicas: BTreeMap<ReplicaId, ReplicaInfo>,
    #[serde(skip)]
    pub people: BTreeMap<PersonId, String>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct MemberOp {
    author: ReplicaId,
    seq: u64,
    wall: u64,
    change: Change,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
enum Change {
    Admit { founder: bool, replica: ReplicaId, info: ReplicaInfo, name: String },
    Remove { replica: ReplicaId, upto: u64 },
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ReplicaInfo {
    pub person: PersonId,
    pub device: String,
    pub sign_key: PublicKey,
    pub box_key: PublicKey,
    /// The ML-KEM-768 half of the box key, if the device has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kem_key: Option<KemKey>,
    /// Its ML-DSA-65 key, once known: the founder's from its first op,
    /// anyone else's from their own announcement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsa_key: Option<DsaKey>,
    /// What that key must hash to, when the device was let in by someone
    /// who read the hash off its code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsa_hash: Option<KeyHash>,
    /// The author's own seq from which its second signature is required:
    /// 0 if it has been bound to that key since it was let in, otherwise
    /// the seq of its announcement. Worked out, never stored.
    #[serde(skip)]
    pub dsa_from: u64,
    pub removed: Option<Removal>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Removal {
    pub by: ReplicaId,
    /// The removed replica's admissions and removals numbered above this do
    /// not count.
    pub upto: u64,
    pub wall: u64,
}

/// A backup of another space, put here by one of this space's members.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Kept {
    /// The seq of the op that put it here.
    pub seq: u64,
    pub stamp: Stamp,
    pub wall: u64,
    pub label: String,
    /// The backup file. Empty once withdrawn.
    pub file: Blob,
}

#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Item {
    types: BTreeMap<Stamp, String>,
    fields: BTreeMap<String, Field>,
    /// What each deleter had seen when they deleted.
    deletes: BTreeMap<Stamp, LevelVector>,
    /// Identity of every op that wrote content to this item.
    content: BTreeSet<(ReplicaId, u64)>,
    /// Files attached: an add-wins set (SPEC.md §4.3).
    #[serde(default)]
    files: BTreeMap<BlobId, FileRef>,
}

/// Every attaching and detaching of one file on one item.
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct FileRef {
    adds: BTreeMap<Stamp, Attached>,
    /// By the stamp of the op that took it off: the adds it had seen.
    dels: BTreeMap<Stamp, Vec<Stamp>>,
}

impl FileRef {
    /// The newest attaching that nobody who saw it has taken off.
    fn live(&self) -> Option<(Stamp, &Attached)> {
        self.adds.iter().rev().find(|(s, _)| !self.dels.values().any(|seen| seen.contains(s))).map(|(s, a)| (*s, a))
    }
}

/// A file as it was attached.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Attached {
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub wall: u64,
}

/// Every write a field has received. The newest is the value; the rest is
/// history.
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Field {
    writes: BTreeMap<Stamp, Write>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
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
            OpBody::AddBlobRef { item, hash, name, size, mime } => {
                let it = self.items.entry(*item).or_default();
                it.content.insert((op.replica, op.seq));
                it.files.entry(*hash).or_default().adds.insert(
                    stamp,
                    Attached { name: name.clone(), size: *size, mime: mime.clone(), wall: op.wall },
                );
            }
            OpBody::DelBlobRef { item, hash, adds } => {
                let it = self.items.entry(*item).or_default();
                it.files.entry(*hash).or_default().dels.insert(stamp, adds.clone());
            }
            OpBody::Genesis { sign_key, box_key, person, name, device, kem_key, dsa_key, .. } => {
                self.member(op, Change::Admit {
                    founder: true,
                    replica: op.replica,
                    info: ReplicaInfo {
                        person: *person,
                        device: device.clone(),
                        sign_key: *sign_key,
                        box_key: *box_key,
                        kem_key: *kem_key,
                        dsa_key: *dsa_key,
                        dsa_hash: None,
                        dsa_from: 0,
                        removed: None,
                    },
                    name: name.clone(),
                });
            }
            OpBody::AddReplica { replica, sign_key, box_key, person, name, device, kem_key, dsa_hash } => {
                self.member(op, Change::Admit {
                    founder: false,
                    replica: *replica,
                    info: ReplicaInfo {
                        person: *person,
                        device: device.clone(),
                        sign_key: *sign_key,
                        box_key: *box_key,
                        kem_key: *kem_key,
                        dsa_key: None,
                        dsa_hash: *dsa_hash,
                        dsa_from: 0,
                        removed: None,
                    },
                    name: name.clone(),
                });
            }
            OpBody::DelReplica { replica, upto } => {
                self.member(op, Change::Remove { replica: *replica, upto: *upto });
            }
            OpBody::SetBoxKey { box_key, kem_key } => {
                let newest = self.box_keys.get(&op.replica).map_or(true, |&(seq, _)| op.seq > seq);
                if newest {
                    self.box_keys.insert(op.replica, (op.seq, *box_key));
                    // The newest op decides both halves.
                    match kem_key {
                        Some(key) => self.kem_keys.insert(op.replica, *key),
                        None => self.kem_keys.remove(&op.replica),
                    };
                    self.resolve();
                }
            }
            OpBody::SetSignKey { dsa_key } => {
                // An author's ops come in the order it made them, but a
                // folded one may be met again: the earliest is the one.
                let first = self.sign_keys.get(&op.replica).map_or(true, |&(seq, _)| op.seq < seq);
                if first {
                    self.sign_keys.insert(op.replica, (op.seq, *dsa_key));
                    self.resolve();
                }
            }
            OpBody::SetPerson { person, name } => {
                self.renames.entry(*person).or_default().insert(stamp, name.clone());
                self.resolve();
            }
            OpBody::Keep { space, label, file } => {
                let key = (*space, op.replica);
                if self.kept.get(&key).map_or(true, |k| op.seq > k.seq) {
                    self.kept.insert(
                        key,
                        Kept { seq: op.seq, stamp, wall: op.wall, label: label.clone(), file: file.clone() },
                    );
                }
            }
        }
    }

    /// Whether this op decides who is a member or where their keys go. Such
    /// ops are always checked against their author's signature, even when
    /// everything else arrives as a snapshot.
    pub(crate) fn is_membership(op: &Op) -> bool {
        matches!(
            op.body,
            OpBody::Genesis { .. }
                | OpBody::AddReplica { .. }
                | OpBody::DelReplica { .. }
                | OpBody::SetBoxKey { .. }
                | OpBody::SetSignKey { .. }
        )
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
    pub(crate) fn resolve(&mut self) {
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
                info.kem_key = self.kem_keys.get(r).copied();
            }
        }
        for (r, (seq, key)) in &self.sign_keys {
            let Some(info) = replicas.get_mut(r) else { continue };
            if info.dsa_key.is_some() {
                continue;
            }
            match info.dsa_hash {
                // Bound to this key since it was let in.
                Some(hash) if hash.0 == crate::crypto::sha256(&[&key.0]) => info.dsa_key = Some(*key),
                // Not the key it was let in under: it counts for nothing.
                Some(_) => {}
                // A device from before: bound from its announcement on.
                None => {
                    info.dsa_key = Some(*key);
                    info.dsa_from = *seq;
                }
            }
        }
        for (p, names) in &self.renames {
            if let (Some(held), Some(name)) = (people.get_mut(p), names.values().next_back()) {
                *held = name.clone();
            }
        }
        self.replicas = replicas;
        self.people = people;
    }

    /// Everything except who is a member: what a snapshot carries on its
    /// sender's word alone (SPEC.md §5.6).
    pub(crate) fn content(&self) -> State {
        State {
            items: self.items.clone(),
            renames: self.renames.clone(),
            kept: self.kept.clone(),
            former: self.former.clone(),
            ..State::default()
        }
    }

    /// Take in the content of another state. Membership is left alone.
    pub(crate) fn merge_content(&mut self, other: &State) {
        for (id, theirs) in &other.items {
            let mine = self.items.entry(*id).or_default();
            for (s, t) in &theirs.types {
                mine.types.entry(*s).or_insert_with(|| t.clone());
            }
            for (name, field) in &theirs.fields {
                let f = mine.fields.entry(name.clone()).or_default();
                for (s, w) in &field.writes {
                    f.writes.entry(*s).or_insert_with(|| w.clone());
                }
            }
            for (s, seen) in &theirs.deletes {
                mine.deletes.entry(*s).or_insert_with(|| seen.clone());
            }
            mine.content.extend(theirs.content.iter().copied());
            for (hash, file) in &theirs.files {
                let f = mine.files.entry(*hash).or_default();
                for (s, a) in &file.adds {
                    f.adds.entry(*s).or_insert_with(|| a.clone());
                }
                for (s, seen) in &file.dels {
                    f.dels.entry(*s).or_insert_with(|| seen.clone());
                }
            }
        }
        for (p, names) in &other.renames {
            let mine = self.renames.entry(*p).or_default();
            for (s, n) in names {
                mine.entry(*s).or_insert_with(|| n.clone());
            }
        }
        for (key, k) in &other.kept {
            if self.kept.get(key).map_or(true, |mine| k.seq > mine.seq) {
                self.kept.insert(*key, k.clone());
            }
        }
        for (r, label) in &other.former {
            self.former.entry(*r).or_insert_with(|| label.clone());
        }
        self.resolve();
    }

    /// Undo everything one replica ever wrote, as if its ops had never been
    /// applied.
    pub(crate) fn forget_author(&mut self, r: ReplicaId) {
        for item in self.items.values_mut() {
            item.types.retain(|s, _| s.replica != r);
            item.deletes.retain(|s, _| s.replica != r);
            item.content.retain(|(a, _)| *a != r);
            for field in item.fields.values_mut() {
                field.writes.retain(|s, _| s.replica != r);
            }
            item.fields.retain(|_, f| !f.writes.is_empty());
            for file in item.files.values_mut() {
                file.adds.retain(|s, _| s.replica != r);
                file.dels.retain(|s, _| s.replica != r);
            }
            item.files.retain(|_, f| !(f.adds.is_empty() && f.dels.is_empty()));
        }
        self.items.retain(|_, it| {
            !(it.types.is_empty() && it.fields.is_empty() && it.deletes.is_empty() && it.content.is_empty() && it.files.is_empty())
        });
        self.member_ops.retain(|_, op| op.author != r);
        self.box_keys.remove(&r);
        self.kem_keys.remove(&r);
        self.sign_keys.remove(&r);
        for names in self.renames.values_mut() {
            names.retain(|s, _| s.replica != r);
        }
        self.renames.retain(|_, names| !names.is_empty());
        self.kept.retain(|(_, by), _| *by != r);
        self.resolve();
    }

    /// Replicas whose letting in is on record and does not count, and
    /// which the content still has something from. (Content can also be
    /// put down to devices with no such record, and that is left alone:
    /// the devices of a space this one was restored from, for one.)
    pub(crate) fn turned_away(&self) -> BTreeSet<ReplicaId> {
        let named = self.member_ops.values().filter_map(|op| match &op.change {
            Change::Admit { replica, .. } if !self.replicas.contains_key(replica) => Some(*replica),
            _ => None,
        });
        let named: BTreeSet<ReplicaId> = named.collect();
        if named.is_empty() {
            return named;
        }
        let mut out = BTreeSet::new();
        for item in self.items.values() {
            out.extend(item.types.keys().map(|s| s.replica));
            out.extend(item.deletes.keys().map(|s| s.replica));
            out.extend(item.content.iter().map(|(a, _)| *a));
            for field in item.fields.values() {
                out.extend(field.writes.keys().map(|s| s.replica));
            }
            for file in item.files.values() {
                out.extend(file.adds.keys().chain(file.dels.keys()).map(|s| s.replica));
            }
        }
        out.extend(self.renames.values().flat_map(|names| names.keys().map(|s| s.replica)));
        out.extend(self.kept.keys().map(|(_, by)| *by));
        out.retain(|r| named.contains(r));
        out
    }

    /// The highest lamport on anything held.
    pub(crate) fn max_lamport(&self) -> u64 {
        let items = self.items.values().flat_map(|it| {
            it.types
                .keys()
                .chain(it.deletes.keys())
                .chain(it.fields.values().flat_map(|f| f.writes.keys()))
                .chain(it.files.values().flat_map(|f| f.adds.keys().chain(f.dels.keys())))
        });
        items
            .chain(self.member_ops.keys())
            .chain(self.renames.values().flat_map(|n| n.keys()))
            .map(|s| s.lamport)
            .chain(self.kept.values().map(|k| k.stamp.lamport))
            .max()
            .unwrap_or(0)
    }

    /// The items of a restored backup, for seeding a new space. Its members
    /// become names for the history only.
    pub(crate) fn carried_over(&self) -> State {
        let mut former = self.former.clone();
        for (r, info) in &self.replicas {
            let person = self.people.get(&info.person).cloned().unwrap_or_default();
            former.insert(*r, (person, info.device.clone()));
        }
        State { items: self.items.clone(), former, ..State::default() }
    }

    /// Person and device of an author who is not a member of this space.
    pub fn former(&self, r: ReplicaId) -> Option<(&str, &str)> {
        self.former.get(&r).map(|(p, d)| (p.as_str(), d.as_str()))
    }

    /// Backups of other spaces held here, withdrawn ones left out.
    pub fn kept(&self) -> impl Iterator<Item = (SpaceId, ReplicaId, &Kept)> {
        self.kept.iter().filter(|(_, k)| !k.file.0.is_empty()).map(|(&(space, by), k)| (space, by, k))
    }

    /// This state without the backups it is keeping for other spaces.
    pub(crate) fn without_kept(&self) -> State {
        let mut s = self.clone();
        s.kept.clear();
        s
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

    /// The lowest level of the format an app must speak to hold all of
    /// this (SPEC.md §6.1).
    pub(crate) fn level(&self) -> u32 {
        let kem = |info: &ReplicaInfo| info.kem_key.is_some() || info.dsa_key.is_some() || info.dsa_hash.is_some();
        if self.replicas.values().any(kem)
            || !self.kem_keys.is_empty()
            || !self.sign_keys.is_empty()
            || self.member_ops.values().any(|op| matches!(&op.change, Change::Admit { info, .. } if kem(info)))
        {
            3
        } else if self.items.values().any(|it| !it.files.is_empty()) {
            2
        } else {
            1
        }
    }

    /// The files attached to items that are not deleted.
    pub fn live_blobs(&self) -> BTreeSet<BlobId> {
        self.items().flat_map(|(_, it)| it.files().map(|(hash, _)| hash)).collect()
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

    /// Files attached now, oldest first.
    pub fn files(&self) -> impl Iterator<Item = (BlobId, &Attached)> {
        let mut live: Vec<(Stamp, BlobId, &Attached)> =
            self.files.iter().filter_map(|(hash, f)| f.live().map(|(s, a)| (s, *hash, a))).collect();
        live.sort_by_key(|(s, hash, _)| (*s, *hash));
        live.into_iter().map(|(_, hash, a)| (hash, a))
    }

    /// The attachings of a file that have been seen here, for the op that
    /// takes it off.
    pub fn file_adds(&self, hash: BlobId) -> Vec<Stamp> {
        self.files.get(&hash).map(|f| f.adds.keys().copied().collect()).unwrap_or_default()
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
