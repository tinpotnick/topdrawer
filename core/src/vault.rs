//! Files encrypted under a passphrase or a held key: the backup file and the
//! local store (SPEC.md §4.4, §8.2).
//!
//! ```text
//! kind        4   "TDB1" backup, "TDS1" local store
//! version     1
//! memory      4   Argon2id memory in KiB; 0 means the key was not derived
//! passes      4   Argon2id passes                       (big-endian)
//! lanes       4   Argon2id lanes
//! salt        16
//! nonce       24
//! extra len   2
//! extra       readable by anyone, protected from change
//! body        XChaCha20-Poly1305, everything above as associated data
//! ```

use crate::crypto::{self, Entropy, Secret};
use serde::{Deserialize, Serialize};

pub const BACKUP: [u8; 4] = *b"TDB1";
pub const STORE: [u8; 4] = *b"TDS1";
const VERSION: u8 = 1;
const FIXED: usize = 4 + 1 + 12 + 16 + 24 + 2;
/// Refuse to spend more than this much memory on someone else's say-so.
const MAX_MEMORY_KIB: u32 = 1024 * 1024;
const WORDS: &str = include_str!("words.txt");

/// How hard a passphrase is stretched.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Stretch {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl Stretch {
    /// For the backup file, which may sit where anyone can try guesses at
    /// leisure: about a second and 256 MB.
    pub const BACKUP: Stretch = Stretch { memory_kib: 256 * 1024, passes: 3, lanes: 1 };
    /// For unlocking the local store, which happens often.
    pub const STORE: Stretch = Stretch { memory_kib: 64 * 1024, passes: 2, lanes: 1 };
    /// A key that came from a keystore, not from a passphrase.
    const NONE: Stretch = Stretch { memory_kib: 0, passes: 0, lanes: 0 };
}

/// A key together with how it was derived, so files made with it say how to
/// derive it again.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Key {
    stretch: Stretch,
    salt: [u8; 16],
    secret: Secret,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VaultError {
    /// Not this kind of file, or cut short.
    NotThisKind,
    UnsupportedVersion(u8),
    /// The file asks for more memory than is reasonable.
    TooCostly,
    /// The file needs a passphrase, or needs a held key, and got the other.
    WrongKeyKind,
    /// Wrong passphrase or key, or the file has been altered.
    WrongKeyOrDamaged,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            VaultError::NotThisKind => "not the right kind of file, or it is incomplete",
            VaultError::UnsupportedVersion(_) => "made by a newer version of the format",
            VaultError::TooCostly => "the file asks for an unreasonable amount of memory to open",
            VaultError::WrongKeyKind => "the file is locked a different way",
            VaultError::WrongKeyOrDamaged => "wrong passphrase, or the file has been altered",
        })
    }
}
impl std::error::Error for VaultError {}

/// Lower-case words separated by single spaces.
fn tidy(passphrase: &str) -> String {
    passphrase.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>().join(" ")
}

fn stretch(passphrase: &str, salt: &[u8; 16], s: Stretch) -> Result<Secret, VaultError> {
    use argon2::{Algorithm, Argon2, Params, Version};
    if s.memory_kib > MAX_MEMORY_KIB || s.passes > 64 || s.lanes > 16 {
        return Err(VaultError::TooCostly);
    }
    let params = Params::new(s.memory_kib, s.passes, s.lanes, Some(32)).map_err(|_| VaultError::NotThisKind)?;
    let mut out = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(tidy(passphrase).as_bytes(), salt, &mut out)
        .map_err(|_| VaultError::TooCostly)?;
    Ok(Secret(out))
}

impl Key {
    /// Derive a key from a passphrase with a fresh salt.
    pub fn from_passphrase(passphrase: &str, how: Stretch, entropy: &mut impl Entropy) -> Result<Key, VaultError> {
        let salt = entropy.bytes();
        Ok(Key { stretch: how, secret: stretch(passphrase, &salt, how)?, salt })
    }

    /// A random key, for a platform keystore to hold.
    pub fn random(entropy: &mut impl Entropy) -> Key {
        Key { stretch: Stretch::NONE, salt: entropy.bytes(), secret: Secret(entropy.bytes()) }
    }

