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
- **An export is written as it is mixed.** `PreparedRender::run_to` hands the mix on
  in pieces to an `ld_media::ExportWriter`, which converts the rate, encodes and
  writes `path.tmp`, and renames it over `path` only in `finish`. Only the tail
  (at most half a minute) is held, to find where it falls silent. `run` holds the
  whole mix and is for tests and the three-hour check; both give the same samples.
  WAV is limited to 4 GB (`ExportFormat::check_length`); FLAC and MP3 have no limit.
- **Nothing that is a user's own is ever moved, overwritten or removed to make a new
  project.** Unpacking (`ld_core::pack`), giving an old project its folders and copying
  found files in only create new files (`create_new`) in a folder that did not exist,
  and take back what they made if they fail. A pack's names are never paths: files get
  names Wren makes. A pack is not compressed and its claims are checked against its own
  length first, so it cannot write more than it is.
- **A project's folder holds nothing of Wren's while it is open**, apart from a take being
  recorded: the open-project mark is a named object that Windows keeps (`on_disk::OpenMark`), so
  Windows can rename the folder. Saving where the folder has gone is refused, not remade.
- **`Media::fingerprint`** is a hint to find a renamed file (`ld_core::fingerprint`), written
  when the project is saved and not part of an undo step. A file found by it is the one
  with the same length and bytes in sixteen places.
- **IDs are never reused**, including after undo.
- **Effect and parameter keys are saved in project files.** Never rename one.
- **Unknown effects survive.** A build that lacks an effect passes audio through
  it and keeps its settings when saving.
- **Writing a user-named file** goes through `persist::uses_file` first, so source
  audio cannot be overwritten. It compares files on disk, not path text, because
  Windows ignores letter case.
- **The microphone is open only while a track is armed** or the Input levels
  window is, which the user opens and which only measures. Opening a project
  never arms a track.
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
  and the output. `FxSlot::key` (`ld-core/src/keys.rs`, `KeyOptions`) can take a
  key before the track's effects or after its fader instead; the default, after
  its effects, is the point every key had before and is left out of the file.
- **Send pan.** `Send::pan` (-1 to 1, left out of the file at 0) pans the copy
  with the same law as the track's pan knob, after the send's level.
- **Resting.** A strip of built-in effects stops running them (`Strip::rest`)
  once nothing has come in for longer than their tails plus half a second, no
  key or sustain pedal holds a note, and what comes out is silent (below about
  -100 dB). Sound or any MIDI message wakes it on the same sample. Built-in
  effects make nothing from silence, so nothing heard changes; plugins and
  keyed effects always run, and an offline render never rests, so exports stay
  exact.
- **Mute and solo.** `Project::audible_tracks`: while anything is soloed, the
  tracks feeding a soloed track and those it feeds stay audible. An inaudible
  track's fader and sends are at zero; its keys still sound. An export keeps the
  effects of an inaudible track that drives a key.
- **Plugin delay.** Each connection has its own delay line. Everything that
  reaches a track's bus, or the master, is held back to meet the latest arrival,
  and a track's own clips wait for its bus. A key is held back to meet the audio
  at its effect. A key that arrives later is lined up only when
  `KeyOptions::lined_up` is set, which a key chosen now gets and one from an
  older file does not: then the keyed track's sound is held back at its start
  (`graph.rs`, the arrivals) so that it meets the key at that effect, and what
  it feeds waits for it as usual. Monitored tracks are
  never held back.
- **Tails.** `Graph::tail_seconds` adds tails along each way to the master and
  takes the longest.
- **File format.** Routing needs format 3, so that an earlier build refuses the
  file rather than mixing every track into the master and dropping the routing
  when it saves.

## A project's audio

`ld-core/src/home.rs` says what goes where in a project's folder, and makes a new
one; `ld-core/src/files.rs` copies audio into it.

```
Night drive\
    Imported audio\    copies of audio brought in
    Recordings\        what was recorded
    Saves\             Night drive.wren and other versions of it
```

- `ProjectFolder::of` works the layout out from where the project file is. In a
  `Saves` folder with one of the other two beside it, it is the one above.
  Anywhere else, as for every project from before 0.7, imports and recordings
  share one `audio` folder beside the file. Projects are never changed from one
  to the other in place.
- A file counts as kept with a project only if it is in one of its audio folders,
  so that a project saved straight into a broad folder does not count everything
  beside it. `bring_in` copies a file there, uses an identical one again and
  never replaces another. Nothing moves or deletes audio.
- The project file names kept audio relative to itself (`..\Imported
  audio\x.wav`), so the whole folder can be moved or renamed, and versions before
  0.7 can open it.
- **New project** and the first save share one window (`ui/new_project.rs`).
  `home::create` makes the folders and refuses a name that is in use; if the
  project cannot then be saved, `remove_if_empty` takes back only empty folders
  and the open project stays as it was.

- **Import.** A loader thread reads the file, then copies it, and the clip names
  the copy. A file that loads after a project has got its folder is sent round
  again to be copied.
- **Saving** into a folder the project was not in, or **Collect files**, copies
  on a thread behind a progress window and saves when done (`ui/files.rs`).
  `Session::move_media` then points the project and every undo snapshot at the
  copies: it is not an edit, and undo must not go back to the originals.
- **Relinking** a lost file is an ordinary undo step (`Session::relink`). A
  folder search takes only a file whose header matches the length, rate and
  channels the project remembers; a file the user picks is taken as it is, with
  a warning if it differs.

## Takes and comping

