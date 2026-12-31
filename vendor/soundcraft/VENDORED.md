# Code borrowed from SoundCraft

Wren's VST3 and CLAP hosting comes from SoundCraft. (Wren was called LightDAW before.)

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
| `clap-host` | `crates/clap-host` | Loads CLAP plugins, runs them and shows their windows. Copied on 2026-12-03 from the same commit. It needs the `clap-sys` crate. |
| `dsp` | `crates/dsp` | The `Plugin` interface the host is built on. Wren uses only the interface; its built-in effects are its own. |

These folders are outside the Wren workspace, so `cargo test --workspace`
does not run their tests.

## Changes made here

Copy these again if the code is ever updated.

1. Every `Cargo.toml` file: settings inherited from SoundCraft's workspace are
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
11. `clap-host`, for Wren's undo: `GuiLink::load_state` restores settings while
    the instance processes, and `ClapPlugin::state_reader` gives a struct
    (`StateHandle`) whose `restore_state` uses it, instead of a closure.
12. `clap-host`, for sidechains: `ClapPlugin` remembers the first input port
    that is not the main one (`in_key`), says so in `has_sidechain_input`, and
    implements `process_with_sidechain`, which feeds the key there (silence
    without one). It and `process` share `ClapPlugin::run`. `ClapPlugin::is_active`
    was added.
13. `clap-host`: `instantiate_plugin_from` makes an instance from one `.clap`
    file without scanning the CLAP folders, and leaves preparing it to Wren.
14. `clap-host/tests`: the test plugin has a "Fixture Key" plugin
    (`org.soundcraft.test.key`) with a second, sidechain, input port, so the
    plugin counts in `tests/it/fixture_e2e.rs` and `tests/common/mod.rs` are 6.
15. `vst3-host`: `Plugin::reset` also switches the plugin off and on again
    (`Instance::restart`). Before, it only let go of held notes, so pitch
    shifters and delay lines carried on where they were.
16. `clap-host/tests`: showing the test plugin's window while its gain is 1.75
    changes the gain and calls `mark_dirty`, as loading a preset does.
17. `clap-host/tests`: at a gain of 0.625 the test plugin sleeps 200 ms in each
    block, to stand for one that misses its deadline.
18. `clap-host/tests`: at a gain of 0.4375 the test plugin stalls its first
    block for 0.6 s and then carries on, and at 0.3125 it sleeps a minute in its
    first block, to stand for a plugin that is slow for a moment and one that
    freezes.
19. `clap-host/tests`: at a gain of 0.8125, set by a parameter event, the test
    plugin asks its host to restart it (`request_restart`), and "Fixture Key"
    implements `clap.tail`, reporting 144 000 samples.
20. `dsp`, for Wren's plugin host: `Plugin::restart_requested`,
    `can_switch_sidechain` and `switch_sidechain`, all with defaults that do nothing.
21. `clap-host`: `clap.tail` is read (`Instance::tail`, `ClapPlugin::tail_samples`), and `ClapPlugin::restart_requested` gives and clears what the
    plugin asked for with `request_restart`.
22. `vst3-host`: `Vst3Plugin::switch_sidechain` switches the sidechain bus in the
    running instance (`Instance::set_aux_input`: off, bus, on).
23. `dsp`, for Wren's automation: `Plugin::set_param_at` sets a parameter by its
    place in the list from a sample offset into the next block, and is not an
    edit. By default it calls `set_param`.
24. `vst3-host`: `Vst3Plugin::set_param_at` queues automation points apart from
    `set_param`'s changes and does not mark the controller out of step. A
    parameter queue holds up to 8 points in a block, in order of offset
    (`ParamChanges::add`), where it held one.
25. `clap-host`: `ClapPlugin::set_param_at` sends a parameter event at the offset.
26. `vst3-host/tests`: each point of the test plugin's "Fixture Gain" takes effect
    on its own sample instead of the last one for the whole block.

## Running its tests

Copy `vst3-host` (or `clap-host`) and `dsp` side by side into an empty folder
elsewhere, then run `cargo test` in the copy of `vst3-host` (or `clap-host`). All
tests of both passed this way on Windows 11 with the changes above.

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
