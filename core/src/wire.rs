//! The bundle as it travels: header, key hand-over, encrypted body
//! (SPEC.md §6 and §7.3).
//!
//! ```text
//! magic       4   "TDR1"
//! version     1
//! space hint  8   truncated hash of the space id
//! sender      16  replica id
//! generation  4   which of the sender's key chains      (big-endian)
//! counter     4   position on that chain                (big-endian)
//! nonce       24
//! key count   2                                         (big-endian)
//! keys        per entry: recipient 16, length 2, sealed chain key
//!             (to X25519 alone, or to X25519 and ML-KEM-768 together:
//!             §7.9; the recipient's key says which)
//! body        XChaCha20-Poly1305 over: signature 64, DEFLATE(CBOR(Bundle)),
//!             and, from a sender with an ML-DSA key, its ML-DSA-65
//!             signature 3309 over the same as the first (§7.9)
//! ```
//!
//! Everything before the body is authenticated as associated data and is
//! covered by the sender's signature.
//!
//! The welcome sent to a joining device (§7.4) is a different file:
//!
//! ```text
//! magic       4   "TDW1"
//! version     1
//! space hint  8
//! sender      16  the member who admitted the device
//! recipient   16  the joining device
//! body        sealed to the one-time pairing key (and the ML-KEM key in
//!             the invite, when it has one), with the header bound in:
//!             signature 64, DEFLATE(CBOR(Welcome)), and the member's
//!             ML-DSA-65 signature 3309 when it has such a key
//! ```
//!
//! The second signature comes after the compressed part so that an app
//! from before it, which stops reading where the compressed part ends,
//! still gets as far as seeing what level the file needs (§6.1).

use crate::crypto::{self, BoxPublic, BoxSecret, Entropy, Secret};
use crate::replica::{from_cbor, to_cbor, Chain};
use crate::ids::Blob;
use crate::{BlobId, Bundle, Card, Invite, Joining, Op, OpBody, ReceiveError, Receipt, Replica, ReplicaId, SpaceId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAGIC: &[u8; 4] = b"TDR1";
const VERSION: u8 = 1;
const FIXED: usize = 4 + 1 + 8 + 16 + 4 + 4 + 24 + 2;
const BUNDLE_DOMAIN: &str = "topdrawer/v1/bundle";
const WELCOME_MAGIC: &[u8; 4] = b"TDW1";
const WELCOME_HEADER: usize = 4 + 1 + 8 + 16 + 16;
const WELCOME_DOMAIN: &str = "topdrawer/v1/welcome";

/// What a joining device is given to start from.
#[derive(Serialize, Deserialize)]
struct Welcome {
    /// Everything the member holds: a snapshot of what it has folded away,
    /// and the ops it still has one by one.
    bundle: Bundle,
    /// Where each member's key chain has got to, the sender's own included.
    chains: BTreeMap<ReplicaId, Chain>,
}

/// Which kind of Top Drawer file this is, from its first bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Bundle,
    Welcome,
    /// Everything on one device, for the device that takes over from it.
    Move,
}

pub fn kind(bytes: &[u8]) -> Option<Kind> {
    match bytes.get(..4)? {
        m if m == MAGIC => Some(Kind::Bundle),
        m if m == WELCOME_MAGIC => Some(Kind::Welcome),
        m if m == MOVE_MAGIC => Some(Kind::Move),
        _ => None,
    }
}

// ---- moving to a new device (SPEC.md §7.8) ---------------------------------
//
// "TDM1", version 1, the new device's id 16; then a sealed box to its
// pairing key, with that header bound in, of DEFLATE(contents). What the
// contents are is the caller's business: here it is only kept from
// everyone but the device that showed the code.

const MOVE_MAGIC: &[u8; 4] = b"TDM1";
const MOVE_HEADER: usize = 4 + 1 + 16;
const MOVE_DOMAIN: &[u8] = b"topdrawer/v1/move\0";

/// Seal `contents` so that only the device that showed `invite` can read it.
pub fn seal_move(invite: &Invite, contents: &[u8], entropy: &mut impl Entropy) -> Vec<u8> {
    let mut out = Vec::with_capacity(MOVE_HEADER + contents.len());
    out.extend_from_slice(MOVE_MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&invite.replica.0);
    let plain = miniz_oxide::deflate::compress_to_vec(contents, 6);
    // An invite with a degenerate pairing key gets a file nobody can open.
    let sealed = crypto::seal(invite.pairing_box(), &out, &plain, entropy).unwrap_or_default();
    out.extend_from_slice(&sealed);
    out
}

impl Invite {
    /// Where a welcome or a move file for this device is sealed to.
    fn pairing_box(&self) -> BoxPublic<'_> {
        BoxPublic { x: &self.pairing_key.0, kem: self.kem_key.as_ref().map(|k| &k.0) }
    }
}

impl Joining {
    fn pairing_secret(&self) -> BoxSecret<'_> {
        BoxSecret { x: &self.pairing, kem: self.kem.as_ref() }
    }
}

/// What the old device shows once it has made the file, for the new one to
/// scan: it ties the file to the screen it was read from, as the card does
/// for a welcome.
pub fn move_check(file: &[u8]) -> [u8; 32] {
    crypto::sha256(&[MOVE_DOMAIN, file])
}

impl Joining {
    /// Open a file made by [`seal_move`] for this device. The caller must
    /// already have compared [`move_check`] with what was scanned.
    pub fn open_move(&self, file: &[u8]) -> Result<Vec<u8>, ReceiveError> {
        use ReceiveError::*;
        match kind(file) {
            Some(Kind::Move) if file.len() >= MOVE_HEADER => {}
            _ => return Err(NotABundle),
        }
        if file[4] != VERSION {
            return Err(UnsupportedVersion(file[4]));
        }
        let (header, sealed) = file.split_at(MOVE_HEADER);
        if header[5..21] != self.invite.replica.0 {
            return Err(NotThisWelcome);
        }
        let plain = crypto::unseal(self.pairing_secret(), header, sealed).map_err(|_| Forged)?;
        miniz_oxide::inflate::decompress_to_vec_with_limit(&plain, MAX_MOVE).map_err(|_| Forged)
    }
}
const TEXT_PREFIX: &str = "topdrawer:1:";

/// Start a fresh chain after this many bundles…
pub const REKEY_BUNDLES: u32 = 100;
/// …or once the chain is this old (30 days, in milliseconds).
pub const REKEY_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// How many missed bundles a receiver will step over to catch up.
pub const MAX_SKIP: u32 = 10_000;
const MAX_BODY: usize = 64 * 1024 * 1024;
/// A move file holds every attached file on the device.
const MAX_MOVE: usize = 1024 * 1024 * 1024;
/// The most attached-file bytes put in one bundle. What does not fit is
/// asked for by the receiver and goes in a later one (SPEC.md §5.7).
pub const BLOB_BUDGET: usize = 24 * 1024 * 1024;