`ld-core/src/takes.rs`. Each track keeps its takes in `Track::takes`, one
`TakeLane` of clips per take. Take clips are never played: `Track::clips` is the
comp, and the engine, export and the item gestures only ever see that.

- **Recording.** `loop_passes` cuts a recording made round a loop into one pass
  per time round (the file itself stays whole). `Project::record_takes` makes an
  ordinary clip of a single pass over empty time; otherwise each pass goes into
  the first lane free at that time, and audio already on the track that no take
  holds yet is copied into a lane first. Then the pass to play is comped in.
- **Count-in.** `LiveOptions::count_in_bars` goes into the graph. A `Record`, or
  a `Play` that asks for it, from standing still starts a `CountIn` in the
  processor: the transport and the disk wait stay as they are, `add_click` sounds
  the beats, as late as plugins make the song, and `process` splits its blocks so that the count-in ends on its last
  sample. The next block rolls from the position asked for, and begins capture
  if it is a recording. Stop clears it, and `Shared::count_in_beat` tells the UI which
  beat is heard.
- **Punch-in.** Capture runs straight through, from two bars before the mark to
  a second after it, and the take is cut afterwards: `punch_pass` keeps the part
  inside the mark, and `record_takes` comps it over what was there. While it
  runs, `Command::Punch` makes the processor silence the clips of armed audio
  tracks inside the mark (faded over the comp's crossfade, so what is heard is
  what the comp will play) and switches the loop off. The processor forgets the
  mark when the transport halts. `App::follow_punch` stops the recording.
- **Comping.** `Project::comp` copies the stretch of a take into the comp, cuts
  what was there, and overlaps the neighbours by `COMP_CROSSFADE` (10 ms) with
  matching fades, kept inside the take's audio.
- **What plays.** `Track::heard_parts` finds the stretches of a lane that the
  comp plays: comp clips with the same source at the same alignment.
- **Engine.** Looping now carries on while recording, so a loop recording is one
  continuous file. `RecordingResult::played_from` says whether the loop was
  reached.
