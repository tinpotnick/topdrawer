use crate::ReplicaId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// "What I have": for each replica, the highest seq held with nothing missing
/// below it. Absent means 0.
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LevelVector(pub BTreeMap<ReplicaId, u64>);

impl LevelVector {
    pub fn get(&self, r: ReplicaId) -> u64 {
        self.0.get(&r).copied().unwrap_or(0)
    }

    /// Raise one entry; levels never go down.
    pub fn raise(&mut self, r: ReplicaId, seq: u64) {
        if seq > self.get(r) {
            self.0.insert(r, seq);
        }
    }

    /// Pointwise maximum.
    pub fn merge(&mut self, other: &LevelVector) {
        for (&r, &seq) in &other.0 {
            self.raise(r, seq);
        }
    }

    pub fn covers(&self, r: ReplicaId, seq: u64) -> bool {
        seq <= self.get(r)
    }

    pub fn iter(&self) -> impl Iterator<Item = (ReplicaId, u64)> + '_ {
        self.0.iter().map(|(&r, &s)| (r, s))
    }
}