/// Where attached files are kept. The core holds only their hashes; the
/// bytes are the caller's to store.
pub trait Blobs {
    fn has(&self, id: &BlobId) -> bool;
    fn get(&self, id: &BlobId) -> Option<Vec<u8>>;
    fn put(&mut self, id: BlobId, bytes: &[u8]);
}

/// For a caller with no attached files: none are sent, asked for or kept.
pub struct NoBlobs;

impl Blobs for NoBlobs {
    fn has(&self, _: &BlobId) -> bool {
        true
    }
    fn get(&self, _: &BlobId) -> Option<Vec<u8>> {
        None
    }
    fn put(&mut self, _: BlobId, _: &[u8]) {}
}

fn space_hint(space: &SpaceId) -> [u8; 8] {
    crypto::sha256(&[b"topdrawer/v1/space-hint\0", &space.0])[..8].try_into().expect("8 of 32")
}

fn seal_context(space: &SpaceId, sender: ReplicaId, to: ReplicaId, generation: u32, counter: u32) -> Vec<u8> {
    let mut c = Vec::with_capacity(56);
    c.extend_from_slice(&space.0);
    c.extend_from_slice(&sender.0);
    c.extend_from_slice(&to.0);
    c.extend_from_slice(&generation.to_be_bytes());
    c.extend_from_slice(&counter.to_be_bytes());
    c
}

/// The text form of a bundle, for transports that only carry text.
pub fn to_text(bundle: &[u8]) -> String {
    format!("{TEXT_PREFIX}{}", crypto::b64_encode(bundle))
}

/// Accept either form: returns the binary bundle.
pub fn from_any(input: &[u8]) -> Option<Vec<u8>> {
    if kind(input).is_some() {
        return Some(input.to_vec());
    }
    let text = std::str::from_utf8(input).ok()?.trim();
    crypto::b64_decode(text.strip_prefix(TEXT_PREFIX)?)
}

struct Header<'a> {
    hint: [u8; 8],
    sender: ReplicaId,
    generation: u32,
    counter: u32,
    nonce: [u8; 24],
    keys: Vec<(ReplicaId, &'a [u8])>,
    /// The header bytes, as authenticated.
    raw: &'a [u8],
    body: &'a [u8],
}

fn parse(bytes: &[u8]) -> Result<Header<'_>, ReceiveError> {
    use ReceiveError::NotABundle;
    if bytes.len() < FIXED || &bytes[..4] != MAGIC {
        return Err(NotABundle);
    }
    if bytes[4] != VERSION {
        return Err(ReceiveError::UnsupportedVersion(bytes[4]));
    }
    let be32 = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    let count = u16::from_be_bytes([bytes[FIXED - 2], bytes[FIXED - 1]]) as usize;
    let mut at = FIXED;
    let mut keys = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let head = bytes.get(at..at + 18).ok_or(NotABundle)?;
        let to = ReplicaId(head[..16].try_into().expect("16 bytes"));
        let len = u16::from_be_bytes([head[16], head[17]]) as usize;
        let sealed = bytes.get(at + 18..at + 18 + len).ok_or(NotABundle)?;
        keys.push((to, sealed));
        at += 18 + len;
    }
    Ok(Header {
        hint: bytes[5..13].try_into().expect("8 bytes"),
        sender: ReplicaId(bytes[13..29].try_into().expect("16 bytes")),
        generation: be32(29),
        counter: be32(33),
        nonce: bytes[37..61].try_into().expect("24 bytes"),
        keys,
        raw: &bytes[..at],
        body: &bytes[at..],
    })
}

/// What anyone holding a bundle file can read from it without a key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Visible {
    pub sender: ReplicaId,
    pub generation: u32,
    pub counter: u32,
    /// Replicas this bundle hands a chain key to.
    pub keys_for: Vec<ReplicaId>,
    pub body_len: usize,
}

pub fn inspect(bytes: &[u8]) -> Option<Visible> {
    let h = parse(bytes).ok()?;
    Some(Visible {
        sender: h.sender,
        generation: h.generation,
        counter: h.counter,
        keys_for: h.keys.iter().map(|(to, _)| *to).collect(),
        body_len: h.body.len(),
    })
}

impl Replica {
    /// Produce an encrypted, signed bundle file.
    ///
    /// This moves the key chain forward. Save the replica before letting the
    /// bytes out of the door: a key must never be used for two bundles.
    pub fn seal(&mut self, targets: Option<&BTreeSet<ReplicaId>>, now: u64, entropy: &mut impl Entropy) -> Vec<u8> {
        self.seal_with(targets, now, entropy, &NoBlobs)
    }

