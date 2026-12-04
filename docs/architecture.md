# Architecture

## Crates

```
ld-app ──► ld-engine ──► ld-dsp
  │  │          ├──────► ld-media
  │  └─────────►└──────► ld-core
  └──► ld-vst ──► ld-engine, ld-dsp, ld-core, vendor/soundcraft
```

`ld-core` depends on no other crate here. It describes a song without knowing how
it is played or drawn. `ld-engine` knows nothing about VST3 or CLAP: it asks an
`EffectProvider` for any effect that is not built in.

## Threads

```
UI thread                                   Audio thread
─────────                                   ────────────
Session (Project, undo, selection)
   │ edit
   ▼
Controller::update ── compiles ──► Graph ──ring──► Processor::process
                                                       │
        old graphs and monitor feeds ◄──── ring ───────┘   (freed on the UI side)
        playhead, meters, CPU load  ◄──── atomics ─────┘
```

**Loader threads** decode and resample files, several at once, and hand the results
over in the order they were asked for. A **disk thread** reads long files ahead of
the playhead. An **export thread** runs the same
`Processor` offline. While recording, a **writer thread** moves input from a ring
buffer to disk.

### Rules for the audio thread

Code reachable from `Processor::process` must not allocate, free, lock or do I/O.

- Everything is allocated while the graph is compiled, on the UI thread.
- A running effect keeps its state across edits: the new graph takes the instance
  from the old one, matched by its `FxKey`: the slot's `FxId` plus the built-in
  effect or plugin instance in it. Changing a knob does not cut off a reverb tail.
- Anything the audio thread replaces goes back through a ring and is dropped on
  the UI thread. If that ring is full, the command waits.

`ld-engine/tests/realtime.rs` counts allocations and frees inside `process`. It
cannot detect locks or I/O, so check those in review.

## Things that must stay true

- **Times in the model are seconds.** The engine converts to samples when it
  compiles. `source_delta` is computed from `offset - start`, so the two halves of
  a split read exactly the same samples.
- **Playback and export share one processing path.** Do not add mixing code to
  only one of them.
- **IDs are never reused**, including after undo.
- **Effect and parameter keys are saved in project files.** Never rename one.
- **Unknown effects survive.** A build that lacks an effect passes audio through
  it and keeps its settings when saving.
- **Writing a user-named file** goes through `persist::uses_file` first, so source
  audio cannot be overwritten. It compares files on disk, not path text, because
  Windows ignores letter case.
- **The microphone is open only while a track is armed**, and opening a project
  never arms one.
- **Routing never loops.** `Project::can_route` refuses an output, send or
  sidechain that would close one, and loading a file puts routing back one
  connection at a time through the same checks.

## Long files

`ld_media::open` holds a file in memory up to a limit (five minutes, set in
`ld-engine/src/library.rs`). Beyond it, the audio is converted a piece at a time
into a working copy: raw float frames at the engine's rate, in a temporary file
that Windows deletes when it is closed. The samples are the same either way.
Peaks of a working copy are coarser, and closer views read the file.

Playing it is `ld-engine/src/stream.rs`:

- The **disk thread** gets the places where long files are heard each time the
  graph is compiled, and reads the chunks needed soon into a fixed set of
  buffers: a few seconds from the playhead, across the loop's jump, and a second
  at the edit cursor while stopped (`Controller::set_cursor`).
- The **audio thread** only copies out of those buffers. A version number on
  each one, odd while it is being rewritten, tells it when to throw a copy away.
  What is not there plays as silence and counts in `Shared::disk_misses`.
- **Starting and seeking** hold the transport until the audio at the playhead has
  been read, for two seconds at most. Capture begins when the transport does, so
  a take stays lined up.
- **Offline rendering** has no disk thread. The processor reads the working copy
  itself, and the export fails if it cannot.

## Routing

A track's `output` names the track it plays into (`None`: the master), its
`sends` play copies into other tracks, and an `FxSlot::sidechain` names the track
whose sound drives that effect. A track that receives anything is a bus; there
is no separate kind of track. `Project::feeds` lists all three kinds of
connection and is what loop checks and the engine's order are built on.

- **Order.** `graph::compile` sorts the tracks so that each runs after every
  track it hears. Routing to a track that runs earlier could only come from a
  loop, and is dropped.
- **Buffers.** Each receiving track, and each effect with a key, gets a block
  buffer (`Graph::buses`) made at compile time. The audio thread clears them at
  the start of a block; tracks add into them as they run.
- **Taps.** A track runs: own clips and input, then its bus, then its effects
  (a keyed effect reads its key bus through `Effect::process_keyed`). Keys and
  pre-fader sends are taken there, then the fader and pan, then post-fader sends
  and the output.
- **Mute and solo.** `Project::audible_tracks`: while anything is soloed, the
  tracks feeding a soloed track and those it feeds stay audible. An inaudible
  track's fader and sends are at zero; its keys still sound. An export keeps the
  effects of an inaudible track that drives a key.
