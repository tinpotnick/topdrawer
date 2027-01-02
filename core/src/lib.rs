//! Top Drawer protocol core.
//!
//! Ops, merge rules, levels and acknowledgements (SPEC.md §4, §5), and the
//! signed, encrypted bundle format with its key ratchet (§6, §7).
//!
//! The core is deterministic: the caller supplies the clock and the source
//! of randomness.

pub mod backup;
pub mod crypto;
mod ids;
mod level;
mod op;
mod replica;
mod state;
pub mod vault;
pub mod wire;

pub use crypto::Entropy;
pub use ids::{Blob, BlobId, DsaKey, ItemId, KemKey, KeyHash, ParseIdError, PersonId, PublicKey, ReplicaId, Signature, SpaceId};
pub use level::LevelVector;
pub use op::{Op, OpBody, SignedOp, Stamp, Value};
pub use replica::{from_cbor, LEVEL};
pub use wire::{Blobs, NoBlobs};
pub use backup::{BackupInfo, KeptBackup};
pub use replica::{
    BackupRecord, Bundle, Card, Invite, Joining, Known, Mark, PeerStatus, ReceiveError, Receipt, Replica, Snapshot,
};
pub use state::{Attached, Field, Item, Kept, Removal, ReplicaInfo, State, Write};
