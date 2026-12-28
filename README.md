# Top Drawer

**The household's top drawer, on your phones and computers.** Passwords,
yes, and also the insurance that renews in March, what the subscriptions
come to, where the stopcock is, and the code for the alarm: the things one
person in a house knows and everyone else has to ask for.

It is shared between the people you choose, and it needs no account, no
subscription and no server. Not ours, not anybody's.

![Top Drawer on a computer: the spaces, what is in Home, and a car insurance policy due in 12 days](docs/desktop.png)

> **Not ready for real secrets yet.** Top Drawer is being built in the
> open. Its encryption design has not had an independent review, there are
> no releases to install, and it has not yet been tried on a real phone.
> Please do not trust it with anything that matters until that changes.

## What makes it different

**There is nothing in the middle.** Most password managers keep your
vault on their servers and send it to your devices. Top Drawer keeps
everything on the devices themselves. When something changes, the app
makes a small encrypted file and you send it the way you already send
things: a message, an email, a shared folder, a memory stick. The other
device opens the file and is up to date.

- **It does not matter how the file travels.** Only the devices in the
  space can open it, so the chat app or the drive it passes through learns
  nothing.
- **Only what is new is sent.** One new login is under a kilobyte. Devices
  pass each other's changes on, so one file brings a whole household up to
  date, whoever opens it and in whatever order.
- **Two people changing things at once is fine.** Changes are merged, and
  an item keeps the history of each field.
- **No company to depend on.** Nothing to sign up for, nothing that can be
  switched off, priced up or broken into on our side, because there is no
  our side. The Android app does not even ask for permission to use the
  internet.

It is a little more effort than a service that syncs by itself. That is
the trade: a file to pass along now and then, in return for nobody else
holding your household's details.

## What goes in the drawer

<img src="docs/phone.png" alt="Top Drawer on a phone: the Home space with a renewal coming up, the subscriptions total, and the list of everything" width="300" align="right">

- **Logins**, with a password maker (random, or four or five words) and
  verification codes for two-step sign-in.
- **Policies and renewals**: insurance, the car's test, a passport. The
  app counts down the days and reminds you, and keeps the sign-in for the
  provider alongside.
- **Subscriptions**, with what each costs and what they come to a month.
- **Notes**: the wifi, the boiler, who to ring.

**Spaces** decide who sees what. *Mine* stays on your own devices. *Home*
is shared with the household. Make as many as you like, such as one for
looking after a parent's affairs with a brother or sister.

Also built:

- **Letting someone in** by showing a code for their device to read. Each
  person can have several devices, and a lost one can be removed.
- **Moving to a new phone or computer**: the old device hands everything
  over in one file and the new one takes its place.
- **Attached files**: a scan or a photo on any item, up to 10 MB, shared
  with the space like everything else. Scanning finds the page, straightens
  it and whitens the paper, inside the app.
- **Backup** to a file opened by five recovery words, with an emergency
  sheet to print.
- **Import** from other password apps (their CSV lists, 1Password's
  files, the Credential Exchange format) and **export** to take your
  things elsewhere.
- **Android and desktop** (Linux, with Mac and Windows builds on the way).
  A phone unlocks with its fingerprint, face or screen lock; a computer
  with a passphrase.

Not built yet: passkeys, and iPhone.

<br clear="right">

## Read more

- **[The user guide](GUIDE.md)**: how to use it, in plain words, including
  an honest section on what is protected and what is not.
- **[The design](SPEC.md)**: how syncing, pairing, encryption and backup
  work, and why each decision was made.
- **[Developing](DEVELOPING.md)**: how the code is laid out, and how to
  build, run and test it.

## Trying it

There is nothing to download yet. To build it from source, see
[DEVELOPING.md](DEVELOPING.md). Every push is tested and built for Linux,
Mac, Windows and Android by the workflow in `.github/workflows`.

## Support Top Drawer

Top Drawer is free, with no subscription and nothing to sell, and it is
made in spare time. If it is useful to your household, you can
[buy me a coffee](https://buymeacoffee.com/tinpotnick), or star the
repository and tell someone who keeps their passwords in a notebook.

## Licence

MIT; see `LICENSE`.

The recovery phrase words are the EFF long word list (`core/src/words.txt`),
by the Electronic Frontier Foundation, CC BY 3.0.

The typefaces shipped in `app/ui/fonts` are Figtree and JetBrains Mono, both
under the SIL Open Font License 1.1 (licence texts alongside them).