- **Recorded together.** `Project::take_groups` lists tracks whose takes were
  recorded in one pass (`group_recorded_with`, from the recording's media).
  `comp_together` and `use_take_together` comp the same stretch, at the same
  lane number, on each of them, so the parts stay in step; a track can
  `leave_take_group`.
- **Turning items into takes.** `make_takes` (`ld-core/src/take_edit.rs`) moves
  the chosen items each into a lane of its own and comps the first of them in,
  so what was heard first is what plays. A take keeps its item's speed, pitch
  and offset, and comping copies them into the comp.
- **Editing a take.** `move_take`, `trim_take`, `split_take` and `delete_take`
  change only the lane; the comp stays until it is comped again.
  `ui/take_lanes.rs` gives a lane Alt+drag, edge trims and its menu.
- **Crossfades.** `ld-core/src/crossfade.rs`. An item dropped wholly inside
  another cuts that one in two around it, fading out where the inner one starts
  and back in where it ends. `crossfade_existing` fades overlaps already in the
  project, for the items chosen. Nothing here runs when a project is opened.
- **File format.** Takes need format 4, so an earlier build refuses the file
  rather than dropping the takes when it saves. Take groups, keys taken
  elsewhere or lined up, and panned sends need format 7.

## Drawing a recording as it is made

The recorder's writing thread adds each block to `ld_media::LivePeaks`, a waveform that
grows, after it has written the block to the file, so drawing never holds up
recording. `AudioIo::live_takes` hands them to `ui/live_takes.rs`, which draws them where
the take will lie: inside a punch mark, or round a loop with the newest time round on
top. The drawing stays after Stop until the finished take is on the track.

## Recording an idea

`App::record_idea` (`ui/mod.rs`) is one press for what takes several. It calls
`Audio::retry_input` so that a failing input is reported again, then
`Session::prepare_idea`, then `start_recording_named`, the body of
`start_recording`, which names the file; `start_recording` itself is the same
with no name.

- `Session::prepare_idea` picks the track: one armed audio track as it is, else
  the track named `IDEA_TRACK` ("Idea"), else a blank default one ("Track 3",
  nothing on it) renamed, else a new one. A track it makes or renames is given
  `Settings::idea_setup` by `Project::set_recording_setup`, which copies the
  effects with new ids and drops instruments and sidechains. This is one undo
  step ("Record idea"). Arming and monitoring are live state and not undo steps,
  and `Session::open` still disarms every track.
- After a recording starts, `App::remember_setup` stores the first recorded
  track's input and effects (plugin settings read with `capture_plugins`) in
  `Settings::idea_setup`, which is saved only when it changed.
- The cursor moves to the end of the Idea track's clips first, so that an idea is
  not recorded over the last one. The count-in applies as for any recording.
- `clock::now` gives the local time (Windows `GetLocalTime`; UTC elsewhere) and
  `Stamp::idea_name` the `Idea YYYY-MM-DD HH-MM` name; `free_file` adds
  ` (2)`, ` (3)` rather than overwrite. With several audio tracks armed, each
  file also carries its track name.

## Folder tracks

`ld-core/src/folders.rs`. A folder is a track with `folder` set; the tracks in
it are the ones whose `output` is that track, so a folder is a bus and the
engine needs nothing new. `Project::arrange_folders` keeps the list in folder
order (each folder followed by its tracks, otherwise as they were) after every
edit that can change a track's folder: `set_track_output`, `place_track`,
`set_folder`, inserting and removing tracks, and loading. `collapsed` is saved
but is not an undo step. The view gives tracks in a closed folder no room
(`Row::hidden`) and indents tracks by `Row::depth`. Older builds ignore the two
fields and play the project the same.

## Time-stretching

A clip's `speed` and `pitch` (`ld-core/src/model.rs`) say how its file plays.
`offset` stays in the file's own time; `Clip::source_time` maps a timeline
position into the file, and trimming, splitting and slipping go through it.
The engine never stretches while playing. `ld_media::stretch` makes a whole
stretched copy of the file ahead of time with the Signalsmith Stretch library,
in memory or, when long, as a working copy on disk. The `MediaLibrary` keeps
copies by `StretchKey` (file, speed, pitch), and the graph plays a stretched
clip from its copy, with `source_delta` divided by the speed. While its copy
is not made yet, a clip playing live reads its file in memory as a quick
version: `ClipNode::quick` holds pieces (from a timeline sample, a place in the
file and a rate), and `add_quick` reads between samples, so the clip is in time
at another pitch. For a file played from disk, each piece is a `Reading` in the
disk thread's plan (`ClipNode::readings`), so the chunks are read at the rate
they are used, and `add_quick` interpolates in what the thread has read.
The graph is made again when the copy arrives. Export never plays a quick
version: it refuses with `RenderError::Stretching`.

An audio clip can have `stretch_markers` (`ld-core/src/stretch_markers.rs`):
each pins a place in the file (`source`) to a place in unit time (`at`, the
time at speed 1). `Clip::source_time`, `timeline_time` and `source_length` go
through them when there are any, and take the old sums when there are none.
`StretchKey` includes them, `LoadedMedia::stretched` makes the copy in pieces
at each part's speed (`ld_media::stretch_pieces`), and the graph reads it with
`source_delta` from `Clip::copy_time`. The quick version takes one piece per
marker (`Clip::speed_pieces`). In the editor, `ui/stretch_markers.rs` draws the
handles, moves them and adds the menu lines.
In the editor, `stretcher.rs` makes copies on two worker threads for every key
the project uses, and stops work on keys it no longer uses. The library lets go
of copies no clip plays. Projects with stretched clips are format 4.

A clip can also name a `part` of its file, `(from, to)` in the file's seconds.
`StretchKey::of` then includes it, and the copy is made of only those frames
(`ld_media::stretch_part`), starting at `from`. The graph reads such a copy with
`source_delta` from `Clip::copy_from`, which is `part.0` for a stretched clip and
0 otherwise. `Clip::fit_part` drops the `part` when trimming or slipping makes the
clip play outside it, which falls back to a copy of the whole file. A build that
does not know `part` plays the same clip from a whole copy, so the field is not
what needs a newer format.

## The practice song

`ld-core/src/song.rs`, `ld-app/src/ui/song.rs`. `Project::song` (`PracticeSong`)
holds one file, its loops (`SongLoop`: a name and a start and end in the file's
seconds, at least one, at most 12), the chosen loop and the speed (0.25 to 2,
kept to whole hundredths so that a speed always names the same copy). The song
plays as an ordinary clip on a track of its own; nothing in the engine knows
about it, so playing, the timeline loop, recording takes and export all work as
they do for any clip.

- **Keeping the clip right.** `Project::apply_song` rewrites the clip from the
  song: it starts at 0, plays the loop (`offset` = loop start, `length` = loop
  length / speed, no pitch change) with 4 ms fades, and has a `part` of the loop
  plus half a second on each side so the stretched copy's ends are not cut dry.
  At speed 1 there is no `part` and the file plays as it is. It also sets the
  timeline loop to `0..length` and switches looping on, and makes the clip, and
  its track, again if the user deleted them. Every operation that changes the
  song ends in it: `open_song`, `set_song_speed`, `set_song_range`,
  `add_song_loop`, `select_song_loop`, `remove_song_loop`.
- **Quick to ready.** Because only the loop is stretched, a slowed loop of 20 s
  is made in about a third of a second, on the stretcher's worker threads. Until
  its copy exists the clip is silent; the screen says *Slowing the loop down...*
  and disables Play and Record (`song::readiness`).
- **UI.** Dragging on the waveform keeps its range in `SongUi::drag` and changes
  the project once, when the pointer is let go. Other changes go through
  `Session::edit_song`, which labels the undo step but leaves it to the frame's
  `checkpoint`, so a value dragged through many numbers is one step. A change while
  playing starts the loop again from 0. Controls are locked while recording.
  Opening a file uses `Purpose::Song` in the loader and `Session::open_song`.
- **Recording.** `Record` seeks to 0 and calls the ordinary `start_recording`;
  the loop is on, so each time round becomes a take (see Takes and comping).
  The song's own track is left out of the Guitar list on the Practice screen.
- **Loading.** `sanitize_song` keeps the song in range and drops it if its file is
  not in the project; the clip is left as the file has it, and `apply_song`
  puts it back when it is missing.
- **File format.** A song needs format 5, so that an earlier build refuses the
  file rather than dropping the loops when it saves. More than 12 loops, a
  sampler with a sound (`FxSlot::sample`) or both need format 6
  (`Project::needs_format_6`).
- **Speed Trainer.** `song_trainer.rs` keeps the playing speed apart from the
  saved one (`App::song_play_speed`) and has the next speed's stretched copy made
  ahead. It sends that graph with `Controller::update_at_loop`: the processor
  holds it in `next_graph` and takes it at the loop wrap, on the loop's first
  sample, or at once when no loop is on. `Shared::loop_wraps` counts the wraps
  the trainer goes by. While recording, the trainer runs too: the engine says
  how long the loop was each time round, and `lap_passes` cuts the recording
  into one take per time round, each at the speed it was played.
- **Short loops.** A loop may be as short as `MIN_SONG_LOOP` (0.1 s). One under
  half a second, which older builds refused, needs format 7.
- **Replacing the file.** `ui/song_replace.rs` asks whether a song's loops stay
  when its file is replaced. Kept loops keep their times; one past the new
  file's end goes.
- **Only the song and the guitar.** A setting, not part of the project. While
  it is on and the Practice screen shows, the graph sent to the engine is made
  from a copy of the project with the song's track, the guitar track and armed
  tracks soloed. The project is not changed.
- **Songs list.** `Settings` keeps the last 200 songs practised; past twelve,
  the menu gets a field to find one by name.

## MIDI

A MIDI item is a clip whose source is `ClipSource::Midi`; its notes are in
`Clip::notes` (`ld-core/src/midi.rs`), timed in the item's own time like
`offset`, so trimming, splitting and slipping need nothing new. Notes that
start inside the item are heard, cut at its end (`Clip::heard_notes`). A note
that starts before the item and is still held at its start is heard from the
start when `Clip::plays_held_notes` is set. New MIDI items set it; items saved
by earlier builds do not have it, so they leave such notes out as before. The
instrument is the first effect on the track, marked `FxSlot::instrument`;
`move_fx` keeps it first and loading drops the mark anywhere else. `Effect` has
`note`, `midi` (any other message) and `notes_off`, which the built-in synth
(`ld-dsp/src/synth.rs`), the
sampler (`ld-dsp/src/sampler.rs`) and `ld-vst`'s plugin wrapper (to the host's
MIDI input) implement; other effects ignore them. A sampler is given its sounds
when it is made (`Effect::set_zones`): the graph looks up the slot's files in the
media library, its zones (`FxSlot::zones`, each with a root, keys, velocities and
a loop) or else its one file (`FxSlot::sample`) on every key. A hash of the
loaded audio's addresses and the zones is part of its `FxKey`, so a change makes
a new instance and the audio thread never swaps buffers. A note starts a voice
in every zone it falls in. `ld-app/src/sampler_files.rs` turns a sampler whose
zones come down to one plain file back into `FxSlot::sample`, so it needs no new
format (zones need format 7). `FxSlot::sample_media` gives every file a sampler
plays, which `files::used_media` counts for collecting, missing files and clean-up.

