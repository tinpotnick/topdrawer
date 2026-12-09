# Transport spike

Throwaway Android app answering SPEC.md Q9: can Top Drawer get into the
*Open with* list for a `.topdrawer` file, and do the bytes arrive intact?

- `topdrawer-spike.apk` — debug build, arm64 + armv7.
- `test.topdrawer` — 4 KB dummy bundle (`TDR1` + random bytes).
- `app/` — the Tauri project.
  - `app/src-tauri/gen/android/app/src/main/java/dev/topdrawer/spike/SpikePlugin.kt`
    — reads incoming files, shares the test file out.
  - `app/src-tauri/gen/android/app/src/main/AndroidManifest.xml` — the intent
    filters. Deliberately `*/*` so we can see what type each transport reports;
    the real app should narrow this.
  - `app/src-tauri/src/lib.rs` — forwards two commands to the plugin.

## Install

Phone connected by USB with USB debugging on:

    ~/Android/Sdk/platform-tools/adb install -r topdrawer-spike.apk

Or copy the APK to the phone and open it (allow installing from that source).

## Rebuild

    cd app
    export ANDROID_HOME=$HOME/Android/Sdk
    export NDK_HOME=$ANDROID_HOME/ndk/26.1.10909125
    export JAVA_HOME=$(ls -d ~/.jdks/jdk-21*)   # system Java is runtime-only
    export PATH=$JAVA_HOME/bin:$PATH
    npm run tauri android build -- --debug --apk --target aarch64 --target armv7

## What to record, per transport

| Check | WhatsApp | Email | Signal |
|---|---|---|---|
| "TD Spike" offered when tapping the file in the chat | | | |
| Received card is green, hash matches the sender's | | | |
| Works with the app closed (card says "cold start") | | | |
| Works with the app already open | | | |
| Type (intent) / Type (provider) shown on the card | | | |
| *Share a test file…* reaches the transport as a document | | | |
| File name still ends `.topdrawer` on arrival | | | |

Uninstall afterwards: because of the `*/*` filter the spike offers itself for
every file type.
