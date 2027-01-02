//! Cryptographic building blocks (SPEC.md §7). Nothing here knows about ops
//! or bundles.
//!
//! - Ed25519 signatures, with a domain label mixed into every message, and
//!   ML-DSA-65 signatures beside them where SPEC.md §7.9 asks for both.
//! - A one-way key chain (the ratchet).
//! - XChaCha20-Poly1305 for bundle bodies.
//! - A sealed box (ephemeral X25519 + XChaCha20-Poly1305) for handing a chain
//!   key to one replica. When the replica has an ML-KEM-768 key as well, the
//!   box is keyed by both together (SPEC.md §7.9): to open it without the
//!   private keys, X25519 and ML-KEM would both have to be broken.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::XChaCha20Poly1305;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroize;

/// Source of randomness, supplied by the caller so the core stays testable.
pub trait Entropy {
    fn fill(&mut self, buf: &mut [u8]);

    fn bytes<const N: usize>(&mut self) -> [u8; N]
    where
        Self: Sized,
    {
        let mut b = [0u8; N];
        self.fill(&mut b);
        b
    }
}

/// A 32-byte secret, wiped when dropped. Never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub(crate) [u8; 32]);

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl serde::Serialize for Secret {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        crate::ids::ser_bytes(&self.0, s)
    }
}

impl<'de> serde::Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        crate::ids::de_array(d).map(Secret)
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CryptoError;

// ---- signatures ----------------------------------------------------------

pub fn sign_public(secret: &Secret) -> [u8; 32] {
    SigningKey::from_bytes(&secret.0).verifying_key().to_bytes()
}

fn framed(domain: &str, parts: &[&[u8]]) -> Vec<u8> {
    let mut m = Vec::with_capacity(domain.len() + 1 + parts.iter().map(|p| p.len() + 8).sum::<usize>());
    m.extend_from_slice(domain.as_bytes());
    m.push(0);
    for p in parts {
        m.extend_from_slice(&(p.len() as u64).to_be_bytes());
        m.extend_from_slice(p);
    }
    m
}

/// Sign `parts` under a domain label. Each part is length-prefixed, so two
/// different splits of the same bytes never sign alike.
pub fn sign(secret: &Secret, domain: &str, parts: &[&[u8]]) -> [u8; 64] {
    SigningKey::from_bytes(&secret.0).sign(&framed(domain, parts)).to_bytes()
}

pub fn verify(public: &[u8; 32], domain: &str, parts: &[&[u8]], sig: &[u8; 64]) -> Result<(), CryptoError> {
    let key = VerifyingKey::from_bytes(public).map_err(|_| CryptoError)?;
    key.verify_strict(&framed(domain, parts), &Signature::from_bytes(sig)).map_err(|_| CryptoError)
}

// ---- the second signature: ML-DSA-65 (SPEC.md §7.9) ----------------------
//
// The private key is kept as the 32-byte seed it is made from (FIPS 204),
// so it is a `Secret` like the Ed25519 one. Signing is the standard's
// deterministic form: the same key and message give the same signature,
// and no randomness is needed at the time.

/// The size of an ML-DSA-65 public key.
pub const DSA_PUBLIC: usize = 1952;
/// The size of an ML-DSA-65 signature.
pub const DSA_SIGNATURE: usize = 3309;

fn dsa_private(secret: &Secret) -> ml_dsa::SigningKey<ml_dsa::MlDsa65> {
    let mut seed = ml_dsa::Seed::from(secret.0);
    let key = ml_dsa::SigningKey::from_seed(&seed);
    seed.zeroize();
    key
}

pub fn dsa_public(secret: &Secret) -> [u8; DSA_PUBLIC] {
    dsa_private(secret).expanded_key().verifying_key().encode().into()
}

/// Sign as [`sign`] does, with ML-DSA-65.
pub fn dsa_sign(secret: &Secret, domain: &str, parts: &[&[u8]]) -> Vec<u8> {
    let signature = dsa_private(secret)
        .expanded_key()
        .sign_deterministic(&framed(domain, parts), b"")
        .expect("an empty context is within the limit");
    signature.encode().to_vec()
}