    /// Whether this passphrase gives this key: lets someone check they
    /// wrote the recovery phrase down correctly.
    pub fn matches(&self, passphrase: &str) -> bool {
        self.stretch != Stretch::NONE
            && stretch(passphrase, &self.salt, self.stretch).is_ok_and(|s| s == self.secret)
    }

    pub fn stretch(&self) -> Stretch {
        self.stretch
    }
}

/// Encrypt `plain`. `extra` stays readable but cannot be changed.
pub fn seal(kind: [u8; 4], extra: &[u8], key: &Key, plain: &[u8], entropy: &mut impl Entropy) -> Vec<u8> {
    let nonce: [u8; 24] = entropy.bytes();
    let mut out = Vec::with_capacity(FIXED + extra.len() + plain.len() + 16);
    out.extend_from_slice(&kind);
    out.push(VERSION);
    out.extend_from_slice(&key.stretch.memory_kib.to_be_bytes());
    out.extend_from_slice(&key.stretch.passes.to_be_bytes());
    out.extend_from_slice(&key.stretch.lanes.to_be_bytes());
    out.extend_from_slice(&key.salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&(extra.len() as u16).to_be_bytes());
    out.extend_from_slice(extra);
    let body = crypto::encrypt(&key.secret, &nonce, &out, plain);
    out.extend_from_slice(&body);
    out
}

struct Parsed<'a> {
    stretch: Stretch,
    salt: [u8; 16],
    nonce: [u8; 24],
    extra: &'a [u8],
    header: &'a [u8],
    body: &'a [u8],
}

fn parse(bytes: &[u8], kind: [u8; 4]) -> Result<Parsed<'_>, VaultError> {
    if bytes.len() < FIXED || bytes[..4] != kind {
        return Err(VaultError::NotThisKind);
    }
    if bytes[4] != VERSION {
        return Err(VaultError::UnsupportedVersion(bytes[4]));
    }
    let be32 = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    let extra_len = u16::from_be_bytes([bytes[FIXED - 2], bytes[FIXED - 1]]) as usize;
    let extra = bytes.get(FIXED..FIXED + extra_len).ok_or(VaultError::NotThisKind)?;
    Ok(Parsed {
        stretch: Stretch { memory_kib: be32(5), passes: be32(9), lanes: be32(13) },
        salt: bytes[17..33].try_into().expect("16 bytes"),
        nonce: bytes[33..57].try_into().expect("24 bytes"),
        extra,
        header: &bytes[..FIXED + extra_len],
        body: &bytes[FIXED + extra_len..],
    })
}

/// Whether these bytes are a file of this kind at all.
pub fn is(bytes: &[u8], kind: [u8; 4]) -> bool {
    bytes.len() >= FIXED && bytes[..4] == kind
}

/// Whether the file is opened with a passphrase (as opposed to a held key).
pub fn needs_passphrase(bytes: &[u8], kind: [u8; 4]) -> Result<bool, VaultError> {
    Ok(parse(bytes, kind)?.stretch != Stretch::NONE)
}

/// The part of the file anyone can read.
pub fn extra(bytes: &[u8], kind: [u8; 4]) -> Result<&[u8], VaultError> {
    Ok(parse(bytes, kind)?.extra)
}

/// Open with a key already held.
pub fn open(bytes: &[u8], kind: [u8; 4], key: &Key) -> Result<Vec<u8>, VaultError> {
    let p = parse(bytes, kind)?;
    crypto::decrypt(&key.secret, &p.nonce, p.header, p.body).map_err(|_| VaultError::WrongKeyOrDamaged)
}

/// Open with a passphrase. Also returns the key, so the file can be written
/// again without asking twice.
pub fn open_with_passphrase(bytes: &[u8], kind: [u8; 4], passphrase: &str) -> Result<(Vec<u8>, Key), VaultError> {
    let p = parse(bytes, kind)?;
    if p.stretch == Stretch::NONE {
        return Err(VaultError::WrongKeyKind);
    }
    let key = Key { stretch: p.stretch, salt: p.salt, secret: stretch(passphrase, &p.salt, p.stretch)? };
    let plain = crypto::decrypt(&key.secret, &p.nonce, p.header, p.body).map_err(|_| VaultError::WrongKeyOrDamaged)?;
    Ok((plain, key))
}