    /// [`Replica::seal`], with the attached files that should go too: each
    /// once with the op that attached it, and again whenever a member says
    /// it lacks it.
    pub fn seal_with(
        &mut self,
        targets: Option<&BTreeSet<ReplicaId>>,
        now: u64,
        entropy: &mut impl Entropy,
        blobs: &dyn Blobs,
    ) -> Vec<u8> {
        let me = self.me;
        let worn = self.sending.as_ref().is_some_and(|c| {
            c.counter >= REKEY_BUNDLES || now.saturating_sub(c.started) >= REKEY_MS
        });
        // Once every member's app can read them, this replica gains its
        // second keys (SPEC.md §7.9).
        let gain = self.lacks_second_keys() && self.hybrid_ok();
        if gain {
            // Announces the ML-DSA key and gives the box key its second half.
            self.gain_second_keys(now, entropy);
        }
        if worn {
            // The periodic change replaces the box key too, so a key sealed
            // to the old one stops being recoverable from this device.
            self.rotate_box_key(now, entropy);
        }
        // A chain whose key went out under X25519 alone is left behind as
        // soon as every member can be sent the next one sealed both ways.
        let strong = self.weak_peers().is_empty();
        let weak_chain = strong && !self.peers().is_empty() && self.sending.as_ref().is_some_and(|c| !c.pq);
        if worn || weak_chain || self.rekey_due || self.sending.is_none() {
            self.rekey(now, entropy);
        }
        let chain = self.sending.clone().expect("set above");

        let mut header = Vec::with_capacity(FIXED);
        header.extend_from_slice(MAGIC);
        header.push(VERSION);
        header.extend_from_slice(&space_hint(&self.space));
        header.extend_from_slice(&me.0);
        header.extend_from_slice(&chain.generation.to_be_bytes());
        header.extend_from_slice(&chain.counter.to_be_bytes());
        let nonce: [u8; 24] = entropy.bytes();
        header.extend_from_slice(&nonce);

        // Hand the chain key to every member not yet known to hold this
        // generation. Repeated until they report having it.
        let mut keys = Vec::new();
        for peer in self.peers() {
            if self.chain_seen.get(&peer) == Some(&chain.generation) {
                continue;
            }
            let Some((box_key, kem_key)) = self.box_of(peer) else { continue };
            let to = BoxPublic { x: &box_key.0, kem: kem_key.as_ref().map(|k| &k.0) };
            let context = seal_context(&self.space, me, peer, chain.generation, chain.counter);
            // A member with a degenerate key simply gets no entry.
            if let Ok(sealed) = crypto::seal(to, &context, &chain.key.0, entropy) {
                keys.push((peer, sealed));
            }
        }
        header.extend_from_slice(&(keys.len() as u16).to_be_bytes());
        for (peer, sealed) in &keys {
            header.extend_from_slice(&peer.0);
            header.extend_from_slice(&(sealed.len() as u16).to_be_bytes());
            header.extend_from_slice(sealed);
        }

        let mut bundle = self.bundle(targets, now);
        let live = self.state.live_blobs();
        let mut going: Vec<BlobId> = self.asked.iter().filter(|id| live.contains(id)).copied().collect();
        for signed in &bundle.ops {
            if let Some(Op { body: OpBody::AddBlobRef { hash, .. }, .. }) = from_cbor(&signed.bytes.0) {
                if live.contains(&hash) && !self.offered.contains(&hash) && !going.contains(&hash) {
                    going.push(hash);
                }
            }
        }
        let mut room = BLOB_BUDGET;
        for id in going {
            let Some(bytes) = blobs.get(&id).filter(|b| b.len() <= room) else { continue };
            room -= bytes.len();
            self.offered.insert(id);
            self.asked.remove(&id);
            bundle.blobs.push((id, Blob(bytes)));
        }
        self.asked.retain(|id| live.contains(id));
        bundle.wants = live.iter().filter(|id| !blobs.has(id)).copied().collect();
        let body = to_cbor(&bundle);
        let sig = crypto::sign(&self.sign, BUNDLE_DOMAIN, &[&header, &body]);
        let mut plain = Vec::with_capacity(64 + body.len() / 2 + crypto::DSA_SIGNATURE);
        plain.extend_from_slice(&sig);
        plain.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&body, 6));
        plain.extend_from_slice(&self.second_signature(BUNDLE_DOMAIN, &header, &body));

        let mut out = header;
        let cipher = crypto::encrypt(&crypto::bundle_key(&chain.key), &nonce, &out, &plain);
        out.extend_from_slice(&cipher);

        // Step the chain; the key just used is gone.
        self.sending = Some(Chain {
            generation: chain.generation,
            counter: chain.counter + 1,
            key: crypto::next_chain(&chain.key),
            started: chain.started,
            pq: chain.pq && strong,
        });
        out
    }

    /// This replica's ML-DSA signature over a file's header and contents,
    /// once its key is announced; nothing before.
    fn second_signature(&self, domain: &str, header: &[u8], body: &[u8]) -> Vec<u8> {
        match &self.dsa {
            Some(dsa) if self.signs_both() => crypto::dsa_sign(dsa, domain, &[header, body]),
            _ => Vec::new(),
        }
    }

    /// Abandon the current sending chain and start a new one. The next
    /// bundle hands the new key to every member.
    pub fn rekey(&mut self, now: u64, entropy: &mut impl Entropy) {
        let generation = self.sending.as_ref().map_or(1, |c| c.generation + 1);
        let pq = self.weak_peers().is_empty();
        self.sending = Some(Chain { generation, counter: 0, key: Secret(entropy.bytes()), started: now, pq });
        self.rekey_due = false;
    }

    /// Open a bundle file and merge it. All or nothing.
    pub fn open(&mut self, bytes: &[u8]) -> Result<Receipt, ReceiveError> {
        self.open_with(bytes, &mut NoBlobs)
    }

    /// [`Replica::open`], keeping the attached files the bundle carries.
    pub fn open_with(&mut self, bytes: &[u8], blobs: &mut dyn Blobs) -> Result<Receipt, ReceiveError> {
        use ReceiveError::*;
        let h = parse(bytes)?;
        if h.hint != space_hint(&self.space) {
            return Err(WrongSpace);
        }
        let me = self.me;
        if h.sender == me {
            return Err(OwnBundle);
        }
        // Opened on a copy: a signature can only be checked once what the
        // file carries has shown which key it should be under, and a file
        // that then fails must leave nothing behind.
        let mut trial = self.clone();
        let Some((sign_key, _)) = self.keys(h.sender) else {
            // Not heard of. Its file is kept only if what it carries shows
            // the sender was let in and the file is signed with the key it
            // was let in under.
            let receipt = trial.open_parsed(&h, None, blobs).map_err(|e| if matches!(e, Newer(_)) { e } else { UnknownSender(h.sender) })?;
            *self = trial;
            return Ok(receipt);
        };
        // Whatever goes wrong with a removed device's bundle, that it was
        // removed is the reason worth giving.
        let removed = self.sender_key(h.sender).is_err();
        let receipt = trial
            .open_parsed(&h, Some(sign_key), blobs)
            .map_err(|e| if removed && !matches!(e, Newer(_)) { Removed(h.sender) } else { e })?;
        *self = trial;
        Ok(receipt)
    }

    /// `sign_key` is the sender's, when this replica knows the sender. With
    /// `None` the signature is checked after merging, against the key the
    /// merged ops give the sender: the caller must be working on a copy.
    fn open_parsed(
        &mut self,
        h: &Header<'_>,
        sign_key: Option<crate::PublicKey>,
        blobs: &mut dyn Blobs,
    ) -> Result<Receipt, ReceiveError> {
        use ReceiveError::*;
        let me = self.me;

        // Find the chain position to start from.
        let held = self.receiving.get(&h.sender);
        let started = held.map_or(0, |c| c.started);
        let (position, mut key) = match held {
            Some(c) if c.generation == h.generation => (c.counter, c.key.clone()),
            Some(c) if c.generation > h.generation => return Err(Superseded(h.sender)),
            _ => {
                let sealed = h.keys.iter().find(|(to, _)| *to == me).ok_or(NoKey(h.sender))?.1;
                let context = seal_context(&self.space, h.sender, me, h.generation, h.counter);
                // It may have been sealed before the sender saw our newest box key.
                let opened = std::iter::once(BoxSecret { x: &self.boxk, kem: self.kem.as_ref() })
                    .chain(self.old_box.iter().rev().map(|old| BoxSecret { x: &old.key, kem: old.kem.as_ref() }))
                    .find_map(|k| crypto::unseal(k, &context, sealed).ok())
                    .ok_or(Forged)?;
                (h.counter, Secret(opened.try_into().map_err(|_| Forged)?))
            }
        };
        if h.counter < position {
            return Err(Superseded(h.sender));
        }
        if h.counter - position > MAX_SKIP {
            return Err(TooFarAhead(h.sender));
        }
        for _ in position..h.counter {
            key = crypto::next_chain(&key);
        }

        let plain = crypto::decrypt(&crypto::bundle_key(&key), &h.nonce, h.raw, h.body).map_err(|_| Forged)?;
        if plain.len() < 64 {
            return Err(Forged);
        }
        let sig: [u8; 64] = plain[..64].try_into().expect("length checked");
        // Anything after the compressed part is the second signature, and
        // is passed over here.
        let body = miniz_oxide::inflate::decompress_to_vec_with_limit(&plain[64..], MAX_BODY).map_err(|_| Forged)?;
        if let Some(key) = sign_key {
            crypto::verify(&key.0, BUNDLE_DOMAIN, &[h.raw, &body], &sig).map_err(|_| Forged)?;
        }
        let bundle: Bundle = from_cbor(&body).ok_or(NotABundle)?;
        if bundle.sender != h.sender {
            return Err(Forged);
        }
        // The second signature (SPEC.md §7.9). A sender known to have an
        // ML-DSA key must have signed with it, unless the file was made
        // before it had one: such a file is older than what is held.
        let second = |r: &Replica| -> Result<(), ReceiveError> {
            let Some(key) = r.dsa_key(h.sender) else { return Ok(()) };
            if bundle.have.get(h.sender) < r.dsa_from(h.sender) {
                return Err(Superseded(h.sender));
            }
            let at = plain.len().checked_sub(crypto::DSA_SIGNATURE).filter(|&at| at >= 64).ok_or(Forged)?;
            crypto::dsa_verify(&key.0, BUNDLE_DOMAIN, &[h.raw, &body], &plain[at..]).map_err(|_| Forged)
        };
        let known_before = self.dsa_key(h.sender).is_some();
        if known_before {
            second(self)?;
        }

        let mut receipt = self.receive(&bundle)?;
        if sign_key.is_none() {
            let key = self.sender_key(h.sender)?;
            crypto::verify(&key.0, BUNDLE_DOMAIN, &[h.raw, &body], &sig).map_err(|_| Forged)?;
        }
        if self.dsa_owed(h.sender) {
            // Let in under the hash of a key, and this file of its does
            // not show the key: not the device's own work.
            return Err(Forged);
        }
        if !known_before && bundle.have.get(h.sender) >= self.dsa_from(h.sender) {
            // This file is where the sender's ML-DSA key was learned, so
            // it is held to it. The caller is working on a copy.
            second(self)?;
        }
        // Only now, with everything verified and merged, move along the chain.
        self.receiving.insert(
            h.sender,
            Chain { generation: h.generation, counter: h.counter + 1, key: crypto::next_chain(&key), started, pq: false },
        );
        // Attached files: kept only if something here refers to them and
        // the bytes are what the hash says. What the sender lacks is noted,
        // to go in the next bundle made here.
        let live = self.state.live_blobs();
        for (id, bytes) in &bundle.blobs {
            if live.contains(id) && !blobs.has(id) && crypto::sha256(&[&bytes.0]) == id.0 {
                blobs.put(*id, &bytes.0);
                receipt.files += 1;
            }
        }
        self.asked.extend(bundle.wants.iter().filter(|id| live.contains(id)));
        Ok(receipt)
    }
}