pub fn dsa_verify(public: &[u8; DSA_PUBLIC], domain: &str, parts: &[&[u8]], sig: &[u8]) -> Result<(), CryptoError> {
    let encoded: [u8; DSA_SIGNATURE] = sig.try_into().map_err(|_| CryptoError)?;
    let signature = ml_dsa::Signature::<ml_dsa::MlDsa65>::decode(&encoded.into()).ok_or(CryptoError)?;
    let key = ml_dsa::VerifyingKey::<ml_dsa::MlDsa65>::decode(&(*public).into());
    if key.verify_with_context(&framed(domain, parts), b"", &signature) { Ok(()) } else { Err(CryptoError) }
}

// ---- hashing and key derivation -----------------------------------------

pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

fn derive(key: &[u8; 32], salt: &[u8], info: &str) -> Secret {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(salt), key)
        .expand(info.as_bytes(), &mut out)
        .expect("32 bytes is a valid HKDF output length");
    Secret(out)
}

/// The key that encrypts the bundle at this chain position.
pub fn bundle_key(chain: &Secret) -> Secret {
    derive(&chain.0, b"", "topdrawer/v1/bundle")
}

/// The next chain key. One-way: the previous key cannot be recovered.
pub fn next_chain(chain: &Secret) -> Secret {
    derive(&chain.0, b"", "topdrawer/v1/chain")
}

// ---- symmetric encryption ------------------------------------------------

pub fn encrypt(key: &Secret, nonce: &[u8; 24], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new_from_slice(&key.0).expect("32-byte key");
    cipher
        .encrypt(nonce.into(), Payload { msg: plain, aad })
        .expect("encryption only fails on absurd lengths")
}

pub fn decrypt(key: &Secret, nonce: &[u8; 24], aad: &[u8], cipher_text: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new_from_slice(&key.0).expect("32-byte key");
    cipher.decrypt(nonce.into(), Payload { msg: cipher_text, aad }).map_err(|_| CryptoError)
}

// ---- sealed box ----------------------------------------------------------

pub fn box_public(secret: &Secret) -> [u8; 32] {
    PublicKey::from(&StaticSecret::from(secret.0)).to_bytes()
}

/// The size of an ML-KEM-768 public (encapsulation) key.
pub const KEM_PUBLIC: usize = 1184;
/// The size of what ML-KEM-768 sends to share a key.
const KEM_CIPHER: usize = 1088;

/// The private half of an ML-KEM-768 key, as the 64-byte seed it is made
/// from (FIPS 203). Wiped when dropped. Never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct KemSecret(pub(crate) [u8; 64]);

impl KemSecret {
    pub fn new(entropy: &mut impl Entropy) -> Self {
        KemSecret(entropy.bytes())
    }
}

impl Drop for KemSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl serde::Serialize for KemSecret {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        crate::ids::ser_bytes(&self.0, s)
    }
}

impl<'de> serde::Deserialize<'de> for KemSecret {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        crate::ids::de_array(d).map(KemSecret)
    }
}

impl std::fmt::Debug for KemSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KemSecret(..)")
    }
}

fn kem_private(secret: &KemSecret) -> ml_kem::DecapsulationKey768 {
    let mut seed = ml_kem::Seed::from(secret.0);
    let key = ml_kem::DecapsulationKey768::from_seed(seed);
    seed.zeroize();
    key
}

pub fn kem_public(secret: &KemSecret) -> [u8; KEM_PUBLIC] {
    use ml_kem::KeyExport;
    kem_private(secret).encapsulation_key().to_bytes().into()
}

/// A replica's private box key: X25519, and ML-KEM-768 once it has one.
#[derive(Clone, Copy)]
pub struct BoxSecret<'a> {
    pub x: &'a Secret,
    pub kem: Option<&'a KemSecret>,
}

/// Where to seal to: a replica's X25519 key, and its ML-KEM-768 key if it
/// has announced one.
#[derive(Clone, Copy)]
pub struct BoxPublic<'a> {
    pub x: &'a [u8; 32],
    pub kem: Option<&'a [u8; KEM_PUBLIC]>,
}

const SEAL_OVERHEAD: usize = 32 + 24 + 16;

fn seal_key(shared: &[u8; 32], eph_public: &[u8; 32], to_public: &[u8; 32]) -> Secret {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(eph_public);
    salt[32..].copy_from_slice(to_public);
    derive(shared, &salt, "topdrawer/v1/seal")
}