- **Plugin delay.** Each connection has its own delay line. Everything that
  reaches a track's bus, or the master, is held back to meet the latest arrival,
  and a track's own clips wait for its bus. A key is held back to meet the audio
  at its effect; a key that arrives later cannot be helped. Monitored tracks are
  never held back.
- **Tails.** `Graph::tail_seconds` adds tails along each way to the master and
  takes the longest.
- **File format.** Routing needs format 3, so that an earlier build refuses the
  file rather than mixing every track into the master and dropping the routing
  when it saves.

## The practice click

The Practice screen's metronome (`ld-engine/src/practice.rs`) is separate from
the song's click. It runs whether or not the song plays, keeps its own beat
counter, and is mixed in after the master bus, so it is never exported. Its
tempo changes only on a beat: the Speed Trainer steps on the downbeat after N
bars, or on the first beat after N seconds, then holds at the target. The UI
sends `Command::Practice` with the settings and reads beats, bar, tempo and
"target reached" from `Shared::practice()` to animate the beat dots on time.
Guitar monitoring needs nothing extra: armed, monitored tracks already play
their input through their effects while the transport is stopped.

## Audio devices

`ld-engine/src/device.rs` uses `cpal` for Windows audio in shared mode and for
ASIO. `cpal` has no exclusive mode, so `ld-engine/src/exclusive.rs` talks to
WASAPI itself through the `windows` crate.

- A Windows input is a device of its own, added while output runs.
- One ASIO driver serves both directions and calls the stream callbacks in the
  order the streams were made. So to open the input, output is closed, then input
  and output are made in that order: a buffer of input reaches the mix in the
  same cycle instead of the next one. The `Processor` is held outside the output
  callback so that it survives this. Closing the input reopens the driver for
  output alone.
- One clock drives both, so the monitor feed keeps at most one device buffer
  waiting (`MonitorFeed::same_clock`). Anything more would be delay that the
  reported latency does not include.
- No other ASIO driver is ever opened in place of the chosen one, and there is no
  fall back to Windows audio: sound must not appear somewhere unexpected.
- A driver's control panel comes from the SDK's `ASIOControlPanel`, which
  `asio-sys` links but does not bind, so `device.rs` declares it. It acts on the
  one loaded driver, hence only the running one. `asio-sys` also leaves unset the
  window handle that ASIO passes to a driver at start, which a driver may want as
  its panel's parent.
- A driver's request to be restarted arrives from `cpal` as an invalidated
  stream. The editor then reopens the device, a limited number of times in a
  short while so that a driver that keeps asking cannot loop.
- **Exclusive mode.** Each stream has its own thread that joins COM, raises
  itself with MMCSS ("Pro Audio") and runs WASAPI's event-driven exclusive
  mode. Opening tries the asked rates, then the device's mix format rate, then
  48 and 44.1 kHz, with 32-bit float, 32-bit, 24-in-32, 24 and 16-bit integer
  samples, and keeps the first the device accepts. The buffer is the chosen size
  or the device's default period, never below its minimum; a size the device
  will not take is aligned as it asks or replaced by the default, and the
  dialog says so. The engine is made only after this, at the rate agreed, so the
  thread hands the result back before the render or capture callback is given
  to it. Converting to and from the device's sample format happens on that
  thread. An input asks for the output's rate first; if it gets another, it
  records but is not monitored, as in shared mode. A device error stops the
  stream and is shown, with no reopening and no fall back to shared mode.
- ASIO is behind the `asio` feature because building it needs Steinberg's SDK,
  and `asio-sys` downloads that by itself if `CPAL_ASIO_DIR` is unset.

## Undo

`History` stores whole-project snapshots. Audio is not part of the project, so
snapshots are small. The UI calls `Session::checkpoint` whenever the pointer is up
and no text field has focus, which turns a whole drag into one step. Call
`Session::begin("name")` before a change to label it.

Plugin settings are in the snapshots too, but a step turns them back only for the
plugins it lists as changed by the user (`History::changes_settings`). All other
settings stay as they are, so undoing an edit never moves a knob by surprise.
After a step, `PluginHost::restore` gives the running instance its settings
without loading it again.

## Plugins

A slot whose `kind` contains a colon, such as `vst3:<class id>` or
`clap:<plugin id>`, is a plugin. `ld-vst` implements `EffectProvider` for the
engine; the code that talks to VST3 and CLAP itself is borrowed from SoundCraft
([details](../vendor/soundcraft/VENDORED.md)). Both host crates hand out a
plugin as the same `soundcraft_dsp::Plugin`, so `PluginHost` treats the formats
alike. They differ only where an instance is made (`PluginHost::load`) and in
scanning, which picks the host crate by the file's extension.

- **Threads.** Plugins are created, shown, asked for their settings and
  destroyed on the main thread. Only processing happens elsewhere. An effect the
  engine or an export drops sends its instance back to the main thread through a
  channel.
