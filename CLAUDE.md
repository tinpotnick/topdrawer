# Working on Top Drawer

- `SPEC.md` is the design and the record of decisions. Change it first when
  behaviour changes, and bump its draft number.
- `GUIDE.md` is the user guide, written for someone who is not technical.
  **Update it in the same piece of work as any change a user would see**, and
  always when a change affects what is or is not protected: anything kept or
  shown outside the encrypted store goes in its section "What is protected,
  and what is not". Describe only what is built; list what is not under
  "Not built yet".
- `README.md` is the front page: what Top Drawer is and why, for someone
  deciding whether to care. Keep it in step with what is built, and keep
  its warning until the design has been reviewed. `DEVELOPING.md` is for
  developers: how to build, run and test.
- Plain words throughout the app and the guide: space, person, device, file,
  code. No jargon, no exclamation marks.
- The Android app must never gain the internet permission.
- Two test suites, both to pass before a commit: `cargo test`, and
  `npm run test:screens` in `app/` for the screens. A change to a screen
  gets a screen test; a fault found in use gets the test that would have
  caught it.
