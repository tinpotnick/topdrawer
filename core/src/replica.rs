//! One replica's sync state and the bundle exchange (SPEC.md §5).

use crate::crypto::{self, Entropy, KemSecret, Secret};
use crate::ids::{Blob, BlobId};
use crate::{
    DsaKey, ItemId, KemKey, KeyHash, LevelVector, Op, OpBody, PersonId, PublicKey, ReplicaId, Signature, SignedOp, SpaceId,
    Stamp, State, Value,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

const OP_DOMAIN: &str = "topdrawer/v1/op";

/// The level of the format this build speaks (SPEC.md §6.1). It goes up
/// by one whenever something is added that an earlier build could not
/// take in: a new kind of op, or a new part of the data.
///
/// 1: as first released. 2: attached files.
pub const LEVEL: u32 = 3;
const CARD_PREFIX: &str = "tdcard:1:";


pub(crate) fn to_cbor<T: Serialize>(value: &T) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::ser::into_writer(value, &mut out).expect("writing to a Vec cannot fail");
    out
}

pub fn from_cbor<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Option<T> {
    // The decoder reads each string of bytes through a working buffer,
    // 4096 bytes unless told otherwise, and refuses a longer one. Nothing
    // read here can be longer than the whole input, so the buffer is given
    // that size: what was written can always be read back.
    let mut working = vec![0u8; bytes.len().max(4096)];
    ciborium::de::from_reader_with_buffer(bytes, &mut working).ok()
}

/// The id of a space: a hash of its founder's keys and a random nonce, so
/// that the founder can be checked from the id alone. A founder with an
/// ML-DSA key has that hashed in too.
pub(crate) fn space_id(sign_key: &PublicKey, nonce: &[u8; 16], dsa_key: Option<&DsaKey>) -> SpaceId {
    let h = match dsa_key {
        None => crypto::sha256(&[b"topdrawer/v1/space\0", &sign_key.0, nonce]),
        Some(dsa) => crypto::sha256(&[b"topdrawer/v2/space\0", &sign_key.0, nonce, &dsa.0]),
    };
    SpaceId(h[..16].try_into().expect("16 of 32 bytes"))
}

/// What a member shows a device that is joining (the second QR code,
/// SPEC.md §7.4): which space, and the key its welcome will be signed with.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Card {
    pub space: SpaceId,
    pub replica: ReplicaId,
    pub sign_key: PublicKey,
    pub person: String,
    pub device: String,
    /// The hash of the member's ML-DSA-65 key, when it has one: the
    /// welcome must then carry a signature made with that key as well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsa_hash: Option<KeyHash>,
}

impl Card {
    pub fn to_text(&self) -> String {
        format!("{CARD_PREFIX}{}", crypto::b64_encode(&to_cbor(self)))
    }

    pub fn from_text(text: &str) -> Option<Card> {
        from_cbor(&crypto::b64_decode(text.trim().strip_prefix(CARD_PREFIX)?)?)
    }
}

/// What a joining device shows a member (the first QR code).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Invite {
    pub replica: ReplicaId,
    pub sign_key: PublicKey,
    /// Where members will send it chain keys once it has joined.
    pub box_key: PublicKey,
    /// Used once, for the welcome, then destroyed.
    pub pairing_key: PublicKey,
    pub person: String,
    pub device: String,
    /// The ML-KEM-768 half of its box key (SPEC.md §7.9). The welcome is
    /// sealed to this together with the pairing key. Absent from a device
    /// whose app came before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kem_key: Option<KemKey>,
    /// The hash of its ML-DSA-65 key. The key is too long for the code;
    /// the device announces it in its first file, and it must match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsa_hash: Option<KeyHash>,
}

impl Invite {
    pub fn to_text(&self) -> String {
        self.to_text_as("join")
    }

    pub fn from_text(text: &str) -> Option<Invite> {
        Invite::from_text_as("join", text)
    }

    /// The code to show, starting with `word` so that a code for one
    /// purpose is not taken for another. With an ML-KEM key in it the code
    /// is long, and is written in the characters a QR code packs tightly:
    /// `TDJOIN:2:…`. Without one it is as it always was: `tdjoin:1:…`.
    pub fn to_text_as(&self, word: &str) -> String {
        match self.kem_key {
            Some(_) => format!("TD{}:2:{}", word.to_ascii_uppercase(), crypto::b44_encode(&to_cbor(self))),
            None => format!("td{word}:1:{}", crypto::b64_encode(&to_cbor(self))),
        }
    }

    pub fn from_text_as(word: &str, text: &str) -> Option<Invite> {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix(&format!("TD{}:2:", word.to_ascii_uppercase())) {
            let invite: Invite = from_cbor(&crypto::b44_decode(rest)?)?;
            return invite.kem_key.is_some().then_some(invite);
        }
        let invite: Invite = from_cbor(&crypto::b64_decode(text.strip_prefix(&format!("td{word}:1:"))?)?)?;
        // The older form never carries the longer key.
        invite.kem_key.is_none().then_some(invite)
    }
}

/// A device between showing its invite and opening its welcome. Holds the
/// one-time pairing key: destroy it once [`Joining::accept`] has succeeded.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Joining {
    pub(crate) invite: Invite,
    pub(crate) sign: Secret,
    pub(crate) boxk: Secret,
    pub(crate) pairing: Secret,
    /// The ML-KEM half of the box key. Absent only from a join begun by an
    /// app from before it.
    #[serde(default)]
    pub(crate) kem: Option<KemSecret>,
    /// The ML-DSA-65 signing key, as its seed.
    #[serde(default)]
    pub(crate) dsa: Option<Secret>,
}

impl Joining {
    pub fn new(person: &str, device: &str, entropy: &mut impl Entropy) -> Self {
        let sign = Secret(entropy.bytes());
        let boxk = Secret(entropy.bytes());
        let pairing = Secret(entropy.bytes());
        let kem = KemSecret::new(entropy);
        let dsa = Secret(entropy.bytes());
        let invite = Invite {
            replica: ReplicaId(entropy.bytes()),
            sign_key: PublicKey(crypto::sign_public(&sign)),
            box_key: PublicKey(crypto::box_public(&boxk)),
            pairing_key: PublicKey(crypto::box_public(&pairing)),
            person: person.into(),
            device: device.into(),
            kem_key: Some(KemKey(crypto::kem_public(&kem))),
            dsa_hash: Some(KeyHash(crypto::sha256(&[&crypto::dsa_public(&dsa)]))),
        };
        Joining { invite, sign, boxk, pairing, kem: Some(kem), dsa: Some(dsa) }
    }

    pub fn invite(&self) -> &Invite {
        &self.invite
    }

    /// Private keys included, unencrypted.
    pub fn save(&self) -> Vec<u8> {
        to_cbor(self)
    }

    pub fn load(bytes: &[u8]) -> Option<Self> {
        from_cbor(bytes)
    }
}