- **Changes from a plugin's window** are reported on the main thread. The host
  must carry them to the processing side itself: they go through a ring to
  `PluginEffect`, which hands them to the plugin before its next block. A
  bypassed plugin gets a short silent block, so that they still reach it. Without
  this a plugin whose two halves are separate ignores its own knobs.
- **Settings** are opaque bytes in `FxSlot::state`. They are read half a second
  after the last change, when the window closes, and before anything that saves,
  exports, removes or reloads. Merely loading a plugin must not change the
  project.
- **A change is the user's** only if the plugin announced it: an edit from its
  window, or `restartComponent`. Merely having the window open is not enough,
  since a state can differ for reasons such as the page being shown.
- **One turn, one step.** With the window open, settings are not read while a
  mouse button is down.
- **Settling.** After a plugin is given settings, at load or by undo, what it
  reports for half a second is taken as how it words them, not as a change. The
  "before" of the next step is that wording, not the project's.
- **A new plugin is given its own first state.** Archetype Nolly X otherwise
  takes restored settings and then drops them for its defaults, because the
  first state it hands out names no preset.
- **Slot ids restart in every project**, so replacing the project drops all
  instances (`PluginHost::forget_all`).
- **Export** makes new instances in offline mode on the main thread
  (`render::prepare`), then renders on a worker. It refuses to run if an active
  plugin is missing or its settings cannot be restored.
- **Delay compensation.** Along every way to the master, sound is delayed to
  match the slowest (see Routing), and the export trims the delay from the
  start. Tracks being monitored are not delayed.
- **Sidechain.** A VST3 plugin's first auxiliary input bus is its sidechain. The
  host activates it only for a slot that has a key, and VST3 allows that only
  while the plugin is inactive, so turning a key on or off makes a new instance
  that carries on with the settings of the old one. A plugin without such a bus
  is left as it is and ignores the key. A CLAP plugin's first input port that is
  not its main one is its sidechain. CLAP ports are always connected, so the
  same instance carries on, and is given silence there while it has no key.
- **CLAP limits.** The borrowed CLAP host notes a plugin's request to be
  restarted but does not act on it, so a new delay a plugin reports that way is
  taken in only when it is loaded again. It does not ask for `clap.tail`, so an
  export gives a CLAP plugin the two-second minimum tail.
- **Scanning** loads each plugin file, VST3 or CLAP, in a copy of the program
  (`--scan-vst3`, a name kept from before CLAP), so a crash or hang costs only
  that copy. The list is kept in `vst3-plugins.json`, also a name from before. Instances in use are
  not isolated like this.

A real plugin may need Windows messages handled before its settings show a
change (the one tried did not without them, in a helper program). Keep that in
mind when testing outside the editor.

## Where new features go

### A new effect

Implement `ld_dsp::Effect` and add one `EffectSpec` to `EFFECTS`. Saving, the
engine, the menus and the sliders all work from that table.

### A new audio file format

Add it in `ld-media/src/decode.rs` and to `IMPORT_EXTENSIONS`. Nothing outside
that crate depends on the format.

### MIDI

`ClipSource` is where item types are declared. Add a `Midi` variant. The compiler
then stops at the places that assume audio: `ClipSource::media` in `ld-core` and
clip compilation in `ld-engine/src/graph.rs`. You will also need:

- a `FORMAT_VERSION` bump, so older builds report a clear message;
- a note-event path through the graph, with sample-accurate timing;
- an instrument at the start of a track's chain, which means `Effect` (or a
  sibling trait) must accept events. For VST3 instruments the borrowed host
  already has note input, and `ld-vst` has to stop leaving instruments out;
- a piano roll in the UI.

Tracks have no audio or MIDI type, so one track can hold both.

### Another plugin format

CLAP was added this way: a host crate that gives plugins as
`soundcraft_dsp::Plugin`, a branch in `PluginHost::load`, and scanning by file
extension in `ld-vst/src/scan.rs`. The model, engine, export, undo and delay
compensation needed no change.

### Running plugins in a separate process

This is what would stop a crashing plugin from taking the editor down. Audio
would cross processes through shared memory within one callback, and each
plugin window would have to belong to the other process.

### Folder tracks

Buses exist (see Routing). Folder tracks would only show the tracks that play
into a bus inside it, in the track list.

### Automation

Add envelopes to the model, compile them to sample positions, and evaluate them in
blocks. Faders are already smoothed; each effect needs checking for how it handles
fast parameter changes.

### Long exports

`PreparedRender::run` collects the whole mix before it is trimmed, converted and
written. Writing it in pieces would need the tail to be found, and the rate
converted, as it goes (`StreamResampler` in `ld-media` does the latter).

## Testing the editor

`ld-app/src/ui/gesture_tests.rs` runs the real `App::frame` with no window or
sound card and sends it input events. The test plays the part of the sound card by
calling `Processor::process`. Add a test there for each new gesture.