fn welcome_header(space: &SpaceId, sender: ReplicaId, to: ReplicaId) -> Vec<u8> {
    let mut header = Vec::with_capacity(WELCOME_HEADER);
    header.extend_from_slice(WELCOME_MAGIC);
    header.push(VERSION);
    header.extend_from_slice(&space_hint(space));
    header.extend_from_slice(&sender.0);
    header.extend_from_slice(&to.0);
    header
}

impl Replica {
    /// The welcome file for a device this replica has admitted.
    pub(crate) fn welcome(&mut self, invite: &Invite, now: u64, entropy: &mut impl Entropy) -> Vec<u8> {
        if self.sending.is_none() || self.rekey_due {
            self.rekey(now, entropy);
        }
        if invite.kem_key.is_none() {
            // This welcome carries the chain keys under X25519 alone.
            if let Some(chain) = &mut self.sending {
                chain.pq = false;
            }
        }
        let mut chains = self.receiving.clone();
        chains.insert(self.me, self.sending.clone().expect("set above"));
        let header = welcome_header(&self.space, self.me, invite.replica);
        let mut bundle = self.bundle(Some(&BTreeSet::new()), now);
        bundle.snapshot = Some(self.snapshot());
        let body = to_cbor(&Welcome { bundle, chains });
        // The newcomer starts with all of this, so none of it need be sent again.
        let have = self.have();
        self.known.entry(invite.replica).or_default().vector.merge(&have);
        let sig = crypto::sign(&self.sign, WELCOME_DOMAIN, &[&header, &body]);
        let mut plain = Vec::with_capacity(64 + body.len() / 2 + crypto::DSA_SIGNATURE);
        plain.extend_from_slice(&sig);
        plain.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&body, 6));
        plain.extend_from_slice(&self.second_signature(WELCOME_DOMAIN, &header, &body));
        let mut out = header;
        // An invite with a degenerate pairing key gets a welcome nobody can open.
        let sealed = crypto::seal(invite.pairing_box(), &out, &plain, entropy).unwrap_or_default();
        out.extend_from_slice(&sealed);
        out
    }
}

impl Joining {
    /// Open the welcome from the member whose card was scanned, and become
    /// a replica. On success, destroy this `Joining`: the pairing key in it
    /// has done its job.
    pub fn accept(&self, member: &Card, welcome: &[u8]) -> Result<Replica, ReceiveError> {
        use ReceiveError::*;
        match kind(welcome) {
            Some(Kind::Welcome) if welcome.len() >= WELCOME_HEADER => {}
            _ => return Err(NotABundle),
        }
        if welcome[4] != VERSION {
            return Err(UnsupportedVersion(welcome[4]));
        }
        let (header, sealed) = welcome.split_at(WELCOME_HEADER);
        if header[5..13] != space_hint(&member.space) {
            return Err(WrongSpace);
        }
        if header[13..29] != member.replica.0 || header[29..45] != self.invite.replica.0 {
            return Err(NotThisWelcome);
        }
        let plain = crypto::unseal(self.pairing_secret(), header, sealed).map_err(|_| Forged)?;
        if plain.len() < 64 {
            return Err(Forged);
        }
        let sig: [u8; 64] = plain[..64].try_into().expect("length checked");
        let body = miniz_oxide::inflate::decompress_to_vec_with_limit(&plain[64..], MAX_BODY).map_err(|_| Forged)?;
        // The key scanned off the member's screen is what makes this trusted.
        crypto::verify(&member.sign_key.0, WELCOME_DOMAIN, &[header, &body], &sig).map_err(|_| Forged)?;
        let Welcome { bundle, chains } = from_cbor(&body).ok_or(NotABundle)?;
        if bundle.space != member.space || bundle.sender != member.replica {
            return Err(Forged);
        }

        let me = self.invite.replica;
        let created = bundle.created;
        let mut r = Replica::blank(member.space, me, self.sign.clone(), self.boxk.clone(), self.kem.clone(), self.dsa.clone());
        let receipt = r.merge(&bundle, true)?;
        // The history must be whole, must show the scanned member as a
        // member under the scanned key, and must show this device admitted.
        if receipt.unknown_author > 0 || receipt.waiting > 0 {
            return Err(Forged);
        }
        if r.sender_key(member.replica)? != member.sign_key {
            return Err(Forged);
        }
        if !r.is_member() || r.keys(me) != Some((self.invite.sign_key, self.invite.box_key)) {
            return Err(NotAMember);
        }
        // The member leaves the longer key out while some member's app is
        // too old to read it. Then this device has, for now, only the key
        // the others know of, and announces the longer one later.
        match r.box_of(me) {
            Some((_, None)) => r.kem = None,
            Some((_, kem)) if kem == self.invite.kem_key => {}
            _ => return Err(NotAMember),
        }
        // The member's second signature, when the code scanned off its
        // screen said it has an ML-DSA key: the key in the history must be
        // the one the code named, and must have signed this welcome.
        if let Some(named) = member.dsa_hash {
            let key = r.dsa_key(member.replica).ok_or(Forged)?;
            if crypto::sha256(&[&key.0]) != named.0 {
                return Err(Forged);
            }
            let at = plain.len().checked_sub(crypto::DSA_SIGNATURE).filter(|&at| at >= 64).ok_or(Forged)?;
            crypto::dsa_verify(&key.0, WELCOME_DOMAIN, &[header, &body], &plain[at..]).map_err(|_| Forged)?;
        }
        // This device's own ML-DSA key. If the member bound it to the hash
        // in the invite, it is announced here and now, before anything
        // else is made; if not, it waits like the ML-KEM half.
        let bound = r.state.replicas.get(&me).and_then(|info| info.dsa_hash);
        match (bound, &self.dsa) {
            (None, _) => {}
            (Some(hash), Some(dsa)) if Some(hash) == self.invite.dsa_hash => {
                r.author(OpBody::SetSignKey { dsa_key: crate::DsaKey(crypto::dsa_public(dsa)) }, created);
            }
            _ => return Err(NotAMember),
        }
        let peers = r.peers();
        r.receiving = chains.into_iter().filter(|(id, _)| peers.contains(id)).collect();
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ItemId, Value};