/// The contents of a bundle, before encryption (SPEC.md §5.2).
///
/// Ops inside are individually signed, but this form is readable: anything
/// leaving the device goes through [`Replica::seal`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Bundle {
    pub space: SpaceId,
    pub sender: ReplicaId,
    pub created: u64,
    /// The acknowledgement: everything the sender holds.
    pub have: LevelVector,
    /// What the sender believes the other replicas hold.
    pub known: BTreeMap<ReplicaId, LevelVector>,
    /// Which generation of each other replica's key chain the sender holds.
    pub chains: BTreeMap<ReplicaId, u32>,
    pub ops: Vec<SignedOp>,
    /// Present when a target needs ops the sender no longer holds one by one.
    pub snapshot: Option<Snapshot>,
    /// Attached files, by their hash (SPEC.md §5.7).
    #[serde(default)]
    pub blobs: Vec<(BlobId, Blob)>,
    /// Attached files the sender knows of and does not hold.
    #[serde(default)]
    pub wants: Vec<BlobId>,
    /// The level of the format the sender's app speaks. Absent from apps
    /// that came before levels, which speak level 1.
    #[serde(default)]
    pub speaks: u32,
    /// The lowest level needed to take in everything in this bundle.
    #[serde(default)]
    pub needs: u32,
}

/// How far an author's ops have been folded away, and the lamport of the
/// last one folded.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Mark {
    pub seq: u64,
    pub lamport: u64,
}

/// The data as its sender holds it, for a replica too far behind to be
/// brought up to date op by op (SPEC.md §5.6).
///
/// The content is taken on the sender's word. Who is a member is not: the
/// ops that decide that travel in `certs` with their authors' signatures.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    /// Per author, the ops this stands in for.
    pub base: BTreeMap<ReplicaId, Mark>,
    pub content: State,
    pub certs: Vec<SignedOp>,
}

/// When the last backup was made, and of what.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BackupRecord {
    pub made: u64,
    pub destination: String,
    pub at: LevelVector,
}

/// The newest report of what another replica holds.
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Known {
    pub vector: LevelVector,
    /// When that replica last told us directly (its clock), if ever.
    pub heard: Option<u64>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub(crate) op: Op,
    pub(crate) signed: SignedOp,
}

/// A position on a key chain (SPEC.md §7.3).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) struct Chain {
    pub(crate) generation: u32,
    /// The bundle number `key` is for.
    pub(crate) counter: u32,
    pub(crate) key: Secret,
    pub(crate) started: u64,
    /// On a sending chain: its key has only ever been handed to box keys
    /// with an ML-KEM half (SPEC.md §7.9). A chain from before this says
    /// no. Means nothing on a receiving chain.
    #[serde(default)]
    pub(crate) pq: bool,
}

/// A box key this replica has replaced but may still be sent keys under.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) struct OldBox {
    /// The seq of the op that announced its replacement.
    pub(crate) replaced_at: u64,
    pub(crate) key: Secret,
    #[serde(default)]
    pub(crate) kem: Option<KemSecret>,
}

#[derive(Clone, Debug)]
pub struct Replica {
    pub(crate) space: SpaceId,
    pub(crate) me: ReplicaId,
    pub(crate) sign: Secret,
    pub(crate) sign_key: PublicKey,
    pub(crate) boxk: Secret,
    /// The ML-KEM half of the box key, once this replica has one.
    pub(crate) kem: Option<KemSecret>,
    /// The ML-DSA-65 signing key, as its seed. It is in use once the
    /// state shows it announced.
    pub(crate) dsa: Option<Secret>,
    /// Kept until every member is known to have seen the replacement.
    pub(crate) old_box: Vec<OldBox>,
    /// Per author, how many ops have been folded into the state and dropped.
    pub(crate) base: BTreeMap<ReplicaId, Mark>,
    /// Per author, the ops after `base`, with nothing missing.
    pub(crate) log: BTreeMap<ReplicaId, Vec<Entry>>,
    /// Folded ops that decide membership: kept, signed, for ever.
    pub(crate) certs: BTreeMap<(ReplicaId, u64), Entry>,
    /// Ops received ahead of a missing predecessor.
    pub(crate) pending: BTreeMap<(ReplicaId, u64), Entry>,
    pub(crate) known: BTreeMap<ReplicaId, Known>,
    pub(crate) lamport: u64,
    pub(crate) state: State,
    pub(crate) backup_key: Option<crate::vault::Key>,
    pub(crate) last_backup: Option<BackupRecord>,
    /// This replica's own key chain.
    pub(crate) sending: Option<Chain>,
    /// Where this replica is on each other replica's chain.
    pub(crate) receiving: BTreeMap<ReplicaId, Chain>,
    /// Which generation of this replica's chain each peer says it holds.
    pub(crate) chain_seen: BTreeMap<ReplicaId, u32>,
    /// Someone has been removed since the sending chain was started.
    pub(crate) rekey_due: bool,
    /// Attached files another member has said it lacks.
    pub(crate) asked: BTreeSet<BlobId>,
    /// Attached files this replica has already put in a bundle unasked.
    pub(crate) offered: BTreeSet<BlobId>,
    /// The level each other replica's app said it speaks, when last heard.
    pub(crate) speaks: BTreeMap<ReplicaId, u32>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u8,
    space: SpaceId,
    me: ReplicaId,
    sign: Secret,
    boxk: Secret,
    #[serde(default)]
    kem: Option<KemSecret>,
    #[serde(default)]
    dsa: Option<Secret>,
    old_box: Vec<OldBox>,
    base: BTreeMap<ReplicaId, Mark>,
    state: State,
    certs: Vec<SignedOp>,
    log: Vec<SignedOp>,
    pending: Vec<SignedOp>,
    backup_key: Option<crate::vault::Key>,
    last_backup: Option<BackupRecord>,
    known: BTreeMap<ReplicaId, Known>,
    sending: Option<Chain>,
    receiving: BTreeMap<ReplicaId, Chain>,
    chain_seen: BTreeMap<ReplicaId, u32>,
    rekey_due: bool,
    #[serde(default)]
    asked: BTreeSet<BlobId>,
    #[serde(default)]
    offered: BTreeSet<BlobId>,
    #[serde(default)]
    speaks: BTreeMap<ReplicaId, u32>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ReceiveError {
    /// Not a bundle at all, or damaged.
    NotABundle,
    /// Made by a newer version of the format.
    UnsupportedVersion(u8),
    WrongSpace,
    OwnBundle,
    /// The sender is not a member this replica knows.
    UnknownSender(ReplicaId),
    /// Older than a bundle already opened from this sender; its key is gone.
    Superseded(ReplicaId),
    /// The sender has started a key chain this replica has not been given.
    NoKey(ReplicaId),
    /// Too many bundles skipped to catch up.
    TooFarAhead(ReplicaId),
    /// Decryption or the sender's signature failed.
    Forged,
    /// Seq 0, a lamport that does not increase, or contents that do not decode.
    BadOp { replica: ReplicaId, seq: u64 },
    BadSignature { replica: ReplicaId, seq: u64 },
    /// Two different ops claim the same identity.
    Conflict { replica: ReplicaId, seq: u64 },
    /// A replica is being admitted under a different identity from the one held.
    KeyMismatch(ReplicaId),
    /// The sender, or the device being admitted, has been removed from the space.
    Removed(ReplicaId),
    /// This device is not a member of the space (any more).
    NotAMember,
    /// A device cannot remove itself.
    CannotRemoveSelf,
    /// A welcome made for a different device, or by a different member than
    /// the one whose card was scanned.
    NotThisWelcome,
    /// Made by a newer app, and holds something that needs this level of
    /// the format, which this app does not speak. Nothing was taken.
    Newer(u32),
}

impl fmt::Display for ReceiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use ReceiveError::*;
        match self {
            NotABundle => f.write_str("this is not a Top Drawer bundle, or it is damaged"),
            UnsupportedVersion(v) => write!(f, "this bundle uses format version {v}, which this app does not understand"),
            WrongSpace => f.write_str("this bundle belongs to a different space"),
            OwnBundle => f.write_str("this bundle was made by this device"),
            UnknownSender(r) => write!(f, "this bundle is from a device ({}) that has not been introduced yet", r.short()),
            Superseded(_) => f.write_str("this bundle is older than one already opened from the same device"),
            NoKey(_) => f.write_str("this bundle cannot be opened yet: its sender has not given this device a key"),
            TooFarAhead(_) => f.write_str("too many bundles from this device were missed to catch up"),
            Forged => f.write_str("this bundle failed its integrity check"),
            BadOp { replica, seq } => write!(f, "change {seq} from {} is malformed", replica.short()),
            BadSignature { replica, seq } => write!(f, "change {seq} from {} has a bad signature", replica.short()),
            Conflict { replica, seq } => {
                write!(f, "change {seq} from {} differs from the copy already held", replica.short())
            }
            KeyMismatch(r) => write!(f, "device {} is already known with different keys", r.short()),
            Removed(r) => write!(f, "device {} has been removed from this space", r.short()),
            NotAMember => f.write_str("this device is not a member of the space"),
            CannotRemoveSelf => f.write_str("a device cannot remove itself; do it from another device"),
            NotThisWelcome => f.write_str("this welcome is for a different device, or is not from the device whose card was scanned"),
            Newer(level) => write!(f, "this holds something that needs format level {level}; this app speaks level {LEVEL}"),
        }
    }
}
impl std::error::Error for ReceiveError {}

