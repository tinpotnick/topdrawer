# Top Drawer — zero-hosting shared personal information manager

Status: draft 0.59 (2027-01-02). Everything here is open to change.

## 1. The idea

Two (or a few) people keep a small, private, structured dataset in sync on their
phones — insurance policies and renewal dates, logins, documents, personal
details — with **no server at all**. Sync happens by sharing a file through
whatever the people already use: WhatsApp, email, Signal, AirDrop, a USB stick.

- **Send**: tap *Sync* → the app builds a *bundle* file → the OS share sheet
  opens → pick a chat/contact.
- **Receive**: tap the file in the chat → *Open with Top Drawer* → the app merges it.

The transport is treated as a dumb, untrusted, unreliable pipe. All correctness
and all security live in the bundle format and the merge rules.

Every bundle carries the sender's *levels*: "I have Bob's changes up to 42 and
Bobbette's up to 17". Those double as acknowledgements, so each side can see how
far behind the other is, and what needs sending next.

## 2. Goals and non-goals

Goals

- G1. No hosted component at runtime. No accounts, no relay, no push service.
- G2. Works over any transport that can move a file (and, for small bundles,
  any transport that can move text).
- G3. Tolerates loss, duplication, reordering and long delays (weeks).
- G4. End-to-end encrypted and authenticated; the transport learns nothing
  useful and cannot forge or alter changes.
- G5. Each party can always see sync state: what they hold, what the other is
  known to hold, how stale that knowledge is.
- G6. Shared spaces *and* private spaces in the same app (my own passwords;
  our household policies).
- G7. The protocol is specified independently of the app, with test vectors,
  so there can be more than one implementation.

Non-goals (v1)

- Real-time collaboration, or automatic background sync. A human moves the file.
- Large groups. Designed for 2 people / 2–6 devices; should not break at ~10.
- Defending against a malicious *member*. Members are a trusting household.
  We defend against the transport and against outsiders.
- Browser autofill integration (later, platform-specific).

## 3. Concepts

| Term | Meaning |
|---|---|
| **Space** | A dataset with a fixed set of members. A user has several: e.g. "Mine" (only my devices) and "Home" (me + partner). Sync state is per space. |
| **Replica** | One install of the app on one device, within one space. Has its own id and signing key. Bob's phone and Bob's tablet are two replicas. |
| **Person** | Who a replica belongs to: a random id plus a name ("Bob"). Part of the protocol, so status can be shown per person *and* per device. Bob's phone and tablet edit independently and are tracked separately. |
| **Op** | One atomic change (set a field, delete an item, add a member…), authored and signed by one replica. |
| **Seq** | Each replica numbers its own ops in a space 1, 2, 3… with no gaps. An op's id is `(replica, seq)`. |
| **Level vector** | Map `replica → highest seq held contiguously`. "What I have." |
| **Bundle** | The file that travels. Encrypted. Contains the sender's level vector plus zero or more ops and blobs. |
| **Blob** | Attachment content (PDF of a policy, a photo), addressed by hash. |

## 4. Data model

### 4.1 Items

An item is `{ id, type, fields{}, attachments[] }`. `id` is random 128-bit,
chosen by the creating replica. `type` selects a template; it does not restrict
which fields may exist (unknown fields are preserved and shown generically, so
old app versions never destroy new data).

Starter types:

- `policy` — provider, policy number, what it covers, start, **renewal date**,
  premium, contact number, notes. (Insurance, MOT, TV licence, passport expiry…)
- `login` — title, url, username, password, TOTP secret, notes.
- `identity` — passport / NI / driving licence numbers, etc.
- `document` — title + attachment(s).
- `note` — free text.

Field values are typed: `text`, `secret` (masked in UI, never in notifications),
`date`, `number`, `money`, `url`, `blobref`.

Reminders are **derived locally** from `date` fields plus a per-field
`remind` rule (e.g. 30 and 7 days before). Each device schedules its own local
notifications; nothing needs a server.

### 4.2 Ops

Replicas never send each other "the current record". They send the **changes**
they made, one at a time, like lines in a diary. Each line is an *op*.
Everyone who holds the same set of ops computes the same data from them.

Example — Bob's phone records a new car insurance renewal date:

```
replica : Bob's phone
seq     : 42                  ← Bob's phone's 42nd change in this space
lamport : 107
wall    : 2026-12-08 14:03
body    : SetField { item: <car insurance>, field: "renewal", value: 2027-03-01,
                     prev: [<the write this replaces>] }
sig     : <Bob's phone's signature>
```

- `replica` + `seq` is the op's identity, and `seq` is the "update id" from the
  original idea. Holding Bob's phone's ops 1…42 with none missing is what "I am
  at level 42 of Bob's phone" means.
- `lamport` answers "which of two edits to the same field is later?" without
  trusting phone clocks. Every new op takes a number one higher than the
  highest the author has seen anywhere. If Bobbette edits *after* receiving
  Bob's op, hers is numbered higher and wins. If they edit without having seen
  each other's, the higher number (replica id on a tie) wins and the loser is
  kept and flagged (§4.3).
- `prev` on a field write lists the earlier writes to that field the author
  could see. That is what separates "Bobbette changed it after seeing Bob's
  value" (an ordinary overwrite) from "they both changed it without seeing
  each other's" (a conflict).
- `wall` is the real time, shown to humans only.
- `sig` proves which replica wrote the op, even when a different replica
  passes it on (§7.6).

```
Op {
  replica   : ReplicaId     // author
  seq       : uint          // author's counter in this space, gap-free
  lamport   : uint          // 1 + max lamport the author had seen
  wall      : timestamp     // author's clock; display only, never for ordering
  body      : one of
      SetField   { item, field, value, prev[] }  // also creates the item implicitly
      DelField   { item, field, prev[] }
      SetType    { item, type }
      DelItem    { item, seen }              // seen = author's level vector at the time
      AddBlobRef { item, hash, name, size, mime }
      DelBlobRef { item, hash, adds[] }  // adds = the attachings the author had seen
      Genesis    { signKey, boxKey, nonce, person, name, device }    // founder's first op
      AddReplica { replica, signKey, boxKey, person, name, device }  // a member admits a newcomer
      DelReplica { replica, upto }           // a member removes a device, §7.5
      SetPerson  { person, name }            // rename a person
      SetBoxKey  { boxKey }                  // author's new receiving key, §7.2
      Keep       { space, label, file }      // hold a backup of another space, §8.3
}

SignedOp { bytes, sig }
```

An op is encoded once, by its author, as CBOR. The signature is Ed25519 over
the label `topdrawer/v1/op`, the space id and those exact bytes. Everyone
else stores and forwards `bytes` and `sig` untouched and never re-encodes, so
no canonical encoding is needed.

**Who may write.** An op is accepted only if its author has been admitted:

- The founder admits itself with `Genesis` as its op 1. This is checkable by
  anyone who knows the space id, because the space id *is* a hash of the
  founder's signing key and the nonce (§7.2).
- Everyone else is admitted by an `AddReplica` authored by an existing member.
- An op whose author has not been admitted yet is set aside and not
  acknowledged, so it is offered again later, by which time the admission
  has usually arrived.
- Nobody can be admitted a second time under a different signing key.
- `person` is a random id. Two devices admitted with the same id belong to
  the same person; `name` is used only when the id is new. A person's name is
  the newest `SetPerson`, if any.

**Who is a member.** Membership is worked out from all the `Genesis`,
`AddReplica` and `DelReplica` ops held, and comes out the same whatever order
they arrived in:

- An admission or removal *counts* when its author was validly admitted and
  no removal that counts was made of that author with an `upto` below the
  op's `seq`. `upto` is how many of the target's ops the remover held. So
  once a device is removed, nothing it does about membership afterwards
  counts, whatever clock values it claims.
- Two devices that remove each other without having seen the other's removal
  each cancel the other under that rule, so one must give way: the removal by
  the device that has been in the space longest stands (founder first, then
  by the stamp of the admission).
- The first admission of a replica that counts describes it, and a removed
  replica is never re-admitted.
- Any member may remove any other device. A device cannot remove itself.
- If a newly learned removal shows that a device was admitted by someone who
  no longer had the right, that device is no longer a member and its ops are
  discarded, exactly as if the removal had been known first.
- Ordinary changes (fields, items) written by a device that was validly
  admitted are kept whenever they arrive, including after its removal. In
  practice they stop arriving, because members who know of the removal refuse
  its bundles (§7.5).

### 4.3 Merge rules

The state is a deterministic function of the *set* of ops held, regardless of
arrival order (a CRDT):

- Each `(item, field)` keeps every write it has received. The value is the
  write with the highest `(lamport, replica)`, compared lexicographically.
  Wall clocks are not used.
- A write is *replaced* once another write names it in `prev`. Writes nobody
  has replaced are the field's *heads*. More than one head means concurrent
  edits: the highest is the value, the others are conflicts. A later write,
  made having seen them all, names them all in `prev` and settles it.
- An item is deleted when at least one `DelItem` exists and every op that
  wrote to the item is covered by some deleter's `seen` vector. An edit no
  deleter had seen therefore brings the item back, with all its fields: an
  edit is never lost. The deletion stays visible in history.
- Attachment refs are an add-wins set: taking a file off cancels only the
  attachings its author had seen, so one made without sight of the removal
  keeps the file attached (§19).
- The **losing value of a concurrent write is kept** and flagged. For a password manager, silently discarding one of two concurrent
  password edits is unacceptable; the UI shows "also set to … by Bobbette's
  phone on 3 Dec".
- Ops from one author are applied strictly in `seq` order. An op whose
  predecessor is missing is held in a pending area, not applied. This is what
  makes a single number per author a complete description of what you hold.

### 4.4 Local storage

**As built so far:** the whole of a replica's state is one file, written to a
temporary name and renamed, so a change is saved completely or not at all. It
is encrypted as a whole (below). At a few kilobytes per space that is simpler
and no slower than a database. The design in the rest of this section is what
it should become once attachments make the file large; it is not built.
Attached files (§19) are kept apart from it, one sealed file each, so the
replica's own file stays small.

**Encryption at rest.** The file is a sealed file of kind `TDS1` (format in
§8.2): XChaCha20-Poly1305 under a key that the app will keep in the platform
keystore behind the device unlock. The command-line tool has no keystore, so
it derives the key from a passphrase (`TD_PASSPHRASE`) with Argon2id at
64 MB and two passes. The device's private keys are inside that file.

**In the app** each space is one such file, named by its space id, and a
`profile` file lists the spaces with this device's own names for them (the
name of a space is local, not shared). All are sealed under one random
*store key*. The store key is itself kept one of two ways:

- **Android:** wrapped by an AES key that never leaves the Android Keystore
  and works only after the person shows a fingerprint, a face or the screen
  lock. On Android 11 and later each use of the key needs its own
  authentication; earlier versions cannot tie the screen lock to one use, so
  there it works for ten seconds after the prompt. The store key goes from
  the keystore to the Rust side without passing through the web view.
- **Desktop:** sealed under a passphrase (Argon2id as above). No desktop
  keystore is used yet.

Consequences worth knowing: if the phone's screen lock is removed, Android
destroys the Keystore key and that device's store cannot be opened again;
the data has to come back from a backup or another device. Android's own
backup and device-to-device transfer are switched off for the app, both
because the store would be useless elsewhere and because a copied replica
would reuse sequence numbers (§5.6).

The store locks when the app is started, when it has been in the background
for two minutes, and after five minutes without use. The last is enforced
on the Rust side as well as by the interface.