    struct Rng(u64);
    impl Entropy for Rng {
        fn fill(&mut self, buf: &mut [u8]) {
            for b in buf {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                *b = (self.0 >> 24) as u8;
            }
        }
    }

    /// Every member holds every sender's chain key, so encryption alone
    /// cannot say who made a bundle. The signature must.
    #[test]
    fn a_member_cannot_pass_a_bundle_off_as_another_members() {
        let mut e = Rng(0x1234_5678_9abc_def1);
        let mut bob = Replica::found("Bob", "phone", 1, &mut e);
        let join = |bob: &mut Replica, person: &str, device: &str, e: &mut Rng| {
            let joining = Joining::new(person, device, e);
            let welcome = bob.admit(joining.invite(), None, 2, e).unwrap();
            joining.accept(&bob.card(), &welcome).unwrap()
        };
        let mut bet = join(&mut bob, "Bobbette", "phone", &mut e);
        let mut tab = join(&mut bob, "Bob", "tablet", &mut e);
        let file = bob.seal(None, 3, &mut e);
        bet.open(&file).unwrap();
        tab.open(&file).unwrap();

        // Bobbette knows where Bob's chain is, and builds "his" next bundle.
        let chain = bet.receiving[&bob.id()].clone();
        let mut header = Vec::new();
        header.extend_from_slice(MAGIC);
        header.push(VERSION);
        header.extend_from_slice(&space_hint(&bet.space));
        header.extend_from_slice(&bob.id().0);
        header.extend_from_slice(&chain.generation.to_be_bytes());
        header.extend_from_slice(&chain.counter.to_be_bytes());
        let nonce = [7u8; 24];
        header.extend_from_slice(&nonce);
        header.extend_from_slice(&0u16.to_be_bytes());

        bet.set_field(ItemId([1; 16]), "a", Value::Text("not from Bob".into()), 4);
        let mut contents = bet.bundle(None, 4);
        contents.sender = bob.id();
        let body = to_cbor(&contents);
        let sig = crypto::sign(&bet.sign, BUNDLE_DOMAIN, &[&header, &body]);
        let mut plain = sig.to_vec();
        plain.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&body, 6));
        let mut forged = header.clone();
        forged.extend_from_slice(&crypto::encrypt(&crypto::bundle_key(&chain.key), &nonce, &header, &plain));

        let before = tab.save();
        assert_eq!(tab.open(&forged), Err(ReceiveError::Forged));
        assert_eq!(tab.save(), before);

        // The genuine next bundle from Bob still opens.
        let real = bob.seal(None, 5, &mut e);
        tab.open(&real).unwrap();
    }

    // ---- key handover both ways (SPEC.md §7.9) ---------------------------

    /// A founder as an app from before ML-KEM left it: X25519 only.
    fn old_founder(e: &mut Rng) -> Replica {
        let sign = Secret(e.bytes());
        let boxk = Secret(e.bytes());
        let sign_key = crate::PublicKey(crypto::sign_public(&sign));
        let nonce: [u8; 16] = e.bytes();
        let space = SpaceId(crypto::sha256(&[b"topdrawer/v1/space\0", &sign_key.0, &nonce])[..16].try_into().unwrap());
        let mut r = Replica::blank(space, ReplicaId(e.bytes()), sign, boxk.clone(), None, None);
        r.author(
            OpBody::Genesis {
                sign_key,
                box_key: crate::PublicKey(crypto::box_public(&boxk)),
                nonce,
                person: crate::PersonId(e.bytes()),
                name: "Bob".into(),
                device: "phone".into(),
                kem_key: None,
                dsa_key: None,
            },
            1,
        );
        r
    }

    /// A joining device as an older app makes it: no ML-KEM key, and the
    /// older form of code.
    fn old_joining(person: &str, device: &str, e: &mut Rng) -> Joining {
        let mut j = Joining::new(person, device, e);
        j.kem = None;
        j.dsa = None;
        j.invite.kem_key = None;
        j.invite.dsa_hash = None;
        assert!(j.invite().to_text().starts_with("tdjoin:1:"));
        j
    }

    /// Whether the chain key a bundle hands to `to` went under both.
    fn entry_len(file: &[u8], to: ReplicaId) -> Option<usize> {
        parse(file).unwrap().keys.iter().find(|(r, _)| *r == to).map(|(_, sealed)| sealed.len())
    }
    const X_ONLY: usize = 32 + 24 + 32 + 16;
    const BOTH: usize = X_ONLY + 1088;

    // ---- the second signature (SPEC.md §7.9) ------------------------------

    fn pair_of_new(e: &mut Rng) -> (Replica, Replica) {
        let mut bob = Replica::found("Bob", "phone", 1, e);
        let joining = Joining::new("Bobbette", "phone", e);
        let welcome = bob.admit(joining.invite(), None, 2, e).unwrap();
        let mut bet = joining.accept(&bob.card(), &welcome).unwrap();
        bob.open(&bet.seal(None, 3, e)).unwrap();
        bet.open(&bob.seal(None, 3, e)).unwrap();
        (bob, bet)
    }

    /// Someone who has worked out a member's Ed25519 key, and holds
    /// everything else that member holds, still cannot make a file of
    /// theirs: it needs the other signature too.
    #[test]
    fn a_file_needs_its_second_signature() {
        let mut e = Rng(0x0dd_ba11_5eed_0011);
        let (bob, mut bet) = pair_of_new(&mut e);
        assert!(bob.signs_both() && bet.signs_both());
        assert_eq!(bet.sealed_both_ways(), Some(true));

        // Everything of Bob's but his ML-DSA key.
        let mut thief = bob.clone();
        thief.dsa = Some(Secret(e.bytes()));
        thief.set_field(ItemId([1; 16]), "a", Value::Text("not from Bob".into()), 4);
        let before = bet.save();
        assert_eq!(bet.open(&thief.seal(None, 4, &mut e)), Err(ReceiveError::Forged));
        // Nor with no second signature at all.
        let mut thief = bob.clone();
        thief.dsa = None;
        thief.set_field(ItemId([1; 16]), "a", Value::Text("not from Bob".into()), 4);
        assert_eq!(bet.open(&thief.seal(None, 4, &mut e)), Err(ReceiveError::Forged));
        assert_eq!(bet.save(), before, "a refused file leaves nothing behind");

        // Bob's own still opens.
        let mut bob = bob;
        bob.set_field(ItemId([1; 16]), "a", Value::Text("from Bob".into()), 5);
        bet.open(&bob.seal(None, 5, &mut e)).unwrap();
    }

    /// The same for what decides who is a member, however it arrives:
    /// here passed on inside another member's honest file.
    #[test]
    fn a_change_of_members_needs_its_second_signature() {
        let mut e = Rng(0x0dd_ba11_5eed_0012);
        let (mut bob, mut bet) = pair_of_new(&mut e);
        let joining = Joining::new("Bob", "tablet", &mut e);
        let welcome = bob.admit(joining.invite(), None, 4, &mut e).unwrap();
        let mut tab = joining.accept(&bob.card(), &welcome).unwrap();
        bet.open(&bob.seal(None, 5, &mut e)).unwrap();
        bob.open(&tab.seal(None, 5, &mut e)).unwrap();

        // With Bob's Ed25519 key, but not his ML-DSA key, someone makes
        // "his" op removing Bobbette, and lets a device of their own in.
        for wrong in [Some(Secret(e.bytes())), None] {
            let mut thief = bob.clone();
            thief.dsa = wrong;
            thief.remove(bet.id(), 6).unwrap();
            let forged = thief.bundle(None, 6);
            let mut relay = tab.bundle(None, 6);
            relay.ops = forged.ops.clone();
            let before = bet.save();
            assert!(matches!(bet.clone().receive(&relay), Err(ReceiveError::BadSignature { .. })));
            assert!(matches!(tab.clone().receive(&forged), Err(ReceiveError::BadSignature { .. })));
            assert_eq!(bet.save(), before);
        }
        let mut thief = bob.clone();
        thief.dsa = Some(Secret(e.bytes()));
        let own = Joining::new("Mallory", "pc", &mut e);
        thief.admit(own.invite(), None, 7, &mut e).unwrap();
        assert!(matches!(tab.clone().receive(&thief.bundle(None, 7)), Err(ReceiveError::BadSignature { .. })));

        // Bob's own removal is taken.
        bob.remove(tab.id(), 8).unwrap();
        bet.open(&bob.seal(None, 8, &mut e)).unwrap();
        assert_eq!(bet.peers(), vec![bob.id()].into_iter().collect());
    }

    /// A device's ML-DSA key is fixed by the code it showed when it was
    /// let in. It cannot announce another, nor be given another by
    /// someone holding its Ed25519 key.
    #[test]
    fn a_second_signing_key_cannot_be_swapped() {
        let mut e = Rng(0x0dd_ba11_5eed_0013);
        let (bob, bet) = pair_of_new(&mut e);
        let held = bob.dsa_key(bet.id()).unwrap();

        let mut thief = bet.clone();
        let seed = Secret(e.bytes());
        thief.dsa = Some(seed.clone());
        thief.author(OpBody::SetSignKey { dsa_key: crate::DsaKey(crypto::dsa_public(&seed)) }, 4);
        assert!(matches!(bob.clone().receive(&thief.bundle(None, 4)), Err(ReceiveError::BadSignature { .. })));
        assert_eq!(bob.dsa_key(bet.id()), Some(held));

        // A device that came in without one (an app from before) may
        // announce one once, and not again.
        let mut e = Rng(0x0dd_ba11_5eed_0014);
        let mut bob = old_founder(&mut e);
        let joining = old_joining("Bobbette", "phone", &mut e);
        let welcome = bob.admit(joining.invite(), None, 2, &mut e).unwrap();
        let mut bet = joining.accept(&bob.card(), &welcome).unwrap();
        for now in 3..7 {
            bet.open(&bob.seal(None, now, &mut e)).unwrap();
            bob.open(&bet.seal(None, now, &mut e)).unwrap();
        }
        assert!(bob.signs_both() && bet.signs_both());
        let held = bob.dsa_key(bet.id()).unwrap();
        let mut thief = bet.clone();
        let seed = Secret(e.bytes());
        thief.dsa = Some(seed.clone());
        thief.author(OpBody::SetSignKey { dsa_key: crate::DsaKey(crypto::dsa_public(&seed)) }, 8);
        assert!(matches!(bob.clone().receive(&thief.bundle(None, 8)), Err(ReceiveError::BadSignature { .. })));
        assert_eq!(bob.dsa_key(bet.id()), Some(held));
        // What the device did before it had the key still stands, and a
        // newcomer reading the whole history from the start accepts it.
        let joining = Joining::new("Bob", "tablet", &mut e);
        let welcome = bob.admit(joining.invite(), None, 9, &mut e).unwrap();
        let tab = joining.accept(&bob.card(), &welcome).unwrap();
        assert_eq!(tab.dsa_key(bet.id()), Some(held));
        assert!(tab.signs_both());
    }

    /// A device let in under the hash of its key is held to it from its
    /// very first file: someone with its Ed25519 key cannot get in ahead
    /// of the announcement.
    #[test]
    fn a_newcomer_is_held_to_the_key_in_its_code_from_its_first_file() {
        let mut e = Rng(0x0dd_ba11_5eed_0016);
        let mut bob = Replica::found("Bob", "phone", 1, &mut e);
        let joining = Joining::new("Bobbette", "phone", &mut e);
        let welcome = bob.admit(joining.invite(), None, 2, &mut e).unwrap();
        assert_eq!(bob.sealed_both_ways(), Some(true), "bound by the code, before anything is heard");
        assert!(bob.dsa_owed(joining.invite().replica));

        // Everything the newcomer holds but its ML-DSA key.
        let mut weak = joining.clone();
        weak.dsa = None;
        assert_eq!(weak.accept(&bob.card(), &welcome).err(), Some(ReceiveError::NotAMember));
        let bet = joining.accept(&bob.card(), &welcome).unwrap();
        let mut thief = bet.clone();
        thief.log.remove(&bet.id());
        thief.state.forget_author(bet.id());
        thief.dsa = None;
        thief.set_field(ItemId([1; 16]), "a", Value::Text("not hers".into()), 3);
        let before = bob.save();
        let refused = bob.open(&thief.seal(None, 3, &mut e));
        assert!(matches!(refused, Err(ReceiveError::BadSignature { .. } | ReceiveError::Forged)), "{refused:?}");
        assert_eq!(bob.save(), before);

        let mut bet = bet;
        bob.open(&bet.seal(None, 4, &mut e)).unwrap();
        assert!(!bob.dsa_owed(bet.id()));
    }

    /// The welcome is signed both ways by a member that has both keys,
    /// and the newcomer holds it to the key named in the member's code.
    #[test]
    fn a_welcome_needs_its_second_signature() {
        let mut e = Rng(0x0dd_ba11_5eed_0015);
        let mut bob = Replica::found("Bob", "phone", 1, &mut e);
        let card = bob.card();
        assert!(card.dsa_hash.is_some());
        assert_eq!(Card::from_text(&card.to_text()).as_ref(), Some(&card));

        let joining = Joining::new("Bobbette", "phone", &mut e);
        for wrong in [Some(Secret(e.bytes())), None] {
            let mut thief = bob.clone();
            thief.dsa = wrong;
            let welcome = thief.admit(joining.invite(), None, 2, &mut e).unwrap();
            // Refused at the first thing that lacks it: the op letting
            // the newcomer in, or else the welcome itself.
            let refused = joining.accept(&card, &welcome).err();
            assert!(matches!(refused, Some(ReceiveError::BadSignature { .. } | ReceiveError::Forged)), "{refused:?}");
        }
        let welcome = bob.admit(joining.invite(), None, 2, &mut e).unwrap();
        let bet = joining.accept(&card, &welcome).unwrap();
        assert!(bet.signs_both());
        // A card that names no second key (an app from before) asks for
        // none, and the same welcome still opens.
        let mut plain = card.clone();
        plain.dsa_hash = None;
        assert!(joining.accept(&plain, &welcome).is_ok());
    }

    #[test]
    fn a_new_space_hands_every_key_over_both_ways() {
        let mut e = Rng(0x0dd_ba11_5eed_0001);
        let mut bob = Replica::found("Bob", "phone", 1, &mut e);
        assert!(bob.has_kem());
        let joining = Joining::new("Bobbette", "phone", &mut e);
        let code = joining.invite().to_text();
        assert!(code.starts_with("TDJOIN:2:"));
        assert_eq!(Invite::from_text(&code).as_ref(), Some(joining.invite()));
        // The code for joining is not taken as the code for moving, nor
        // the other way.
        assert!(Invite::from_text_as("move", &code).is_none());
        assert!(Invite::from_text(&joining.invite().to_text_as("move")).is_none());

        let welcome = bob.admit(joining.invite(), None, 2, &mut e).unwrap();
        // The welcome is sealed to both keys: the pairing key alone does
        // not open it.
        let mut weak = joining.clone();
        weak.kem = None;
        assert_eq!(weak.accept(&bob.card(), &welcome).err(), Some(ReceiveError::Forged));
        let mut bet = joining.accept(&bob.card(), &welcome).unwrap();
        assert!(bet.has_kem() && bet.weak_peers().is_empty() && bob.weak_peers().is_empty());

        let file = bet.seal(None, 3, &mut e);
        assert_eq!(entry_len(&file, bob.id()), Some(BOTH));
        bob.open(&file).unwrap();
        let file = bob.seal(None, 4, &mut e);
        bet.open(&file).unwrap();
        assert!(bob.sending.as_ref().unwrap().pq && bet.sending.as_ref().unwrap().pq);

        // The periodic change of box key keeps its ML-KEM half, and a key
        // sealed to the one before still opens until the change is known.
        let before = bob.state.replicas[&bob.id()].kem_key;
        bob.rotate_box_key(5, &mut e);
        assert!(bob.has_kem());
        assert_ne!(bob.state.replicas[&bob.id()].kem_key, before);
        bet.rekey(6, &mut e);
        let file = bet.seal(None, 6, &mut e);
        assert_eq!(entry_len(&file, bob.id()), Some(BOTH));
        bob.open(&file).unwrap();
    }

    #[test]
    fn a_space_from_before_gains_the_second_key_once_every_app_can_read_it() {
        let mut e = Rng(0x0dd_ba11_5eed_0002);
        let mut bob = old_founder(&mut e);
        let joining = old_joining("Bobbette", "phone", &mut e);
        let welcome = bob.admit(joining.invite(), None, 2, &mut e).unwrap();
        let mut bet = joining.accept(&bob.card(), &welcome).unwrap();
        assert!(!bob.has_kem() && !bet.has_kem());

        // Bob's app is updated; Bobbette's has not been heard from, so for
        // all Bob knows it is an old one. Nothing it could not read is
        // made, and the key goes over as before.
        assert_eq!(bob.older_peers(), vec![bet.id()]);
        // Nor is it known to take attached files (level 2), which is what
        // the person is warned of before attaching one.
        assert_eq!(bob.peers_below(2), vec![bet.id()]);
        bob.set_field(ItemId([1; 16]), "title", Value::Text("Car".into()), 3);
        let file = bob.seal(None, 3, &mut e);
        assert!(!bob.has_kem());
        assert_eq!(entry_len(&file, bet.id()), Some(X_ONLY));
        assert!(!bob.sending.as_ref().unwrap().pq);
        bet.open(&file).unwrap();
        // The same if the other app says it speaks the level before.
        bob.speaks.insert(bet.id(), 2);
        assert!(!bob.hybrid_ok());
        bob.speaks.remove(&bet.id());

        // Bobbette's file shows her app is up to date, and that she has
        // learned the same of Bob's: her key gains its second half there
        // and then.
        let generation = bob.sending.as_ref().unwrap().generation;
        let file = bet.seal(None, 4, &mut e);
        assert!(bet.has_kem());
        assert_eq!(entry_len(&file, bob.id()), Some(X_ONLY), "Bob has no second half yet");
        bob.open(&file).unwrap();
        assert!(bob.older_peers().is_empty() && bob.peers_below(2).is_empty());

        // Bob's next file announces his, and starts a new chain, since
        // the key of the old one went out under X25519 alone.
        let file = bob.seal(None, 5, &mut e);
        assert!(bob.has_kem());
        assert_eq!(bob.sending.as_ref().unwrap().generation, generation + 1);
        assert_eq!(entry_len(&file, bet.id()), Some(BOTH));
        assert!(bob.sending.as_ref().unwrap().pq);
        bet.open(&file).unwrap();

        // And Bobbette's next does the same for her chain.
        let generation = bet.sending.as_ref().unwrap().generation;
        let file = bet.seal(None, 6, &mut e);
        assert_eq!(bet.sending.as_ref().unwrap().generation, generation + 1);
        assert_eq!(entry_len(&file, bob.id()), Some(BOTH));
        bob.open(&file).unwrap();
        assert!(bob.weak_peers().is_empty() && bet.weak_peers().is_empty());
        assert_eq!(bob.state, bet.state);
        // Each has announced its second signing key as well, and says so.
        assert!(bob.signs_both() && bet.signs_both());
        assert_eq!((bob.sealed_both_ways(), bet.sealed_both_ways()), (Some(true), Some(true)));

        // From here nothing more changes of itself.
        let generations = (bob.sending.as_ref().unwrap().generation, bet.sending.as_ref().unwrap().generation);
        let file = bob.seal(None, 7, &mut e);
        assert_eq!(entry_len(&file, bet.id()), None);
        bet.open(&file).unwrap();
        let file = bet.seal(None, 8, &mut e);
        bob.open(&file).unwrap();
        assert_eq!(generations, (bob.sending.as_ref().unwrap().generation, bet.sending.as_ref().unwrap().generation));

        // What was saved before the change still loads, and what is saved
        // now keeps the second half.
        let again = Replica::load(&bob.save()).unwrap();
        assert!(again.has_kem());
        assert_eq!(again.save(), bob.save());
    }

    #[test]
    fn an_older_device_let_into_a_space_that_has_moved_on_holds_nothing_back() {
        let mut e = Rng(0x0dd_ba11_5eed_0003);
        let mut bob = Replica::found("Bob", "phone", 1, &mut e);
        let joining = Joining::new("Bobbette", "phone", &mut e);
        let welcome = bob.admit(joining.invite(), None, 2, &mut e).unwrap();
        let mut bet = joining.accept(&bob.card(), &welcome).unwrap();
        let file = bet.seal(None, 3, &mut e);
        bob.open(&file).unwrap();
        let file = bob.seal(None, 4, &mut e);
        bet.open(&file).unwrap();
        assert!(bob.sending.as_ref().unwrap().pq);

        // A tablet showing the older form of code is let in by Bob. Its
        // welcome can only be sealed to X25519, and carries both chains.
        let tablet = old_joining("Bob", "tablet", &mut e);
        let welcome = bob.admit(tablet.invite(), None, 5, &mut e).unwrap();
        assert!(!bob.sending.as_ref().unwrap().pq);
        assert_eq!(bob.weak_peers(), vec![tablet.invite().replica]);
        // The files here need level 3, which an app that old would refuse
        // until it is updated; this one is as if it had been.
        let mut tab = tablet.accept(&bob.card(), &welcome).unwrap();
        assert!(!tab.has_kem());

        // Bobbette learns of the tablet, and that her chain key may have
        // gone to it the weaker way.
        let file = bob.seal(None, 6, &mut e);
        assert_eq!(entry_len(&file, tab.id()), Some(X_ONLY), "sent again until the tablet says it has it");
        bet.open(&file).unwrap();
        assert!(!bet.sending.as_ref().unwrap().pq);
        // The space already holds the longer keys, so the tablet need wait
        // for nobody: its first file announces its own.
        tab.open(&file).unwrap();
        let file = tab.seal(None, 7, &mut e);
        assert!(tab.has_kem());
        bob.open(&file).unwrap();
        bet.open(&file).unwrap();
        assert!(bob.weak_peers().is_empty() && bet.weak_peers().is_empty());

        // Both then leave behind the chains the old welcome carried.
        let (b, t) = (bob.sending.as_ref().unwrap().generation, bet.sending.as_ref().unwrap().generation);
        let file = bob.seal(None, 8, &mut e);
        assert_eq!(bob.sending.as_ref().unwrap().generation, b + 1);
        assert_eq!(entry_len(&file, tab.id()), Some(BOTH));
        tab.open(&file).unwrap();
        bet.open(&file).unwrap();
        let file = bet.seal(None, 9, &mut e);
        assert_eq!(bet.sending.as_ref().unwrap().generation, t + 1);
        assert_eq!(entry_len(&file, tab.id()), Some(BOTH));
        tab.open(&file).unwrap();
        bob.open(&file).unwrap();
        assert_eq!(bob.state, tab.state);
    }

    #[test]
    fn a_newcomers_longer_key_waits_while_a_members_app_is_too_old_to_read_it() {
        let mut e = Rng(0x0dd_ba11_5eed_0004);
        let mut bob = old_founder(&mut e);
        let old = old_joining("Bobbette", "phone", &mut e);
        let welcome = bob.admit(old.invite(), None, 2, &mut e).unwrap();
        let mut bet = old.accept(&bob.card(), &welcome).unwrap();

        // Bob lets in a tablet with a new app while Bobbette's app is, as
        // far as he knows, an old one.
        let joining = Joining::new("Bob", "tablet", &mut e);
        let welcome = bob.admit(joining.invite(), None, 3, &mut e).unwrap();
        let mut tab = joining.accept(&bob.card(), &welcome).unwrap();
        // The welcome itself went under both keys, but the op that tells
        // the others of the tablet says nothing Bobbette's app could not
        // read, and the tablet holds its longer key back.
        assert!(!tab.has_kem() && !bob.has_kem());
        assert_eq!(bob.state.level(), 1);
        assert_eq!(bob.speaks(tab.id()), 3, "a device that showed the new code is not an older one");
        let file = bob.seal(None, 4, &mut e);
        assert_eq!(bob.bundle(None, 4).needs, 1);
        bet.open(&file).unwrap();
        tab.open(&file).unwrap();

        // Once all three have heard from each other, all three gain it.
        for round in 0..3u64 {
            let now = 10 + round * 10;
            let file = bet.seal(None, now, &mut e);
            bob.open(&file).unwrap();
            tab.open(&file).unwrap();
            let file = tab.seal(None, now + 1, &mut e);
            bob.open(&file).unwrap();
            bet.open(&file).unwrap();
            let file = bob.seal(None, now + 2, &mut e);
            bet.open(&file).unwrap();
            tab.open(&file).unwrap();
        }
        for r in [&bob, &bet, &tab] {
            assert!(r.has_kem() && r.weak_peers().is_empty());
            assert!(r.sending.as_ref().unwrap().pq);
        }
        assert_eq!(bob.state, bet.state);
        assert_eq!(bob.state, tab.state);
    }

    #[test]
    fn a_move_file_is_sealed_to_both_keys() {
        let mut e = Rng(0x0dd_ba11_5eed_0005);
        let joining = Joining::new("Bob", "new phone", &mut e);
        let file = seal_move(joining.invite(), b"everything", &mut e);
        assert_eq!(joining.open_move(&file).unwrap(), b"everything");
        let mut weak = joining.clone();
        weak.kem = None;
        assert_eq!(weak.open_move(&file), Err(ReceiveError::Forged));
        // One begun by an older app still works as it did.
        let old = old_joining("Bob", "new phone", &mut e);
        let file = seal_move(old.invite(), b"everything", &mut e);
        assert_eq!(old.open_move(&file).unwrap(), b"everything");
    }
}
