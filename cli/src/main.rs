//! `td` — Top Drawer command-line reference implementation.
//!
//! Each directory is one "phone". Bundles are files you move between them
//! however you like.

use clap::{Parser, Subcommand};
use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::sync::OnceLock;
use topdrawer_core::vault::{self, Key, Stretch};
use topdrawer_core::{
    backup, wire, Card, Entropy, Field, Invite, Item, ItemId, Joining, ReceiveError, Replica, ReplicaId,
    Stamp, Value,
};

type Res<T> = Result<T, Box<dyn Error>>;

const STORE: &str = "topdrawer.db";
/// A device that has shown its invite and is waiting for its welcome.
const JOINING: &str = "joining.db";
/// If set, the device's files are encrypted under this passphrase.
const PASSPHRASE: &str = "TD_PASSPHRASE";
/// The key the store was opened with, so saving does not derive it again.
static STORE_KEY: OnceLock<Key> = OnceLock::new();

#[derive(Parser)]
#[command(name = "td", about = "Top Drawer: a shared record of household details, synced by passing files")]
struct Cli {
    /// The directory acting as this device
    #[arg(short = 'C', long, global = true, default_value = ".")]
    dir: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Set this directory up as a device
    Init {
        /// Whose device this is, e.g. Bob
        #[arg(long)]
        person: String,
        /// What to call the device, e.g. phone
        #[arg(long)]
        device: String,
        /// Prepare to join an existing space instead of starting a new one
        #[arg(long)]
        join: bool,
    },
    /// Show this device's invite again, while it is waiting to join
    Invite,
    /// Show this device's card, for a joining device to scan
    Card,
    /// Let a new device into the space, given the invite it showed. Writes its welcome file
    Admit {
        invite: String,
        /// It is another device of mine, not a new person
        #[arg(long, conflicts_with = "of")]
        mine: bool,
        /// It is another device of this person, who is already in the space
        #[arg(long)]
        of: Option<String>,
        /// Where to write the welcome file
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Finish joining: the card of the device that admitted this one, and the welcome file it sent
    Join { card: String, welcome: PathBuf },
    /// Remove a device from the space
    Remove { device: String },
    /// List everyone in the space and their devices
    Members,
    /// Change a person's name
    Rename { person: String, name: String },
    /// Write a backup file. The first time, prints the recovery phrase that opens it
    Backup {
        /// Where to write the file
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// A note of where the file is going, e.g. "Google Drive"
        #[arg(long)]
        to: Option<String>,
        /// Do not write a backup; check that this is the recovery phrase
        #[arg(long)]
        check: Option<String>,
    },
    /// Start a new space on this device from a backup file and its recovery phrase
    Restore {
        file: PathBuf,
        #[arg(long)]
        phrase: String,
        #[arg(long)]
        person: String,
        #[arg(long)]
        device: String,
    },
    /// Put a backup file of another space into this one, so the other members' devices hold a copy
    Keep {
        file: PathBuf,
        /// What to call it, e.g. "Bob's private things"
        #[arg(long)]
        label: String,
    },
    /// List the backups this space is holding, or write one out to hand back
    Kept {
        /// Which one to write out, by its number in the list
        #[arg(long, requires = "out")]
        export: Option<usize>,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Add an item: td add policy "Car insurance" renewal=2027-03-01 provider=Aviva
    Add {
        item_type: String,
        title: String,
        /// name=value, or name:secret=value (also :date, :int, :url)
        fields: Vec<String>,
    },
    /// Change fields on an item
    Set {
        item: String,
        #[arg(required = true)]
        fields: Vec<String>,
    },
    /// Remove a field from an item
    Unset { item: String, field: String },
    /// Delete an item
    Rm { item: String },
    /// List items
    Ls {
        /// Include deleted items
        #[arg(long)]
        deleted: bool,
    },
    /// Show one item
    Show {
        item: String,
        /// Show secret values
        #[arg(long)]
        reveal: bool,
        /// Show every past value of every field
        #[arg(long)]
        history: bool,
    },
    /// Write a bundle file to pass to the others
    Send {
        /// Aim at one person or device; default is everyone
        #[arg(long)]
        to: Option<String>,
        /// Where to write the file
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Print the bundle as text to paste, instead of writing a file
        #[arg(long, conflicts_with = "out")]
        text: bool,
    },
    /// Merge a bundle received from someone: a file, or pasted text saved in a file
    Receive { file: PathBuf },
    /// Show who has what
    Status,
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("td: {e}");
        std::process::exit(1);
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

struct Os;

impl Entropy for Os {
    fn fill(&mut self, buf: &mut [u8]) {
        getrandom::fill(buf).expect("the operating system's random source is unavailable");
    }
}

/// Read one of the device's files, decrypting it if it is encrypted.
fn read_private(path: &Path) -> Res<Vec<u8>> {
    let bytes = fs::read(path)?;
    if !vault::is(&bytes, vault::STORE) {
        return Ok(bytes);
    }
    let passphrase = std::env::var(PASSPHRASE)
        .map_err(|_| format!("{} is encrypted: set {PASSPHRASE} to its passphrase", path.display()))?;
    let (plain, key) = vault::open_with_passphrase(&bytes, vault::STORE, &passphrase)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let _ = STORE_KEY.set(key);
    Ok(plain)
}

fn load(dir: &Path) -> Res<Replica> {
    let path = dir.join(STORE);
    if !path.exists() {
        return Err(if dir.join(JOINING).exists() {
            format!("{} has not finished joining yet (run `td join`)", dir.display())
        } else {
            format!("{} is not set up as a device yet (run `td init`)", dir.display())
        }
        .into());
    }
    Replica::load(&read_private(&path)?)
        .ok_or_else(|| format!("{} is damaged or from another version", path.display()).into())
}

fn save(dir: &Path, r: &Replica) -> Res<()> {
    write_private(dir, STORE, &r.save())
}

/// Written to a temporary file and renamed, so a crash never leaves half a
/// file. These files hold the device's private keys: they are encrypted when
/// TD_PASSPHRASE is set, and readable only by their owner either way.
fn write_private(dir: &Path, name: &str, bytes: &[u8]) -> Res<()> {
    let sealed;
    let bytes = match (STORE_KEY.get(), std::env::var(PASSPHRASE)) {
        (Some(key), _) => {
            sealed = vault::seal(vault::STORE, b"", key, bytes, &mut Os);
            &sealed
        }
        (None, Ok(passphrase)) => {
            let key = Key::from_passphrase(&passphrase, Stretch::STORE, &mut Os)?;
            sealed = vault::seal(vault::STORE, b"", &key, bytes, &mut Os);
            let _ = STORE_KEY.set(key);
            &sealed
        }
        (None, Err(_)) => bytes,
    };
    let tmp = dir.join(format!("{name}.tmp"));
    fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, dir.join(name))?;
    Ok(())
}

fn load_joining(dir: &Path) -> Res<Joining> {
    let path = dir.join(JOINING);
    if !path.exists() {
        return Err(format!("{} is not waiting to join a space (run `td init --join`)", dir.display()).into());
    }
    Joining::load(&read_private(&path)?).ok_or_else(|| "the saved invite is damaged or from another version".into())
}

fn run(cli: Cli) -> Res<()> {
    let dir = cli.dir;
    match cli.cmd {
        Cmd::Init { person, device, join } => {
            if dir.join(STORE).exists() || dir.join(JOINING).exists() {
                return Err(format!("{} is already set up", dir.display()).into());
            }
            fs::create_dir_all(&dir)?;
            if join {
                let joining = Joining::new(&person, &device, &mut Os);
                write_private(&dir, JOINING, &joining.save())?;
                println!("{person}'s {device} is ready to join a space.");
                println!("Show this invite to a device that is already in it:\n\n  {}\n", joining.invite().to_text());
                println!("  td -C <their dir> admit <invite>");
            } else {
                let r = Replica::found(&person, &device, now(), &mut Os);
                save(&dir, &r)?;
                println!("New space {}. {person}'s {device} is its first device.", r.space().short());
                println!("To add another device:  td -C <its dir> init --person <name> --device <name> --join");
            }
        }
        Cmd::Invite => println!("{}", load_joining(&dir)?.invite().to_text()),
        Cmd::Card => {
            let r = load(&dir)?;
            println!("{}", r.card().to_text());
        }
        Cmd::Admit { invite, mine, of, out } => {
            let mut r = load(&dir)?;
            let invite = Invite::from_text(&invite).ok_or("that is not a Top Drawer invite")?;
            let person = match (&of, mine) {
                (Some(name), _) => {
                    let wanted = name.to_lowercase();
                    let found: Vec<_> =
                        r.state().people.iter().filter(|(_, n)| n.to_lowercase() == wanted).map(|(p, _)| *p).collect();
                    match found.as_slice() {
                        [one] => Some(*one),
                        [] => return Err(format!("nobody called \"{name}\" is in the space (see `td members`)").into()),
                        _ => return Err(format!("more than one person is called \"{name}\"").into()),
                    }
                }
                (None, true) => r.person(r.id()),
                (None, false) => None,
            };
            let welcome = r.admit(&invite, person, now(), &mut Os)?;
            save(&dir, &r)?;
            let path = out.unwrap_or_else(|| PathBuf::from(format!("welcome-{}.topdrawer", invite.replica.short())));
            fs::write(&path, &welcome)?;
            println!("{} is now a member.", name(&r, invite.replica));
            println!("Wrote its welcome to {} ({} bytes). Only that device can open it.", path.display(), welcome.len());
            println!("Show it this card, and send it the file:\n\n  {}\n", r.card().to_text());
            println!("  td -C <its dir> join <card> {}", path.display());
        }
        Cmd::Join { card, welcome } => {
            let joining = load_joining(&dir)?;
            let card = Card::from_text(&card).ok_or("that is not a Top Drawer card")?;
            let bytes = wire::from_any(&fs::read(&welcome)?)
                .ok_or_else(|| format!("{} is not a Top Drawer file", welcome.display()))?;
            let r = joining.accept(&card, &bytes).map_err(|e| match e {
                ReceiveError::NotABundle => "that file is not a welcome, or it is damaged".to_string(),
                ReceiveError::Forged => {
                    "the welcome failed its integrity check: it was not made by the device whose card you gave, or it has been altered".to_string()
                }
                other => other.to_string(),
            })?;
            save(&dir, &r)?;
            // The one-time pairing key has done its job.
            fs::remove_file(dir.join(JOINING))?;
            let others = r.peers().len();
            println!(
                "Joined space {} as {}. It has {} other device{} and {} item{}.",
                r.space().short(),
                name(&r, r.id()),
                others,
                plural(others as u64),
                r.state().items().count(),
                plural(r.state().items().count() as u64),
            );
            println!("Send a bundle so the others can reach this device: td send");
        }
        Cmd::Remove { device } => {
            let mut r = load(&dir)?;
            let found = resolve(&r, &device)?;
            let mut it = found.into_iter();
            let (Some(id), None) = (it.next(), it.next()) else {
                return Err(format!("\"{device}\" matches more than one device; use person/device (see `td members`)").into());
            };
            let who = name(&r, id);
            r.remove(id, now())?;
            save(&dir, &r)?;
            println!("Removed {who}. Send a bundle so the others stop trusting it too: td send");
            println!("It keeps everything it already had: change any passwords it could see.");
        }
        Cmd::Members => {
            let r = load(&dir)?;
            for (person, pname) in &r.state().people {
                println!("{pname}");
                for (id, info) in r.state().replicas.iter().filter(|(_, i)| i.person == *person) {
                    let mut notes = Vec::new();
                    if *id == r.id() {
                        notes.push("this device".to_string());
                    }
                    if let Some(removal) = &info.removed {
                        notes.push(format!("removed by {} on {}", name(&r, removal.by), date(removal.wall)));
                    }
                    let notes = if notes.is_empty() { String::new() } else { format!("  ({})", notes.join("; ")) };
                    println!("  {:<12} {}{notes}", info.device, id.short());
                }
            }
        }
        Cmd::Rename { person, name: new } => {
            let mut r = load(&dir)?;
            let wanted = person.to_lowercase();
            let found: Vec<_> =
                r.state().people.iter().filter(|(_, n)| n.to_lowercase() == wanted).map(|(p, _)| *p).collect();
            let [id] = found.as_slice() else {
                return Err(format!("no one person is called \"{person}\" (see `td members`)").into());
            };
            r.rename_person(*id, &new, now());
            save(&dir, &r)?;
            println!("{person} is now called {new}.");
        }
        Cmd::Backup { out, to, check } => {
            let mut r = load(&dir)?;
            if let Some(phrase) = check {
                let key = r.backup_key().ok_or("no backup has been made yet, so there is no phrase to check")?;
                println!("{}", if key.matches(&phrase) { "Yes, that is the recovery phrase." } else { "No, that is not the recovery phrase." });
                return Ok(());
            }
            if r.backup_key().is_none() {
                let phrase = vault::new_phrase(5, &mut Os);
                r.set_backup_key(Key::from_passphrase(&phrase, Stretch::BACKUP, &mut Os)?);
                println!("Recovery phrase for this space's backups. Write it down now: it is not stored");
                println!("and will not be shown again. Without it a backup cannot be opened.\n\n  {phrase}\n");
            }
            let t = now();
            let path = out.unwrap_or_else(|| PathBuf::from(format!("backup-{}-{t}.tdbackup", r.space().short())));
            let destination = to.unwrap_or_else(|| path.display().to_string());
            let file = r.backup(&destination, t, &mut Os).expect("key set above");
            save(&dir, &r)?;
            fs::write(&path, &file)?;
            println!("Wrote {} ({} bytes). It is safe to store anywhere.", path.display(), file.len());
        }
        Cmd::Restore { file, phrase, person, device } => {
            if dir.join(STORE).exists() || dir.join(JOINING).exists() {
                return Err(format!("{} is already set up", dir.display()).into());
            }
            let bytes = fs::read(&file)?;
            if backup::info(&bytes).is_none() {
                return Err(format!("{} is not a Top Drawer backup", file.display()).into());
            }
            if !vault::phrase_words_known(&phrase) {
                return Err("that is not a recovery phrase: at least one word is not on the list. Check the spelling.".into());
            }
            let r = Replica::restore(&bytes, &phrase, &person, &device, now(), &mut Os)
                .map_err(|e| format!("could not open the backup: {e}"))?;
            fs::create_dir_all(&dir)?;
            save(&dir, &r)?;
            let n = r.state().items().count();
            println!("Restored {n} item{} into a new space, {}.", plural(n as u64), r.space().short());
            println!("{person}'s {device} is its first device; pair the others again.");
            println!("The same recovery phrase opens this space's backups.");
        }
        Cmd::Keep { file, label } => {
            let mut r = load(&dir)?;
            let bytes = fs::read(&file)?;
            let info = r
                .keep(&bytes, &label, now())
                .ok_or_else(|| format!("{} is not a Top Drawer backup", file.display()))?;
            save(&dir, &r)?;
            println!("Holding \"{label}\" (backup of {}). Send a bundle so the others hold it too: td send", date(info.made));
        }
        Cmd::Kept { export, out } => {
            let r = load(&dir)?;
            let kept = r.kept();
            if let (Some(n), Some(path)) = (export, out) {
                let k = n.checked_sub(1).and_then(|i| kept.get(i)).ok_or("no backup with that number (see `td kept`)")?;
                fs::write(&path, r.kept_file(k.space, k.by).expect("listed above"))?;
                println!("Wrote \"{}\" to {}. Only its recovery phrase opens it.", k.label, path.display());
                return Ok(());
            }
            if kept.is_empty() {
                println!("No backups are being held here.");
            }
            for (i, k) in kept.iter().enumerate() {
                let made = k.info.map_or("?".to_string(), |b| date(b.made));
                println!("{}. \"{}\"  backup of {made}, {} bytes, put here by {}", i + 1, k.label, k.bytes, name(&r, k.by));
                for id in &k.held_by {
                    println!("     held by {}", name(&r, *id));
                }
                for id in &k.not_yet {
                    println!("     not yet with {}", name(&r, *id));
                }
            }
        }
        Cmd::Add { item_type, title, fields } => {
            let mut r = load(&dir)?;
            let parsed = fields.iter().map(|f| parse_field(f)).collect::<Res<Vec<_>>>()?;
            let item = ItemId(Os.bytes());
            let t = now();
            r.set_type(item, &item_type, t);
            r.set_field(item, "title", Value::Text(title.clone()), t);
            for (name, value) in parsed {
                r.set_field(item, &name, value, t);
            }
            save(&dir, &r)?;
            println!("Added {item_type} \"{title}\" ({})", item.short());
        }
        Cmd::Set { item, fields } => {
            let mut r = load(&dir)?;
            let id = find(&r, &item)?;
            let parsed = fields.iter().map(|f| parse_field(f)).collect::<Res<Vec<_>>>()?;
            let n = parsed.len();
            for (name, value) in parsed {
                r.set_field(id, &name, value, now());
            }
            save(&dir, &r)?;
            println!("Updated {n} field{} on {}", plural(n as u64), describe(&r, id));
        }
        Cmd::Unset { item, field } => {
            let mut r = load(&dir)?;
            let id = find(&r, &item)?;
            if r.state().item(id).and_then(|it| it.value(&field)).is_none() {
                return Err(format!("{} has no field \"{field}\"", describe(&r, id)).into());
            }
            r.del_field(id, &field, now());
            save(&dir, &r)?;
            println!("Removed \"{field}\" from {}", describe(&r, id));
        }
        Cmd::Rm { item } => {
            let mut r = load(&dir)?;
            let id = find(&r, &item)?;
            let what = describe(&r, id);
            r.del_item(id, now());
            save(&dir, &r)?;
            println!("Deleted {what}");
        }
        Cmd::Ls { deleted } => {
            let r = load(&dir)?;
            let mut n = 0;
            for (id, it) in r.state().all_items() {
                if it.is_deleted() && !deleted {
                    continue;
                }
                n += 1;
                let conflicts: usize = it.fields().map(|(_, f)| f.conflicts().len()).sum();
                let mut flags = String::new();
                if it.is_deleted() {
                    flags.push_str("  [deleted]");
                }
                if conflicts > 0 {
                    flags.push_str(&format!("  [{conflicts} conflicting edit{}]", plural(conflicts as u64)));
                }
                println!(
                    "{}  {:<10} {}{}{flags}",
                    id.short(),
                    it.item_type().unwrap_or("-"),
                    title(it),
                    it.value("renewal").map(|v| format!("  (renews {})", v.display())).unwrap_or_default(),
                );
            }
            if n == 0 {
                println!("No items.");
            }
        }
        Cmd::Show { item, reveal, history } => {
            let r = load(&dir)?;
            let id = find(&r, &item)?;
            let it = r.state().item(id).expect("found above");
            println!("{} \"{}\"  {}", it.item_type().unwrap_or("item"), title(it), id);
            if it.is_deleted() {
                println!("  deleted");
            } else if it.was_ever_deleted() {
                println!("  was deleted, then brought back by an edit the deleter had not seen");
            }
            for (name, field) in it.fields() {
                let w = field.winner().expect("has a value");
                println!("  {name:<12} {}", shown(w.value.as_ref(), reveal));
                for lost in field.conflicts() {
                    println!(
                        "  {:<12} also set to {} by {} on {}",
                        "",
                        shown(lost.value.as_ref(), reveal),
                        who(&r, lost.stamp),
                        date(lost.wall)
                    );
                }
                if history {
                    print_history(&r, field, reveal);
                }
            }
        }
        Cmd::Send { to, out, text } => {
            let mut r = load(&dir)?;
            let targets = match &to {
                Some(name) => Some(resolve(&r, name)?),
                None => None,
            };
            let t = now();
            let changes = r.bundle(targets.as_ref(), t).ops.len() as u64;
            let bundle = r.seal(targets.as_ref(), t, &mut Os);
            // The key chain has moved on: record that before the bundle
            // leaves, so its key can never be used twice.
            save(&dir, &r)?;
            let whom = to.unwrap_or_else(|| "everyone".into());
            let what = if changes == 0 {
                "acknowledgement only, no new changes".to_string()
            } else {
                format!("{changes} change{}", plural(changes))
            };
            if text {
                eprintln!("For {whom}: {what}");
                println!("{}", wire::to_text(&bundle));
            } else {
                let path = out.unwrap_or_else(|| {
                    PathBuf::from(format!("sync-{}-{t}.topdrawer", r.id().short()))
                });
                fs::write(&path, &bundle)?;
                println!("Wrote {} for {whom}: {what} ({} bytes)", path.display(), bundle.len());
            }
        }
        Cmd::Receive { file } => {
            let mut r = load(&dir)?;
            let bundle = wire::from_any(&fs::read(&file)?)
                .ok_or_else(|| format!("{} is not a Top Drawer bundle", file.display()))?;
            if wire::kind(&bundle) == Some(wire::Kind::Welcome) {
                return Err("this is a welcome for a device that is joining, not a bundle. On that device: td join <card> <file>".into());
            }
            let receipt = match r.open(&bundle) {
                Ok(receipt) => receipt,
                Err(e) => return Err(explain(&r, e).into()),
            };
            // Changes everyone is now known to hold need not be kept one by one.
            r.compact();
            save(&dir, &r)?;
            let sender = receipt.sender.expect("set on success");
            let from = name(&r, sender);
            if receipt.applied.is_empty() {
                println!("From {from}: nothing new");
            }
            for (&author, &n) in &receipt.applied {
                let via = if author == sender {
                    String::new()
                } else {
                    format!(" (written on {})", name(&r, author))
                };
                println!("From {from}: {n} new change{}{via}", plural(n));
            }
            if receipt.waiting > 0 {
                println!(
                    "{} change{} cannot be applied yet: earlier ones are missing. Ask for another sync.",
                    receipt.waiting,
                    plural(receipt.waiting)
                );
            }
            if receipt.unknown_author > 0 {
                println!(
                    "{} change{} set aside: written on a device that has not been introduced yet.",
                    receipt.unknown_author,
                    plural(receipt.unknown_author)
                );
            }
            for gone in &receipt.removed {
                println!("{} has been removed from the space.", name(&r, *gone));
            }
            if !r.is_member() {
                println!("This device has been removed from the space. It will be sent nothing more.");
            } else if receipt.sender_lacks > 0 {
                println!(
                    "{from} is {} change{} behind you. Send a bundle back: td send",
                    receipt.sender_lacks,
                    plural(receipt.sender_lacks)
                );
            } else {
                println!("{from} has everything you have.");
            }
        }
        Cmd::Status => {
            let r = load(&dir)?;
            println!("This device: {}  space {}", name(&r, r.id()), r.space().short());
            if !r.is_member() {
                println!("This device has been removed from the space.");
            }
            let status = r.status();
            if status.is_empty() {
                println!("No other devices known yet.");
            }
            for s in status {
                println!("\n{}", name(&r, s.replica));
                if s.behind == 0 {
                    println!("  has everything you have");
                } else {
                    println!(
                        "  {} change{} not yet seen by them (has yours up to {} of {})",
                        s.behind,
                        plural(s.behind),
                        s.has_of_mine,
                        s.mine_total
                    );
                }
                if s.theirs_reported > s.have_of_theirs {
                    println!(
                        "  you have theirs up to {} of at least {}: you are behind",
                        s.have_of_theirs, s.theirs_reported
                    );
                } else {
                    println!("  you have theirs up to {} (complete as far as you know)", s.have_of_theirs);
                }
                match s.heard {
                    Some(t) => println!("  last heard from: {}", date(t)),
                    None => println!("  never heard from directly"),
                }
            }
            if r.pending_count() > 0 {
                println!("\n{} change(s) waiting for earlier ones to arrive.", r.pending_count());
            }
            match (r.last_backup(), r.changes_since_backup()) {
                (Some(b), Some(0)) => println!("\nBackup: {} to {}, up to date.", date(b.made), b.destination),
                (Some(b), Some(n)) => {
                    println!("\nBackup: {} to {}, {n} change{} behind. td backup", date(b.made), b.destination, plural(n))
                }
                _ => println!("\nNo backup has been made. td backup"),
            }
            let kept = r.kept().len();
            if kept > 0 {
                println!("Holding {kept} backup{} for safe keeping. td kept", plural(kept as u64));
            }
        }
    }
    Ok(())
}

fn plural(n: u64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn title(it: &Item) -> String {
    it.value("title").map(Value::display).unwrap_or_else(|| "(untitled)".into())
}

fn describe(r: &Replica, id: ItemId) -> String {
    match r.state().item(id) {
        Some(it) => format!("\"{}\"", title(it)),
        None => id.short(),
    }
}

/// "Bob / phone", or the short id for a device that has not been introduced.
fn name(r: &Replica, id: ReplicaId) -> String {
    match r.label(id) {
        Some((person, device)) => format!("{person} / {device}"),
        None => format!("unknown device {}", id.short()),
    }
}

/// Say what to do about a bundle that could not be opened.
fn explain(r: &Replica, e: ReceiveError) -> String {
    match e {
        ReceiveError::Superseded(from) => format!(
            "this bundle is older than one already opened from {}. Nothing to do: anything it carried has arrived, or will come again.",
            name(r, from)
        ),
        ReceiveError::NoKey(from) => format!(
            "this bundle from {} cannot be opened: it holds no key for this device. Either it was made before they knew about this device (ask them for a newer one), or this device has been removed from the space.",
            name(r, from)
        ),
        ReceiveError::UnknownSender(_) => format!(
            "{e}. Sync with the device that admitted it first."
        ),
        ReceiveError::Removed(from) => format!(
            "this bundle is from {}, which has been removed from the space. It was not opened.",
            name(r, from)
        ),
        other => other.to_string(),
    }
}

fn who(r: &Replica, stamp: Stamp) -> String {
    name(r, stamp.replica)
}

fn shown(value: Option<&Value>, reveal: bool) -> String {
    match value {
        None => "(removed)".into(),
        Some(v) if v.is_secret() && !reveal => "••••••••".into(),
        Some(v) => v.display(),
    }
}

fn print_history(r: &Replica, field: &Field, reveal: bool) {
    for w in field.history() {
        println!(
            "  {:<12}   {}  {}  {}",
            "",
            date(w.wall),
            who(r, w.stamp),
            shown(w.value.as_ref(), reveal)
        );
    }
}

fn looks_like_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// `name=value` or `name:kind=value`.
fn parse_field(arg: &str) -> Res<(String, Value)> {
    let (key, value) = arg
        .split_once('=')
        .ok_or_else(|| format!("\"{arg}\": expected name=value"))?;
    let (name, kind) = match key.split_once(':') {
        Some((n, k)) => (n, Some(k)),
        None => (key, None),
    };
    if name.is_empty() {
        return Err(format!("\"{arg}\": the field needs a name").into());
    }
    let v = value.to_string();
    let value = match kind {
        None if looks_like_date(&v) => Value::Date(v),
        None | Some("text") => Value::Text(v),
        Some("secret") => Value::Secret(v),
        Some("url") => Value::Url(v),
        Some("date") if looks_like_date(&v) => Value::Date(v),
        Some("date") => return Err(format!("\"{v}\": dates are written YYYY-MM-DD").into()),
        Some("int") => Value::Int(v.parse().map_err(|_| format!("\"{v}\" is not a whole number"))?),
        Some(k) => return Err(format!("unknown kind \"{k}\" (use text, secret, date, int or url)").into()),
    };
    Ok((name.to_string(), value))
}

/// Find an item by the start of its id or by its exact title.
fn find(r: &Replica, wanted: &str) -> Res<ItemId> {
    let lower = wanted.to_lowercase();
    let matches: Vec<ItemId> = r
        .state()
        .all_items()
        .filter(|(id, it)| {
            (wanted.len() >= 4 && id.to_string().starts_with(&lower))
                || title(it).to_lowercase() == lower
        })
        .map(|(id, _)| id)
        .collect();
    // Prefer live items when a title is shared with a deleted one.
    let live: Vec<ItemId> = matches
        .iter()
        .copied()
        .filter(|id| r.state().item(*id).is_some_and(|it| !it.is_deleted()))
        .collect();
    match (live.as_slice(), matches.as_slice()) {
        ([one], _) | ([], [one]) => Ok(*one),
        ([], []) => Err(format!("no item matches \"{wanted}\" (see `td ls`)").into()),
        _ => Err(format!("more than one item matches \"{wanted}\"; use the id from `td ls`").into()),
    }
}

/// Devices matching a person, a device, or "person/device".
fn resolve(r: &Replica, wanted: &str) -> Res<BTreeSet<ReplicaId>> {
    let w = wanted.to_lowercase().replace(' ', "");
    let found: BTreeSet<ReplicaId> = r
        .peers()
        .into_iter()
        .filter(|id| {
            r.label(*id).is_some_and(|(person, device)| {
                let p = person.to_lowercase();
                let d = device.to_lowercase();
                w == p || w == d || w == format!("{p}/{d}")
            })
        })
        .collect();
    if found.is_empty() {
        return Err(format!("no known person or device called \"{wanted}\" (see `td status`)").into());
    }
    Ok(found)
}

/// Unix milliseconds as `YYYY-MM-DD HH:MM` UTC.
fn date(ms: u64) -> String {
    let secs = ms / 1000;
    let (h, m) = ((secs / 3600) % 24, (secs / 60) % 60);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(mo <= 2);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02} UTC")
}