The synth and the sampler have two settings on how they are played
(`ld_dsp::PLAYING`): `bend_range`, and `controllers`, which makes them follow
volume, pan and aftertouch (the sampler also the mod wheel and expression).
`controllers` defaults to off, so a slot saved before it existed plays as
before; `EffectSpec::new_params` turns it on for a new instrument. Choosing a
sound (`Sound::apply_to`) keeps both. The user's own sounds are
`Settings::my_sounds`; a project keeps a copy of those its instruments use in
`Project::sounds` (`ui/sounds.rs`), so that they keep their names elsewhere.
Format 7 is needed by a saved sound, and by an instrument whose bend range is
not two semitones on a track that bends, or that follows a controller older
builds ignore on a track that has one.

The sustain pedal, pitch bend and controllers are `Clip::controls`, one value
at a time each. Numbers 0 to 127 are controllers; 128 is the pitch wheel, 129
channel aftertouch, 130 the program and 131 key aftertouch, whose value holds
the key above the pressure (`midi::key_pressure`). `Clip::heard_controls` sets
at the item's start what was set before the part that plays, and lets go at its
end of what is still held (`Control::rest`). A program has no rest and stays;
key aftertouch belongs to one note, so it is neither carried to a start nor
chased. The piano roll's lane (`ui/piano/lane.rs`) shows velocity or one
number at a time and edits its points like an automation lane.

The graph compiles each track's notes and controls to sample-exact `MidiEvent`s.
The processor sends those in each block to the track's effects, with their
offsets in the block. When it picks the song up anywhere but where the last
block ended, it first sends each controller's value at that point (`chase`). It
releases sounding notes on seek, loop wrap, stop, a graph swap while playing,
and at the end of the song; the synth and the plugin wrapper then let the pedal
and wheels go too. A keyboard (`ld-engine/src/midi_in.rs`, through midir) feeds
a `MidiFeed`, one in each of `MAX_MIDI_INPUTS` slots (`ui/audio/midi_inputs.rs`
opens those ticked in Audio settings). Its messages go at the start of the next
block to the armed tracks with an instrument whose `Track::midi_input` is none
or its name, and while capturing each is written back with the song position it
was heard at, its slot and its lap: the times round the loop since capturing
began (`Shared::capture_laps`). The pedal and wheel already held are written
when capturing begins and again at each jump back. When recording stops,
`ld-app/src/recorded.rs` gives each group of tracks the messages of its input,
and `ld_core::midi_takes` pairs the notes (`pair_notes`) one time round at a
time; several passes go in take lanes like audio (`Project::record_midi_takes`),
all in one undo step. Projects with
MIDI items are format 4, and format 6 with controls. Format 7 is needed by an
item that plays a note held over its start, and by aftertouch or program
changes (`Project::needs_format_7`).

The piano roll is `ld-app/src/ui/piano.rs`. While it has been clicked in, it
takes Delete, select all, copy, cut, paste and Escape before the timeline does.

### Tempo changes

