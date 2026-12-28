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
//! body        XChaCha20-Poly1305 over: signature 64, DEFLATE(CBOR(Bundle))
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
//! body        sealed to the one-time pairing key, with the header bound in:
//!             signature 64, DEFLATE(CBOR(Welcome))
//! ```

use crate::crypto::{self, Entropy, Secret};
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
    let sealed = crypto::seal(&invite.pairing_key.0, &out, &plain, entropy).unwrap_or_default();
    out.extend_from_slice(&sealed);
    out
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
        let plain = crypto::unseal(&self.pairing, header, sealed).map_err(|_| Forged)?;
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
        if worn {
            // The periodic change replaces the box key too, so a key sealed
            // to the old one stops being recoverable from this device.
            self.rotate_box_key(now, entropy);
        }
        if worn || self.rekey_due || self.sending.is_none() {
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
            let Some((_, box_key)) = self.keys(peer) else { continue };
            let context = seal_context(&self.space, me, peer, chain.generation, chain.counter);
            // A member with a degenerate key simply gets no entry.
            if let Ok(sealed) = crypto::seal(&box_key.0, &context, &chain.key.0, entropy) {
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
        let mut plain = Vec::with_capacity(64 + body.len() / 2);
        plain.extend_from_slice(&sig);
        plain.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&body, 6));

        let mut out = header;
        let cipher = crypto::encrypt(&crypto::bundle_key(&chain.key), &nonce, &out, &plain);
        out.extend_from_slice(&cipher);

        // Step the chain; the key just used is gone.
        self.sending = Some(Chain {
            generation: chain.generation,
            counter: chain.counter + 1,
            key: crypto::next_chain(&chain.key),
            started: chain.started,
        });
        out
    }

    /// Abandon the current sending chain and start a new one. The next
    /// bundle hands the new key to every member.
    pub fn rekey(&mut self, now: u64, entropy: &mut impl Entropy) {
        let generation = self.sending.as_ref().map_or(1, |c| c.generation + 1);
        self.sending = Some(Chain { generation, counter: 0, key: Secret(entropy.bytes()), started: now });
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
        let Some((sign_key, _)) = self.keys(h.sender) else {
            // Not heard of. Its file is looked at on a copy, and kept only
            // if what it carries shows the sender was let in and the file
            // is signed with the key it was let in under.
            let mut trial = self.clone();
            let receipt = trial.open_parsed(&h, None, blobs).map_err(|e| if matches!(e, Newer(_)) { e } else { UnknownSender(h.sender) })?;
            *self = trial;
            return Ok(receipt);
        };
        // Whatever goes wrong with a removed device's bundle, that it was
        // removed is the reason worth giving.
        let removed = self.sender_key(h.sender).is_err();
        self.open_parsed(&h, Some(sign_key), blobs).map_err(|e| if removed && !matches!(e, Newer(_)) { Removed(h.sender) } else { e })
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
                let opened = std::iter::once(&self.boxk)
                    .chain(self.old_box.iter().rev().map(|old| &old.key))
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
        let body = miniz_oxide::inflate::decompress_to_vec_with_limit(&plain[64..], MAX_BODY).map_err(|_| Forged)?;
        if let Some(key) = sign_key {
            crypto::verify(&key.0, BUNDLE_DOMAIN, &[h.raw, &body], &sig).map_err(|_| Forged)?;
        }
        let bundle: Bundle = from_cbor(&body).ok_or(NotABundle)?;
        if bundle.sender != h.sender {
            return Err(Forged);
        }

        let mut receipt = self.receive(&bundle)?;
        if sign_key.is_none() {
            let key = self.sender_key(h.sender)?;
            crypto::verify(&key.0, BUNDLE_DOMAIN, &[h.raw, &body], &sig).map_err(|_| Forged)?;
        }
        // Only now, with everything verified and merged, move along the chain.
        self.receiving.insert(
            h.sender,
            Chain { generation: h.generation, counter: h.counter + 1, key: crypto::next_chain(&key), started },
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
        let mut plain = Vec::with_capacity(64 + body.len() / 2);
        plain.extend_from_slice(&sig);
        plain.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&body, 6));
        let mut out = header;
        // An invite with a degenerate pairing key gets a welcome nobody can open.
        let sealed = crypto::seal(&invite.pairing_key.0, &out, &plain, entropy).unwrap_or_default();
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
        let plain = crypto::unseal(&self.pairing, header, sealed).map_err(|_| Forged)?;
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
        let mut r = Replica::blank(member.space, me, self.sign.clone(), self.boxk.clone());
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
}
