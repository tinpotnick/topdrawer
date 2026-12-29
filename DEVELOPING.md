# Developing Top Drawer

How to build, run and test. What the app is for is in [README.md](README.md);
the design and its reasons are in [SPEC.md](SPEC.md).

## Layout

- `core/` — the protocol library (`topdrawer-core`).
- `cli/` — `td`, the command-line reference implementation.
- `shell/` — what the app does short of drawing it (`topdrawer-shell`): the
  locked store, several spaces, items as the interface sees them, pairing
  and the files that pass between devices.
- `app/` — the app: a Tauri wrapper (`app/src-tauri`) round a plain HTML,
  CSS and JavaScript interface (`app/ui`). Android and desktop.
- `spike/` — throwaway Android app that tested *Open with* and sharing.

## State of the protocol

Slices 1 to 4 of the build plan, which is the whole protocol: ops, merge
rules, levels and acknowledgements; signed ops; signed, encrypted bundles
with a forward-moving key chain; pairing with a sealed welcome file; people
with several devices; removing a device; rotating keys; folding away
acknowledged changes; backup files opened by a five-word recovery phrase;
backups held by the other members; an encrypted local store.

**Not ready for real secrets.** The cryptographic design has had no
independent review (see SPEC.md §7.7 and §10).

The app keeps spaces and items behind the device's own lock, lets another
person or device into a space, makes and opens sync files (by hand or under
*Open with*), reminds about renewals, backs up and restores, gives one-time
codes, reads QR codes, and brings items in from and out to other password
apps. It cannot
yet read a code with the camera (codes are pasted), and has not been tried
on a real phone.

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

## The app

Step 1: set-up, lock and unlock, several spaces, adding and editing items
of four starter types, secrets hidden until asked for, a field's history,
what is coming up for renewal, moving an item between spaces.

Step 2: joining a space and letting a device in (codes shown as QR codes),
the welcome file, people and devices, removing a device, sending changes
and opening a file from another device.

Desktop (unlocks with a passphrase):

    cd app && npm install
    npm run tauri dev

Android (unlocks with fingerprint, face or the screen lock):

    cd app
    export ANDROID_HOME=$HOME/Android/Sdk
    export NDK_HOME=$ANDROID_HOME/ndk/26.1.10909125
    export JAVA_HOME=$(ls -d ~/.jdks/jdk-21*) PATH=$JAVA_HOME/bin:$PATH
    npm run tauri android build -- --debug --apk --target aarch64
    $ANDROID_HOME/platform-tools/adb install -r \
        src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk

The Android app asks for no network permission. A debug build can be
screenshotted; a release build cannot.

To try the release build as it would be installed, without admin rights
(Linux): build the package and unpack it into your own account. The app
then appears among your applications, and opening a `.topdrawer` file
starts it.

    cd app && npm run tauri build -- --bundles rpm
    ../scripts/install-linux-user.sh
    ../scripts/install-linux-user.sh --remove    # to take it off again

A release build keeps its data in `~/.local/share/uk.co.tinpot.topdrawer`,
ignores `TOPDRAWER_DIR` and `TOPDRAWER_OUT`, saves to the real Downloads
folder and runs as a single copy. The deb and rpm packages carry
`app/src-tauri/linux/topdrawer.xml`, which tells the desktop what a
`.topdrawer` file is; without it the launcher's claim to open them does
nothing.

To try pairing with two copies on one desktop, build once and run it
twice with separate data (development builds only):

    cd app && npm run tauri build -- --debug --no-bundle
    TOPDRAWER_DIR=/tmp/td-bob TOPDRAWER_OUT=/tmp/td-files src-tauri/target/debug/topdrawer-app &
    TOPDRAWER_DIR=/tmp/td-bobbette TOPDRAWER_OUT=/tmp/td-files src-tauri/target/debug/topdrawer-app &

Use "Copy the code instead" under each QR code and paste it in the other
window; files to pass across are saved in `/tmp/td-files`.

To work on the interface in a browser, against the real logic but with no
app build (development only: it serves decrypted data on the loopback
address):

    cargo run -p topdrawer-shell --example bridge -- /tmp/td-dev app/ui
    # then open http://127.0.0.1:7878/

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
- `shell/tests/shell.rs` — the app's logic driven as the interface drives
  it: set-up and locking, what reaches disk, items, secrets, spaces,
  pairing two devices, passing changes, removing a device.

### The screens

    cd app
    npm install                      # once
    npx playwright install chromium  # once: the browser the tests drive
    npm run test:screens

`app/tests/screens/` drives the interface (`app/ui`) in a headless browser.
Each test starts its own devices: each is the development bridge
(`shell/examples/bridge.rs`) with a store in a scratch folder, so the
screens talk to the real shell and core. The bridge is rebuilt before every
run. Any error the interface throws or logs fails the test.

- `layout.spec.js` — the columns of a wide window, panels in place of
  pop-ups, the phone's single column, the keyboard.
- `items.spec.js` — making a password, verification codes, subscription
  costs and their total.
- `coming.spec.js` — what is coming up, across spaces.
- `backup.spec.js` — recovery words, a backup file, bringing it back on a
  second device.