/// What receiving a bundle did.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Receipt {
    pub sender: Option<ReplicaId>,
    /// Ops applied, per author. Includes ops released from the waiting area.
    pub applied: BTreeMap<ReplicaId, u64>,
    /// Ops in the bundle that were already held.
    pub duplicates: u64,
    /// Ops still waiting for a predecessor after this bundle.
    pub waiting: u64,
    /// Ops set aside because their author has not been introduced yet. They
    /// are not acknowledged, so they will be sent again.
    pub unknown_author: u64,
    /// Ops held here that the sender is not known to have.
    pub sender_lacks: u64,
    /// Devices this bundle showed to have been removed.
    pub removed: Vec<ReplicaId>,
    /// The bundle carried a snapshot, which was taken in.
    pub snapshot: bool,
    /// Attached files that arrived and were kept.
    pub files: u64,
}

impl Receipt {
    pub fn applied_total(&self) -> u64 {
        self.applied.values().sum()
    }
}

/// Sync position relative to one other replica (SPEC.md §5.5).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PeerStatus {
    pub replica: ReplicaId,
    pub person: String,
    pub device: String,
    /// How many of this replica's own ops the peer is known to hold…
    pub has_of_mine: u64,
    /// …out of this many.
    pub mine_total: u64,
    /// Ops held here, by any author, that the peer is not known to hold.
    pub behind: u64,
    /// How many of the peer's ops are held here…
    pub have_of_theirs: u64,
    /// …and the highest anyone has reported the peer reaching.
    pub theirs_reported: u64,
    pub heard: Option<u64>,
}

enum Ingest {
    Applied,
    Duplicate,
    Parked,
    UnknownAuthor,
}

impl Replica {
    pub(crate) fn blank(
        space: SpaceId,
        me: ReplicaId,
        sign: Secret,
        boxk: Secret,
        kem: Option<KemSecret>,
        dsa: Option<Secret>,
    ) -> Self {
        Replica {
            space,
            me,
            sign_key: PublicKey(crypto::sign_public(&sign)),
            sign,
            boxk,
            kem,
            dsa,
            old_box: Vec::new(),
            base: BTreeMap::new(),
            log: BTreeMap::new(),
            certs: BTreeMap::new(),
            backup_key: None,
            last_backup: None,
            pending: BTreeMap::new(),
            known: BTreeMap::new(),
            lamport: 0,
            state: State::default(),
            sending: None,
            receiving: BTreeMap::new(),
            chain_seen: BTreeMap::new(),
            rekey_due: false,
            asked: BTreeSet::new(),
            offered: BTreeSet::new(),
            speaks: BTreeMap::new(),
        }
    }

    /// Start a new space with this replica as its first member.
    pub fn found(person: &str, device: &str, now: u64, entropy: &mut impl Entropy) -> Self {
        let sign = Secret(entropy.bytes());
        let boxk = Secret(entropy.bytes());
        let sign_key = PublicKey(crypto::sign_public(&sign));
        let box_key = PublicKey(crypto::box_public(&boxk));
        let nonce: [u8; 16] = entropy.bytes();
        let kem = KemSecret::new(entropy);
        let kem_key = Some(KemKey(crypto::kem_public(&kem)));
        let dsa = Secret(entropy.bytes());
        let dsa_key = Some(DsaKey(crypto::dsa_public(&dsa)));
        let space = space_id(&sign_key, &nonce, dsa_key.as_ref());
        let mut r = Replica::blank(space, ReplicaId(entropy.bytes()), sign, boxk, Some(kem), Some(dsa));
        r.author(
            OpBody::Genesis {
                sign_key,
                box_key,
                nonce,
                person: PersonId(entropy.bytes()),
                name: person.into(),
                device: device.into(),
                kem_key,
                dsa_key,
            },
            now,
        );
        r
    }

    /// Admit the device whose invite was scanned, and make the welcome file
    /// to send it (SPEC.md §7.4). `person` says whose device it is when that
    /// person is already in the space; `None` adds the invite's name as a
    /// new person.
    ///
    /// Admitting the same invite again changes nothing and makes a fresh
    /// welcome, in case the first was lost.
    pub fn admit(
        &mut self,
        invite: &Invite,
        person: Option<PersonId>,
        now: u64,
        entropy: &mut impl Entropy,
    ) -> Result<Vec<u8>, ReceiveError> {
        if !self.is_member() {
            return Err(ReceiveError::NotAMember);
        }
        match self.state.replicas.get(&invite.replica) {
            Some(held) if held.sign_key != invite.sign_key => {
                return Err(ReceiveError::KeyMismatch(invite.replica));
            }
            Some(held) if held.removed.is_some() => return Err(ReceiveError::Removed(invite.replica)),
            Some(_) => {}
            None => {
                // A device with the longer key is the moment for this one
                // to gain its own, if every member's app can read it. One
                // without is running an older app, and is not given a
                // space it could not read on that account.
                if invite.kem_key.is_some() && self.lacks_second_keys() && self.hybrid_ok() {
                    self.gain_second_keys(now, entropy);
                }
                // Its longer key goes in only if every member's app can
                // read an op that carries one; otherwise the newcomer
                // announces it itself once they can (SPEC.md §7.9).
                let kem_key = invite.kem_key.filter(|_| self.hybrid_ok());
                let dsa_hash = invite.dsa_hash.filter(|_| self.hybrid_ok());
                self.author(
                    OpBody::AddReplica {
                        replica: invite.replica,
                        sign_key: invite.sign_key,
                        box_key: invite.box_key,
                        person: person.unwrap_or_else(|| PersonId(entropy.bytes())),
                        name: invite.person.clone(),
                        device: invite.device.clone(),
                        kem_key,
                        dsa_hash,
                    },
                    now,
                );
                if invite.kem_key.is_some() {
                    // Only an app that speaks this level shows such a code.
                    let spoken = self.speaks.entry(invite.replica).or_insert(0);
                    *spoken = (*spoken).max(3);
                }
                self.note_weak_peers();
            }
        }
        Ok(self.welcome(invite, now, entropy))
    }