`Project::tempo_changes` holds changes of tempo at places in quarter notes
(`ld-core/src/tempo.rs`); `TempoMap` lays them out as segments with their start
in seconds. Everything that turns time into beats asks `ld-core/src/time.rs`:
`beat_at`, `seconds_at_beat`, `bar_beat_to_seconds`, `snap`, `grid_lines`,
`format_bar_beat`, `tempo_at`. Each of them takes the sums of one tempo when the
list is empty, so such a project is unchanged to the bit, and `needs_format_7`
asks for format 7 only when it is not. A `gradual` change is reached along a
segment whose tempo moves evenly in time (`Segment::slope`). Changes of time
signature (`ld-core/src/meter.rs`, `Project::signature_changes`) are kept by the
number of their bar, so each falls on a bar line. The engine's `Beats` (`ld-engine/src/beats.rs`)
is the same map in samples, made when the graph is compiled: the click, the
count-in and what plugins are told look up the stretch they are in with a
binary search, which neither allocates nor locks. The tempo lane is
`ui/tempo.rs`, under the ruler.

An item with `follows_tempo` (`ld-core/src/follow_tempo.rs`) is put back on its
beats by every edit of the tempo (`set_tempo`, `set_tempo_at` and the tempo
change functions), which keep the map from before and call
`Project::follow_tempo` with it. An audio item gets a new start, length and
speed, so the same audio fills its beats; a MIDI item gets a new start and
length, and each note and control is moved to its beat. The edit and the move
are one undo step. No item has the flag unless the user ticks it.

## Automation

`ld-core/src/automation.rs`. A track's `automation` (and the master's) is a list
of `Envelope`s, one per setting (`AutoTarget`: volume, pan, mute, solo, a send's
level or pan, or an effect's setting by its id). An envelope always has a point; values
are heights in the lane from 0 to 1. A point's `bend` (-1 to 1, saved only when
not 0) bends the line to the next point: `bent(t, bend)` is `t` raised to
`2^(-3·bend)`, so a bent line still meets both points. An envelope with `steps`
holds each point's value until the next; switches and lists of the built-in
effects get it, and the engine rounds their values to whole steps.

- **Meaning of a height.** Volume and send levels follow the fader's travel
  (`db_to_fader`) and are *added* to the fader, so the fader moves the whole
  line; the bottom is silence. Pan (top is left) is added to the pan knob.
  Effect settings use `ParamSpec::normalize`, the slider's own scale, and
  replace the setting. Mute and solo are on from half the height up, and a track
  is muted or soloed while its button or its lane says so. Solo bears on every
  track, so `Project::audible_changes` works out who is heard from each such
  point on, and the graph gives each track a `Heard` line made from it.
- **Engine.** `graph.rs` turns envelopes into `Curve`s in samples and an
  `Automation` per strip. Each block, `processor::automate` sets the fader, pan
  and send targets (which glide like any fader move) and gives automated
  effects their values. Blocks are at most 64 samples while anything is
  automated. Each value is read `lag` samples behind the playhead, the plugin
  delay before that point, so it changes with the sound it belongs to. An
  automated effect gets its first settings from the automation on the audio
  thread, and an export starts every level where its line is.
- **UI.** `ui/automation.rs` draws the lanes under a track's take lanes, and the
  master's below the last track. A lane shows the sum with the fader or knob
  and turns a height the user picks back into the envelope's value. Which lanes
  are open is view state (`View::auto_shown`, `auto_hidden`): an envelope's lane
  shows unless hidden.
- **Edits.** Removing a send, effect or track removes the automation that named
  it. `ld-core/src/auto_edit.rs` has the edits of several points at once, bends,
  writing, and `carry_automation_of`, which moves the points over moved items
  when `Project::automation_follows_items` is on (off by default). Only volume,
  pan, mute and solo go with an item to another track, as sends and effects are
  the track's own.
- **Writing.** `ui/auto_write.rs`. While `App::auto_write` is on and Wren plays,
  `touch` turns a fader, knob, send or effect setting moved into points at the
  playhead, relative to the control, which stays put. A continuous setting ends
  when let go, going back to the lane's old value; a switch or list holds until
  playing stops. A pass is one undo step: `Session::hold` keeps the checkpoint
  open until `let_go` when playing stops or writing is switched off.
- **File format.** Automation needs format 4, like takes. Bends, steps, and
  points that move with items need format 7 (`automation_needs_format_7`).
- **Plugin settings.** A lane can name a VST3 or CLAP plugin's setting:
  `AutoTarget::Param` with the plugin's slot and the setting's id. Its height
  is the setting's normalized travel (`ParamInfo::from_normalized`). The engine
  (`ld-engine/src/plugin_auto.rs`, `PluginCurve`) gives the plugin the lane's
  value at every 64th sample of the timeline (`PLUGIN_GRID`), at its offset
  inside the block, and once at offset 0 after a jump; a value equal to the
  last is not sent. The marks are the timeline's, not the block's, so playing
  and export give the plugin the same values at the same samples whatever the
  block sizes. `Effect::automate` passes them on: VST3 as points in the
  setting's parameter queue (up to eight per block), CLAP as parameter events
  at their time, and a plugin in its helper process gets the offset with each
  change in the shared block. `PluginHost` marks a plugin with lanes as
  automated: a setting that moves without the user then is not stored in the
  project, makes no undo step and does not mark the project changed.
  `ui/plugin_lanes.rs` keeps what running plugins said of their settings
  (`View::plugin_settings`), for names and values; a lane of a plugin that is
  missing or stopped keeps its points and shows the setting's id. Settings
  moved in the plugin's window while writing are written as touches that end
  half a second after the last move. Plugin lanes need format 7.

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
  one loaded driver. For a driver that is not the running one, the Audio window
  loads it first with the driver and buffer chosen there (what Apply would do for
  those two), then asks for its panel. `asio-sys` also leaves unset the
  window handle that ASIO passes to a driver at start, which a driver may want as
  its panel's parent.
