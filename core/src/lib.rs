//! Top Drawer protocol core.
//!
//! Ops, merge rules, levels and acknowledgements (SPEC.md §4, §5), and the
//! signed, encrypted bundle format with its key ratchet (§6, §7).
//!
//! The core is deterministic: the caller supplies the clock and the source
//! of randomness.

pub mod crypto;
mod ids;
mod level;
mod op;
mod replica;
mod state;
pub mod wire;

pub use crypto::Entropy;
pub use ids::{Blob, ItemId, ParseIdError, PersonId, PublicKey, ReplicaId, Signature, SpaceId};
pub use level::LevelVector;
pub use op::{Op, OpBody, SignedOp, Stamp, Value};
pub use replica::{Bundle, Card, Invite, Joining, Known, PeerStatus, ReceiveError, Receipt, Replica};
pub use state::{Field, Item, Removal, ReplicaInfo, State, Write};