    /// Remove a device from the space (SPEC.md §7.5). It keeps what it
    /// already has; it is sent nothing more, and nothing more is accepted
    /// from it.
    pub fn remove(&mut self, replica: ReplicaId, now: u64) -> Result<(), ReceiveError> {
        if !self.is_member() {
            return Err(ReceiveError::NotAMember);
        }
        if replica == self.me {
            return Err(ReceiveError::CannotRemoveSelf);
        }
        match self.state.replicas.get(&replica) {
            None => return Err(ReceiveError::UnknownSender(replica)),
            Some(info) if info.removed.is_some() => return Ok(()),
            Some(_) => {}
        }
        let upto = self.level(replica);
        self.author(OpBody::DelReplica { replica, upto }, now);
        self.after_membership_change();
        Ok(())
    }

    pub fn rename_person(&mut self, person: PersonId, name: &str, now: u64) {
        self.author(OpBody::SetPerson { person, name: name.into() }, now);
    }

    /// Replace this replica's box key. The old one is kept until every
    /// member is known to have seen the change.
    ///
    /// The new key has an ML-KEM half if the old one had, or if every
    /// member's app can now read an op that carries one (SPEC.md §7.9).
    pub fn rotate_box_key(&mut self, now: u64, entropy: &mut impl Entropy) {
        let fresh = Secret(entropy.bytes());
        let box_key = PublicKey(crypto::box_public(&fresh));
        let fresh_kem = (self.kem.is_some() || self.hybrid_ok()).then(|| KemSecret::new(entropy));
        let kem_key = fresh_kem.as_ref().map(|k| KemKey(crypto::kem_public(k)));
        let old = std::mem::replace(&mut self.boxk, fresh);
        let old_kem = std::mem::replace(&mut self.kem, fresh_kem);
        let replaced_at = self.author(OpBody::SetBoxKey { box_key, kem_key }, now).seq;
        self.old_box.push(OldBox { replaced_at, key: old, kem: old_kem });
        self.forget_old_box_keys();
    }

    /// Whether this replica has yet to gain the ML-KEM half of its box key
    /// or to announce its ML-DSA signing key.
    pub(crate) fn lacks_second_keys(&self) -> bool {
        self.kem.is_none() || !self.signs_both()
    }

    /// Whether this replica's ML-DSA key is announced, and so in use.
    pub fn signs_both(&self) -> bool {
        self.dsa.is_some() && self.state.replicas.get(&self.me).is_some_and(|info| info.dsa_key.is_some())
    }

    /// Announce this replica's ML-DSA key, and give its box key an ML-KEM
    /// half, whichever of the two it lacks. Only when every member's app
    /// can read the ops that say so.
    pub(crate) fn gain_second_keys(&mut self, now: u64, entropy: &mut impl Entropy) {
        if !self.signs_both() {
            let seed = self.dsa.get_or_insert_with(|| Secret(entropy.bytes())).clone();
            self.author(OpBody::SetSignKey { dsa_key: DsaKey(crypto::dsa_public(&seed)) }, now);
        }
        if self.kem.is_none() {
            self.rotate_box_key(now, entropy);
        }
    }

    /// Whether an op carrying an ML-KEM key can be read by every member:
    /// either the space already holds one, or no member's app is older
    /// than this level.
    pub(crate) fn hybrid_ok(&self) -> bool {
        self.state.level() >= 3 || self.peers().into_iter().all(|r| self.speaks(r) >= 3)
    }

    /// The members whose box key has no ML-KEM half yet.
    pub fn weak_peers(&self) -> Vec<ReplicaId> {
        self.peers().into_iter().filter(|r| self.box_of(*r).is_some_and(|(_, kem)| kem.is_none())).collect()
    }

    /// Whether this replica's own box key has its ML-KEM half.
    pub fn has_kem(&self) -> bool {
        self.kem.is_some()
    }

    /// While any member's box key has no ML-KEM half, every chain key is
    /// liable to be handed over under X25519 alone: by this replica, or by
    /// whoever welcomes a newcomer. The sending chain is marked, to be
    /// replaced once nobody is in that position.
    pub(crate) fn note_weak_peers(&mut self) {
        if !self.weak_peers().is_empty() {
            if let Some(chain) = &mut self.sending {
                chain.pq = false;
            }
        }
    }

    /// Drop replaced box keys nobody can still be sealing to.
    fn forget_old_box_keys(&mut self) {
        let (me, peers) = (self.me, self.peers());
        let known = &self.known;
        self.old_box.retain(|old| {
            !peers.iter().all(|p| known.get(p).is_some_and(|k| k.vector.get(me) >= old.replaced_at))
        });
    }

    /// How many replaced box keys are still held.
    pub fn old_box_keys(&self) -> usize {
        self.old_box.len()
    }

    /// What a joining device scans to know which space it is joining.
    pub fn card(&self) -> Card {
        let (person, device) = self.label(self.me).unwrap_or(("?", "?"));
        Card {
            space: self.space,
            replica: self.me,
            sign_key: self.sign_key,
            person: person.to_string(),
            device: device.to_string(),
            dsa_hash: self.dsa_key(self.me).map(|key| KeyHash(crypto::sha256(&[&key.0]))),
        }
    }
    pub fn space(&self) -> SpaceId {
        self.space
    }
    pub fn id(&self) -> ReplicaId {
        self.me
    }
    pub fn state(&self) -> &State {
        &self.state
    }
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// False once this replica has learned of its own removal.
    pub fn is_member(&self) -> bool {
        self.state.replicas.get(&self.me).is_some_and(|i| i.removed.is_none())
    }

    pub fn person(&self, r: ReplicaId) -> Option<PersonId> {
        self.state.replicas.get(&r).map(|i| i.person)
    }

    /// Person and device label of any replica ever admitted, or named in
    /// history carried over from a backup.
    pub fn label(&self, r: ReplicaId) -> Option<(&str, &str)> {
        let Some(info) = self.state.replicas.get(&r) else { return self.state.former(r) };
        Some((self.state.people.get(&info.person).map_or("?", String::as_str), &info.device))
    }

    /// Signing and box public keys of anyone ever admitted.
    /// A replica's announced ML-DSA key, and the seq of its own from which
    /// its second signature is required.
    pub(crate) fn dsa_key(&self, r: ReplicaId) -> Option<DsaKey> {
        self.state.replicas.get(&r).and_then(|info| info.dsa_key)
    }

    /// Whether a replica was let in under the hash of an ML-DSA key it has
    /// yet to show.
    pub(crate) fn dsa_owed(&self, r: ReplicaId) -> bool {
        self.state.replicas.get(&r).is_some_and(|info| info.dsa_hash.is_some() && info.dsa_key.is_none())
    }

    pub(crate) fn dsa_from(&self, r: ReplicaId) -> u64 {
        self.state.replicas.get(&r).map_or(0, |info| info.dsa_from)
    }

    /// Where to seal a key for a replica: both halves of its box key.
    pub(crate) fn box_of(&self, r: ReplicaId) -> Option<(PublicKey, Option<KemKey>)> {
        self.state.replicas.get(&r).map(|info| (info.box_key, info.kem_key))
    }

