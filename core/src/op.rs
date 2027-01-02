use crate::ids::Blob;
use crate::{BlobId, DsaKey, ItemId, KemKey, KeyHash, LevelVector, PersonId, PublicKey, ReplicaId, Signature, SpaceId};
use serde::{Deserialize, Serialize};

/// Orders writes: higher lamport wins, replica id breaks ties.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct Stamp {
    pub lamport: u64,
    pub replica: ReplicaId,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Value {
    Text(String),
    /// Masked in the UI, never shown in notifications.
    Secret(String),
    /// ISO date, `YYYY-MM-DD`.
    Date(String),
    Int(i64),
    Url(String),
}

impl Value {
    pub fn is_secret(&self) -> bool {
        matches!(self, Value::Secret(_))
    }

    pub fn display(&self) -> String {
        match self {
            Value::Text(s) | Value::Secret(s) | Value::Date(s) | Value::Url(s) => s.clone(),
            Value::Int(n) => n.to_string(),
        }
    }
}

/// One atomic change, authored by one replica (SPEC.md §4.2).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Op {
    pub replica: ReplicaId,
    /// The author's own counter in this space: 1, 2, 3… with no gaps.
    pub seq: u64,
    /// One more than the highest lamport the author had seen.
    pub lamport: u64,
    /// Author's clock, unix milliseconds. Display only.
    pub wall: u64,
    pub body: OpBody,
}

impl Op {
    pub fn stamp(&self) -> Stamp {
        Stamp { lamport: self.lamport, replica: self.replica }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpBody {
    /// Set a field, creating the item if need be. `prev` lists the writes to
    /// this field the author could see and is replacing; a write nobody has
    /// replaced is a concurrent edit.
    SetField { item: ItemId, field: String, value: Value, prev: Vec<Stamp> },
    DelField { item: ItemId, field: String, prev: Vec<Stamp> },
    SetType { item: ItemId, item_type: String },
    /// Delete an item. `seen` is everything the author held at the time, so
    /// an edit they had not seen brings the item back.
    DelItem { item: ItemId, seen: LevelVector },
    /// Attach a file to an item. The bytes travel apart from the op
    /// (SPEC.md §5.7); `hash` says which they are.
    AddBlobRef { item: ItemId, hash: BlobId, name: String, size: u64, mime: String },
    /// Take a file off an item. `adds` are the attaching ops the author
    /// could see: one made without sight of this keeps the file attached.
    DelBlobRef { item: ItemId, hash: BlobId, adds: Vec<Stamp> },
    /// The founder's first op. Self-certifying: the space id is a hash of
    /// `sign_key` and `nonce`, so anyone who knows the space id can check it.
    Genesis {
        sign_key: PublicKey,
        box_key: PublicKey,
        nonce: [u8; 16],
        person: PersonId,
        name: String,
        device: String,
        /// The ML-KEM-768 half of the box key (SPEC.md §7.9). Absent from
        /// devices that have none, and then absent from the encoding too.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kem_key: Option<KemKey>,
        /// The founder's ML-DSA-65 key, for its second signature. The
        /// space id is then a hash of this too.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dsa_key: Option<DsaKey>,
    },
    /// An existing member admits a new replica. `name` names the person if
    /// they are new to the space.
    AddReplica {
        replica: ReplicaId,
        sign_key: PublicKey,
        box_key: PublicKey,
        person: PersonId,
        name: String,
        device: String,
        /// The ML-KEM-768 half of the box key (SPEC.md §7.9). Absent from
        /// devices that have none, and then absent from the encoding too.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kem_key: Option<KemKey>,
        /// The hash of its ML-DSA-65 key, read off its code. The key
        /// itself is announced by the newcomer's own `SetSignKey`, and
        /// must match.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dsa_hash: Option<KeyHash>,
    },
    /// A member removes a replica. `upto` is how many of that replica's ops
    /// the author held: its later admissions and removals do not count.
    DelReplica { replica: ReplicaId, upto: u64 },
    /// The author replaces its own box key, both halves: with no `kem_key`
    /// it has no ML-KEM half from here on.
    SetBoxKey {
        box_key: PublicKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kem_key: Option<KemKey>,
    },
    /// The author announces its ML-DSA-65 key. From here on the ops of
    /// its that decide membership, and its bundles, carry a second
    /// signature made with it (SPEC.md §7.9). Only the first counts.
    SetSignKey { dsa_key: DsaKey },
    /// Rename a person.
    SetPerson { person: PersonId, name: String },
    /// Put a backup file of another space here for safe keeping, replacing
    /// the author's previous one for that space. An empty file withdraws it.
    Keep { space: SpaceId, label: String, file: Blob },
}

impl OpBody {
    /// The lowest level of the format (SPEC.md §6.1) an app must speak to
    /// understand this op.
    pub fn level(&self) -> u32 {
        match self {
            OpBody::AddBlobRef { .. } | OpBody::DelBlobRef { .. } => 2,
            OpBody::Genesis { kem_key: Some(_), .. }
            | OpBody::AddReplica { kem_key: Some(_), .. }
            | OpBody::SetBoxKey { kem_key: Some(_), .. }
            | OpBody::Genesis { dsa_key: Some(_), .. }
            | OpBody::AddReplica { dsa_hash: Some(_), .. }
            | OpBody::SetSignKey { .. } => 3,
            _ => 1,
        }
    }
}

/// An op exactly as its author encoded it, with the author's signature over
/// those bytes. Kept and forwarded verbatim, never re-encoded.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SignedOp {
    pub bytes: Blob,
    pub sig: Signature,
    /// The author's ML-DSA-65 signature over the same, on an op that
    /// decides membership once the author has such a key (SPEC.md §7.9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsa_sig: Option<Blob>,
}