/// A recovery phrase: `words` words chosen at random from a list of 7,776
/// (the EFF long word list). Five words is about 65 bits.
pub fn new_phrase(words: usize, entropy: &mut impl Entropy) -> String {
    let list: Vec<&str> = WORDS.lines().collect();
    debug_assert_eq!(list.len(), 7776);
    let mut chosen = Vec::with_capacity(words);
    while chosen.len() < words {
        // 62,208 is the largest multiple of 7,776 below 65,536: reject
        // above it so every word is equally likely.
        let n = u16::from_be_bytes(entropy.bytes()) as usize;
        if n < 62_208 {
            chosen.push(list[n % 7776]);
        }
    }
    chosen.join(" ")
}

/// Whether every word is on the list: catches a mistyped phrase before the
/// slow part.
pub fn phrase_words_known(phrase: &str) -> bool {
    let tidy = tidy(phrase);
    !tidy.is_empty() && tidy.split(' ').all(|w| WORDS.lines().any(|known| known == w))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    const QUICK: Stretch = Stretch { memory_kib: 64, passes: 1, lanes: 1 };

    #[test]
    fn passphrase_file_round_trips_and_detects_change() {
        let mut e = Rng(99);
        let key = Key::from_passphrase("Correct  horse battery", QUICK, &mut e).unwrap();
        let file = seal(BACKUP, b"label", &key, b"the contents", &mut e);
        assert!(!file.windows(8).any(|w| w == b"contents"));
        assert_eq!(extra(&file, BACKUP).unwrap(), b"label");
        assert_eq!(open(&file, BACKUP, &key).unwrap(), b"the contents");
        // Spacing and case of the phrase do not matter.
        let (plain, again) = open_with_passphrase(&file, BACKUP, " correct horse  BATTERY ").unwrap();
        assert_eq!((plain.as_slice(), &again), (&b"the contents"[..], &key));
        assert!(key.matches("correct horse battery") && !key.matches("correct horse batter"));
        assert_eq!(open_with_passphrase(&file, BACKUP, "wrong").err(), Some(VaultError::WrongKeyOrDamaged));
        assert_eq!(open(&file, STORE, &key).err(), Some(VaultError::NotThisKind));
        for i in 0..file.len() {
            let mut bad = file.clone();
            bad[i] ^= 1;
            assert!(open_with_passphrase(&bad, BACKUP, "correct horse battery").is_err(), "byte {i}");
        }
    }

    #[test]
    fn held_key_file_needs_that_key() {
        let mut e = Rng(5);
        let key = Key::random(&mut e);
        let file = seal(STORE, b"", &key, b"data", &mut e);
        assert_eq!(needs_passphrase(&file, STORE), Ok(false));
        assert_eq!(open(&file, STORE, &key).unwrap(), b"data");
        assert!(open(&file, STORE, &Key::random(&mut e)).is_err());
        assert_eq!(open_with_passphrase(&file, STORE, "x").err(), Some(VaultError::WrongKeyKind));
        assert!(!key.matches(""));
    }

    #[test]
    fn a_file_cannot_demand_unlimited_memory() {
        let mut e = Rng(6);
        let key = Key::from_passphrase("a b", QUICK, &mut e).unwrap();
        let mut file = seal(BACKUP, b"", &key, b"data", &mut e);
        file[5..9].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(open_with_passphrase(&file, BACKUP, "a b").err(), Some(VaultError::TooCostly));
    }

    #[test]
    fn phrases_are_words_from_the_list() {
        let mut e = Rng(7);
        let a = new_phrase(5, &mut e);
        let b = new_phrase(5, &mut e);
        assert_eq!(a.split(' ').count(), 5);
        assert_ne!(a, b);
        assert!(phrase_words_known(&a) && phrase_words_known(&a.to_uppercase()));
        assert!(!phrase_words_known("zzzz notaword") && !phrase_words_known(""));
        assert_eq!(WORDS.lines().count(), 7776);
    }
}