    pub(crate) fn keys(&self, r: ReplicaId) -> Option<(PublicKey, PublicKey)> {
        self.state.replicas.get(&r).map(|info| (info.sign_key, info.box_key))
    }

    /// The signing key of a current member, whose bundles are accepted.
    pub(crate) fn sender_key(&self, r: ReplicaId) -> Result<PublicKey, ReceiveError> {
        match self.state.replicas.get(&r) {
            None => Err(ReceiveError::UnknownSender(r)),
            Some(info) if info.removed.is_some() => Err(ReceiveError::Removed(r)),
            Some(info) => Ok(info.sign_key),
        }
    }

    /// This replica's level vector.
    pub fn have(&self) -> LevelVector {
        let mut v = LevelVector::default();
        for r in self.authors() {
            v.raise(r, self.level(r));
        }
        v
    }

    fn authors(&self) -> BTreeSet<ReplicaId> {
        self.log.keys().chain(self.base.keys()).copied().collect()
    }

    fn folded(&self, r: ReplicaId) -> u64 {
        self.base.get(&r).map_or(0, |m| m.seq)
    }

    pub(crate) fn level(&self, r: ReplicaId) -> u64 {
        self.folded(r) + self.log.get(&r).map_or(0, |ops| ops.len() as u64)
    }

    /// How many ops are still held one by one.
    pub fn log_len(&self) -> usize {
        self.log.values().map(Vec::len).sum()
    }

    /// Every other current member.
    pub fn peers(&self) -> BTreeSet<ReplicaId> {
        self.state
            .replicas
            .iter()
            .filter(|(&r, info)| r != self.me && info.removed.is_none())
            .map(|(&r, _)| r)
            .collect()
    }

    // ---- authoring -------------------------------------------------------

    /// Record and sign a new local change.
    pub fn author(&mut self, body: OpBody, now: u64) -> &Op {
        let me = self.me;
        self.lamport += 1;
        let op = Op { replica: me, seq: self.level(me) + 1, lamport: self.lamport, wall: now, body };
        let bytes = to_cbor(&op);
        let sig = crypto::sign(&self.sign, OP_DOMAIN, &[&self.space.0, &bytes]);
        // The second signature, on an op that decides membership, from
        // the op that brings this replica's ML-DSA key onwards.
        let brings = matches!(op.body, OpBody::Genesis { dsa_key: Some(_), .. } | OpBody::SetSignKey { .. });
        let dsa_sig = match &self.dsa {
            Some(dsa) if State::is_membership(&op) && (brings || self.signs_both()) => {
                Some(Blob(crypto::dsa_sign(dsa, OP_DOMAIN, &[&self.space.0, &bytes])))
            }
            _ => None,
        };
        self.state.apply(&op);
        let ops = self.log.entry(me).or_default();
        ops.push(Entry { op, signed: SignedOp { bytes: Blob(bytes), sig: Signature(sig), dsa_sig } });
        &ops.last().expect("just pushed").op
    }

    fn heads(&self, item: ItemId, field: &str) -> Vec<Stamp> {
        self.state
            .item(item)
            .and_then(|it| it.field(field))
            .map(|f| f.heads())
            .unwrap_or_default()
    }

    pub fn set_field(&mut self, item: ItemId, field: &str, value: Value, now: u64) {
        let prev = self.heads(item, field);
        self.author(OpBody::SetField { item, field: field.into(), value, prev }, now);
    }

    pub fn del_field(&mut self, item: ItemId, field: &str, now: u64) {
        let prev = self.heads(item, field);
        self.author(OpBody::DelField { item, field: field.into(), prev }, now);
    }

    pub fn set_type(&mut self, item: ItemId, item_type: &str, now: u64) {
        self.author(OpBody::SetType { item, item_type: item_type.into() }, now);
    }

    /// Attach a file to an item. The caller keeps the bytes; `hash` is
    /// their SHA-256.
    pub fn attach(&mut self, item: ItemId, hash: BlobId, name: &str, size: u64, mime: &str, now: u64) {
        // Made here, so it goes with the op that tells of it, once.
        self.offered.remove(&hash);
        self.author(OpBody::AddBlobRef { item, hash, name: name.into(), size, mime: mime.into() }, now);
    }

    /// Take a file off an item.
    pub fn detach(&mut self, item: ItemId, hash: BlobId, now: u64) {
        let adds = self.state.item(item).map(|it| it.file_adds(hash)).unwrap_or_default();
        self.author(OpBody::DelBlobRef { item, hash, adds }, now);
    }

    pub fn del_item(&mut self, item: ItemId, now: u64) {
        let seen = self.have();
        self.author(OpBody::DelItem { item, seen }, now);
    }

    // ---- sending ---------------------------------------------------------

    /// Build the contents of a bundle for the given replicas, or for every
    /// current member.
    ///
    /// It carries every op held that a target has not acknowledged, so a
    /// bundle that never arrives is covered by the next one (§5.3).
    pub fn bundle(&self, targets: Option<&BTreeSet<ReplicaId>>, now: u64) -> Bundle {
        let all;
        let targets = match targets {
            Some(t) => t,
            None => {
                all = self.peers();
                &all
            }
        };
        let mut ops = Vec::new();
        let mut too_far_behind = false;
        for author in self.authors() {
            // A replica always has its own ops, so it never needs them back.
            let start = targets
                .iter()
                .filter(|&&t| t != author)
                .map(|t| self.known.get(t).map_or(0, |k| k.vector.get(author)))
                .min();
            let start = match start {
                Some(s) => s,
                // The author is the only target.
                None if !targets.is_empty() => continue,
                // Nobody known yet: send everything.
                None => 0,
            };
            let folded = self.folded(author);
            too_far_behind |= start < folded;
            if let Some(held) = self.log.get(&author) {
                ops.extend(held.iter().skip(start.saturating_sub(folded) as usize).map(|e| e.signed.clone()));
            }
        }
        let snapshot = too_far_behind.then(|| self.snapshot());
        let needs = ops
            .iter()
            .filter_map(|signed: &SignedOp| from_cbor::<Op>(&signed.bytes.0))
            .map(|op| op.body.level())
            .chain(snapshot.iter().map(|s| s.content.level()))
            .max()
            .unwrap_or(1);
        Bundle {
            space: self.space,
            sender: self.me,
            created: now,
            have: self.have(),
            known: self.known.iter().map(|(&r, k)| (r, k.vector.clone())).collect(),
            chains: self.receiving.iter().map(|(&r, c)| (r, c.generation)).collect(),
            ops,
            snapshot,
            blobs: Vec::new(),
            wants: Vec::new(),
            speaks: LEVEL,
            needs,
        }
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot {
            base: self.base.clone(),
            content: self.state.content(),
            certs: self.certs.values().map(|e| e.signed.clone()).collect(),
        }
    }

    /// Fold away every op that all current members are known to hold
    /// (SPEC.md §5.6). Their effect stays in the data; the ops themselves
    /// are dropped, except those that decide membership, which are kept
    /// with their signatures. Returns how many were folded.
    pub fn compact(&mut self) -> usize {
        let peers = self.peers();
        let mut folded = 0;
        for author in self.authors() {
            let stable = peers
                .iter()
                .filter(|&&p| p != author)
                .map(|p| self.known.get(p).map_or(0, |k| k.vector.get(author)))
                .min()
                .unwrap_or(u64::MAX)
                .min(self.level(author));
            let from = self.folded(author);
            if stable <= from {
                continue;
            }
            let held = self.log.get_mut(&author).expect("level is above the fold");
            let gone: Vec<Entry> = held.drain(..(stable - from) as usize).collect();
            let last = gone.last().expect("at least one").op.lamport;
            self.base.insert(author, Mark { seq: stable, lamport: last });
            folded += gone.len();
            for entry in gone {
                if State::is_membership(&entry.op) {
                    self.certs.insert((author, entry.op.seq), entry);
                }
            }
        }
        self.log.retain(|_, held| !held.is_empty());
        folded
    }