**Locking never costs what was being typed** (found in use 2026-12-16: a
policy took long enough to fill in that Save was refused with "Top Drawer
is locked", and the only way on was to leave, unlock and type it again).
Three rules:

- *Typing is use.* The Rust side counts only what it is asked, and someone
  filling in a form asks it nothing. While there are touches or keys the
  interface tells it once a minute that someone is there (`status`).
- *A form with something typed in it is covered, not thrown away.* When
  the lock falls and a form has been typed into, the keys are dropped on
  the Rust side as always, and the unlock screen is drawn over the top of
  the screen, which can be neither seen nor reached. After unlocking the
  cover goes and the form is as it was. With nothing typed, everything is
  cleared from the window as before.
- *Unlocking is offered wherever it is needed.* Any command refused
  because the store is locked brings up the same cover; once unlocked, the
  command is asked again and the person carries on.

The cost, stated: while covered, what was typed (which may include a new
password) and whatever else that screen showed stays in the window's
memory. Before, a lock emptied the window. It is still gone when the app
is closed. Nothing is written to disk.

**What is written must read back** (found in use 2026-12-27). A detail of
more than about 4,000 characters, such as a key file kept as text, was
saved without complaint, and the store then refused to open: "A space on
this device is damaged or from another version." Nothing was lost; the
file held everything. The CBOR reader takes each byte string through a
working buffer of 4,096 bytes unless given a larger one, and a signed op
is a byte string, so one large op could be written and not read. The
same reader is used for files from other devices and for backups, so
such an op could not be received or restored either. The reader is now
given a buffer as large as its input, in the one function every part
uses. There is no limit on the length of a detail other than the 64 MiB
limit on a file's contents (§6).

Two kinds of data with opposite needs:

- **Protocol bookkeeping** — op log, level vectors, ratchet keys, pending ops.
  Fixed shape, and it must change *atomically*: a bundle is applied completely
  or not at all, and a ratchet key must never be advanced without the matching
  data being saved (or the reverse).
- **Item content** — deliberately schemaless (§4.1).

So: a transactional embedded database for the bookkeeping, with item content
stored in it as documents. Recommended: SQLite, with a handful of fixed tables
and the flexible parts as JSON/CBOR columns. Loose JSON files are ruled out by
the atomicity requirement, not by the data's shape.

| Store | Key | Value |
|---|---|---|
| `ops` | (space, replica, seq) | signed op bytes, exactly as received |
| `pending` | (space, replica, seq) | ops waiting for a predecessor |
| `items` | (space, item) | materialised document: fields, stamps, history |
| `levels` | (space, about, replica) | `have` and every `known[r]`, with timestamps |
| `replicas` | (space, replica) | keys, person, removed-at |
| `chains` | (space, replica) | ratchet state, §7.3 |
| `blobs` | hash | bytes (or a file path) |
| `spaces` | space | name, own replica id, base snapshot, last backup |

`items` is a cache: it can always be rebuilt from the base snapshot plus `ops`.
The core library talks to storage through a small interface (get/put/range
within a transaction), so the same core runs on SQLite in the app and on an
in-memory map in tests. The whole store is encrypted at rest.

### 4.5 Moving items between spaces

An item lives in exactly one space: it is private or shared, never both. Moving
is a local, single-transaction pair of changes: the item is created in the
destination space (new item id, current values and attachments, no history)
and deleted in the source space.

Moving out of a shared space cannot make the other members forget what they
already saw; the UI says so, as it does for removal (§7.5).

## 5. Sync protocol

### 5.1 State each replica keeps (per space)

- `have` — its own level vector.
- `known[r]` — for every other replica `r`, the newest level vector `r` has
  reported, and when that report was made/received. Vectors only ever grow, so
  merging two reports is a pointwise max.
- the op log (until compacted, §5.6), pending ops, blobs.

### 5.2 Bundle contents (plaintext, before encryption)

```
Bundle {
  sender   : ReplicaId
  created  : timestamp
  have     : LevelVector                  // the acknowledgement
  known    : { ReplicaId → LevelVector }  // gossip of what sender believes others hold
  chains   : { ReplicaId → generation }   // which ratchet chains the sender holds, §7.3
  ops      : [Op]                         // may be empty → pure ack
  blobs    : [ { hash, bytes } ]          // optional
  wants    : [ hash ]                     // blobs the sender lacks
  snapshot : optional (see §5.6)
  sig      : sender's Ed25519 over header + everything above
}
```

A bundle is not addressed. Any member of the space can open any bundle, so one
bundle dropped in a family group chat updates everyone.

### 5.3 Building a bundle

Target is a replica `R`, a person, or "everyone". Include every op `o` held
where `o.seq > known[R][o.replica]` (for several targets, the pointwise minimum
of their known vectors).

Consequences, all intended:

- Selection is based on what the recipient has **acknowledged**, not on what
  was previously sent. A bundle that got lost is simply covered by the next one.
  Nothing needs a retry mechanism.
- Ops by third replicas are relayed. Bob's tablet can reach Bobbette's phone via
  Bob's phone. Safe because each op carries its author's signature.
- If nothing is outstanding the bundle is a pure ack, a few hundred bytes.
- The cost: until an acknowledgement comes back, each new bundle repeats the
  previous one's ops plus whatever is new. Ops are small and the bundle is
  compressed, so this is cheap; the incentive to reply with an ack is built in.
  Attachments are the exception and are handled separately (§5.7).

### 5.4 Receiving a bundle

1. Decrypt and verify (§7). Reject on failure; nothing is partially applied.
   A bundle older than the newest already opened from that sender can no
   longer be decrypted (§7.3). It is reported as "already superseded" and
   ignored; anything it carried that is still unacknowledged will be resent.
2. For each op: verify the author signature; discard if already held
   (duplicates are harmless); apply if next-in-sequence; otherwise park as
   pending. Re-scan pending after each apply.
3. `known[sender] = max(known[sender], bundle.have)`; merge `bundle.known`
   likewise for other replicas.
4. Store blobs whose hash is referenced; note `wants`.
5. Report to the user: "3 changes from Bobbette. She has all of yours." /
   "She is 2 behind — send?" If the incoming `have` shows the sender lacks ops
   we hold, or we just received new ops, offer a one-tap reply bundle.

Receiving the same bundle twice, or an old bundle after a newer one, is a no-op.

**What a file did is always said (built 2026-12-29).** Found in use: a file
opened with the app on a phone brought the app forward and nothing was
said, so there was no telling whether it had gone in.

- The panel after a file is headed "File opened" with the space's name,
  and lists the items the file added, changed or deleted, by title. One
  that was added or changed opens when pressed. More than eight are cut
  short with a count. The list is worked out by comparing the items before
  and after, so it is right whatever the file carried; titles only, never
  a secret.
- A file the phone could not hand to the app, one with nothing in it, and
  one over 16 MB each used to be dropped without a word. Each now puts up
  "That file could not be opened" with the reason.
- The app also looks for a waiting file whenever it comes to the front, not
  only when it is told it had been hidden.

Not known: which of these the fault found in use was. It has not been seen
again on a phone since.

### 5.5 What the user sees

Per space, grouped by person, one line per device:

```
Bobbette                                   3 changes not yet seen by her
  Phone    has yours up to 39 of 42        last heard 3 Dec
           you have hers up to 17          (complete as far as you know)
Bob (you)
  Tablet   has yours up to 42 of 42        last heard 6 Dec
           you have its up to 5
```

Sending "to Bobbette" targets all of her devices at once (§5.3).

Plus: a badge on *Sync* when anyone is known to be behind; a warning when
pending ops exist ("changes 5–6 from Bob's tablet are missing; ask for a
sync"); a gentle nudge if unacknowledged changes are older than N days.

Note the inherent limit: you can only know the other side is ahead of you once
*something* from them arrives. "Complete as far as you know" is the honest
wording.

### 5.6 Snapshots and compaction

- **Compaction ("folding")**: an op is *stable* once every current member is
  known to hold it (pointwise minimum over `have` and every `known[r]`).
  Stable ops are dropped; their effect stays in the data, history included.
  For each author the replica remembers how many ops were folded and the
  lamport of the last. An op at or below that mark is treated as already held.
- **Membership ops are never dropped.** `Genesis`, `AddReplica`, `DelReplica`
  and `SetBoxKey` are kept for ever with their signatures, however old.
- **Snapshot**: the data as its sender holds it, the fold marks, and the kept
  membership ops. A bundle carries one when a target is known to lack ops the
  sender has folded; the welcome to a joining device always does. The
  receiver checks the membership ops against their authors' signatures,
  starting from the founder, exactly as for ordinary ops. It merges the rest
  as given and moves its own marks up.
- So a snapshot's *content* is vouched for by its sender only: a member can
  put words in another member's mouth this way. Acceptable under the
  trusting-household assumption. *Who is a member, and where their keys go,*
  is never taken on trust, so a snapshot cannot let anyone in or redirect
  anyone's keys.
- A snapshot from a device believed removed is never looked at (§7.5).
- A snapshot carries the content of everyone its *sender* accepts. If the
  receiver holds the op that let one of those devices in and knows it does
  not count (it was made by a device already removed), what that device
  wrote is dropped from what the snapshot brought, as its ops would have
  been. Without this the receiver kept it and the sender, on learning of
  the removal, dropped it, and the two never agreed again. Found by the
  randomised tests while draft 0.59 was being built; the fault was in
  every release up to 0.1.5 and needed a removal, a device let in by the
  removed one, and a snapshot, all crossing in the post.
- A replica that has gone silent blocks compaction. That is fine at this scale;
  the remedy is removing the dead replica (§7.5).
- Not built: dropping old history or tombstones. Everything ever written to a
  field is still kept.
- Known gap: a device put back to an earlier state (restored from a phone
  image) is not noticed, and will reuse sequence numbers. Restore from a
  backup file instead (§8.2).

### 5.7 Blobs

Ops reference blobs by SHA-256. Blob bytes travel in bundles but are decoupled
from op sync: a sender may omit them and the receiver lists them in `wants`
in its next bundle.

As built (§19): a replica puts a blob in a bundle once, alongside the op
that attached it, and again whenever a member's `wants` names it. At most
24 MB of blobs go in one bundle; what does not fit is left to `wants`. A
blob is kept by the receiver only if an item that is not deleted refers to
it and its bytes hash to its name. Not built: splitting one blob across
several bundles (the 10 MB limit on a file makes it unnecessary), and a
choice for the person about whether to send them.

## 6. Bundle file format

```
magic       4   "TDR1"
version     1   = 1
space hint  8   first 8 bytes of SHA-256("topdrawer/v1/space-hint\0" ‖ spaceId)
sender      16  replica id — selects the key chain
generation  4   which of the sender's chains (§7.3)        big-endian
counter     4   position on that chain = bundle number      big-endian
nonce       24
key count   2                                               big-endian
keys        per entry: recipient 16, length 2, sealed chain key (§7.3)
body        XChaCha20-Poly1305( signature 64 ‖ DEFLATE( CBOR(Bundle) ) )
```

- Everything before the body is the *header*. It is the associated data of
  the encryption and is covered by the sender's signature, so no byte of the
  file can be altered undetected.
- The signature is the sender's Ed25519 over the label `topdrawer/v1/bundle`,
  the header, and the uncompressed CBOR body. Since draft 0.59 a sender
  with an ML-DSA key adds its ML-DSA-65 signature over the same, after the
  compressed body (§7.9).
- Compression is raw DEFLATE rather than zstd: a pure-Rust implementation
  keeps the core free of C dependencies, which matters for the phone builds.
- File name: `sync-<date>.topdrawer`. No names, no space title in the clear.
- **Text form**: the same bytes, base64url without padding, as
  `topdrawer:1:<base64url>`, for transports that only carry text, for pasting,
  and as a QR code when small enough. A pure acknowledgement is about 250
  bytes once keys have been exchanged.
- Never embed in an image: messengers recompress pictures. Always send as a
  document/file.

### 6.1 Format levels (agreed and built 2026-12-28)

**Why.** Attached files (§19) added two kinds of op. An app from before
them cannot read such an op, and refused the whole file as "damaged or
altered", which is untrue and frightening, and tells the person nothing
about what to do. Refusing is right; the words were wrong, and the sender
was given no warning either.

**The level.** One number for the format of what passes between devices
and is kept on them. It goes up by one whenever something is added that an
earlier app could not take in. Level 1 is the first release; level 2 adds
attached files; level 3 adds the ML-KEM half of a device's box key (§7.9). It is not the app's version: most releases change nothing
here.

- Every bundle says what its sender **speaks** (its app's level) and what
  the bundle **needs** (the highest level of anything in it: each op has a
  level, and so has a snapshot's content). Both are inside the encrypted
  body. An app from before levels says neither, and counts as level 1.
- **Receiving.** A bundle that needs more than this app speaks is refused
  whole, before any op in it is read, and the person is told: made by a
  newer Top Drawer, update this device, open it again, nothing is lost.
  Nothing is lost because nothing was acknowledged: the sender goes on
  including those changes until this device reports having them (§5.3).
  A welcome is a bundle and is treated the same.
- **Why refuse, and not take what is understood.** Ops from one author are
  numbered without gaps (§4.2), and an op is folded into the data and
  dropped once everyone has it (§5.6). A device that skipped an op it did
  not understand could never apply it later. Holding back the whole file
  until the app is updated loses nothing and needs no new machinery.
- **Needs is what is in the file, not who made it.** A newer app that has
  used nothing new makes files an older app takes in as before. A household
  is held up only when someone uses the new thing.
- **Sending.** Each replica remembers what every other member last said it
  speaks. A member that has not been heard from, or whose app predates
  levels, is taken to speak level 1. Where using something would make a
  file some member is not known to be able to read, the app says so first,
  by name. Built for attached files: the Files section of an item names the
  devices, and People and devices marks them. The warning goes when a file
  from that device shows it has caught up. It is a warning, not a bar: the
  person may know the other phone was updated yesterday.

**What this cannot mend.** The first release (0.1.0) knows nothing of
levels and will still call such a file damaged. The sender is warned, which
is the half that can be done from here.

**Not covered.** Backups and the move file carry no level. An older app
restoring a newer backup takes the items and silently leaves what it does
not know (attached files). A device being moved to is, in practice, newly
installed.

## 7. Security

### 7.1 Threat model

- The transport and its operator see only ciphertext, sizes and timing.
- Bundles live forever in chat histories and mailboxes, and may be backed up to
  third-party clouds. Assume every bundle ever sent is eventually available to
  an attacker.
- A lost/stolen locked phone must not reveal data.
- Members are trusted. A member can lie, replay, or leak; we do not defend.

### 7.2 Keys

- **Signing key** (Ed25519), one per replica, long-lived. This *is* the
  replica's identity. It signs ops and bundles and is never used to encrypt.
  Since draft 0.59 an ML-DSA-65 key beside it, also long-lived, signs
  bundles, welcomes and the ops that decide membership a second time
  (§7.9).
- **Box key**, one per replica, rotating: an X25519 key and, since draft
  0.58, an ML-KEM-768 key beside it (§7.9). Used only to receive sealed
  chain keys. A replica announces a new one with a `SetBoxKey` op, at the
  same time as each periodic change of its sending chain (§7.3). It keeps the
  old private half, to open keys sealed before the others heard, until every
  member has acknowledged that op; then it is destroyed.
- **Sending chain**, one per replica per space: the ratchet (§7.3).
- There is no space-wide key.
- **Space id** = first 16 bytes of SHA-256(`topdrawer/v1/space\0` ‖ founder's
  signing key ‖ a random 16-byte nonce). The founder's identity is therefore
  built into the space id, and a replica that joined through any member can
  verify the founder without ever having met it.
- Private keys live in the platform keystore where possible. The local
  database is encrypted at rest; unlock by biometrics/PIN.

### 7.3 Ratchet (forward secrecy)

Each replica owns a *sending chain*; every other member holds a copy of it.

```
bundleKey[n]   = HKDF-SHA256(chainKey[n], info "topdrawer/v1/bundle")
chainKey[n+1]  = HKDF-SHA256(chainKey[n], info "topdrawer/v1/chain")   then chainKey[n] is deleted
```

- **Sending**: encrypt bundle number `n` with `bundleKey[n]`, step the chain,
  delete the old key. The step is committed to storage *before* the file is
  handed to the share sheet.
- **Receiving** a bundle with counter `n` from sender `S`, holding `S`'s chain
  at position `p`:
  - `n ≥ p`: step forward to `n` (bounded, e.g. at most 10,000 steps), decrypt,
    and on success keep `chainKey[n+1]` only. Keys for skipped bundles are not
    retained.
  - `n < p`: the key is gone. The bundle is "already superseded". This is
    harmless by design: senders resend whatever has not been acknowledged
    (§5.3), so lost and late bundles never need to be readable.
- Effect: keys taken from a device open nothing sent before that device's
  current chain positions. Old files in chat histories become permanently
  unreadable to everyone, members included.

**Starting a new chain (rekey).** A replica picks a fresh random chain key,
increments `generation`, and puts the new key in the bundle header's key list (§6),
sealed separately to each member's current box key. It repeats the
entry for a member until that member's `chains` report shows the new
generation. A rekey happens:

- when a replica joins (its first chain),
- when any replica is removed (every remaining replica rekeys, §7.5),
- periodically, so that a thief who copied keys once is eventually locked out
  again: on the first bundle sent once the current chain is 30 days old or has
  carried 100 bundles, whichever comes first.

**Sealing a chain key.** A fresh X25519 key pair is made for each entry.
The shared secret with the recipient's box key goes through HKDF (salt: both
public keys; info `topdrawer/v1/seal`) to key XChaCha20-Poly1305. Space,
sender, recipient, generation and counter are bound in as associated data. An
entry is `ephemeral public key 32 ‖ nonce 24 ‖ ciphertext`. That is the
form for a box key with no ML-KEM half; one with both is sealed both ways,
as §7.9 sets out. Anyone can make
such an entry, so a received chain key is trusted only once the bundle it
unlocks has passed the sender's signature check.

A receiver keeps one position per sender: the newest generation. A bundle on
a chain the receiver has no key for is refused with "no key"; the sender keeps
attaching the key until the receiver reports having it, so asking for a newer
bundle resolves it.

### 7.4 Pairing — QR only

Adding a replica needs the two devices in the same room. Scanning a code off
the other person's screen is what proves whose key it is; there is no remote
introduction.

1. **Joiner shows a QR, the *invite*** (`TDJOIN:2:…`; `tdjoin:1:…` from an
   app before draft 0.58): its replica id, signing public key, first box
   key with its ML-KEM half, the hash of its ML-DSA signing key (§7.9), a
   one-time *pairing* box key, and the person and device names it
   suggests.
2. **Member scans it**, says whether this is a new person or another device
   of someone already in the space, and authors `AddReplica`.
3. **Member shows a QR, its *card*** (`tdcard:1:…`): space id, its replica id
   and signing public key, and the hash of its ML-DSA key when it has one.
   Joiner scans it.
4. **Member sends the welcome** as a file over any transport: sealed to the
   pairing key and the invite's ML-KEM key together (§7.9), signed by the
   member. It contains every op the member holds
   (a snapshot, once those exist) and where every member's key chain has got
   to, the member's own included.
5. **Joiner opens it.** It checks the signature against the key scanned in
   step 3, replays the ops, and insists that the history is complete, that it
   leads from the founder (verified through the space id) to the scanned
   member under the scanned key, and that it shows this device admitted. It
   then destroys the pairing private key, announces its ML-DSA key as its
   first op (§7.9), and sends its first bundle, which carries its chain
   key for everyone.

The welcome file is useless to anyone else: it only opens with a key that
existed for a few minutes on the joiner's phone. Adding your own second device
is the same flow. Members not in the room learn of the newcomer through the
`AddReplica` op, relayed by anyone, the newcomer included (changed
2026-12-28, see below). Because the
welcome passes on the other members' chain positions, the newcomer can open
their bundles straight away, even ones made before they had heard of it.

Admitting the same invite twice is harmless and produces a fresh welcome, in
case the first went astray.

**A bundle from a device not heard of (changed 2026-12-28).** Until this
date a member refused a bundle whose sender it did not know, and had to be
told of the newcomer by an older member first. That made it impossible for
a device to take over from one that is gone (§7.8): the only member who
could vouch for it was the one being retired. Now such a bundle is opened
on a copy of the replica. The chain key is in its header, sealed to this
member's box key; the body is decrypted and its signed ops merged (never a
snapshot). It is kept only if, afterwards, the sender is a current member
and the bundle's signature verifies under the key the sender was admitted
with. Otherwise the copy is thrown away and the bundle refused as before.
Nothing is trusted that was not already: the `AddReplica` op is signed by a
member this device knows, and would have been accepted from anyone who
relayed it. The cost is that a stranger can make a device spend the effort
of one decryption and merge before being refused.

**Welcome file.** Magic `TDW1`, version, space hint 8, sender 16, recipient
16; then a sealed box (§7.3) to the pairing key, with that header bound in,
of: signature 64 ‖ DEFLATE(CBOR(ops and levels, chain positions)). The
signature is Ed25519 over `topdrawer/v1/welcome`, the header and the
uncompressed contents; a member with an ML-DSA key adds that signature
after the compressed contents, as on a bundle (§7.9).

### 7.5 Removal

Any member can remove any other device with `DelReplica` (rules in §4.2).

- The remover, and every member as it learns of the removal, starts a new
  sending chain before sending anything else and gives the key only to the
  remaining members. The removed device can therefore read nothing sent by a
  member who knows.
- Members who know refuse the removed device's bundles. A change it made
  that reaches a member who has *not* yet heard is kept and passed on like
  any other; nothing it wrote while a member is lost.
- One exception to refusing: a bundle from a device believed removed is
  examined, and accepted only if what it carries shows the removal does not
  stand (two devices removed each other and this member had heard one side).
- The removed device keeps everything it already had — the UI must say so
  ("change any passwords it could see"). It is not told it was removed; it
  simply stops being able to open anything.
- A device admitted by a device that was, at that moment, already being
  removed elsewhere does not get in. Pair it again with a current member.

### 7.6 Why sign as well as encrypt

Encryption and signing answer different questions.

- Being able to **decrypt** a bundle shows only that it was made by *someone
  holding that chain key* — and every member holds a copy of every chain. It
  cannot tell Bob's phone from Bobbette's, or from a removed replica that still
  remembers an old key. (Encrypting to a public key says even less: anyone can
  do that.)
- A **signature** can only be made by the one replica holding that private
  key.

Signatures are therefore what make these safe: relaying ops written by a third
replica; the "changed by" shown in history; rejecting forgeries by a removed
replica; and trusting the welcome bundle during pairing. Every op is signed by
its author and every bundle by its sender, inside the encryption so the
transport cannot see who signed.

### 7.7 Known limits (stated honestly)

- This is standard parts (hash ratchet, sealed boxes, sender chains as used for
  group messaging) in a new arrangement. It has had **no independent review**
  and must get one before holding real passwords.
- A replica that has not opened recent bundles still holds the keys for them.
  Forward secrecy reaches back only as far as each device has caught up.
- A sealed chain key is exposed until the box key it was sealed to is rotated
  out and deleted.
- An ordinary change is signed with Ed25519 alone; files and changes of
  membership are signed twice (§7.9, "What this does not do").
- Backups (§8) are not forward secret; that is what a backup is.
- Metadata: size, timing, sender id and bundle counter are visible, and
  `spaceHint` links bundles of the same space.
- Removal is aimed at a lost or retired device, or one whose thief cannot use
  the app. It does not settle a fight: if a removed device still under
  someone's control removes its remover without acknowledging its own
  removal, the older of the two devices wins. A stolen, *unlocked* device
  that has been in the space longer than the device trying to remove it can
  therefore hold its place. The members will see what happened; the answer
  is a new space.
- Until a member hears of a removal, it still sends to the removed device.
- No recovery authority. See §8.

### 7.8 Moving to a new device (agreed and built 2026-12-28)

**Why.** Found in use, moving two phones to the app's new identifier: a new
phone is the one thing every household is certain to meet, and as built it
took knowing that shared spaces are joined again from someone else, that
spaces of one's own come back from a backup, and that the old device must
then be removed from each space by hand. The app also refuses Android's own
phone-to-phone copy, on purpose (§9), so a person who sets up a new phone
the usual way finds Top Drawer installed and empty. Restoring a backup
cannot be the answer, for the reasons in §8.2: it must never resume an old
identity.

**What it is.** The old device, while it still works, lets the new one into
every space as another device of the same person, and hands it everything
in one file. The new device then removes the old one. It is pairing (§7.4),
done for all spaces at once, with the removal added. The new device has an
identity of its own; nothing is copied that would let it pass as the old.

1. **The new device shows a code** (`TDMOVE:2:…`; `tdmove:1:…` before
   draft 0.58): an invite as in §7.4,
   under a prefix of its own so that it cannot be taken for a request to
   join one space, nor the other way about.
2. **The old device scans it**, shows what will go, and on a second press
   admits the new device to every space it is a member of, as a device of
   the person this device belongs to there. It makes **the move file**: for
   each space the old device's name for it, its card (§7.4 step 3) and the
   welcome; and the key its backups are made with, so the same recovery
   words go on working.
3. **The old device shows a code** (`tdfrom:1:…`): SHA-256 over
   `topdrawer/v1/move` and the whole file. This does the job the card does
   in pairing: what was read off the old device's screen is what makes the
   file trusted. The cards inside are trusted because the file is.
4. **The file travels** any way the person likes.
5. **The new device opens it**: checks it against the scanned code, opens
   every welcome exactly as in §7.4 step 5, and authors `DelReplica` for the
   old device in every space. All of it or none. Spaces already on the
   device are left alone and named. A space on the new device that is empty
   and unshared makes way (a new device starts with one). The pairing key
   is destroyed.
6. **The others hear from the new device's first file**, which carries the
   admission and the removal together (§7.4, a bundle from a device not
   heard of). Nothing need be sent from the old device.
7. **The old device is cleared** by the person, once the new one shows
   everything: every file Top Drawer keeps there is removed and it is as it
   was before set-up. This is offered only on a device that has made a move
   file. A device cannot remove itself (§4.2), and does not need to.

One identity is used by the new device in every space. An op's signature
covers the space id (§4.2) and a welcome's header names the space, so
nothing signed for one space can be replayed in another.

**Move file.** Magic `TDM1`, version, recipient replica 16; then a sealed
box (§7.3) to the pairing key, with that header bound in, of
DEFLATE(CBOR(person, device, backup key, and for each space: name, card,
welcome)). Each welcome inside is sealed and signed as usual.

**If it goes wrong.**
- The file never arrives: the old device can make it again (a fresh file
  and a fresh code to scan), or say the move did not happen, which removes
  the device it let in from every space and carries on.
- The old device is used after the move: its changes reach anyone who has
  not yet heard of the removal and are kept (§7.5); after that it is
  refused. The app says on its home screen that it has been moved.
- The old device is lost or broken: none of this can be used. Shared spaces
  are joined again from another member and the lost device removed; spaces
  held alone come back from a backup. The screen that starts a move says so.

**Not carried over:** the record of the last backup (the new device has not
made one), and backups kept for others' safekeeping under the old device's
name (§8.3), which stay listed under the removed device until the new one
makes a backup of its own.

**Limits.** Between steps 2 and 5 the old device has admitted a device that
may never appear; undoing the move tidies that. Someone who can unlock the
old device can move everything to a device of theirs: but they could
already read everything on it. The move file is as safe to send as a
welcome: it opens only with a key that exists for a few minutes on the new
device.

### 7.9 Handing keys over under two locks, and signing twice (asked for by the user; built 2027-01-02)

**Why.** In December 2026 two AI laboratories said that unreleased models
had found weaknesses in some widely used cryptography, and press reports
pointed at elliptic curves. Nothing has been published and no curve named.
Separately, a large enough quantum computer has been known since 1994 to
break every elliptic curve, and the standards bodies are already moving
off them. Top Drawer used Curve25519 in two places: X25519 to hand a chain
key to a device, and Ed25519 to sign. Everything else (XChaCha20-Poly1305,
HKDF-SHA256, Argon2id) is symmetric and is not what either worry is about.
The user's decision: do not wait to find out; move key handover to
something that does not rest on the curve alone.

**What was chosen.** X25519 and ML-KEM-768 together. ML-KEM is the NIST
standard for this (FIPS 203), built on a different kind of mathematics,
and the laboratories said the post-quantum standards are not affected.
Both are used, not ML-KEM in place of X25519: ML-KEM is young, and if
*it* turns out to have a flaw the handover is then no worse than it was.
To read a handed-over key without the private keys, both have to be
broken. This is the arrangement the wider world has settled on for the
same reason.

**The box key has two halves.** A replica's box key is its X25519 key and
an ML-KEM-768 key (public half 1,184 bytes; the private half is kept as its
64-byte seed). `Genesis`, `AddReplica` and `SetBoxKey` carry the second
half as `kem_key`, absent when there is none; a `SetBoxKey` without one
means the replica has none from then on. Both halves are replaced together
whenever the box key is (§7.3).

**Sealing both ways.** To a box key with both halves:

```
ephemeral X25519 public 32 ‖ ML-KEM ciphertext 1088 ‖ nonce 24 ‖ ciphertext
key = HKDF-SHA256( ikm  = X25519 shared secret ‖ ML-KEM shared secret,
                   salt = SHA-256(ephemeral public ‖ ML-KEM ciphertext ‖
                                  recipient's X25519 public ‖ recipient's ML-KEM public),
                   info = "topdrawer/v1/seal-hybrid" )
```

then XChaCha20-Poly1305 with the same associated data as before. A private
key with both halves opens only a box sealed both ways: one sealed to its
X25519 half alone is refused, so a weaker box cannot be passed off in
place of a stronger one. Which form an entry takes is decided by the key
it was sealed to, and the header layout of §6 is unchanged.

The same sealing is used for the three things that were sealed to X25519:
a chain key in a bundle header, the welcome (to the pairing key and the
invite's ML-KEM key), and the move file (§7.8).

**The pairing code.** The invite must carry the ML-KEM public key, which
is 37 times the size of the X25519 one. The choice put to the user was
between that and a random secret in the code mixed into the welcome's key,
which keeps the code small but makes it matter who sees it. The user chose
the key in the code: a key exchange should need nothing kept secret, and
this one still does not. A photographed code is harmless even with the
curve broken.

- One ML-KEM key in the invite, not two. It is the ML-KEM half of the
  device's first box key, and the welcome is sealed to it together with
  the one-time X25519 pairing key. A pairing ML-KEM key as well would
  double the code for little: whoever later holds the device's box key
  holds the device.
- The code is written in the 44 characters a QR code packs into 5.5 bits
  each (figures, capitals, `$%*+-./:`; two bytes to three characters), as
  `TDJOIN:2:…` and `TDMOVE:2:…`. That is within a few per cent of raw
  bytes and still text that can be copied. The 45th such character, the
  space, is left out so that a pasted code can be trimmed.
- The result is a square 129 across where it was 57 (125 with the
  ML-KEM key; the hash of the ML-DSA key, draft 0.59, took it to 129).
  It is drawn as wide as the screen allows, and the camera is asked for
  a sharper picture.
  **Tried on real phones: not yet.** If it does not scan reliably, the
  agreed fallback is the same code shown as three smaller squares in turn.
- An app from before this shows `tdjoin:1:…`, which is still read. An app
  from before this cannot read `TDJOIN:2:…`, and says it is not a code it
  knows: the device letting someone in has to be updated first.

**Format level 3.** An op that carries a `kem_key` needs level 3 (§6.1),
and so does the data of a space in which any device has one. So:

- **A new space** has both halves from its first op.
- **A space from before** goes on exactly as it was until every member's
  app is known to speak level 3 (each has sent a file since updating).
  Nothing is made that an un-updated device could not read. Then each
  device, on the next file it makes, replaces its box key with one that
  has both halves.
- **A chain whose key went out under X25519 alone is left behind.** Each
  sending chain remembers whether its key has only ever been handed to box
  keys with both halves. While any member has a box key without its second
  half, every chain counts as not so (that member, or a welcome sealed for
  it, may carry the key the weaker way). Once no member is in that
  position, the next file each device makes starts a new chain. From then
  on nothing in the space rests on X25519 alone.
- **A device joining** with the new code is known to speak level 3 from
  the code itself. Its ML-KEM key goes into `AddReplica` only if every
  member's app can read it; otherwise the newcomer holds it back and
  announces it like everyone else, when they can.
- **A device joining with the older code** is let in as before, and on
  its account alone a space is not raised to level 3. If the space is at
  level 3 already, its app will say the welcome was made by a newer Top
  Drawer and ask to be updated.
- People and devices says which state a shared space is in: locked in two
  separate ways, or in one for now.

**What this does not do.**

- **Files already sent stay as they were.** A chain key that went out
  under X25519 alone, in a file someone else kept a copy of, is as exposed
  as it ever was, and with it the bundles on that chain. Only changing the
  passwords in them mends that.
- **An ordinary change is still signed with Ed25519 alone** (see
  "Signing twice" below for what is signed twice and why not this).
- **A device that is never updated, or never sends a file, holds the
  whole space at one lock.** The app says so but does not force it;
  removing the device is the way out.
- **A public key is still never sent in the clear**, as before: in a QR
  code in the same room, or inside an encrypted file. Nothing now depends
  on that, but it costs nothing to keep.
- **The ML-KEM and ML-DSA code is the RustCrypto `ml-kem` and `ml-dsa`
  crates**, in pure Rust like the rest. They follow FIPS 203 and 204 and
  each says of itself that it has never been independently audited. That
  is one more reason for both and not one, and one more thing for the
  review of §7.7.
- **Backups and the device's own store** never used the curve and are
  unchanged.

**Signing twice** (draft 0.59; the user asked for it straight after the
handover was built). Ed25519 rests on the same curve as X25519, so the
same worry applies to who made a file. The replacement is ML-DSA-65
(FIPS 204), used beside Ed25519 and not in place of it, for the same
reason as above: to forge, both must be broken. Its signatures are 3,309
bytes and its public keys 1,952, which decides where it is used.

- **What is signed twice.** Every bundle, every welcome, and every op
  that decides who is a member or which key is whose: `Genesis`,
  `AddReplica`, `DelReplica`, `SetBoxKey`, and the new `SetSignKey`.
- **What is not.** Every other op: an edit, a delete, an attached file, a
  name. A second signature there would add 3.3 KB to every change made
  and kept. What Ed25519 alone leaves open is narrow. A bundle is
  encrypted under a chain key only members hold, and is signed twice by
  its sender, so nobody outside the space can put a change in. A *member*
  who had broken another member's Ed25519 key could put an edit in their
  own file and have it pass as that member's. Members can already read
  and change everything, so what is lost is the truth of who changed
  what, not the secrecy or the membership of the space.
- **The key.** One ML-DSA-65 key per replica, kept as its 32-byte seed.
  Signing is deterministic, with an empty context, over the same labelled
  and length-framed message as the Ed25519 signature.
- **On a bundle and a welcome** the second signature follows the
  compressed body inside the encryption: `signature 64 ‖ DEFLATE(body) ‖
  ML-DSA signature 3309`. It comes last so that an app from before it,
  which stops reading where the compressed part ends, still gets as far
  as the level the file needs and can say "made by a newer Top Drawer"
  (§6.1). An op carries it as `dsa_sig` beside `sig`.
- **How a device's key becomes known.**
  - *The founder of a new space* puts it in `Genesis` (`dsa_key`). The
    space id is then a hash of both its keys and the nonce (label
    `topdrawer/v2/space`), so the founder's ML-DSA key is as fixed as its
    Ed25519 key, and a space made with a stolen Ed25519 key is a
    different space.
  - *A device joining* puts the SHA-256 of its key in its code
    (`dsa_hash`, 32 bytes; the key itself would not fit), and the member
    copies that into `AddReplica`. The newcomer's first op is
    `SetSignKey` with the key, made as it opens the welcome. Until that
    op is held, nothing else of the newcomer's is accepted, and a file of
    its that does not bring it is refused. A `SetSignKey` that does not
    match the hash is refused.
  - *A device from before* announces its key with `SetSignKey` at the
    same moment as it gains the second half of its box key: when every
    member's app is known to speak level 3. Only its first announcement
    counts. Its ops up to that one stand on Ed25519 as they did; from it
    on they need both. **This is the weak moment:** the announcement
    itself can only be vouched for by Ed25519 (and by the bundle it came
    in). Someone who could already forge that device's Ed25519 signature
    *and* make a bundle the others would open, before the device itself
    announced, could plant a key of their own. After the announcement has
    reached the others that door is shut. A new space never has it.
- **The member's card** (the code a newcomer scans back) carries the hash
  of the member's key when it has one. The newcomer then requires the
  history in the welcome to show a key with that hash, and the welcome to
  be signed with it. A card without one (a member whose key is not yet
  announced) asks for Ed25519 only, as before.
- **Checking.** An op that needs the second signature is refused without
  a good one, wherever it arrives from: a bundle, a welcome, or the
  signed membership ops beside a snapshot. A bundle from a sender whose
  ML-DSA key is known is refused without a good one; if the bundle is
  where the key is first learned, the check is made after its ops are
  read, on a copy, and nothing of it is kept if it fails. A file made
  before the sender had the key, arriving after the key is known, is
  refused as out of date; its ops come again in the next.
- **Format level.** All of this needs level 3, like the ML-KEM key, and
  follows the same rule: nothing is made that an un-updated member could
  not read.
- People and devices counts both together: "locked in two separate ways"
  means every device has both halves of its box key and is held to an
  ML-DSA key.

**Checked.** The core's tests make a space from before, a device from
before, and the mixtures, and follow each to the point where every chain
has been replaced and every device signs twice. They take everything a
member holds but its ML-DSA key and show that its files, its changes of
membership, its welcome and a swap of its key are each refused.
`core/tests/upgrade.rs` loads what release 0.1.5 saved and the files it
made, and carries on from them. The other direction was checked by hand
when each part was built: the code of 0.1.5 opened a sync file and a
welcome made by this code for a household not yet all updated, read the
card of a fully updated member, and, asked to join a household that had
all updated, said the welcome needed a newer Top Drawer.

## 8. Backup and recovery

With the ratchet, old bundles in a chat history are unreadable, so message
history is **not** a backup. Recovery comes from exactly two places.

### 8.1 Another replica

For a shared space this is the normal route. Lost phone: install, pair by QR
with any surviving member, receive a snapshot, remove the old replica.

### 8.2 Backup file

An explicit, first-class feature, per space.

- **Contents**: the data — items, full history, member names — and the level
  vector it was taken at. No private keys, no ratchet state, and not the
  backups this space is holding for others (§8.3).
- **Encryption**: under a *recovery phrase* of five random words, generated by
  the app (never chosen by the user) from the EFF long word list of 7,776
  words, stretched with Argon2id (256 MB, three passes: about a second on a
  phone). Shown once to write down, and re-enterable to check it was
  recorded. The derived key is stored with the replica, so making a backup
  needs no typing; the phrase itself is not stored and is typed only on
  restore. Case and spacing do not matter.
  - Why app-generated: the strength comes entirely from the words being
    random. Four random words is about 52 bits, five about 65.
  - Why the slow stretch: a backup file held by a friend or a cloud drive can
    be guessed at offline, without limit. Argon2id is what makes each guess
    expensive.
  - Five, not four: whoever holds the file can keep guessing for years, and
    the phrase is typed so rarely that a fifth word costs nothing.
- **Destination**: the share sheet / file save — cloud drive, email to self,
  USB, a friend. The file is safe to store anywhere.
- **Knowing where the latest is**: the replica records when the last backup
  was made, the destination the user named, and the level vector, and shows
  "Backup: 3 Dec to Google Drive — 12 changes behind". The app should nag
  when that grows, and always after a new secret is added. The file carries
  its space id, date and change count in the clear, so two backup files can
  be compared without opening them.
- **Restore always creates a new space** seeded from the backup, with this
  device as its first replica. It never resumes an old replica identity:
  reusing sequence numbers or rewinding a ratchet would corrupt the others.
  The old members become names in the history, not members; pair everyone
  again. New edits are numbered after everything carried over. The same
  phrase goes on protecting the new space's backups. If any other member
  still has the space, pair with them instead — they are more up to date
  than any backup. A device that still works is moved, not restored (§7.8).

Replica ids are never reused.

**Sealed file format**, shared by the backup (`TDB1`) and the local store
(`TDS1`): kind 4, version 1, Argon2id memory in KiB 4, passes 4, lanes 4
(memory 0 means the key was not derived from a passphrase), salt 16, nonce
24, label length 2, label, then XChaCha20-Poly1305 with everything before it
as associated data. A backup's label is space id 16, made 8, change count 8;
its contents are DEFLATE(CBOR). A file asking for more than 1 GiB of memory
is refused unopened.

### 8.3 Backup held by the other members

A private space has no other member, so 8.1 does not cover it. Its backup
file can be put into a shared space, where every member's device then holds a
copy. No new cryptography: it is the 8.2 file, which the holders cannot read.

- `Keep { space, label, file }` is an ordinary op in the shared space, so the
  file travels in ordinary bundles and is acknowledged like any change. The
  owner sees, per backup, which devices are known to hold it.
- Each device's newest `Keep` for a space replaces its previous one. Once
  that is acknowledged and folded, the old file is gone everywhere.
- A holder can write the file out to hand back. An empty `Keep` withdraws it.
- **Limits**: holders see the size and timing of the backups, and can guess
  at the phrase offline for as long as they like. A holder who leaves or
  loses their phone takes the copy with them: it is a second copy, not the
  only one. A large backup makes every bundle large until acknowledged.
- **Not the same as** splitting the recovery key among friends so that they
  can jointly restore it. That protects against forgetting the phrase, which
  this does not.
- By hand works too: share the backup file to anyone like any other file.

### 8.4 Emergency sheet

A page to print and keep with the passports: the recovery phrase as words and
as a QR code, the space name, the date, and where the backup file is kept
(the keeper's name, or the drive). Scanning the QR on a fresh install, then
opening the backup file, restores everything.

It is one more thing that must not be lost or seen, and that is the point: one
piece of paper to guard is easier than remembering a phrase used once in ten
years. The app only ever shows or prints it on request, behind the unlock, and
never includes it in a bundle or a backup.

### 8.5 As built in the app

The core is as §8.2 and §8.3 describe: one backup file per space. The app
puts a simpler face on it, because "which space did I back up?" is a
question nobody should have to answer.

- **One set of words per device**, not per space. They are made when the
  person first opens *Backup*, shown once, and typed back before they are
  put to use. The key derived from them is kept in the device's sealed
  profile; the words are not kept anywhere.
- **One file holds every space on the device.** It is the core's backup
  files end to end (`TDA1`, a count, then each file with its length), led
  by the device's names for its spaces sealed under the same key (`TDN1`).
  A single core backup file is accepted wherever this is.
- **New words** can be had at any time, for when the paper is lost. Later
  backups use them; earlier files still need the old ones.
- **Where it lives**: under ☰ in the top row, with the other things that
  belong to the device and not to one space. It was first put under a
  space's ⋯, where it was not looked for.
- **Where the file goes.** A phone hands it to the share sheet. A computer
  asks where to save it before making it, so backing out makes nothing and
  the last-backup record stays true; the chosen path is held on the Rust
  side and never given to the interface. Files named with their date; the
  app cannot delete old ones from a drive it has no way to reach, and says
  so. Sync files still go to Downloads unasked.
- **The phone's own copy of a shared file** lives in the app's cache, since
  the receiving app reads it later and does not say when. It is removed
  after an hour if locked (backup, sync file, welcome) and after ten
  minutes if not (§16), when the next file is shared, and at the next
  start if its time has passed. The timed removal runs only while the app's
  process lives; otherwise the next start does it. Not yet run on a device.
- **Restore** asks for the file, then the words, then which spaces to bring
  back. Each returns as a new space (§8.2). On a newly set-up device the
  empty first space makes way for a restored one of the same name.
- **Kept copies (§8.3)** are offered for spaces that are on this device
  alone, into any shared space. Making a backup renews the copies already
  kept. A holder can hand a copy back as a file.
- **The emergency sheet** needs the words typed in, since they are not
  kept. It prints from a computer; on a phone it is shown to copy by hand.
  The QR code on it is for the day codes can be scanned (§9); until then
  the words are typed.
- **Nagging**: when something is on this device alone and there is no
  backup, or the backup is ten or more changes behind. Nothing is said
  while everything is shared, since the other devices are the spare copy
  (§8.1). Backup belongs to the device, so it is not repeated in every
  space (changed 2026-12-11): a wide window shows *Backup* with a yellow
  label ("Not set up", "12 behind") in the first column, only while it
  wants attention; a phone puts a yellow dot on ☰ and the same label on
  the Backup row inside. A phone also keeps one strip on the home screen
  for the case of no backup at all, which matters too much for a dot.
- **Opening a file the app is handed.** On Android the app offers itself
  for files of type `application/octet-stream` and
  `application/x-topdrawer`, under both *Open with* and *Share*; on a
  computer it takes a file named on its command line, which is what a file
  manager does. The file is read into memory and waits for the unlock. Sync
  files, welcomes and backups all arrive this way. Not tested on a real
  phone: which type each messaging app reports.
- **Taking a space off a device.** A removed device is never told (§7.5),
  so it cannot wait to find out: any space but the last can be taken off
  the device it is on. The others are not told.

### 8.6 Changing the passphrase (built)

The store key is random and the passphrase only wraps it (`key.tdk`), so a
new passphrase could be had by wrapping the same key again. That is not
enough: someone who copied `key.tdk` while the old passphrase was in use
would hold a key that still opens the data files as they are now. So a
change of passphrase also makes a **new store key** and seals every `.tds`
file under it.

- Asked for: the passphrase in use (checked against the key file, not
  just against the open session) and the new one, at least 8 characters.
  Only on a device unlocked by passphrase; a phone uses its keystore.
- Several files cannot be replaced in one step, so the key file is the
  switch. (1) `key.tdk` is written under the new passphrase holding the
  new key and the old. From this moment the old passphrase is refused.
  (2) Each `.tds` file is opened with the old key and sealed with the new,
  one atomic write each. (3) `key.tdk` is written again without the old
  key. Stopped anywhere after (1), the next unlock sees the old key still
  listed and finishes (2) and (3) before reading anything; a file already
  under the new key is left alone.
- Key files from before this hold the bare store key and are still read.
- Not touched: backups (locked by the recovery words), the keys this
  device uses with others, other devices.
- Limits, stated in the guide: the earlier copy still opens the data as
  it was when copied; and on flash storage the replaced files may linger
  in unused blocks, beyond the app's reach.

### 8.7 About, and saying thanks (built)

Decided 2026-12-12: the app has an About page, the last row under *This
device*: the version, a link to the guide, a link to the project, and one
button, *Buy me a coffee*. Rules:

- **It is the only place.** Nothing in a space, no strip, no prompt, no
  reminder ever asks for money or thanks. A password safe that asks while
  someone is looking up a login would be distrusted, rightly.
- **The app still connects to nothing.** A button hands an address to the
  browser (desktop: the system's opener; Android: a view intent, which
  needs no permission). The window asks for a link by name (`coffee`,
  `guide`, `project`) and the addresses are fixed on the Rust side, so the
  interface cannot be made to open anything else.
- **The address is shown in full** beside the button, so it is plain where
  it leads before it is pressed.
- **A web address kept in an item can be opened too** (2026-12-16), by a
  button beside it. The window does not pass the address: it names the
  space, item and field, and the Rust side takes the address from the
  store (`site`). It is opened only if it is plainly a web address:
  `http` or `https`, an ordinary host name, no name-and-password part
  before the host (`bank.example@elsewhere.example` goes to elsewhere).
  A field of the web address kind may leave off `https://`; plain text
  must spell it out and be nothing but the address. So the interface can
  open only what someone put in the drawer, and never a file, a script or
  another app. Policies and subscriptions gained a *Web address* field
  for this; logins had one. An address that arrived from another member
  or an import is as trustworthy as they are: the address is shown in
  full in the row before it is pressed.
- Google Play has rules about payment outside its own billing; a link of
  this kind is a grey area. Accepted risk: if Play objects, the button
  comes out of the Play build.

## 9. Platform and "zero hosting" reality check

**Decided: a native cross-platform app.** A PWA needs its files hosted
somewhere, which is against the point, and cannot receive a shared file on iOS.

The protocol does not care; the app does. Needs: appear in the share sheet as
a source, register as *Open with* handler for the bundle file, local
notifications, secure key storage, camera for QR.

**Decided: Tauri, with the protocol core written in Rust.**

- One Rust core crate holds everything in §4–§8: ops, merge, bundles, ratchet,
  pairing, backup, storage. It has no UI and no platform dependencies.
- The same crate builds into the CLI reference implementation, the test
  harness, and the Tauri app (Android, iOS, and desktop as a bonus).
- Key material stays in Rust and is wiped on drop; it never enters the
  webview. The web UI sees decrypted item content only, through Tauri commands.
- The web layer is UI only.

**Decided 2026-12-27: the app's identifier is `uk.co.tinpot.topdrawer`**,
on every platform. It was `dev.topdrawer.app`, which implied a domain the
project does not own. It is fixed before the first store upload because a
store never lets it change. To Android a different identifier is a
different app, so installs made under the old one are not updated: the
new app is set up beside it and filled from a backup file or by being let
back into the space. On a computer it names the data folder
(`~/.local/share/uk.co.tinpot.topdrawer` on Linux).

Risk: Tauri's mobile side is younger than its desktop side, and registering a
custom file type for *Open with* on Android and iOS may need hand-written
Kotlin/Swift plugin code. The transport spike (§10 step 2) is done in Tauri to
find out. Fallback if it proves unworkable: keep the Rust core, swap the shell.

| Option | Open-with / share-in | Hosting | Notes |
|---|---|---|---|
| Native / cross-platform app (Kotlin, Swift, Flutter, Capacitor…) | Yes on both platforms | None at runtime; distribution via stores or a sideloaded APK | Best fit. Store listing is "hosting" only in the loosest sense. |
| Installed PWA | Android: Web Share Target. iOS: no way to receive a shared file | Static files must live somewhere (free static hosting) | Cheapest to build; iOS receive falls back to a manual file picker or paste of the text form. |
| Single self-contained HTML file passed around | Manual file picker only | Truly none | Fun purist option; weak storage and no notifications. |

**As built (app step 1).** Three layers: `core` (the protocol), `shell`
(the locked store, several spaces, and items as the interface is shown
them; one entry point taking a command name and JSON) and `app` (the Tauri
wrapper and a plain HTML/CSS/JavaScript interface with no build step). The
interface holds no keys. A secret field's value is sent to it only when it
asks for that field by name, to show or copy it. The page may load nothing
but its own files (content security policy), and the Android app requests
no network permission at all: it cannot reach the internet, by construction
and checkably.

**As built (app step 2).** Pairing and membership are in the app, following
§7.4 from both sides. The joining device shows its invite as a QR code; the
member reads it, says whether it is a new person or another device of
someone already there, admits it, shows its own card as a QR code and hands
over the welcome file. The app can also make and open the ordinary sync
file, since a joined space is no use until one has gone each way. Files
leave through the share sheet on Android and are saved to the Downloads
folder on a desktop; they come in through the system file picker. *Open
with* and being a share target come with step 3.

**Reading a code with the camera** (built, not yet tried on a real phone).
The interface takes pictures from the camera, or one picture the person
chooses, turns each into brightness values and hands them to the shell,
which finds and reads the QR code (§15). Nothing is kept. The same reader
serves pairing and verification codes, and on a computer it works with a webcam
or with a screenshot. Pasting a code is still allowed, which weakens "QR
only": a pasted code could have come from anywhere (Q10).

The profile holds a join in progress, pairing key included, so an invite
survives the app being closed between showing the code and opening the
welcome. A joined space is named "With <the member's person>" on the
joining device until renamed.

Test results so far:

- 2026-12-10, Android 16 emulator: the welcome file went out through the
  share sheet and a second device (the development bridge) joined with it;
  the sync file it sent back was opened through the system file picker.

- 2026-12-08, WhatsApp, Android (older phone), sent as a document, there and
  back: bytes identical (SHA-256 match), file name and `.topdrawer` extension
  preserved. Tapping the file offered an *Open with* chooser listing three
  unrelated apps, so the phone is treating it as a generic file — the app
  will have to register for generic types and check the magic bytes.

- 2026-12-08, Tauri spike app (`spike/`), same Android phone: the app
  appeared under *Open with* and read a `.topdrawer` file in full when opened
  from WhatsApp and from Slack; sharing a file out of the app to Slack worked.
  The inline Kotlin plugin approach works. Not yet noted: the file types each
  transport reported, cold start versus already running, sharing out to
  WhatsApp, email.
- 2026-12-27, found in use: a file opened from WhatsApp while the app had
  been in the background for more than two minutes brought the app
  forward, asked to unlock, and then took nothing in; opening it again
  worked. Coming to the front both started the lock and fetched the
  waiting file, and the platform hands a file over only once, so it was
  spent on a store that had just locked. Rules since: when it is time to
  lock, the lock is finished before the file is looked for; a file that
  has been handed over is held by the interface (in memory, still
  encrypted) until it has been taken in or refused, whatever locks in
  between; and a file never interrupts a form with something typed in
  it: it is taken in when the form is saved or left.

Still to verify on real devices:

- Whether WhatsApp/Signal/Gmail preserve the file name and extension of a
  custom document type end to end, and what MIME type the receiving app is
  handed. Android handlers matching on extension are unreliable for
  `content://` URIs; the usual workaround is to accept generic binary types
  and check the magic bytes.
- iOS custom document type (UTI) registration and whether WhatsApp offers
  "Open in…" for it.
- Practical size ceilings per transport (email ~20–25 MB is the tight one).

### 9.2 Syncing over the home network (considered 2026-12-13; not built)

The idea: the devices of a household are often on the same home network,
so let them find each other there and swap their waiting files directly,
as an option beside passing files by message.

**Decided: not built.** Recorded in full because the question will come
back, and because the answer depends on what is being synced.

For it:

- The protocol needs nothing new. A bundle is already encrypted and signed
  (§6, §7.6), so whatever carries it needs no trust. A network link is one
  more carrier for the same files; `core` would not change.
- No third party sees even the encrypted file or the fact that one was
  sent. Passing by WhatsApp or email tells that service who sent a Top
  Drawer file to whom, and when.
- Nothing to find in a chat, download and open. When it works it is one
  press, or none.
- It works with no internet connection at all, and for a person's own two
  devices it saves sending a message to oneself.
- No size ceiling from a mail or chat service (§9), which will matter
  once attachments exist (§5.7).

Against it:

- **The Android permission.** Android has no permission for "the local
  network only". Opening any connection, even to a laptop in the same
  room, needs the full internet permission, which is given silently at
  install and cannot be refused by the user. Today anyone can look at the
  app's permissions and see that it cannot reach a network at all (§12).
  With the permission, "it only talks to your own devices" is a promise
  to be taken on trust, and every later fault in the app or in the
  webview becomes a possible way out for what is in the store. For a
  password safe that is the wrong trade. (Not checked: newer Android
  versions appear to add a separate local-network prompt on top of the
  internet permission, not in place of it.)
- **Both devices must be open at once.** A phone app that is not on the
  screen cannot listen. So in practice it is "is your app open? right,
  press receive". Passing by message is send and forget: the file waits
  in the chat until the other person next looks, at home or away. For a
  household the network way is the fussier of the two, not the easier.
  Listening in the background would need a service that runs all the
  time and a standing notification, for an app that changes a few times
  a week.
- It only works at home. The message way still has to exist and be good,
  so this is a second way to maintain, not a replacement.
- Computers get in the way: Fedora refuses incoming connections by
  default, Windows asks the user a firewall question, and guest networks
  and some mesh routers stop devices seeing each other. Each of these
  fails in a way a non-technical person cannot diagnose.
- A listening port is new attack surface for anything else on the home
  network, where today there is none.

Ways to have it without the main app gaining the permission, should it
be wanted later:

1. A separate small companion app that holds the network permission and
   only ever handles encrypted files, handing them to Top Drawer the way
   a chat app does now. The main app stays provably offline and the
   companion never holds a key. The preferred route if this is reopened.
   It does not cure "both open at once".
2. Bluetooth, which has its own permission and no internet access. Slow,
   and awkward to make work alike on Linux, Mac and Windows.
3. Between computers only, where no permission is in question. Misses
   the phones, which is most of a household.

What would change the answer:

- Android gaining a local-network-only permission that does not bring
  internet access with it.
- Use showing that passing files is what stops people keeping in step,
  after *Open with* and double-click (§9.1) have been made to work well.
- Attachments large enough that mail and chat ceilings bite.

A note for other uses of this protocol. The sync design (ops, bundles,
merge; §4, §5) stands apart from the carrier, and the two objections that
decide it here are particular to Top Drawer: the first matters because
the content is secrets and the app's offline state is a selling point,
the second because a household is rarely all in the app at once. For
something less sensitive, or something people have open most of the day,
both weaken, and a network carrier (alone or beside files) is a
reasonable choice. The signing and encryption should stay either way:
they are what let the carrier be untrusted.

## 10. Build plan

Progress: slices 1 to 4 are built — `core/` and `cli/`, see DEVELOPING.md — and
the first step of the app (`shell/`, `app/`). Slices 1 to 4 are the whole
protocol: signed ops, encrypted and signed bundles with the
ratchet, pairing, removal, key rotation, folding and snapshots, backup and
restore, backups held by other members, and an encrypted local store. What
is left is the app, and these gaps:

- No independent review (§7.7). Nothing here should hold real secrets yet.
- The app is at step 2 of 4: spaces and items behind the device's lock
  (§4.4), pairing, the people and devices screen, removing a device, and
  sync files out and in by hand (§9), *Open with*, and backup, restore,
  kept copies and the emergency sheet (§8.5). Still to come: reading codes
  with the camera, and testing on a real phone.
- The count of changes waiting to be sent is in protocol changes, not
  items: a new note with a title and a body is three.
- On a computer only one copy runs, so that two never write to the same
  store. Starting it again, by opening a file or otherwise, brings the
  running copy to the front and gives it the file (which then goes the same
  way as any opened file, after unlocking if need be). Checked: the second
  copy hands over and exits. Not yet watched: the file arriving on screen.
  Development builds given `TOPDRAWER_DIR` are exempt, so two can run side
  by side as two devices.
- The Android unlock was tested on an emulator running Android 16 with a
  PIN. Not yet tested: a real phone, a real fingerprint, and the path for
  Android 10 and earlier.
- A copied secret is cleared from the clipboard after 30 seconds only while
  the app stays open, and other apps may read it sooner.
- No reminders (notifications) for renewal dates yet; the app lists what is
  coming up when opened.
- No database (§4.4). Attachments were added without one (§19).
- Old history and tombstones are never dropped.
- No emergency sheet (§8.4): it needs printing and a QR code, so it belongs
  with the app.
- A device cannot leave a space by itself.

1. **Rust core crate + CLI reference implementation.** Ops, merge, bundle
   encode/decode, ratchet, pairing, backup/restore. Two directories on disk act as two phones; files
   copied between them are the transport. Property tests that drop, duplicate
   and reorder bundles and assert convergence. Publish test vectors.
2. **Transport spike.** A throwaway Tauri app that only sends and receives a dummy
   bundle through WhatsApp, email and one other, on Android and iOS, to settle
   the §9 unknowns before any UI is built.
3. **App v0**: one shared space, `policy` and `note` types, in-person pairing,
   sync status screen, renewal reminders, backup file.
4. **v1**: logins/secrets, attachments, multiple spaces, removal + rekey,
   compaction — and the security review (§7.7) before real secrets go in.

## 11. Prior art worth reading

Version vectors and anti-entropy (Bayou); Secure Scuttlebutt (per-author signed
append-only logs, the closest relative); delay-tolerant networking's Bundle
Protocol; `git bundle`; Automerge/Yjs for the CRDT side; Briar for
serverless messaging; KeePass-file-over-Syncthing as the incumbent "no server"
password setup.

## 12. Open questions

Decided so far: the name; Tauri with a Rust core; person is a protocol concept
with devices tracked separately; a space is the unit of access (no per-replica
addressing); items move between spaces and are never in two at once (an item
may point at another in the same space, §14.4); edits beat an unseen
delete; QR-only pairing; ratchet from day one; five-word recovery phrase;
rekey at 30 days / 100 bundles; receivers keep no skipped bundle keys; the
keeper mechanism (§8.3) is built with the backup file in slice 4.

Chosen while building slice 3, open to being overruled:

- Any member may remove any other device (no owner or admin role).
- A removed device's last ordinary changes are kept if they reach a member
  before the news of its removal does, and are refused afterwards.
- When two devices remove each other, the one longest in the space wins.

- Five recovery words, not four (§8.2).
- No SQLite until attachments exist (§4.4).
- The keeper is every member of a shared space, not one named person (§8.3).
- The emergency sheet (§8.4) waits for the app.

Chosen while building the app's first step, open to being overruled:

- A space's name is each device's own, not shared (§4.4).
- The Android app has no network permission (§9). Syncing over the home
  network was weighed against this and declined (§9.2).
- On Android the screen lock is accepted as well as a fingerprint or face;
  there is no separate app passphrase there.
- Removing the phone's screen lock loses that device's copy (§4.4).
- Starter types are policy, login, identity document and note. Files can
  be attached to any of them (§19), so no separate `document` type was made.

Chosen while building the app's second step, open to being overruled:

- A new person sets the app up first (getting a private space), then joins
  from "+ New space"; there is no separate join-only first run.
- Codes use the lowest QR error correction: they are read off a clean
  screen, and it keeps the invite to 57 squares a side.
- On a desktop a file to send is saved in the Downloads folder, never over
  an existing file.

- Q10. A desktop joining, or admitting, cannot scan a code. Options: use a
  webcam; show a short code to compare by eye on both screens after a paste;
  or allow a desktop to join only as a second device of someone whose phone
  is already in. Undecided.

- Q9. *Open with* under Tauri: works on Android from WhatsApp and Slack
  (§9). Open: which file types to register for instead of everything, and
  iOS, which needs a Mac to build.

## 13. Look and feel

This section covers how the app looks and feels. It does not change what the
screens do; functional changes to the screens come in a later pass and are
listed at the end so they are not lost.

### 13.1 Who it is for and what they do

Two people in a household, one of whom did not choose the app. It is opened
a few times a month, often on a phone, often while doing something else: on
hold to an insurer, at a counter, filling in a form.

In order of how often:

1. Find an item and read or copy one value from it.
2. See what is due soon.
3. Add or change an item.
4. Send changes, or open a file someone sent.
5. Add a person or a device (a handful of times, ever).

The look serves 1 to 3. Tasks 4 and 5 must be clear, but they should not
shape the main screens.

### 13.2 What is wrong with the look as built

The first build was made to prove the layers worked. Its look is dated for
specific reasons:

- Every group is a box with a border, a shadow and a hairline between each
  row. Three devices are doing one job.
- Section headings are small, grey, uppercase and letter-spaced.
- Type is one size nearly everywhere, so nothing leads the eye. The screen
  title is barely larger than a row.
- Every button is the same outlined grey box; the one that matters does not
  stand out enough.
- The palette is cream paper with a muted teal. It reads as soft and low in
  contrast.
- Nothing moves. Screens and sheets swap in an instant, so the app feels
  like a web page.
- It uses whatever font the system has, so it looks different, and plainer,
  on each device.

### 13.3 Principles

1. **Content first.** The item names and values are the interface. Chrome
   (bars, boxes, labels) is removed until something is missing without it.
2. **Hierarchy by type, not by boxes.** Large, confident titles; clear steps
   in size and weight between title, row and detail; space, not lines,
   between groups.
3. **Tone separates surfaces.** A surface differs from the page by a small
   step in tone. No borders and no shadows except on things that float over
   the page (sheets, the toast).
4. **One accent, used for one thing.** The accent colour means "this is the
   main action here". Status colours (due soon, overdue, clash) are the only
   other colours.
5. **Made for a thumb.** Main actions sit in the bottom third of the screen.
   Touch targets are at least 48 px.
6. **Movement explains.** Opening an item, going back and raising a sheet
   each have a short transition (about 200 ms) that shows where things came
   from. No decoration. All of it is off when the device asks for reduced
   motion.
7. **Calm about security.** No padlocks, shields or warnings in normal use.
   Trust comes from the app being plain and precise. Warnings appear only
   when something needs doing.
8. **Light and dark are equals.** Both are designed, neither is derived, and
   the app follows the device.

### 13.4 Fixed points

These hold whichever direction is chosen:

- **One typeface, shipped inside the app.** The app has no network
  permission (§9), so the font is bundled. It must be free to ship, have
  tabular figures for dates and amounts, and have a clear companion for
  secrets, where `0`/`O` and `1`/`l`/`I` cannot be confused.
- **Text contrast of at least 4.5:1** in both themes, and the layout holds
  when the device's text size is raised to 200%.
- **Secrets are in the monospace face** and masked until revealed.
- **QR codes are always black on white** with their quiet zone, in both
  themes.
- **Plain CSS and no framework.** It must look the same in Android's WebView
  and the desktop webviews, so nothing that only one of them supports.
- **Words stay plain.** Short sentences, no jargon, no exclamation marks.
  "Space", "person", "device", "file" and "code" are the only terms a user
  has to learn.

### 13.5 Directions to choose between

Three directions are to be mocked up as clickable pages with made-up data,
covering the same five screens: the list, one item, editing an item, a
sheet, and a pairing step with a QR code. One is chosen, or parts are
combined, before the app is restyled.

- **A. Quiet.** Near-monochrome. Very large titles, generous space, almost no
  chrome. The accent appears only on the main action. Closest in feel to a
  good notes or task app.
- **B. Warm.** Each space has its own colour, which tints its screens.
  Softer, rounder, friendlier; reads as "ours" more than "a tool".
- **C. Of the phone.** Follows Android's current design language closely, so
  it feels like one of the phone's own apps. Least distinctive, most
  familiar.

Decided (2026-12-11): **B, Warm**, with Figtree for text and JetBrains Mono
for secrets. The mock-ups are kept in `design/`. Still undecided: whether the
app should have a mark of its own beyond the drawer glyph.

As built: the app follows the mock-up of B. A space takes one of six colours
by its place in the list of spaces on that device, so the colour is the
device's own, like the space's name (§4.4); choosing a colour is left for the
functional pass. Three things moved to fit the layout, with no change to what
they do: *Send* and *Open a file* sit in one strip on a shared space's
screen; *Move* and *Delete* are under ⋯ on an item, leaving *Edit* as its
main action; and the first date on an item that counts down is shown large
above its details.

### 13.6 Kept for the functional pass

Noted while writing this, deliberately not changed yet:

- Spaces are a row of chips across the top. The row scrolls sideways and a
  long name is cut short in its chip; many spaces will still want something
  better.
- Sending and opening files are two equal buttons on the main screen,
  although they are task 4.
- "What is due soon" (task 2) has no view of its own across spaces. (It
  has now: §13.7.)
- The device glyph is always a phone.
- Change counts are protocol changes, not items (§10).

### 9.1 Passing files on a computer (built; the platform side unwatched)

A computer has no share sheet worth the name (none at all on Linux), and
the places a file is going are mostly web pages: WhatsApp Web, Slack, a
drive. Those all take a pasted file. So, decided 2026-12-11:

- **Out.** After any file is saved (sync, welcome, backup, a copy taken
  out) the panel offers *Copy the file*, which puts the saved file on the
  clipboard the way a file manager does (`text/uri-list` and
  `x-special/gnome-copied-files`), and *Show in folder*. The path stays on
  the Rust side. Copy is Linux only for now; dragging out was considered
  and left, copy being enough.
  What is pasted is the file's location, and many Linux apps are sealed
  off from most folders (Flatpak, Snap): found in use 2026-12-12, when
  Slack refused a file saved under `/tmp` and Gmail in Chrome saw it as
  empty. Downloads is the folder such apps are most often allowed to
  read, so an encrypted file saved anywhere else is copied into Downloads
  and that copy is what is put on the clipboard. An export, which is not
  encrypted, is never copied about. To settle for Mac and Windows when
  copy is built there; the fuller answer on Linux is the desktop's file
  transfer portal, not yet looked at.
- **In.** Three ways, all ending in the same place as *Open a file*:
  a file dragged onto the window; a file opened from the file manager
  (§10); and one found in Downloads. On drawing the list and on the window
  regaining focus, the app lists `*.topdrawer` in Downloads (names and
  times only) and offers the newest that is under three days old, that it
  has not opened or set aside, and that it is waiting for. To tell, it
  reads the file and asks the shell (`peek_file`, which changes nothing):
  wanted means changes whose sender is another device in a space that is
  here, or a welcome while a join is under way. A file this device made,
  a backup, a file for a space that is not here, and anything else are
  passed over without a word. (First built on a list of names this device
  had written, which missed files from before the list existed and
  offered the device its own files and backups: Nick, 2026-12-11.) Which names have been
  dealt with is kept in the interface's local storage, not in the store.
  After a sync or welcome file from Downloads is taken in, it offers to
  move it to the bin; never a backup.
- Direct integration with a drive or a messaging service was considered
  and left: it needs the internet permission and an account with each
  provider. A watched folder kept in step by a drive's own program was
  also proposed and set aside for now. Either may come back; the files are
  encrypted, so the carrier need not be trusted.

- The *Send* strip on a space shows only when this device has made
  changes since it last made a file to send, and some device still lacks
  them; it names the device (or says how many). The profile keeps, for
  each space, how many changes of its own the device had made at its last
  send. First built as "the most any one device is not known to have",
  which was wrong in use (Nick, 2026-12-11): after sending, the sender
  went on being told to send until a file came back, and the receiver,
  with nothing new, was shown no way to send one. What is unconfirmed is
  still known (`unconfirmed`, and the devices `waiting`) and is said in
  the ⋯ menu under *Send a file*, for when a file went astray. Passing on
  another device's changes is never prompted; the bundle carries them
  whenever a file is next made.
- **Replying so the sender knows** (2026-12-11). A receiver cannot
  acknowledge by itself: making a file is easy, getting it anywhere needs
  the person. Left alone, a device that only receives never acknowledges,
  the sender's files repeat everything (measured: about 400 bytes a
  login, 207 KB for 500 unconfirmed logins, 296 bytes with nothing new),
  old keys are held back (§7.3), and a quiet device looks the same as a
  lost one. So the profile counts, for each space, the files with
  something new and the changes taken in since this device last made a
  file. At three files or fifty changes the space shows *Send a file
  back*; making any file clears the count. A file that brings nothing new
  is not counted. The panel shown after opening a file also offers to
  send one back at once, without pressing. *Open a file* is not repeated there: it is under ☰ or in the
  first column. A file with nothing new, which still acknowledges what
  this device has received, is sent from the space's ⋯ menu.
- Wording (2026-12-11): *Import* and *Export*, not "Bring in from another
  app" and "Take a copy out". They are the words the other apps use, and
  the ones people look for.

Checked: the screens, with the platform layer faked. Not yet run for real:
the clipboard (in particular under Wayland, and whether each web app
accepts the paste), the Downloads listing, the bin, and dropping a file on
the window.

### 13.7 A wide window (built)

A computer is a first-class place to use Top Drawer: the same passwords are
wanted on the laptop as on the phone. A window 900 px wide or more is laid
out in columns; a narrower one keeps the phone's single column. It is the
same interface and the same code, chosen by width alone, so a phone or
tablet on its side gets it too.

- **Left, in the space's colour**: the spaces with their item counts, *New
  space*, and at the bottom *This device* (the same sheet as ☰: Backup,
  Open a file, Import, Export, none of them for every day), Lock, and
  whose device
  this is. This replaces the row of chips and the ☰ sheet, and has room for
  many spaces.
- **Middle**: the space: its name, who it is shared with, ⋯ and *Add*, then
  search, anything needing attention, coming up, subscriptions, and the
  list. It stays while an item is open, being edited or being renewed, and
  marks the open one.
- **Right**: whatever is open in the space: an item, or a prompt to choose
  one, adding, the space's menu, people and devices, adding a device. The
  list stays beside all of them.
- **Coming up belongs to the device, not a space** (2026-12-11). A
  space's own column shows only what is due in that space; showing other
  spaces' dates under "Search Mine" wove in and out of the space. What is
  due anywhere is one entry at the top of the first column, labelled with
  the soonest ("2 days", amber or red as the item is), opening a list of
  everything across spaces, soonest first, each saying which space. A
  space with something due has a dot by its name. On a phone: the home
  screen shows the current space's, another space's tab carries the dot,
  and a line ("1 in Home") goes there. Notifications are unchanged; they
  always covered every space.
- **What belongs to the whole device takes everything beside the first
  column**, with the space's list put away: *This device* and what is
  opened from it (Import, Export), Backup and its screens, Coming up, and
  joining a space.
- **No pop-ups** (steer from Nick, 2026-12-11: "I don't like modals").
  What is a sheet rising from the bottom on a phone is, on a wide window,
  a panel that takes the right column over whatever was there, with a
  back arrow at its top; Esc also closes it. What was underneath, a
  half-filled form for instance, is still there when it closes. *This
  device* and *Backup* in the first column are marked while theirs is the
  panel or screen that is open.
- Choosing a second item replaces the first in the back history. What is
  typed in search is kept while moving between items.
- The main action sits bottom right at an ordinary size. Movement between screens is a fade.
- Keys: Ctrl+F search, Ctrl+N add, Ctrl+L lock, Esc closes a panel.
- Changing the window's width lays it out again, except in the middle of
  an edit, which would lose what was typed.
- The desktop window now opens at 1180 × 800.

Checked in a headless browser at 1180 × 800, light and dark, and at phone
width. Not yet looked at: the real desktop window, and every flow screen.

### 13.8 The page does not zoom (built 2026-12-29)

Found in use: two fingers on any screen enlarged the whole page, which
then slid about under the finger. An app does not do that; a web page
does. The page no longer zooms on a pinch or a double tap, on any screen.
Scrolling is as before. A picture that is being looked at is the one thing
that still enlarges, and it does that for itself (§19).

Not settled: this takes away the only way there was to make the words
larger. Whether the app follows the text size set on the phone has not
been checked on a phone, and there is no text size setting in the app.

### 13.9 The phone's back button (built 2026-12-31)

Found in use: Back closed the app from places where a step back was
expected. Each screen was already a step in the history, but a panel over
a screen, the camera, a picture being looked at and a list narrowed to a
category were not, so from those Back went by the history alone.

The page now takes the back button itself. One press is one step back
from wherever this is:

1. a panel over the screen (a menu, a question, the camera, a picture)
   closes;
2. otherwise a screen goes back to the one before;
3. otherwise, on the list, a category goes back to the categories, and
   the categories to the items;
4. otherwise the app goes to the background. It is not closed, and locks
   on its usual timing.

While the app is locked, Back puts it away. A panel with something half
typed is closed by Back as it is by the cross; nothing asks first.

Tried in the screen tests with the button faked. Not yet on a phone.

## 14. Keeping things covered (agreed 2026-12-11; built, see §14.7)

One driver for the app is not forgetting to renew something that matters,
such as the house insurance. This section is the design for that. It is the
first part of the functional pass.

It must work for someone who is wary of technology: nothing here may need a
new idea to be learnt beyond "this is due" and "this is done".

### 14.1 The item is the need; this year's details are a term

An item such as "Car insurance" stands for the thing that must stay covered,
not for one year's policy. The provider, policy number, dates and cost are
its current **term**.

- **Renewing replaces the term in place.** The item stays; the old term is
  kept under "Previous years" on the same item. This is the same whether the
  provider is the same or a different one.
- A renewal does not create a new item. A new item each year would fill the
  list with dead policies, break anything that points at the item (§14.4),
  and give two unrelated items if two people renew before syncing. In place,
  two renewals are ordinary edits to the same fields and the existing merge
  rule and clash display (§4.3) deal with them.
- The same applies to anything with a date that comes round: MOT, passport,
  boiler service. The wording changes ("Done, next due…") but not the
  mechanism.
- No separate asset ("Car", which needs insurance, MOT and tax) is modelled.
  The item already persists as the standing need. An asset could later be a
  grouping of such items; nothing here rules it out.

To settle when built: which template fields belong to the term, and whether
"Previous years" is derived from the per-field history at each renewal or
stored as a snapshot. Deriving it is preferred, since it adds nothing to
merge.

### 14.2 A date is never finished until someone says so

An item with a date that has come due can be closed in only these ways:

- **Renewed** (or "Done"): asks for the new date, offered as one term on from
  the old one, and any details that changed.
- **I have already added the new one**: pick the item that replaced it; this
  one closes.
- **No longer needed**: it closes.

Until one of these is chosen it escalates and stays put: a quiet card from 30
days before, amber from 14, red and held at the top once overdue. It shows
on every device in the space, and closing it on one closes it for all at the
next sync.

Closed items are not deleted. They go to an "Old" list in the space, from
which they can be reopened.

### 14.3 When someone adds a new policy instead of renewing

This must not leave the old one nagging with no obvious way out. Two places
catch it, and neither depends on matching names:

- **On adding.** If anything in the space is due within about 60 days, or
  overdue, the first question is "Is this replacing one of these?", listing
  them, with "No, it is new". Choosing one turns the add into a renewal of
  that item. When nothing is due the question is not asked.
- **On the reminder.** "I have already added the new one" (§14.2).

### 14.4 Sign-in details are linked, and the link is not shown

A sign-in belongs to an account with a provider, which outlives any one
term: the provider may be dropped and returned to a year later, and one
sign-in often covers several policies. So the sign-in is its own `login`
item and the policy points at it.

- The person never sees a link. The policy has an "Online account" part
  showing the sign-in name and password, with copy and reveal in place.
- Filling it in on the policy creates a real `login` item named after the
  provider, which appears in the list and in search. "Use one already here"
  picks an existing login instead.
- **Same space only.** A login in one space cannot be attached to an item in
  another, since the other people there could not read it. If either item is
  moved to another space the attachment is dropped, and the app says so
  before the move.
- The login outlives the policy: closing, renewing away from or deleting the
  policy leaves it. Deleting the login empties the "Online account" part.
- The login's own screen says what uses it.

In the data this is one field on the policy holding the login's item id; it
merges like any other field. It needs a new field kind.

Known cost: a login appears in the list that the person did not knowingly
create.

### 14.5 Subscriptions

Subscriptions are the same problem from the other side: the risk is not that
they lapse but that they carry on, paid for and unused. They should be listed
so that they can be remembered and cancelled.

- A `subscription` starter type: what it is, cost, how often it is paid, the
  next payment or renewal date, how to cancel, and an online account (§14.4).
- The closing rule of §14.2 applies with the question turned round. Before a
  yearly renewal, or once a year for one that rolls monthly, the card asks
  "Still want this?" with **Keep** (quiet until next time) and **Cancel
  it**, which shows how to cancel and the sign-in, then "I have cancelled",
  which closes it.
- A free trial is a subscription whose date is when charging starts; the
  reminder comes before it.
- Cost is recorded as an amount and a period, not free text, so that a space
  can show what its subscriptions come to each month.

  As built: the form's field kind `money` takes just an amount, with or
  without a currency mark before or after it (`£9.99`, `9.99`, `1,200`,
  `9,99 €`), and refuses anything else. It is kept as ordinary text in a
  tidy form (`£9.99`, `£1,200`, `99 kr`), not as a new kind of value, so the
  protocol is unchanged and older data still reads. The space view carries
  the total a month and a year for each currency mark in use; an amount
  with no mark joins the one mark in use when there is only one. Yearly
  costs are spread over twelve months, to the nearest hundredth. Left out:
  stopped subscriptions. Named as not counted, with the reason: ones with
  no cost, a cost that is not just an amount (written before this), or no
  "Paid" set. The list shows "£9.99 a month". A policy's premium is still
  free text.

Steer for the design as a whole: every dated item ends in one of three
answers, **keep**, **change** or **stop**, and the wording for each type is
chosen from those. Renewing a policy and keeping a subscription are the same
act.

### 14.6 Reminders

- **How early.** Each item with a date has a "Start reminding" choice: a
  week, two weeks, one, two, three or six months before. One person wants two
  months to shop around; another is content with a week. When not set it is a
  month for a policy, three months for an identity document and two weeks
  for a subscription. The first card appears then; amber is from 14 days
  before, or from the start when the notice is shorter than that.
- **With the app shut.** The phone itself is asked to speak up: when
  reminding starts, a fortnight before, on the day, and a week after if
  nothing was done. These are alarms kept by the phone, so no network is
  involved. A notification gives the item's title and "Renews in 30 days",
  never one of its details.
- **On a computer** there is nothing to keep an alarm while the app is shut,
  so it speaks only while open and unlocked: a desktop notification the
  first time each thing starts reminding, again when it turns amber, and
  again when it is overdue. What has been said is remembered by item id, not
  by title. Reminding with the app shut would need it to start with the
  computer and sit in the background; not built.

Decided against for now (2026-12-11): a "Worth having" list of common items
to catch cover that was never recorded. It can be reconsidered; the closing
rule cannot notice a new car with no policy.

### 14.7 As built

Everything above is built, in the shell (`shell/src/cover.rs`) and the app.
It uses ordinary fields with reserved names, so nothing in the core, the
file format or the merge rules changed, and an older version of the app
loses nothing:

- `remind` (whole number of days), `closed` (a date) with `closed_why`
  (`stopped` or `replaced`), `renewed` (a date, written at each renewal) and
  `account` (the login's item id, as text; not a new field kind after all).
- "Previous years" is derived, not stored: for each write of `renewed`, the
  values the term fields held just before it. The term fields are provider,
  policy number, start, renewal, premium and contact number on a policy;
  number, issued and expires on an identity document; cost and date on a
  subscription.
- Keeping a subscription moves only its date, by a year by default, whether
  it is paid monthly or yearly.

Known gaps:

- "I have already added the new one" closes the old item but does not record
  which item replaced it.
- The question on adding ("Is this replacing one of these?") lists what is
  within its own reminder period or overdue, not a fixed 60 days.
- **What the phone holds outside the sealed store.** To speak while the store
  is locked, and to set its alarms again after a restart, the phone keeps the
  pending reminders (item titles and dates) in the app's private settings,
  unencrypted. Details and secrets are never among them. Someone who could
  read the app's private files on an unlocked, rooted phone could see that a
  car insurance policy renews in January.
- Checked on the Android emulator: alarms are set from real items, and a
  notification is shown with the app's process gone. Not checked: on a real
  phone, or what a phone maker's battery saver does to the alarms.
- The system bars on Android take the colour at the top and bottom of the
  screen being shown. Leave to show notifications is asked for from a
  strip on the home screen, once, when there is first something to remind
  about. Reminders were seen to be set again after a restart of the
  emulator; one firing after a restart has not been watched.

## 15. Verification codes (agreed 2026-12-11; built)

Called *verification code* in the app and the guide (renamed from "one-time
code" on 2026-12-11): it is the wording most websites print beside the box
where the number is typed, so the label matches the question being asked.

Many accounts ask for a six-digit code from an "authenticator app" as well
as a password. Top Drawer does this itself, so that the codes are shared,
backed up and not lost with a phone.

- **Where it is kept.** A login has a detail named `otp`. It is an ordinary
  secret field holding the standard address every authenticator uses,
  `otpauth://totp/Label?secret=…` (RFC 6238; SHA-1, SHA-256 or SHA-512; 6 to
  8 digits). No new kind of value and nothing new on the wire, as with §14.
  A bare key is turned into that form when saved. Counter-based codes are
  refused.
- **What the interface gets.** Never the key: it asks the shell for the
  code at this moment and the seconds it has left, and counts down itself.
  The key can still be revealed like any secret, which is how it is moved
  to another app.
- **Setting it up.** Scan the code the website shows, with the camera or
  from a picture, or paste the key.
- **The trade.** Both factors now sit behind one lock. Decided knowingly:
  for the people this is for, the common failure is a lost phone taking the
  codes with it, not a thief who has already opened the password store.
  The guide says so, and says a separate app is the answer for anyone who
  wants the two apart.
- **Reading QR codes** is done in the shell (the `rqrr` crate), from
  greyscale pictures the interface sends, at most 4096 dots a side. On
  Android this adds the camera permission, used only while scanning.
- **Checked:** the standard's own test values; a code read from a picture
  and from a camera in a headless browser (a pretend camera). A small or
  tilted code in the corner of the picture was not read, so the screen
  asks for the code to fill the picture. Not checked: a real phone camera.

## 16. In from other apps, and out again (agreed 2026-12-11; built)

People arrive with their passwords somewhere else, and must be able to
leave with them. The rule is to play fair: what comes in can go out in a
standard form, and nothing is dropped without being named.

### 16.1 Formats

| | In | Out |
|---|---|---|
| FIDO Credential Exchange Format (CXF 1.0, JSON) | yes | yes, everything |
| 1Password 1PUX | yes | no |
| CSV of logins (`name,url,username,password,note`) | yes | yes, logins only |

- **CXF is the main one.** Its kinds map onto ours: `basic-auth` and `totp`
  make a login (the first address in `scope.urls` is its web address),
  `note` is the notes, `passport`, `drivers-license` and `identity-document`
  make an identity document, and `credit-card`, `wifi`, `api-key`,
  `address`, `person-name` and `custom-fields` become a note with named
  details, concealed ones kept as secrets. `passkey`, `ssh-key` and `file`
  are listed as not taken. A file zipped by its writer is opened.
- **Out as CXF**, each item carries an extension
  `uk.co.tinpot.topdrawer.item` (read as `dev.topdrawer.item` too, the
  name before the identifier was settled) with its type, and details with no place in the standard go as
  `custom-fields` whose `id` is our own name for the detail. Another app
  sees ordinary logins, notes and documents; Top Drawer reading its own
  file gets back the same items of the same types. `exporterRpId` is
  `topdrawer.invalid`, since there is no site to name.
- **1PUX** is unzipped here (stored and deflated entries only). Logins and
  the "Password" kind make logins; passports and driving licences make
  identity documents; everything else becomes a note with its details.
  Archived items, documents and attached files are listed as not taken.
- **CSV** columns are found by name, so the layouts of Chrome, Firefox,
  Bitwarden and others are read. A cell that a spreadsheet would run as a
  formula is written with a leading apostrophe.
- **What stands between the cells is worked out, not assumed** (built
  2026-12-31; found in use, when one provider's file with semicolons was
  refused). Commas, semicolons, tabs and upright bars are read: whichever
  the heading line has most of outside quotes, the comma winning a tie. A
  first line of `sep=;`, which spreadsheets write, is taken at its word.
  Out, it is always commas. Not handled: a file that is not UTF-8.

### 16.2 Behaviour

- Reading a file changes nothing: the person is shown what was found, what
  cannot come and why, and picks the space.
- An item that is already there, with the same type and every imported
  detail the same, is not added again.
- Tags, favourites, folders and password histories are not carried.
- The files are plain text. They are read in memory and nothing of them is
  kept; the app says to delete the file, in both directions. Export is a
  red button with the warning beside it, and points to Backup for a spare
  copy.

### 16.3 Not built, not checked

- The handoff between two apps on one Android phone (Credential Exchange
  Protocol through Google Play services), which needs no file at all. It
  belongs with the phone work, and whether it can be had without the
  internet permission has not been looked into.
- Nothing here has been tried against a real export from 1Password,
  DroidPass or a browser: the tests use files written from the published
  descriptions. Two points of the CXF text were not confirmed when it was
  read (whether a verification code's `secret` is base32, and whether the
  standard defines a zipped form); the reader accepts base32 and base64url,
  and a zip holding the JSON. 1Password's list of category numbers came
  from memory, not from its documentation.

## 17. Making a password (built)

Beside every secret box on the edit screen is *Make one*. The shell makes
the password from the operating system's random source; the interface only
shows it.

- **Characters**: 12 to 32 of them (20 unless changed), from lower case,
  upper case, digits and, unless turned off, the symbols `!@#$%&*-_=+?`.
  The look-alikes `l I O 0 1` are left out. One of each class is always
  present, by drawing again until that is so, which keeps every allowed
  password equally likely. Twenty characters from 69 is about 122 bits.
- **Words**: four, five or six from the same list of 7,776 as the recovery
  words (§8.2), joined with hyphens: about 52, 65 or 78 bits. Unless turned
  off, the first letter is a capital and two digits are added at the end,
  because many websites refuse a password without them; that is there to
  satisfy the rule, not for strength.
- The last choices made are remembered on the device (the kind and length,
  never a password).
- The old password is still in the field's history after a new one is
  saved, as with any edit.

## 18. Pinned items (built 2026-12-21)

Any item can be pinned from its menu (*Pin to the top*, *Unpin*). Pinned
items are listed first in their space under the heading *Pinned*, in title
order, with the rest below under *Everything else*. Search looks in both.

- **Pinned for everyone in the space.** The pin is an ordinary field of
  the item with a reserved name (`pinned`), like `closed` (§14), so it
  crosses in the next file and merges like any other edit. Chosen over a
  pin kept on each device because a person's phone and computer should
  agree, and because what a household reaches for most (the car
  insurance, the wifi password) is usually the same for all of them. The
  cost: one person cannot pin something for themselves alone. Open to
  being overruled.
- The field is not shown among an item's details and is left out of
  exports.
- An item that is no longer needed goes to Old as before and is not shown
  as pinned there; if it is reopened, it is pinned again.
- Moving a pinned item to another space keeps it pinned there.

## 19. Attached files (agreed and built 2026-12-28)

A scan of a policy, a photo of a passport, a PDF from an insurer: a file
can be attached to any item, and reaches everyone in the space.

**Decided with the user:**

- **10 MB at most for one file**, and 20 files on one item. Files travel
  inside the files passed between devices, which go by message and email;
  10 MB keeps those within what mail will carry.
- **Pictures are shown inside the app; anything else is opened by another
  app.** A picture never leaves the store. A PDF or other document has no
  viewer here, so another app is handed an unlocked copy, kept ten minutes.
- **A picture being looked at fills the screen and can be enlarged**
  (built 2026-12-29). The page does not zoom (§13.8), so the picture does
  it for itself: two fingers make it larger or smaller, up to six times;
  one finger moves it, no further than its own edge; a double tap goes in
  and back out. Smaller and Larger buttons, the plus, minus and arrow
  keys, and the wheel of a mouse do the same for anyone not using two
  fingers. Tried in the screen tests only, not yet by hand on a phone.
- **A file goes with the next file sent**, like any other change, with no
  step where the others ask for it.
- **Large pictures are made smaller on the way in**, and **a photo can be
  taken from inside the app**, so that it never goes to the phone's gallery
  or its cloud backup.

**How it is kept.** Each attached file is a sealed file of its own beside
the space's (`file-<space>-<hash>.tds`, kind `TDS1`, under the store key),
so a change of passphrase re-seals it with the rest (§8.6). The item holds
the reference: hash, name, size and type (§4.2). Only the last part of a
file's name is kept, never its folder. When nothing that is not deleted
refers to a file any more, its bytes are removed from the device.

**How it travels.** §5.7. A device that joins later, or missed the bundle
that carried a file, has the item and its file's name at once and the bytes
after one exchange: its next bundle says what it lacks, and the answer
brings it. Until then the item shows the file as not yet on this device.

**Shrinking.** A JPEG, PNG or WebP picture that is over 1 MB, or longer
than 2,400 pixels on its longer side, is redrawn at no more than 2,400
pixels and saved as a JPEG at quality 0.85, if that comes out smaller. That
keeps a page of small print readable (about 200 dots to the inch on A4) at
a few hundred kilobytes. The original is not kept. Other kinds of file are
attached as they are.

**Taking a photo.** The camera is shown in the app, as for scanning a
code; the frame is taken from the moving picture and treated as above.
Simple on purpose. Not built: finding the edges of a page, straightening
or cropping it, several pages into one file, or reading the text.

**Opening.**
- A picture: read from the store, shown in a panel. *Save or send a copy*
  is there for the day one is needed elsewhere; that copy is unlocked.
- Anything else: the platform layer takes the bytes from the store and
  writes an unlocked copy for another app to show. On Android it goes in
  the app's cache and is handed over by a content address that only the
  chosen app is let read; it is removed after ten minutes, when the next
  file is shared or opened, and at the next start. On a computer it goes
  in a folder only this person can read, under the app's cache, and is
  removed after ten minutes, when the next is opened, and at the next
  start. The other app may keep its own copy; nothing can be done about
  that, and the guide says so.

**Elsewhere.**
- **Backup (§8.5)** holds every attached file that is on the device: each
  is one more part of the archive, kind `TDF1`, sealed under the backup
  key with the space and hash bound in. A backup made before this still
  restores, and an older app ignores the new parts. Copies kept by other
  members (§8.3) do not hold attached files: they travel as ops, where
  megabytes do not belong.
- **Moving to a new device (§7.8)**: the move file carries them.
- **Moving an item to another space (§4.5)**: its files go with it, those
  that have arrived on this device.
- **Import and export (§16)**: neither carries attached files. An import
  lists them as not taken, as before.

**Compatibility.** Attached files are level 2 of the format (§6.1). An
app that speaks only level 1 refuses a file that contains one and says
that it needs updating; the first release says "damaged" instead. Before
attaching, the app names any device in the space not known to speak
level 2.

**Limits, stated plainly.**
- A file is only as private as the least careful app it is opened with.
- Removing a file removes it from devices as they hear; it cannot reach a
  copy someone saved elsewhere.
- The bytes are not deduplicated between spaces.
- A device holds every attached file in its spaces. There is no "fetch
  when needed"; with a 10 MB limit and household use this is judged fine.
- Found while building this: the Android file provider was told only of
  the folder for sealed files, so sharing an unsealed export (§16) from a
  phone would have failed. The folder for unsealed copies is now listed.

### 19.1 Scanning a document (agreed and built 2026-12-28)

**Why.** The files people most want here are pages: a passport, a policy,
a letter. A plain photo of a page includes the table, is seen at an angle
and is grey where it should be white. The user asked for scanning as part
of attaching, and called it important.

**What it does.** "Use the camera", beside "Attach a file", wherever files
are added.

1. **A picture**, from the camera inside the app (never the device's
   gallery), or one already on the device where there is no camera.
   While the camera is open the page is looked for five times a second
   in what it sees, and outlined, so the person can see it has been found
   before taking the picture (asked for by the user after the first try
   on a phone). All of what the camera sees is shown, not a cropped
   middle, so the line is where the page is. The line is dropped only
   after several misses in a row, so it does not flicker.
2. **The page is found**: the picture is made small and grey, split into
   light and dark at the level that separates them best, and the largest
   light patch is taken for the page; its four corners are the points of
   it furthest towards each corner of the picture. This finds a light
   page on a darker surface. When no patch stands out (a white page on a
   white table) the corners start at the picture's own, and the person is
   told the page could not be found.
3. **The person checks the corners** and drags any that are wrong; they
   also move with the arrow keys. "Turn it round" turns the picture a
   quarter turn. "Use the whole picture" puts the corners at its edges.
4. **It is pulled square**: the four-cornered shape is mapped onto a
   rectangle, as if photographed from straight above, 2,400 pixels on its
   longer side at most.
5. **It is cleaned**, one of three ways: white paper and dark ink, keeping
   colour (the default); black and white; or as it was taken. What it will
   look like is shown before anything is attached.
6. **Several pages** are taken one after another. Each page is attached as
   a picture of its own.

**Decisions.**

- **Pages are separate pictures, not one PDF.** A picture is shown inside
  the app; a PDF has to be handed to another app as an unlocked copy
  (§19). A passport scan should not have to leave the store to be looked
  at. The cost: a ten-page document is ten files, against a limit of
  twenty on an item, and is sent on as ten files.
- **Written here, in plain arithmetic on pixels** (`app/ui/scan.js`), with
  no library: the app cannot fetch one, and a general vision library is
  many megabytes for four steps. The price is that finding the page is
  simple and will miss in poor conditions. That is why the corners are
  always shown to be checked and are never taken on trust.
- **Nothing new is kept or sent.** A scan is an attached picture like any
  other. The picture it was made from is held in memory until the scan is
  attached or abandoned, and nowhere else.

- **One way in for the camera** (decided with the user after trying it):
  "Use the camera", beside "Attach a file". There was a separate "Take a
  photo", which opened the same camera; the user could see no reason for
  it. The reason was things that are not pages (a boiler's label, a
  ring), which the scanner would spoil by whitening. So the button went
  and the ability stayed: where no page is found the picture starts as a
  plain photo, all of it and as it was taken, attached in one press; and
  "Use the whole picture" also sets it to as-taken unless the person has
  already chosen a look. A picture left that way is named `photo-<time>`,
  any other `scan-<time>`; several in one go end `-1`, `-2`.
- **It says it is working** before a page is made, and the buttons are
  put out of use, because that step can take a second or two on a slow
  phone (asked for by the user: safer even if it only flickers).
- **Slow phones.** The live look paces itself to about a fifth of the
  device's time, and the preview is made from a small copy. Tried on a
  Samsung S23 Ultra only.

- **Which camera.** A phone with several back cameras, asked for "the
  back camera", may hand over a wide or zoom lens. On the user's Samsung
  S23 Ultra it did, and that lens offered no light. So the first time,
  if the camera given has no light, the other back cameras are tried in
  turn and the first with a light is used and remembered until the app
  is closed. That is the main camera, and the better lens for a page.
  One camera is open at a time: the first is closed before another is
  tried.
- **The light** (asked for by the user: other scanners need one
  sometimes). Steady, not a flash, so glare on a shiny page is seen
  before the picture is taken. Off each time the camera opens. Offered
  only where the camera says the app may switch it; elsewhere it is not
  shown. Not worked around on the Android side.
- **Laid out as a camera** (asked for by the user: the screen had grown
  until the button to take the picture had to be scrolled to). What the
  camera sees fills a black screen; one round button below it takes the
  picture, with the light on one side and the device's own pictures on
  the other, a cross to close, and one short line of words. Nothing
  scrolls. Where there is no camera the same screen offers a picture
  from the device.

**Not built.** Reading the words in a scan. Taking the picture by itself
when the page is steady. Several pages in one file.

### 19.2 Files while an item is being written (built 2026-12-28)

The form for a new item, and for editing one, has the same Files section
with the same ways in. The user found a new item with nowhere to add
a file, and took it that files could not be added at all. A file chosen
there waits in memory, shown as "Attached when you save", and is attached
after the item is saved. If one will not attach, the item is still saved
and the person is told which did not go on.

## 20. Finding the way in a long list (asked for by the user; built 2026-12-31)

A space with a handful of items needs nothing but the list. One with
dozens needs a way in.

As first built, all of this appeared only once a space held six items.
The user's experience is that a control which comes and goes by a rule
nobody was told reads as a fault, and the row of kinds left out whichever
kinds a space did not have, so it differed from space to space as well.
Since draft 0.57 the row of kinds and the order are there in every space
that holds anything, always the same. Only the letters still wait for a
list long enough to need them.

- **Letters.** In letter order, when six or more items are listed below
  the pinned ones, they are filed under their first letter, each letter a
  heading that stays at the top while its items pass. An accent is
  ignored (É is under E); anything starting with a figure or a mark is
  under #, which comes first. Pinned items stay in their own list above
  (§18) and are not filed.
- **The rail.** Down the right edge, the letters in use and no others. It
  stays where it is while the list moves and marks the letter being read.
  Pressing a letter goes to it; a finger drawn down the rail goes through
  them with the letter shown large beside it. Near the end of a list a
  late letter cannot be brought to the top, so the one pressed is the one
  marked until the list is moved again. The rail is not shown until the
  letters have come up level with it, so it never lies over the strips
  and cards above the list; and it goes whenever the letters go.
- **Kinds.** One row under the search: All, Logins, Policies,
  Subscriptions, IDs and Notes, every one of them whatever the space
  holds. A kind there is none of says so ("No policies in Home."). The
  row scrolls sideways. The choice lasts while the app is open and is not
  kept.
- **Order.** At the right of that row: A to Z, Due soonest (dated items
  first, the soonest at the top, the rest after in letter order), and
  Recently changed. Kept on the device, the same for every space.
  "Changed" goes by the clock of whichever device wrote last, so two
  devices with clocks apart can disagree by that much.
- **What is coming up gives way.** The cards show only while the list is
  whole, unsearched and in letter order, so that anything asked for is at
  the top. The strips (a file to send, backup) stay.
- **Different from what was asked:** the request did not say the row
  should be left off a short list; it is, for the same reason the letters
  are. And the rail waits for the letters to reach it, where the request
  had it always on screen.
- Categories, asked for with these, are §21.
- Tried in the screen tests and looked at in pictures of a phone and a
  wide window. Not yet used by hand on a phone.

## 21. Categories (asked for by the user; agreed and built 2026-12-31)

A kind says what sort of thing an item is. It does not say what it is for:
under Logins sit the insurer, the university and the work server. A
category is the second way to cut the same space, in the household's own
words.

- **One category to an item, typed freely.** A detail called Category on
  every kind of item, just under its title. One, not several: a card on
  the grid then holds each item once and the counts add up. Open to being
  overruled if things turn out to belong in two places.
- **No fixed list.** The categories are whatever has been typed. While
  typing, those already in use in the space are offered, so the same one
  is not spelt two ways; the same word in another case is the same
  category, shown as first met.
- **Shared with the space.** It is an ordinary field of the item with the
  name `category`, so it goes in the next file and merges like any other
  edit. No change to the file format: an older app shows it as one more
  detail on the item and keeps it. It goes out in a Credential Exchange
  export as a custom field; the CSV of logins has no column for it.
  Folders and tags in files from other apps are still not brought in as
  categories (§16.2).
- **Items or Categories**, a switch at the end of the search, shown once
  anything in the space has a category. Categories is a grid two across:
  the category's first letter, how many items, its name, the kinds inside
  ("1 login, 2 policies"), and "Due soon" if anything in it is. What has
  no category is one last card, "No category", which is also the way to
  go through what is still to be sorted.
- **Two separate cuts.** Pressing a category goes to Items showing that
  category only, with a line above saying which and "Show all". The order
  and the letters work as in any list. The row of kinds is not shown
  inside a category, nor over the grid: kinds cut the whole list one way,
  categories another, and the user asked for the two to be kept distinct
  rather than combined (draft 0.57; before that the kinds narrowed within
  a category). "Show all" brings the kinds back with All chosen.
- **Search is across everything.** Typed while the grid is showing, it
  lists matching items from the whole space, and matches a category's
  name as well as an item's. Cleared, the grid is back.
- The view and the category chosen last while the app is open and are
  not kept.
- Not built: giving a category to several items at once; renaming a
  category everywhere in one go; a picture for a category.
- Tried in the screen tests and looked at in pictures of a phone and a
  wide window. Not yet used by hand on a phone.