/// The key of a box sealed both ways. Both shared secrets go in, with
/// everything that was sent and both of the recipient's public keys, so the
/// key is as hard to find as the harder of the two.
fn hybrid_key(
    x_shared: &[u8; 32],
    kem_shared: &[u8; 32],
    eph_public: &[u8; 32],
    kem_cipher: &[u8],
    to_x: &[u8; 32],
    to_kem: &[u8; KEM_PUBLIC],
) -> Secret {
    let mut both = [0u8; 64];
    both[..32].copy_from_slice(x_shared);
    both[32..].copy_from_slice(kem_shared);
    let salt = sha256(&[eph_public, kem_cipher, to_x, to_kem]);
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&salt), &both)
        .expand(b"topdrawer/v1/seal-hybrid", &mut out)
        .expect("32 bytes is a valid HKDF output length");
    both.zeroize();
    Secret(out)
}

/// Encrypt `plain` so only the holder of the recipient's private keys can
/// read it. `context` is bound in and must be supplied again to open.
///
/// To an X25519 key alone: ephemeral public key, nonce, ciphertext. To a
/// key with an ML-KEM half: ephemeral public key, ML-KEM ciphertext, nonce,
/// ciphertext.
pub fn seal(to: BoxPublic<'_>, context: &[u8], plain: &[u8], entropy: &mut impl Entropy) -> Result<Vec<u8>, CryptoError> {
    let eph = StaticSecret::from(entropy.bytes::<32>());
    let eph_public = PublicKey::from(&eph).to_bytes();
    let shared = eph.diffie_hellman(&PublicKey::from(*to.x));
    if !shared.was_contributory() {
        return Err(CryptoError);
    }
    let mut out = Vec::with_capacity(plain.len() + SEAL_OVERHEAD + KEM_CIPHER);
    out.extend_from_slice(&eph_public);
    let key = match to.kem {
        None => seal_key(shared.as_bytes(), &eph_public, to.x),
        Some(kem) => {
            let theirs = ml_kem::EncapsulationKey768::new(&ml_kem::array::Array::from(*kem)).map_err(|_| CryptoError)?;
            // The same as the library's own `encapsulate`, with the
            // randomness from the caller's source.
            let mut m = ml_kem::B32::from(entropy.bytes::<32>());
            let (cipher, kem_shared) = theirs.encapsulate_deterministic(&m);
            m.zeroize();
            out.extend_from_slice(&cipher);
            hybrid_key(shared.as_bytes(), &kem_shared.into(), &eph_public, &cipher, to.x, kem)
        }
    };
    let nonce = entropy.bytes::<24>();
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&encrypt(&key, &nonce, context, plain));
    Ok(out)
}

/// Open a sealed box. A key with an ML-KEM half opens only boxes sealed
/// both ways: one sealed to its X25519 half alone is refused, so nobody can
/// get a weaker box accepted in place of a stronger one.
pub fn unseal(secret: BoxSecret<'_>, context: &[u8], sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let extra = if secret.kem.is_some() { KEM_CIPHER } else { 0 };
    if sealed.len() < SEAL_OVERHEAD + extra {
        return Err(CryptoError);
    }
    let eph_public: [u8; 32] = sealed[..32].try_into().expect("length checked");
    let mine = StaticSecret::from(secret.x.0);
    let my_public = PublicKey::from(&mine).to_bytes();
    let shared = mine.diffie_hellman(&PublicKey::from(eph_public));
    if !shared.was_contributory() {
        return Err(CryptoError);
    }
    let rest = &sealed[32 + extra..];
    let key = match secret.kem {
        None => seal_key(shared.as_bytes(), &eph_public, &my_public),
        Some(kem) => {
            use ml_kem::{Decapsulate, KeyExport};
            let cipher = &sealed[32..32 + KEM_CIPHER];
            let private = kem_private(kem);
            let kem_shared = private.decapsulate_slice(cipher).map_err(|_| CryptoError)?;
            let my_kem: [u8; KEM_PUBLIC] = private.encapsulation_key().to_bytes().into();
            hybrid_key(shared.as_bytes(), &kem_shared.into(), &eph_public, cipher, &my_public, &my_kem)
        }
    };
    let nonce: [u8; 24] = rest[..24].try_into().expect("length checked");
    decrypt(&key, &nonce, context, &rest[24..])
}

// ---- the 44 characters a QR code packs tightly ---------------------------
//
// A QR code holds capital letters, figures and a few marks in 5.5 bits
// each, against 8 for anything else. A pairing code with an ML-KEM key in
// it is written in these so that the square stays as coarse as it can be.
// Two bytes make three characters; a last odd byte makes two. (The 45th
// such character is the space, left out so that a pasted code can be
// trimmed.)

const B44: &[u8; 44] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ$%*+-./:";

