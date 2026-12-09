#![allow(dead_code)]
use topdrawer_core::{Entropy, Joining, Replica};

/// Deterministic randomness for tests.
pub struct Rng(pub u64);

impl Rng {
    pub fn seeded(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

impl Entropy for Rng {
    fn fill(&mut self, buf: &mut [u8]) {
        for b in buf {
            *b = (self.next() >> 24) as u8;
        }
    }
}

/// The whole pairing flow: the newcomer shows its invite, the member admits
/// it and hands back a welcome, the newcomer opens it.
pub fn join(member: &mut Replica, person: &str, device: &str, now: u64, e: &mut Rng) -> Replica {
    let joining = Joining::new(person, device, e);
    let welcome = member.admit(joining.invite(), None, now, e).unwrap();
    joining.accept(&member.card(), &welcome).unwrap()
}
