# Top Drawer

A shared record of household details — policies, logins, documents — kept in
sync between a few phones with no server, by passing files over whatever you
already use. Design: [SPEC.md](SPEC.md).

- `core/` — the protocol library (`topdrawer-core`).
- `cli/` — `td`, the command-line reference implementation.
- `spike/` — throwaway Android app that tested *Open with* and sharing.

## State

Slices 1 to 4 of the build plan, which is the whole protocol: ops, merge
rules, levels and acknowledgements; signed ops; signed, encrypted bundles
with a forward-moving key chain; pairing with a sealed welcome file; people
with several devices; removing a device; rotating keys; folding away
acknowledged changes; backup files opened by a five-word recovery phrase;
backups held by the other members; an encrypted local store.

**Not ready for real secrets.** The cryptographic design has had no
independent review (see SPEC.md §7.7 and §10). The app is not built.

## Try it

Each directory acts as one phone.

    cargo build
    alias td=$PWD/target/debug/td

    td -C bob init --person Bob --device phone
    td -C bob add policy "Car insurance" renewal=2027-03-01 provider=Aviva
    td -C bob add login "Aviva" username=bob password:secret=hunter2

    # Pairing. The invite and the card stand in for the two QR scans.
    td -C bet init --person Bobbette --device phone --join   # prints her invite
    td -C bob admit <her invite> -o welcome.topdrawer        # prints Bob's card
    td -C bet join <Bob's card> welcome.topdrawer            # she has everything

    td -C bet send -o to-bob.topdrawer                  # "share"
    td -C bob receive to-bob.topdrawer                  # "open with"
    td -C bob send -o ack.topdrawer                     # his levels go back
    td -C bet receive ack.topdrawer

    td -C bob status
    td -C bet members
    td -C bet show "Aviva" --reveal --history

A bundle can only be opened once, in order: opening an older one afterwards
is refused, by design. A welcome opens only on the device it was made for.

A second device of your own: `td admit <invite> --mine`. Losing one:
`td remove <device>` on any other, then `td send` so the rest hear of it.

Backup, and getting it back:

    td -C bob backup -o home.tdbackup --to "USB stick"   # first time: prints the
                                                         # recovery phrase, once
    td -C bob status                                     # "Backup: … 3 changes behind"
    td -C new restore home.tdbackup --phrase "<five words>" --person Bob --device phone

A backup of one space can be held by the members of another:

    td -C bob keep private.tdbackup --label "Bob's private things"
    td -C bob send -o to-bet.topdrawer        # it travels with ordinary sync
    td -C bet kept                            # she holds it, and cannot read it
    td -C bet kept --export 1 -o returned.tdbackup

Set `TD_PASSPHRASE` and a device's files are encrypted under it.

Other commands: `set`, `unset`, `rm`, `rename`, `card`, `invite`,
`send --to <person or device>`, `send --text` (prints the bundle as pasteable
text). `td --help` lists them.

## Tests

    cargo test

- `core/tests/sync.rs` — the sync rules, one behaviour at a time.
- `core/tests/members.rs` — pairing, people and devices, removal, key
  rotation, and what happens when devices remove each other.
- `core/tests/wire.rs` — the encrypted file: tampering, outsiders, the ratchet,
  key hand-over.
- `core/tests/backup.rs` — folding, snapshots, backup and restore, backups
  held for others.
- `core/tests/chaos.rs` — hundreds of random sessions over a network that
  loses, duplicates, delays and reorders encrypted bundles, with devices
  joining, restarting, changing keys, folding and being removed along the
  way; every remaining member must end with the same data.

The recovery phrase words are the EFF long word list (`core/src/words.txt`),
by the Electronic Frontier Foundation, CC BY 3.0.