    /// Check and apply the membership ops that came with a snapshot.
    /// Returns those whose author is not (yet) known.
    fn take_certs<'a>(
        &mut self,
        certs: Vec<&'a SignedOp>,
        base: &BTreeMap<ReplicaId, Mark>,
    ) -> Result<Vec<&'a SignedOp>, ReceiveError> {
        // An op's author may be admitted by another op in the same list.
        // Each author's are taken in the order it made them, so that the
        // op announcing its ML-DSA key is met before those signed with it.
        let mut todo = certs;
        let place = |signed: &&SignedOp| from_cbor::<Op>(&signed.bytes.0).map(|op| (op.replica, op.seq));
        todo.sort_by_key(place);
        loop {
            let mut left = Vec::new();
            for &signed in &todo {
                let op: Op = from_cbor(&signed.bytes.0)
                    .ok_or(ReceiveError::BadOp { replica: ReplicaId([0; 16]), seq: 0 })?;
                let bad = ReceiveError::BadOp { replica: op.replica, seq: op.seq };
                if !State::is_membership(&op) || op.seq == 0 {
                    return Err(bad);
                }
                let id = (op.replica, op.seq);
                // Not covered by the snapshot, or held already.
                let ahead = op.seq > base.get(&op.replica).map_or(0, |m| m.seq);
                let in_log = op.seq > self.folded(op.replica) && op.seq <= self.level(op.replica);
                if ahead || in_log || self.certs.contains_key(&id) {
                    continue;
                }
                let Some(key) = self.author_key(&op) else {
                    left.push(signed);
                    continue;
                };
                crypto::verify(&key.0, OP_DOMAIN, &[&self.space.0, &signed.bytes.0], &signed.sig.0)
                    .map_err(|_| ReceiveError::BadSignature { replica: op.replica, seq: op.seq })?;
                self.check_admission(&op)?;
                self.check_second_signature(&op, signed)?;
                self.lamport = self.lamport.max(op.lamport);
                self.state.apply(&op);
                self.certs.insert(id, Entry { op, signed: signed.clone() });
            }
            let stuck = left.len() == todo.len();
            todo = left;
            if stuck || todo.is_empty() {
                return Ok(todo);
            }
        }
    }

    /// Take in a snapshot. Membership ops are checked like any other op;
    /// the rest is merged as given. Returns membership ops that could not
    /// be checked yet, to try again once the bundle's own ops are in.
    fn adopt<'a>(&mut self, snapshot: &'a Snapshot) -> Result<Vec<&'a SignedOp>, ReceiveError> {
        let unchecked = self.take_certs(snapshot.certs.iter().collect(), &snapshot.base)?;
        self.state.merge_content(&snapshot.content);
        self.lamport = self.lamport.max(snapshot.content.max_lamport());
        for (&author, &mark) in &snapshot.base {
            if author == self.me || mark.seq <= self.level(author) {
                continue;
            }
            // Jump: everything up to the mark is now in the data.
            self.log.remove(&author);
            self.base.insert(author, mark);
            self.lamport = self.lamport.max(mark.lamport);
            self.pending.retain(|&(r, seq), _| r != author || seq > mark.seq);
            let mut seq = mark.seq;
            while let Some(waiting) = self.pending.remove(&(author, seq + 1)) {
                self.append(waiting)?;
                seq += 1;
            }
        }
        Ok(unchecked)
    }

    // ---- receiving -------------------------------------------------------

    /// Merge the contents of a bundle. All or nothing: on error this replica
    /// is unchanged. Receiving the same contents again changes nothing.
    pub fn receive(&mut self, bundle: &Bundle) -> Result<Receipt, ReceiveError> {
        if bundle.space != self.space {
            return Err(ReceiveError::WrongSpace);
        }
        if bundle.sender == self.me {
            return Err(ReceiveError::OwnBundle);
        }
        if bundle.needs > LEVEL {
            return Err(ReceiveError::Newer(bundle.needs));
        }
        match self.sender_key(bundle.sender) {
            Ok(_) => self.merge(bundle, true),
            // A removed device is heard out in one case only: when what it
            // brings shows that its removal does not stand (two devices
            // removed each other, and this one had heard only one side).
            Err(ReceiveError::Removed(r)) => {
                let mut trial = self.clone();
                // Only its signed ops are looked at, never a snapshot.
                let receipt = trial.merge(bundle, false).map_err(|_| ReceiveError::Removed(r))?;
                trial.sender_key(r)?;
                *self = trial;
                Ok(receipt)
            }
            // A device this one has not heard of is heard out when what it
            // brings shows it was let in: the op that admitted it, signed
            // by a member, is among them (SPEC.md §7.4). That is how the
            // others learn of a device that has taken over from one that
            // is gone. Only its signed ops are looked at, never a snapshot.
            Err(ReceiveError::UnknownSender(r)) => {
                let mut trial = self.clone();
                let receipt = trial.merge(bundle, false).map_err(|_| ReceiveError::UnknownSender(r))?;
                trial.sender_key(r)?;
                *self = trial;
                Ok(receipt)
            }
            Err(e) => Err(e),
        }
    }

    /// `receive` without the check that the sender is a member: a joining
    /// device learns who the members are from the bundle itself.
    pub(crate) fn merge(&mut self, bundle: &Bundle, snapshots: bool) -> Result<Receipt, ReceiveError> {
        // Something in it is beyond this app: said so, before anything is
        // looked at that might not be understood (SPEC.md §6.1).
        if bundle.needs > LEVEL {
            return Err(ReceiveError::Newer(bundle.needs));
        }
        let mut next = self.clone();
        next.speaks.insert(bundle.sender, bundle.speaks.max(1));
        let mut receipt = Receipt { sender: Some(bundle.sender), ..Receipt::default() };
        let mut unchecked = Vec::new();
        if let (Some(snapshot), true) = (&bundle.snapshot, snapshots) {
            unchecked = next.adopt(snapshot)?;
            receipt.snapshot = true;
        }

        // An op can only be checked once its author has been admitted, and
        // the admission may be later in the same bundle. Go round until
        // nothing more can be done.
        let mut todo: Vec<&SignedOp> = bundle.ops.iter().collect();
        loop {
            let mut left = Vec::new();
            for &signed in &todo {
                match next.ingest(signed, true, &mut receipt)? {
                    Ingest::UnknownAuthor => left.push(signed),
                    Ingest::Duplicate => receipt.duplicates += 1,
                    Ingest::Applied | Ingest::Parked => {}
                }
            }
            let stuck = left.len() == todo.len();
            todo = left;
            if stuck || todo.is_empty() {
                break;
            }
        }
        receipt.unknown_author = todo.len() as u64;
        if let Some(snapshot) = &bundle.snapshot {
            // Whatever is still unchecked was written by someone this
            // replica does not accept; their ops are dropped just below.
            next.take_certs(unchecked, &snapshot.base)?;
        }

        let me = next.me;
        let from = next.known.entry(bundle.sender).or_default();
        from.vector.merge(&bundle.have);
        from.heard = from.heard.max(Some(bundle.created));
        for (&r, vector) in &bundle.known {
            if r != me {
                next.known.entry(r).or_default().vector.merge(vector);
            }
        }
        // Taken as stated, not as a high-water mark: a peer that has dropped
        // this replica's chain must be given the key again.
        next.chain_seen.insert(bundle.sender, bundle.chains.get(&me).copied().unwrap_or(0));

        next.drop_unadmitted();
        let gone = |r: &Replica| -> BTreeSet<ReplicaId> {
            r.state.replicas.iter().filter(|(_, i)| i.removed.is_some()).map(|(&id, _)| id).collect()
        };
        let (before, after) = (gone(self), gone(&next));
        if after != before {
            receipt.removed = after.difference(&before).copied().collect();
            next.after_membership_change();
        }
        next.forget_old_box_keys();
        next.note_weak_peers();

        receipt.waiting = next.pending.len() as u64;
        // Judged against the newest report from the sender, so an old bundle
        // arriving late does not make them look further behind than they are.
        let theirs = next.known.get(&bundle.sender).map(|k| k.vector.clone()).unwrap_or_default();
        receipt.sender_lacks = next
            .have()
            .iter()
            .filter(|&(r, _)| r != bundle.sender)
            .map(|(r, n)| n.saturating_sub(theirs.get(r)))
            .sum();
        *self = next;
        Ok(receipt)
    }

    /// A newly learned removal can show that a device was admitted by
    /// someone who no longer had the right. Its ops are then discarded, as
    /// they would have been had the removal been known first.
    fn drop_unadmitted(&mut self) {
        let me = self.me;
        // Content counts as well as ops: a snapshot brings the content of
        // everyone its sender accepts, and this replica may know that one
        // of them was let in by someone who no longer had the right.
        let mut held = self.authors();
        held.extend(self.state.turned_away());
        let out: Vec<ReplicaId> =
            held.into_iter().filter(|r| *r != me && !self.state.replicas.contains_key(r)).collect();
        if out.is_empty() {
            return;
        }
        for r in &out {
            self.log.remove(r);
            self.base.remove(r);
            self.receiving.remove(r);
            self.chain_seen.remove(r);
            self.known.remove(r);
            self.state.forget_author(*r);
        }
        self.pending.retain(|(r, _), _| !out.contains(r));
        self.certs.retain(|(r, _), _| !out.contains(r));
        // Their ops may have been what admitted someone else.
        self.drop_unadmitted();
    }

    /// The set of removed devices changed: stop using their chains, and
    /// start a new one of our own before sending anything else.
    fn after_membership_change(&mut self) {
        let current = self.peers();
        self.receiving.retain(|r, _| current.contains(r));
        self.chain_seen.retain(|r, _| current.contains(r));
        self.rekey_due = true;
    }

    /// The key that must have signed this op, if its author was admitted.
    fn author_key(&self, op: &Op) -> Option<PublicKey> {
        if let Some((sign_key, _)) = self.keys(op.replica) {
            return Some(sign_key);
        }
        // The founder's first op vouches for itself through the space id.
        match &op.body {
            OpBody::Genesis { sign_key, nonce, dsa_key, .. }
                if op.seq == 1 && space_id(sign_key, nonce, dsa_key.as_ref()) == self.space =>
            {
                Some(*sign_key)
            }
            _ => None,
        }
    }

    fn ingest(&mut self, signed: &SignedOp, verify: bool, receipt: &mut Receipt) -> Result<Ingest, ReceiveError> {
        let op: Op = from_cbor(&signed.bytes.0)
            .ok_or(ReceiveError::BadOp { replica: ReplicaId([0; 16]), seq: 0 })?;
        let bad = ReceiveError::BadOp { replica: op.replica, seq: op.seq };
        let clash = ReceiveError::Conflict { replica: op.replica, seq: op.seq };
        if op.seq == 0 || op.lamport == 0 {
            return Err(bad);
        }
        let held = self.level(op.replica);
        let folded = self.folded(op.replica);
        if op.seq <= folded {
            // Folded away: nothing to compare it with.
            return Ok(Ingest::Duplicate);
        }
        if op.seq <= held {
            return if self.log[&op.replica][(op.seq - folded) as usize - 1].signed == *signed {
                Ok(Ingest::Duplicate)
            } else {
                Err(clash)
            };
        }
        if let Some(existing) = self.pending.get(&(op.replica, op.seq)) {
            return if existing.signed == *signed { Ok(Ingest::Duplicate) } else { Err(clash) };
        }
        if verify {
            let Some(key) = self.author_key(&op) else { return Ok(Ingest::UnknownAuthor) };
            crypto::verify(&key.0, OP_DOMAIN, &[&self.space.0, &signed.bytes.0], &signed.sig.0)
                .map_err(|_| ReceiveError::BadSignature { replica: op.replica, seq: op.seq })?;
        }
        let author = op.replica;
        let entry = Entry { op, signed: signed.clone() };
        if entry.op.seq > held + 1 {
            self.pending.insert((author, entry.op.seq), entry);
            return Ok(Ingest::Parked);
        }
        let mut seq = entry.op.seq;
        self.append(entry)?;
        *receipt.applied.entry(author).or_default() += 1;
        // Release anything that was waiting for this op.
        while let Some(waiting) = self.pending.remove(&(author, seq + 1)) {
            self.append(waiting)?;
            *receipt.applied.entry(author).or_default() += 1;
            seq += 1;
        }
        Ok(Ingest::Applied)
    }

    /// Append the next op in an author's sequence.
    fn append(&mut self, entry: Entry) -> Result<(), ReceiveError> {
        let op = &entry.op;
        let bad = ReceiveError::BadOp { replica: op.replica, seq: op.seq };
        let last = match self.log.get(&op.replica).and_then(|ops| ops.last()) {
            Some(entry) => entry.op.lamport,
            None => self.base.get(&op.replica).map_or(0, |m| m.lamport),
        };
        if op.lamport <= last {
            return Err(bad);
        }
        self.check_admission(op)?;
        self.check_second_signature(op, &entry.signed)?;
        self.lamport = self.lamport.max(op.lamport);
        self.state.apply(op);
        self.log.entry(op.replica).or_default().push(entry);
        Ok(())
    }

    fn check_admission(&self, op: &Op) -> Result<(), ReceiveError> {
        // Only the founder's first op may be a founding op.
        if let OpBody::Genesis { sign_key, nonce, dsa_key, .. } = &op.body {
            if op.seq != 1 || space_id(sign_key, nonce, dsa_key.as_ref()) != self.space {
                return Err(ReceiveError::BadOp { replica: op.replica, seq: op.seq });
            }
        }
        // Nobody may be re-admitted under a different identity.
        let admits = match &op.body {
            OpBody::Genesis { sign_key, .. } => Some((op.replica, *sign_key)),
            OpBody::AddReplica { replica, sign_key, .. } => Some((*replica, *sign_key)),
            _ => None,
        };
        if let Some((replica, sign_key)) = admits {
            if self.keys(replica).is_some_and(|(held, _)| held != sign_key) {
                return Err(ReceiveError::KeyMismatch(replica));
            }
        }
        Ok(())
    }

    /// The ML-DSA signature on an op that decides membership
    /// (SPEC.md §7.9). Called as the op is about to be applied, with the
    /// author's earlier ops already in.
    ///
    /// - The founder's first op, when it carries an ML-DSA key, and any
    ///   `SetSignKey`, are signed with the key they carry.
    /// - A device let in under the hash of a key must announce that key
    ///   before anything else, and its `SetSignKey` must match.
    /// - A device from before may announce a key once. From that op on its
    ///   ops are held to it; the ones before stand on Ed25519 as they did.
    fn check_second_signature(&self, op: &Op, signed: &SignedOp) -> Result<(), ReceiveError> {
        let bad = ReceiveError::BadSignature { replica: op.replica, seq: op.seq };
        let held = self.state.replicas.get(&op.replica);
        if !State::is_membership(op) {
            // A device let in under the hash of a key says nothing at all
            // until it has shown the key.
            let silent = held.is_some_and(|info| info.dsa_hash.is_some() && info.dsa_key.is_none());
            return if silent { Err(bad) } else { Ok(()) };
        }
        let key = match &op.body {
            OpBody::Genesis { dsa_key, .. } => *dsa_key,
            OpBody::SetSignKey { dsa_key } => {
                match held.map(|info| (info.dsa_key, info.dsa_hash)) {
                    // Announced already: only the same key again.
                    Some((Some(known), _)) if known != *dsa_key => return Err(bad),
                    Some((None, Some(hash))) if hash.0 != crypto::sha256(&[&dsa_key.0]) => return Err(bad),
                    _ => {}
                }
                Some(*dsa_key)
            }
            _ => match held {
                Some(info) => match (info.dsa_key, info.dsa_hash) {
                    (Some(key), _) if op.seq >= info.dsa_from => Some(key),
                    (Some(_), _) => None,
                    // Bound to a key it has not yet shown.
                    (None, Some(_)) => return Err(bad),
                    (None, None) => None,
                },
                None => None,
            },
        };
        let Some(key) = key else { return Ok(()) };
        let sig = signed.dsa_sig.as_ref().ok_or(bad.clone())?;
        crypto::dsa_verify(&key.0, OP_DOMAIN, &[&self.space.0, &signed.bytes.0], &sig.0).map_err(|_| bad)
    }

    // ---- status ----------------------------------------------------------

    /// Highest level anyone has reported for a replica's own ops.
    fn reported(&self, r: ReplicaId) -> u64 {
        self.known.values().map(|k| k.vector.get(r)).max().unwrap_or(0).max(self.level(r))
    }

    /// The level of the format another member's app speaks, as far as is
    /// known: what it last said, or 1 if nothing has been heard from it or
    /// its app came before levels. A device with an ML-KEM key speaks at
    /// least the level that brought them.
    pub fn speaks(&self, r: ReplicaId) -> u32 {
        let said = self.speaks.get(&r).copied().unwrap_or(1);
        if self.box_of(r).is_some_and(|(_, kem)| kem.is_some()) { said.max(3) } else { said }
    }

    /// The members whose apps are not known to speak this app's level.
    pub fn older_peers(&self) -> Vec<ReplicaId> {
        self.peers_below(LEVEL)
    }

    /// The members whose apps are not known to speak `level`.
    pub fn peers_below(&self, level: u32) -> Vec<ReplicaId> {
        self.peers().into_iter().filter(|r| self.speaks(*r) < level).collect()
    }

    /// Whether every key that passes between the members of this space is
    /// sealed both ways, and every file signed both ways (SPEC.md §7.9):
    /// every device's box key has its ML-KEM half and every device has
    /// announced its ML-DSA key, this one included. `None` where there is nobody to
    /// pass a key to.
    pub fn sealed_both_ways(&self) -> Option<bool> {
        // A device let in under the hash of its key is held to that key
        // from the start, though the key itself comes with its first file.
        let signing =
            |r: &ReplicaId| self.state.replicas.get(r).is_some_and(|info| info.dsa_key.is_some() || info.dsa_hash.is_some());
        (!self.peers().is_empty())
            .then(|| self.has_kem() && self.weak_peers().is_empty() && self.signs_both() && self.peers().iter().all(signing))
    }

    pub fn status(&self) -> Vec<PeerStatus> {
        let have = self.have();
        let me = self.me;
        self.peers()
            .into_iter()
            .map(|r| {
                let empty = Known::default();
                let k = self.known.get(&r).unwrap_or(&empty);
                let (person, device) = self.label(r).unwrap_or(("?", "?"));
                PeerStatus {
                    replica: r,
                    person: person.to_string(),
                    device: device.to_string(),
                    has_of_mine: k.vector.get(me),
                    mine_total: self.level(me),
                    behind: have
                        .iter()
                        .filter(|&(a, _)| a != r)
                        .map(|(a, n)| n.saturating_sub(k.vector.get(a)))
                        .sum(),
                    have_of_theirs: self.level(r),
                    theirs_reported: self.reported(r),
                    heard: k.heard,
                }
            })
            .collect()
    }

    // ---- persistence -----------------------------------------------------

    /// Everything needed to restore this replica, private keys included.
    /// Not encrypted: at-rest protection is the caller's job for now.
    pub fn save(&self) -> Vec<u8> {
        to_cbor(&Saved {
            version: 3,
            space: self.space,
            me: self.me,
            sign: self.sign.clone(),
            boxk: self.boxk.clone(),
            kem: self.kem.clone(),
            dsa: self.dsa.clone(),
            old_box: self.old_box.clone(),
            base: self.base.clone(),
            state: self.state.clone(),
            certs: self.certs.values().map(|e| e.signed.clone()).collect(),
            log: self.log.values().flatten().map(|e| e.signed.clone()).collect(),
            pending: self.pending.values().map(|e| e.signed.clone()).collect(),
            known: self.known.clone(),
            sending: self.sending.clone(),
            receiving: self.receiving.clone(),
            chain_seen: self.chain_seen.clone(),
            rekey_due: self.rekey_due,
            asked: self.asked.clone(),
            offered: self.offered.clone(),
            speaks: self.speaks.clone(),
            backup_key: self.backup_key.clone(),
            last_backup: self.last_backup.clone(),
        })
    }

    pub fn load(bytes: &[u8]) -> Option<Self> {
        let saved: Saved = from_cbor(bytes)?;
        if saved.version != 3 {
            return None;
        }
        let mut r = Replica::blank(saved.space, saved.me, saved.sign, saved.boxk, saved.kem, saved.dsa);
        r.old_box = saved.old_box;
        r.base = saved.base;
        r.state = saved.state;
        r.state.resolve();
        r.lamport = r.state.max_lamport();
        for signed in &saved.certs {
            let op: Op = from_cbor(&signed.bytes.0)?;
            r.certs.insert((op.replica, op.seq), Entry { op, signed: signed.clone() });
        }
        // Already verified when first received, and already in the data:
        // applying an op twice changes nothing.
        let mut scratch = Receipt::default();
        for signed in saved.log.iter().chain(&saved.pending) {
            r.ingest(signed, false, &mut scratch).ok()?;
        }
        r.known = saved.known;
        r.sending = saved.sending;
        r.receiving = saved.receiving;
        r.chain_seen = saved.chain_seen;
        r.rekey_due = saved.rekey_due;
        r.asked = saved.asked;
        r.offered = saved.offered;
        r.speaks = saved.speaks;
        r.backup_key = saved.backup_key;
        r.last_backup = saved.last_backup;
        Some(r)
    }
}
