//! Cryptographic building blocks (SPEC.md §7). Nothing here knows about ops
//! or bundles.
//!
//! - Ed25519 signatures, with a domain label mixed into every message.
//! - A one-way key chain (the ratchet).
//! - XChaCha20-Poly1305 for bundle bodies.
//! - A sealed box (ephemeral X25519 + XChaCha20-Poly1305) for handing a chain
//!   key to one replica.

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

const SEAL_OVERHEAD: usize = 32 + 24 + 16;

fn seal_key(shared: &[u8; 32], eph_public: &[u8; 32], to_public: &[u8; 32]) -> Secret {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(eph_public);
    salt[32..].copy_from_slice(to_public);
    derive(shared, &salt, "topdrawer/v1/seal")
}

/// Encrypt `plain` so only the holder of `to_public`'s secret can read it.
/// Output: ephemeral public key, nonce, ciphertext. `context` is bound in and
/// must be supplied again to open.
pub fn seal(to_public: &[u8; 32], context: &[u8], plain: &[u8], entropy: &mut impl Entropy) -> Result<Vec<u8>, CryptoError> {
    let eph = StaticSecret::from(entropy.bytes::<32>());
    let eph_public = PublicKey::from(&eph).to_bytes();
    let shared = eph.diffie_hellman(&PublicKey::from(*to_public));
    if !shared.was_contributory() {
        return Err(CryptoError);
    }
    let key = seal_key(shared.as_bytes(), &eph_public, to_public);
    let nonce = entropy.bytes::<24>();
    let mut out = Vec::with_capacity(plain.len() + SEAL_OVERHEAD);
    out.extend_from_slice(&eph_public);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&encrypt(&key, &nonce, context, plain));
    Ok(out)
}

pub fn unseal(secret: &Secret, context: &[u8], sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if sealed.len() < SEAL_OVERHEAD {
        return Err(CryptoError);
    }
    let eph_public: [u8; 32] = sealed[..32].try_into().expect("length checked");
    let nonce: [u8; 24] = sealed[32..56].try_into().expect("length checked");
    let mine = StaticSecret::from(secret.0);
    let shared = mine.diffie_hellman(&PublicKey::from(eph_public));
    if !shared.was_contributory() {
        return Err(CryptoError);
    }
    let key = seal_key(shared.as_bytes(), &eph_public, &PublicKey::from(&mine).to_bytes());
    decrypt(&key, &nonce, context, &sealed[56..])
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
        let sealed = seal(&box_public(&bet), b"ctx", b"chain key", &mut e).unwrap();
        assert_eq!(unseal(&bet, b"ctx", &sealed).unwrap(), b"chain key");
        assert!(unseal(&bet, b"other", &sealed).is_err());
        assert!(unseal(&Secret([10; 32]), b"ctx", &sealed).is_err());
        assert!(seal(&[0; 32], b"ctx", b"x", &mut e).is_err(), "degenerate public key refused");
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