- A driver's request to be restarted arrives from `cpal` as an invalidated
  stream. The editor then reopens the device, a limited number of times in a
  short while so that a driver that keeps asking cannot loop.
- A driver that stops asking for audio without asking for a restart is found by
  the watchdog in `ui/audio.rs`. The editor closes any take first (`stop`), and
  opens the device again only when no take is still open, and at most three times
  a minute (`ui/driver_care.rs`, `after_stall`). ASIO is opened at once, Windows
  audio through `Comeback`.
- **Windows audio that failed or stopped** is opened again by `Comeback`. Every two
  seconds the device lists are read on a thread. A device chosen by name is opened
  once it is listed, and no other in its place, so that sound meant for headphones
  does not come out of speakers; for the system default any output will do. A
  device that is listed but does not open is tried five times, one, two, four,
  eight and sixteen seconds apart. An input chosen by name that is missing when the
  output is back is held (`Audio::hold_input`) until it is listed.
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
- **Calibration** (`ld-engine/src/calibrate.rs`). A take is placed from the
  driver's reported latencies and the time its first buffer arrived
  (`record::compensated_start`). What that leaves out is measured with a cable:
  in calibration mode the `Processor` renders only a few short chirps, so
  neither the song nor monitoring can feed back, and one input is recorded
  through the ordinary recorder. The chirps are unevenly spaced, so only one
  delay lines them all up; each must then match, be loud enough not to be
  crosstalk, and agree with the others. The editor makes three tries, offers
  the middle one and keeps it under a name for the setup (`setup_name`).
  Notes from a MIDI keyboard have a figure of their own for the setup
  (`midi_record_offsets`, 0 until set, by hand), applied when the notes are
  placed. The first time a setup with an input is open and has no figure, a window
  offers the calibration (`calibration_offered` remembers it). The files of
  recordings made in this run are kept by setup; if the figure changes, a window
  asks whether to move the clips that play them (`Project::move_recordings`), as
  one undo step.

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
- **Export** makes new instances in offline mode. With a helper program they all
  run in helper processes, also those set to **Run inside Wren**, since the
  export's copy has no window; they start on other threads first
  (`PluginHost::start_offline`, for the slots of `render::export_project`), while
  the window keeps going. If a helper cannot be started at all, that plugin is
  loaded in Wren instead (`NO_HELPER`); one that failed or crashed in its helper
  is not, as that could take Wren with it. Without a helper program everything
  must be made on the main thread: `OfflineStart` holds them back and the editor
  loads one a frame, after it has drawn its name. `render::prepare` then hands the mix to a
  worker. It refuses to run if an active plugin is missing or its settings
  cannot be restored.
- **Copies of one plugin** (`ld-app/src/ui/twins.rs`). Copies that share a kind
  are restarted together, from the same sample (`Controller::restart_effects`),
  after one is added or switched on, its window closes, its settings change
  outside it or it misses audio (`PluginHost::copy_mark`), also for a change made
  in a window that is still open (it counts once the plugin has settled, which is
  not while a knob is held), and only while nothing plays or records. What was
  owed by then is done the moment playing stops; copies that fall out of step
  while nothing plays wait ten seconds between restarts.
- **Delay compensation.** Along every way to the master, sound is delayed to
  match the slowest (see Routing), and the export trims the delay from the
  start. Tracks being monitored are not delayed.
- **Sidechain.** A VST3 plugin's first auxiliary input bus is its sidechain. The
  host activates it only for a slot that has a key, and VST3 allows that only
  while the plugin is inactive, so turning a key on or off makes a new instance
  that carries on with the settings of the old one. Where the plugin has such a
  bus, switching it is done in the running instance instead (`Plugin::switch_sidechain`):
  the engine's half of the plugin switches it off, changes the bus and switches
  it on again at the start of its next block, as a restart does, which takes a
  moment in which that plugin is silent, and nothing is loaded again. A plugin
  without such a bus is left as it is and ignores the key. A CLAP plugin's first input port that is
  not its main one is its sidechain. CLAP ports are always connected, so the
  same instance carries on, and is given silence there while it has no key.
- **A plugin that asks to be restarted** (CLAP `request_restart`, as plugins do
  when their delay or ports change) is noticed by its engine half
  (`Plugin::restart_requested`, in the helper through the shared block) and made
  again by `PluginHost::restart_asked`, with the settings it has now, only when
  nothing plays, records or counts (`ui/plugin_asked.rs`). A window it had open is
  opened again. A plugin is made again for this at most five times, so one that
  asks every time is left as it is.
- **Tails.** In an export a plugin is given the tail it reports, from two to 30
  seconds, and ten if it says it never ends. The minimum is for the many that
  report none although they ring on; silence at the end is cut anyway.
- **`WREN_PLUGIN_FILES`** limits what scanning looks at to a list of files, written as
  `PATH` is. The tests that run `wren-cli` use it so that the plugins installed on the
  computer are never loaded.
- **Scanning** loads each plugin file, VST3 or CLAP, in a copy of the program
  (`--scan-vst3`, a name kept from before CLAP), so a crash or hang costs only
  that copy. The list is kept in `vst3-plugins.json`, also a name from before.

### Plugins in helper processes

The editor calls `PluginHost::set_helper` with its own program, and from then on
`PluginHost::load` starts every instance, live or for an export, with
`remote::start` instead of in this process. Kinds listed with
`PluginHost::set_inside` (the effect window's **Run inside Wren**, kept in the
settings as `plugins_inside`) still load here, live. `wren-cli render` asks for a
helper by itself (its own program, see `main`; `--inside` turns that off); the
tests that do not ask for one load everything here.