- `exchange.spec.js` — import and export.
- `files.spec.js` — two paired devices passing files: which files are
  offered, when Send is asked for, when a reply is asked for.

What these do not reach is the layer under `app/src-tauri` (and the Android
plugins): saving files, the clipboard, the Downloads folder, notifications,
the device's own lock. `helpers.js` stands in for it with `fakeDesktop`.
Those parts are checked by hand in the desktop app and on an emulator.

When a fault is found in use, add the test that would have caught it:
to `shell/tests/shell.rs` if it is in the logic, here if it is in the
screens.

### On the build server

`.github/workflows/ci.yml` runs on every push to `main` and every pull
request: both test suites, then the app built for Linux (deb, rpm,
AppImage), Mac (dmg), Windows (msi, exe) and Android (a debug APK). The
builds are unsigned and kept with the run for two weeks; nothing is
published. The Android job fails if the APK asks for the internet
permission.

Not yet done there: signing for any platform, release builds for Android,
and iOS. The Mac and Windows builds have never been run on a real machine.

## Trying a build on a phone

A debug build is its own app, **Test Top Drawer**
(`uk.co.tinpot.topdrawer.debug`), with its own empty store. Its icon is
the same drawing on red, and its name starts with Test, so that the two
are told apart on the phone even where the name is cut short. It installs
beside the one from Google Play and cannot replace it: Android only lets
an app be replaced by one signed with the same key, and Play signs with a
key of its own. Never uninstall the real app to make room for a build;
that erases what is in it.

    cd app && npm run tauri android build -- --debug --apk --target aarch64
    adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk

The identifier is set in `app/src-tauri/gen/android/app/debug-id.gradle`,
a file of its own because the Tauri tool rewrites `build.gradle.kts`. The
name and icon are in `app/src-tauri/gen/android/app/src/debug/res`.

## Releasing the Android app

The app's identifier is `uk.co.tinpot.topdrawer`. Google Play takes a
signed release bundle (`.aab`), and wants a higher version each time.

**The upload key.** Made once, on your own computer, and kept somewhere
safe outside the repository. Google holds the key that users' phones
check (Play App Signing); this one only proves an upload is yours, and
Google can replace it if it is lost.

    keytool -genkeypair -v -keystore ~/topdrawer-upload.jks \
      -alias upload -keyalg RSA -keysize 4096 -validity 10000

**Building a release here.** Put the key's details in
`app/src-tauri/gen/android/keystore.properties`, which git ignores:

    storeFile=/home/you/topdrawer-upload.jks
    storePassword=...
    keyAlias=upload
    keyPassword=...

    cd app && npm run tauri android build -- --aab --apk --target aarch64 --target armv7

The bundle is in
`app/src-tauri/gen/android/app/build/outputs/bundle/universalRelease/`.
Without the properties file the build is made unsigned.

**The first upload is by hand**, in the Play Console: Google's upload
service refuses an app it has never seen. Every one after it can go from
the build server.

**From the build server** (`.github/workflows/release-android.yml`). Set
the version in `app/src-tauri/tauri.conf.json`, `app/package.json` and
`app/src-tauri/Cargo.toml`, commit, then push a tag of the same number:

    git tag v0.1.1 && git push origin v0.1.1

It runs the tests, builds, checks that the app has no internet
permission, is signed and is laid out for 16 KB pages, and sends the
bundle to the internal testing track as a draft. Running it by hand from
the Actions page lets the track and status be chosen. It needs these
repository secrets:

- `ANDROID_KEYSTORE`: the key file as base64 (`base64 -w0 ~/topdrawer-upload.jks`)
- `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`
- `PLAY_SERVICE_ACCOUNT_JSON`: the key of a Google Cloud service account
  that has been invited in the Play Console (Users and permissions) with
  permission to release to testing tracks.

Android's version code comes from the version: 0.1.1 is 1001, 1.2.3 is
1002003.

## Adding something an older app cannot read

What passes between devices has a level (`LEVEL` in `core/src/replica.rs`,
SPEC.md §6.1). A new kind of op, or a new part of the data that an older
app would lose or choke on, means: raise `LEVEL` by one, give the new op
that level in `OpBody::level` (and `State::level` if it lives in the
data), and warn in the interface before someone uses it in a space where a
device is not known to speak it (`older` in the overview). A release that
adds nothing of the kind leaves the level alone.

## Shortcuts

With [just](https://just.systems) installed:

- `just test` runs both test suites.
- `just stats` shows how the project is being found on GitHub: release
  downloads, views and clones for the last 14 days, referrers and stars.
  It needs the GitHub CLI (`gh`), logged in as someone who can push here.

## User guide

`GUIDE.md` is the guide for people using the app. It is kept in step with the
app: any change a user would see, or to what is and is not encrypted, goes in
it as part of the same work.

## Design mock-ups

Open `design/looks.html` in a browser. It shows three candidate looks side by
side with made-up data (SPEC.md §13.5). Nothing in it is app code. It is one
self-contained file built from the others by `python3 design/build.py`, so it
also opens in a sandboxed (Flatpak) browser.
