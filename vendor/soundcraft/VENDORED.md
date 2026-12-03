# Code borrowed from SoundCraft

Wren's VST3 hosting comes from SoundCraft. (Wren was called LightDAW before.)

- Source: <https://github.com/storytold/soundcraft>
- Commit: `728634732f0a88ae3a94cf9da967edaa300e062c` (version 0.20.1, which its
  authors call pre-alpha)
- Licence: MIT or Apache-2.0, at your option. `LICENSE-MIT`, `LICENSE-APACHE`
  and `NOTICE` here are unchanged copies. Keep them with the code. Most of
  `NOTICE` is about SoundCraft's own program. The ArtCraft name and logos are
  trademarks that the licence does not cover, and Wren does not use them.

| Folder | SoundCraft folder | What it is |
|---|---|---|
| `vst3-host` | `crates/vst3-host` | Loads VST3 plugins, runs them and shows their windows. |
| `dsp` | `crates/dsp` | The `Plugin` interface the host is built on. Wren uses only the interface; its built-in effects are its own. |

These folders are outside the Wren workspace, so `cargo test --workspace`
does not run their tests.

## Changes made here

Copy these again if the code is ever updated.

1. Both `Cargo.toml` files: settings inherited from SoundCraft's workspace are
   written out, `publish = false` is set, the `dsp` dependency is a relative path
   and the lint settings are removed.
2. `dsp`: its `tests` and `examples` folders were not copied.
3. `vst3-host/src/ffi/host.rs`: the name given to plugins is `Wren`. The
   test in `src/ffi.rs` expects it.
4. `vst3-host/src/ffi/window/windows.rs`:
   - the window class is `WrenVst3Editor`;
   - plugin windows open over the middle of the app and are kept on screen,
     also when the plugin changes its size. Before this, Archetype Nolly X
     opened with most of its window below a 1080-pixel screen. A test covers the
     placement sums.
5. `vst3-host/src/plugin.rs`: added `Vst3Plugin::is_active`.
6. For undo, settings can be given to a running instance:
   `PluginStateReader::restore_state` in `dsp`; in `vst3-host` the reader is now
   a struct (`StateHandle`) that implements it, `EditorLink::load_state` was
   added, and it shares `load_into` with `Instance::load_state`.
7. `vst3-host/src/plugin.rs`: the editor implements `state_changed`, true after
   the plugin calls `restartComponent`.
8. `dsp`: `Plugin::process_with_sidechain`, which by default ignores the key
   and calls `process`.
9. `vst3-host`, for sidechains: `Instance::configure` takes a `sidechain` flag
   and then also activates the first auxiliary audio input bus, which
   `Layout::aux_input` names. `Vst3Plugin` has `use_sidechain` (for the next
   `prepare`), `has_sidechain_input`, and `process_with_sidechain`, which feeds
   the key into that bus; it and `process` share `Vst3Plugin::run`.
10. `vst3-host/tests`: the test plugin has a "Fixture Key" class with a
    sidechain input, so the class counts in `tests/it/fixture_e2e.rs` and
    `tests/common/mod.rs` are 7.

## Running its tests

Copy `vst3-host` and `dsp` side by side into an empty folder elsewhere, then run
`cargo test` in the copy of `vst3-host`. All tests passed this way on Windows 11
with the changes above.

## What the host expects from the app

A change made in a plugin's window is only *reported* by `PluginEditor::idle`.
The app has to pass it to the processing instance with `Plugin::set_param`, or
the sound and the saved settings do not follow. `ld-vst` does this.

## Other libraries this brought in

`vst3` 0.3.0, `com-scrape-types` 0.1.1, `rustfft` 6.4.1, `num-integer` 0.1.47,
`primal-check` 0.3.4, `strength_reduce` 0.2.4 and `transpose` 0.2.3 are MIT or
Apache-2.0. `libloading` 0.9.1 is ISC. The `vst3` crate contains bindings for
Steinberg's VST3 SDK, which has been MIT-licensed since version 3.8. "VST" is a
Steinberg trademark: read Steinberg's usage guidelines before using the name or
logo to advertise a build.