- **One process per instance**, the program run with `--plugin-host <pipe>`.
  `ld_vst::run_child_if_asked` at the top of `main` turns it into the helper
  (`remote/child.rs`). The parent gets back a `RemotePlugin`, which is a
  `soundcraft_dsp::Plugin` like any other, so the engine, export, undo and delay
  compensation do not know the difference.
- **Audio** crosses in a shared memory block (`remote/shared.rs`): the parent
  writes the input, the setting changes, notes and transport, raises `sequence`
  and sets the "go" event; the helper's audio thread processes, sets `done` and
  the "done" event. The parent waits for "done" or the helper's process ending,
  for twice the block's length (at least 20 ms) while playing and a minute in an
  export. A block that comes back late is silence, and the next block waits
  until the helper has caught up. A helper still on one block after two seconds
  (`HUNG_AFTER`) is taken as frozen. One block is a few milliseconds of sound, so a
  plugin that is merely slow for a moment, such as one reading its sounds from
  disk in its first block (the test plugin stalls 0.6 s once), is heard again and
  never reported.
- **Requests** (settings, windows, value text) are length-prefixed messages
  (`remote/wire.rs`) on the helper's standard input, and the answers come back on
  a pipe it inherits, not standard output, which plugins print to. The helper's
  main thread owns the plugin and takes requests through a hidden window, so
  they are still answered while a plugin runs a dialog of its own. A timer on
  that window looks after the plugin's window and sends its edits back.
- **A crash or freeze** is noticed by `PluginHost::poll`, which reports it once
  through `take_stopped`, ends a frozen helper, and gives `PluginStatus::Stopped`
  from then on. `PluginHost::restart` drops the instance, and the engine's next
  update loads a new one. The editor calls it by itself once for each slot in
  five minutes (`ui/plugin_restarts.rs`).
- **What a crash would lose.** The slot keeps the settings last read. The host
  also keeps what was changed since (`Unsaved` in `host.rs`): each setting
  changed in the window, and the settings the helper reads and sends on its own
  (`SNAPSHOT`) 20 ms after a change that does not say what changed, such as a
  preset. Reading them is not repeated sooner than 200 ms, or than four times as
  long as the last reading took, so that a plugin whose settings are slow to read
  is asked a fifth of the time at most (`snapshot_due` in `remote/child.rs`). The
  new instance is given both.
- **Cost.** Measured with the test plugin in a debug build, in
  `cost_of_a_helper` (an ignored test, run by hand): a helper adds about 10 to
  15 microseconds to a block, about 1% of a 64-sample block at 48 kHz and less
  for larger ones, and uses under 1% of a core while playing; it holds about
  7 MB. Its window timer used to run all the time (about 66 wakeups a second, 16
  ms of CPU in 10 s with nothing happening); it now runs only while the plugin's
  window is open or settings are waiting to be read, and an idle helper uses no
  measurable CPU.
- **Windows.** The helper makes the plugin's window, so it belongs to the helper
  and has no owner in Wren: owning across processes would tie their input
  together, and a frozen plugin would freeze Wren. The parent allows the helper
  to bring it forward, and puts the helpers' windows above its own again when
  Wren is brought forward (`front.rs`).
- **A helper whose parent is gone** ends itself: its audio thread waits on the
  parent's process as well as on "go".

A real plugin may need Windows messages handled before its settings show a
change (the one tried did not without them, in a helper program). Keep that in
mind when testing outside the editor.

## Autosave

`ld-app/src/ui/autosave.rs` looks four times a second (less often when
looking takes long), and when the project differs
from the last copy hands it to a writer thread (`recovery::Keeper`), so the
window never waits for the disk. A write that a later one replaces is skipped.
The copy also names the audio takes being recorded (`Recovery::takes`), and
holds the notes played so far as items; restoring puts them on their tracks.
Every 5 seconds while nothing sounds, and every 30 while something does, plugins are
asked for settings they changed without saying so.

## The look

`ui/theme.rs` holds both sets of colours (`theme::c()` is the one in use), the
fonts and the easing; `ui/controls.rs` the buttons, switches, faders, knobs,
menus and window frames; `ui/appearance.rs` the choice between dark, light and
what Windows uses. Screens take colours and controls from these and make none of
their own. [DESIGN.md](DESIGN.md) has the rules.

`ld-media/src/peaks.rs` keeps, beside each waveform's height, how high its sound
is, which the timeline turns into shade.

## The sidebar

`ui/inspector.rs` is the panel at the right with the Track, Item and Song tabs.
`follow` compares the selection with that of the last frame and turns to the tab of
what was clicked; the Song tab stays until something else is chosen by hand. Below
`WIDE_ENOUGH` the panel is hidden until asked for, which is not saved. The fields call the
same functions as the track headers, the mixer and the menus, so there is one undo
step and one rule for each. `toolbar::dock_controls` leaves out what the Song tab has
when the sidebar takes its room.

## Updates

`ld-app/src/update.rs` is the only code that goes online. On a thread of its own
it asks `api.github.com` for the latest release through WinHTTP, at start unless
`no_update_check` is set, and compares the version numbers. From the reply it
takes the version's three numbers and the size and SHA-256 of the file for this
kind of copy; names and addresses are made from the fixed repository address.
**Update now** fetches that file, and a wrong size or checksum throws it away.

`ld-app/src/install.rs` puts it in place. A program cannot replace itself while it
runs, so `arm` writes a job into the `update` folder beside the settings and
copies Wren there as `updater.exe`. When the window has closed, `run` starts that
copy with `--finish-update`. It waits for Wren to end, then:

- **installed copy:** checks the setup program's checksum again and runs it
  silently, for the user or for everyone as before;
- **portable copy:** moves the new files, unzipped with Windows' `tar`, over the
  old ones. The old ones are set aside and put back if any step fails. Folders,
  such as `Data` and `Projects`, are never touched.

It writes `outcome.json` and opens Wren again, which says how it went and removes
the folder. A copy that is neither installed nor portable, such as one just built,
only gets the link to the download page.

Every window holds a shared lock on `open.lock`, so an update waits while another
one is open. `ui/updates.rs` has the window and the note in the menu bar.

A `wren-cli mcp` holds a named mutex for the folder it is in
(`install::AssistantMark`), and an update waits for that too. It is not a file, because
an assistant from a Windows app package may see its own copy of `%APPDATA%`.

## AI assistants

`ld-app/src/ai/` holds what an assistant can do, with no window code. `wren-cli mcp` and
`wren-cli do` are two ways into `Assistant::run`.

- `catalog.rs` lists every operation: inputs with their ranges, errors and an example.
  The MCP tools, `wren-cli ops`, the help and the checks on what comes in are made from
  it. A test compares it with [AI-OPERATIONS.md](AI-OPERATIONS.md) and with the guide
  the assistant reads, [AI-GUIDE.md](AI-GUIDE.md), which is built into the program.
- `closed.rs` is the only place that writes a project. It marks the file as open, looks
  for a recovery copy, compares the revision, runs the changes on a copy, backs the file
  up unless the last to write it was this same run, looks once more whether it changed, and saves. Undo steps are a
  `History` for each project and are dropped if anything else changed the file.
- `export.rs` starts another `wren-cli` for each export, since plugins must be loaded on
  a program's first thread and one that crashes takes only that copy with it. The copy
  stops when its input closes, so it never outlives the assistant.
- `mcp.rs` is a function from one line of JSON to another. It answers the protocol of
  2026-07-28 and the older ones that begin with `initialize`.
- `ui/assistants.rs` is **Options > AI assistants**: the text to paste into an assistant,
  and whether one is connected, from `install::assistant_connected`.

- `edits.rs` has the editing operations of phase 2 (tracks, mixer, markers, items, notes, built-in
  effects). Every value is checked against its range there; plugins and instruments are not offered.
- `live.rs` is phase 3 and has no window code: `permitted` is the one list of what may be done in an
  open window (nothing that records, arms, opens an input or uses a plugin exists to ask for), and
  `handle` turns a request into what the window should do (`Do`). A list of changes is made on a copy of the
  open project and replaces it only whole, as one undo step ("AI: ..."), if its revision is the one the
  assistant read and nothing is recording.
- `pipe.rs` is a Windows named pipe, one request and one answer per connection. Its access list names the
  current user and nobody else (`D:P(A;;GA;;;<SID>)`), it refuses remote clients, the first instance is made
  with `FILE_FLAG_FIRST_PIPE_INSTANCE` so the name cannot be taken first, and a request is at most 1 MiB. Its
  name has the user's SID in it. `wren-cli` sends a request for a project that is open there only when
  `Places::link` is set, which it is only when `Settings::ai_link` is on.
- `ui/assistant_link.rs` owns the pipe while `ai_link` is on, asks the user the first time each assistant
  connects (kept for the run), holds requests while the user drags or types (ten seconds, then `busy`), and
  shows what was done with an **Undo** button. Switching it off drops the pipe and what was approved.

To add an operation: a row in `OPS`, an arm in the `match` that its tool uses, a **1** (or **2, built**,
**3, built**) in AI-OPERATIONS.md, a recipe in the guide if it needs one, and a test in `ai/tests.rs`. For
the open window, also decide whether it belongs in `live::permitted`; the default is that it does not.

### One project, two programs

`on_disk.rs` keeps two programs from undoing each other's work. While a project is open,
`OpenMark` holds a hidden file beside it, `.<name>.wren.open`, which Windows removes
however the program ends. Before each save the window compares the file's `fingerprint`
with the one from when it read or wrote it, and asks if they differ.

## Copies of one plugin

A pitch shifter's place in its cycle depends on how long its instance has run, so
two copies of a plugin fed the same sound differ if one was loaded later.
`ui/twins.rs` asks the engine to restart such copies before the same block
(`Command::Restart`) when one joins or a window closes, never while playing or
recording. A restart switches a VST3 plugin off and on, which takes tens of
milliseconds; the helper is given longer for that one block.

## Where new features go

### A new effect

Implement `ld_dsp::Effect` and add one `EffectSpec` to `EFFECTS`. Saving, the
engine, the menus and the sliders all work from that table.

### A new audio file format

Add it in `ld-media/src/decode.rs` and to `IMPORT_EXTENSIONS`. Nothing outside
that crate depends on the format.

### Another plugin format

CLAP was added this way: a host crate that gives plugins as
`soundcraft_dsp::Plugin`, a branch in `PluginHost::load`, and scanning by file
extension in `ld-vst/src/scan.rs`. The model, engine, export, undo and delay
compensation needed no change.

### Folder tracks

Buses exist (see Routing). Folder tracks would only show the tracks that play
into a bus inside it, in the track list.

### Automation

Add envelopes to the model, compile them to sample positions, and evaluate them in
blocks. Faders are already smoothed; each effect needs checking for how it handles
fast parameter changes.

## Testing the editor

`ld-app/src/ui/gesture_tests.rs` runs the real `App::frame` with no window or
sound card and sends it input events. The test plays the part of the sound card by
calling `Processor::process`. Add a test there for each new gesture.