pub fn b44_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3 / 2 + 2);
    for pair in bytes.chunks(2) {
        let (mut n, digits) = match pair {
            [a, b] => (usize::from(*a) << 8 | usize::from(*b), 3),
            [a] => (usize::from(*a), 2),
            _ => unreachable!("chunks of two"),
        };
        for _ in 0..digits {
            out.push(B44[n % 44] as char);
            n /= 44;
        }
    }
    out
}

pub fn b44_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 3 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() * 2 / 3);
    for group in bytes.chunks(3) {
        let mut n = 0usize;
        for &c in group.iter().rev() {
            n = n * 44 + B44.iter().position(|&x| x == c)?;
        }
        if group.len() == 3 {
            out.extend_from_slice(&u16::try_from(n).ok()?.to_be_bytes());
        } else {
            out.push(u8::try_from(n).ok()?);
        }
    }
    Some(out)
}

// ---- base64url, for the text form of a bundle ---------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.iter().fold(0u32, |acc, &b| (acc << 8) | b as u32) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

pub fn b64_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for &c in chunk {
            n = (n << 6) | B64.iter().position(|&x| x == c)? as u32;
        }
        n <<= 6 * (4 - chunk.len());
        for i in 0..chunk.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Counter(u8);
    impl Entropy for Counter {
        fn fill(&mut self, buf: &mut [u8]) {
            for b in buf {
                self.0 = self.0.wrapping_mul(31).wrapping_add(7);
                *b = self.0;
            }
        }
    }

    /// `Counter` comes round again after 256 bytes, which is too soon for
    /// a test that makes two boxes.
    struct Long(u64);
    impl Entropy for Long {
        fn fill(&mut self, buf: &mut [u8]) {
            for b in buf {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                *b = (self.0 >> 24) as u8;
            }
        }
    }

    #[test]
    fn signatures_bind_domain_and_split() {
        let sk = Secret([7; 32]);
        let pk = sign_public(&sk);
        let sig = sign(&sk, "a", &[b"hello", b"world"]);
        assert!(verify(&pk, "a", &[b"hello", b"world"], &sig).is_ok());
        assert!(verify(&pk, "b", &[b"hello", b"world"], &sig).is_err());
        assert!(verify(&pk, "a", &[b"hellow", b"orld"], &sig).is_err());
        assert!(verify(&sign_public(&Secret([8; 32])), "a", &[b"hello", b"world"], &sig).is_err());
    }

    #[test]
    fn the_second_signature_binds_domain_and_split() {
        let sk = Secret([7; 32]);
        let pk = dsa_public(&sk);
        let sig = dsa_sign(&sk, "a", &[b"hello", b"world"]);
        assert_eq!((pk.len(), sig.len()), (DSA_PUBLIC, DSA_SIGNATURE));
        assert!(dsa_verify(&pk, "a", &[b"hello", b"world"], &sig).is_ok());
        assert!(dsa_verify(&pk, "b", &[b"hello", b"world"], &sig).is_err());
        assert!(dsa_verify(&pk, "a", &[b"hellow", b"orld"], &sig).is_err());
        assert!(dsa_verify(&dsa_public(&Secret([8; 32])), "a", &[b"hello", b"world"], &sig).is_err());
        assert!(dsa_verify(&pk, "a", &[b"hello", b"world"], &sig[1..]).is_err());
        let mut bad = sig.clone();
        bad[100] ^= 1;
        assert!(dsa_verify(&pk, "a", &[b"hello", b"world"], &bad).is_err());
        // The same seed gives the same key, and the same signature.
        assert_eq!(pk, dsa_public(&Secret([7; 32])));
        assert_eq!(sig, dsa_sign(&sk, "a", &[b"hello", b"world"]));
    }

    #[test]
    fn chain_moves_forward_and_keys_differ() {
        let c0 = Secret([1; 32]);
        let c1 = next_chain(&c0);
        assert_ne!(c0, c1);
        assert_ne!(bundle_key(&c0), bundle_key(&c1));
        assert_ne!(bundle_key(&c0), c1);
    }

    #[test]
    fn encryption_round_trips_and_rejects_tampering() {
        let key = Secret([3; 32]);
        let ct = encrypt(&key, &[4; 24], b"header", b"payload");
        assert_eq!(decrypt(&key, &[4; 24], b"header", &ct).unwrap(), b"payload");
        assert!(decrypt(&key, &[4; 24], b"other", &ct).is_err());
        assert!(decrypt(&Secret([5; 32]), &[4; 24], b"header", &ct).is_err());
        let mut bad = ct.clone();
        bad[0] ^= 1;
        assert!(decrypt(&key, &[4; 24], b"header", &bad).is_err());
    }

    #[test]
    fn sealed_box_opens_only_for_the_recipient() {
        let mut e = Counter(1);
        let bet = Secret([9; 32]);
        let mine = BoxSecret { x: &bet, kem: None };
        let sealed = seal(BoxPublic { x: &box_public(&bet), kem: None }, b"ctx", b"chain key", &mut e).unwrap();
        assert_eq!(unseal(mine, b"ctx", &sealed).unwrap(), b"chain key");
        assert!(unseal(mine, b"other", &sealed).is_err());
        assert!(unseal(BoxSecret { x: &Secret([10; 32]), kem: None }, b"ctx", &sealed).is_err());
        assert!(seal(BoxPublic { x: &[0; 32], kem: None }, b"ctx", b"x", &mut e).is_err(), "degenerate public key refused");
    }

    #[test]
    fn a_box_sealed_both_ways_needs_both_private_keys() {
        let mut e = Long(0x1234_5678_9abc_def1);
        let (x, kem) = (Secret([9; 32]), KemSecret::new(&mut e));
        let (x_public, kem_public) = (box_public(&x), kem_public(&kem));
        let to = BoxPublic { x: &x_public, kem: Some(&kem_public) };
        let mine = BoxSecret { x: &x, kem: Some(&kem) };
        let sealed = seal(to, b"ctx", b"chain key", &mut e).unwrap();
        assert_eq!(sealed.len(), 32 + KEM_CIPHER + 24 + 9 + 16);
        assert_eq!(unseal(mine, b"ctx", &sealed).unwrap(), b"chain key");
        assert!(unseal(mine, b"other", &sealed).is_err());

        // Either private key alone is not enough.
        let other_kem = KemSecret::new(&mut e);
        assert!(unseal(BoxSecret { x: &x, kem: Some(&other_kem) }, b"ctx", &sealed).is_err());
        assert!(unseal(BoxSecret { x: &Secret([10; 32]), kem: Some(&kem) }, b"ctx", &sealed).is_err());
        assert!(unseal(BoxSecret { x: &x, kem: None }, b"ctx", &sealed).is_err());

        // A box sealed to the X25519 half alone is not taken by a key that
        // has both, and no byte of a box sealed both ways can be changed.
        let weaker = seal(BoxPublic { x: &x_public, kem: None }, b"ctx", b"chain key", &mut e).unwrap();
        assert!(unseal(mine, b"ctx", &weaker).is_err());
        for at in [0, 31, 32, 32 + KEM_CIPHER - 1, 32 + KEM_CIPHER, sealed.len() - 1] {
            let mut bad = sealed.clone();
            bad[at] ^= 1;
            assert!(unseal(mine, b"ctx", &bad).is_err(), "byte {at}");
        }

        // Two boxes for the same key share nothing.
        let again = seal(to, b"ctx", b"chain key", &mut e).unwrap();
        assert_ne!(sealed[..32], again[..32]);
        assert_ne!(sealed[32..64], again[32..64]);

        // A public key that is not a valid ML-KEM key is refused.
        assert!(seal(BoxPublic { x: &x_public, kem: Some(&[0xff; KEM_PUBLIC]) }, b"ctx", b"x", &mut e).is_err());
        // The same seed always gives the same key.
        assert_eq!(kem_public, super::kem_public(&kem.clone()));
    }

    #[test]
    fn the_tight_text_form_round_trips() {
        for len in 0..40usize {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            let text = b44_encode(&data);
            assert!(text.bytes().all(|c| B44.contains(&c)));
            assert_eq!(b44_decode(&text).unwrap(), data);
        }
        assert_eq!(b44_decode(&b44_encode(&[0xff, 0xff])).unwrap(), [0xff, 0xff]);
        assert!(b44_decode("A").is_none());
        assert!(b44_decode("a0").is_none());
        assert!(b44_decode("::::").is_none());
        assert!(b44_decode(":::").is_none(), "more than two bytes' worth");
    }

    #[test]
    fn base64url_round_trips() {
        for len in 0..40usize {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(b64_decode(&b64_encode(&data)).unwrap(), data);
        }
        assert_eq!(b64_encode(b"hello"), "aGVsbG8");
        assert!(b64_decode("a").is_none());
        assert!(b64_decode("a+b/").is_none());
    }
}
