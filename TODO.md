# To do

Small jobs and open questions that are not yet anyone's current work.
Features a user is waiting for are listed in `GUIDE.md` under "Not built
yet"; design questions are in `SPEC.md` §12.

## Releases

- The release run warns that `track` is to be removed from the step that
  sends the build to Google Play: change it to `tracks` in
  `.github/workflows/release-android.yml`.
- The release run warns that Node.js 20 is no longer supported for
  actions: move `actions/checkout`, `actions/setup-node` and the artifact
  action to versions built for Node.js 24.
- Releases arrive on internal testing as drafts and are published by
  hand. Decide whether they should publish themselves.
- Google Play: privacy policy, store listing, data safety form and
  screenshots; then a closed test with 12 testers for 14 days.

## Encryption

- Reports in December 2026 say elliptic curves may be weaker than
  thought; nothing is published and no curve is named. Top Drawer uses
  Curve25519 (X25519 to hand keys to a device, Ed25519 to sign) and no
  RSA. Watch for what is published, and for advice from NIST and NCSC.
- Plan the move to sealing keys with X25519 and ML-KEM-768 together, and
  later to signing with ML-DSA as well as Ed25519. The format levels
  (SPEC §6.1) are the way in. The pairing codes get much larger with
  these keys, which needs working out first.
- Write down in SPEC §7 that a device's public keys never travel
  unencrypted, and keep it so: it is what limits the harm if the curve
  is broken.

## The app

- A setting for the size of the words.
- Giving a category to several things at once; renaming a category
  everywhere.
- Several scanned pages in one PDF.
- CSV files that are not UTF-8.
- Tidy the screen for checking the corners of a scan.
- Try on a slower phone, and build and install on the laptop.
