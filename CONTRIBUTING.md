# Contributing

Bug reports and pull requests are welcome.

## Reporting a bug

Open an issue with your Windows version, the Wren version, whether you use the installed or the
portable copy, your audio interface and driver if it is about sound, what you did, and what happened.
Remove file names, paths or anything else you would not want public.

## Changing the code

1. Build as described in the [README](README.md#build-from-source).
2. Make the change, with a test that fails without it.
3. Run `cargo test --workspace`. It must pass. No test needs a sound card.

Rules that decide a review:

- **Recordings must never be damaged or removed.** A change that weakens that is not accepted.
- The audio thread must not allocate or wait for a lock.
- `ld-core` has no audio or interface code.
- New third-party code needs a licence that fits GPL-3.0-only.

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) describes the layout and where new
features go, and [docs/DESIGN.md](docs/DESIGN.md) how the program looks. The
`ui-test` build feature saves a picture of the app's own window; its options are listed at the top of
`crates/ld-app/src/ui/screenshot.rs`.

By contributing you agree that your work is licensed under GPL-3.0-only.
