# What an AI assistant could do in Wren

**The operations of phase 1 work, and those marked 2, built. The others are a proposal.** [AI-DESIGN.md](AI-DESIGN.md) explains how
they work, and [AI-GUIDE.md](AI-GUIDE.md) how an assistant uses them. `wren-cli ops <name>` gives the
exact inputs of one that works, taken from the program itself.

## How to read the tables

**State** says how much of the operation Wren had before phase 1:

| State | Meaning |
|---|---|
| **Ready** | The code does this now, without the window. It only needs a name, checks and an answer |
| **Small** | Most of it exists, but part has to be moved out of the window code or added |
| **Large** | Real work: something new, or the link to the open window |

**Phase** is the phase in the design that adds it. Those with a **1** or **2, built** work now. An operation that works in phase 1 or 2 also
works in the open window from phase 3.

**Used by all of them:**

- **Time** is in seconds from the start of the timeline, or a bar and beat: `{"bar": 9, "beat": 1}`.
  Bars follow the project's tempo and time signature, and every change of them.
- **IDs** are numbers given by `project.read` and by every operation that makes something. They are
  never used twice. In one list of changes, `"as": "left"` names a result, and `"$left"` uses it.
- Projects and files are given as whole paths, from the drive letter.
- **Track** can also be `"master"` where the table says so.
- **Volume** is in dB, from -90 (silent) to +12. **Pan** goes from -100 (left) to 100 (right).
- Every change needs the `project` and its `revision`, and gives back a new `revision`.

**Errors that any operation can give.** The tables list only the others.

| Error | Meaning |
|---|---|
| `not_found` | No such project, track, item or effect. It may have been deleted |
| `bad_value` | Out of range or of the wrong kind. The answer says what is allowed |
| `project_changed` | Something else changed the project. Read it again |
| `project_open` | Wren has it open, and the link to the window is off |
| `has_recovery` | Wren has an unsaved copy from a crash. The user must open Wren and choose |
| `needs_wren` | This works only in an open Wren with the link switched on |
| `not_allowed` | The user has not allowed this kind of action |
| `declined` | The user was asked, and said no |
| `busy` | The user is in the middle of something, or Wren is recording |
| `path_refused` | A network path, or a kind of file that Wren does not use |
| `newer_format` | Made by a newer Wren |
| `write_failed` | Windows could not write the file: full disk, no permission. Nothing was changed |

## 1. Looking (`wren_read`)

| Operation | Does | Inputs | Gives back | Errors | State | Phase |
|---|---|---|---|---|---|---|
| `app.status` | Says what is possible now | – | Wren's version, open windows and their projects, what the user allows | – | Small | 1 |
| `project.list` | Lists projects | folder (else the projects folder) | Name, file, when changed, whether it has a practice song | – | Small | 1 |
| `project.read` | Reads a project | parts: `summary`, `tracks`, `items`, `effects`, `song`, `markers`, `mixer` | Those parts, with IDs, and the revision | – | Small | 1 |
| `project.check` | Looks for trouble | – | Missing files, files outside the project folder, plugins not installed, tracks that are muted or make no sound | – | Small | 1 |
| `project.versions` | Lists the versions in `Saves` | – | Name, file, when changed | – | Ready | 1 |
| `project.unused_audio` | Lists audio that no version uses | – | Files and sizes. Removes nothing | `version_unreadable`: then nothing is listed | Small | 2 |
| `file.probe` | Reads an audio file's facts | file | Length, sample rate, channels | `unreadable` | Ready | 1 |
| `file.read_midi` | Looks into a MIDI file | file | Tempo, parts, number of notes | `unreadable` | Ready | 2 |
| `midi.read` | Reads an item's notes | item, from, to | Notes, pedal, pitch bend, controllers | `not_midi` | Ready | 2 |
| `automation.read` | Reads a curve | track or master, target | Points, in dB, pan or the setting's unit | – | Small | 2 |
| `effect.list` | Lists built-in effects | – | Effects, settings, ranges, units, ready-made sounds | – | Ready | 2 |
| `plugin.list` | Lists the plugins Wren has scanned | search, effects or instruments | Name, maker, version, kind | `not_scanned` | Ready | 2 |
| `device.list` | Lists sound devices | – | Outputs, inputs, MIDI inputs, and which are chosen. Opens none | – | Small | 4 |
| `live.state` | Says what the window is doing | – | Playing, recording, position, selection, loop, unsaved changes | – | Large | 3, built |

## 2. Projects and files (`wren_make`, `wren_edit`)

| Operation | Does | Inputs | Gives back | Errors | State | Phase |
|---|---|---|---|---|---|---|
| `project.create` | Makes a project and its folders | name, location, tempo, time signature | Project, revision | `name_not_possible`, `name_taken` (gives a free one) | Ready | 1 |
| `project.save` | Saves the open project, as Ctrl+S does | – | File | – | Large | 3 |
| `project.save_version` | Saves a copy under another name in `Saves` | name | File | `name_taken` | Small | 2 |
| `project.rename` | Renames the project and its folder | name | New paths | `name_taken`, `file_in_use` | Large | 3 |
| `project.collect` | Copies outside files into the project | – | Files copied | `missing_audio` | Small | 2 |
| `project.relink` | Points a missing file at the right one | file, new file | Items mended | `does_not_match` (length, rate or channels) | Small | 2 |
| `project.find_missing` | Looks for missing files by name | folder | Likely files for each. Changes nothing | – | Small | 2 |
| `project.set_tempo` | Sets the tempo, from the start or from a place on, at once or little by little | 20 to 400 BPM, place, gradual | – | – | Ready | 1 |
| `project.remove_tempo_change` | Takes away a tempo change | place | – | `not_found` | Ready | 1 |
| `project.set_time_signature` | Sets beats per bar, from the start or from a bar on | beats, unit, place | – | – | Ready | 1 |
| `project.remove_time_signature_change` | Takes away a change of time signature | place | – | `not_found` | Ready | 1 |
| `history.undo`, `history.redo` | Steps back or forward | steps | What was undone | `nothing_to_undo` | Ready | 1 |

`history.undo` reaches changes made since the assistant's program started `wren-cli`, or in the open
window, everything Edit > Undo reaches. Renaming needs the window, because Wren's settings and its
Songs menu have to follow.

## 3. A song to practise (`wren_edit`)

These work on the Practice screen's song. Loop times are in the **song file's** own seconds, whatever
the speed.

| Operation | Does | Inputs | Gives back | Errors | State | Phase |
|---|---|---|---|---|---|---|
| `song.open` | Copies an audio file in and makes it the practice song | file, channels | Song, its track, its length | `unreadable`, `too_short` (under a tenth of a second) | Small | 1 |
| `song.set_loop` | Sets the chosen loop's start and end | from, to | The range as set, at least a tenth of a second | `no_song` | Ready | 1 |
| `song.add_loop` | Adds a named loop and chooses it | name, from, to | Its number | `no_song`, `too_many_loops` (99) | Ready | 1 |
| `song.choose_loop` | Chooses a loop | number | – | `no_song` | Ready | 1 |
| `song.rename_loop` | Renames a loop | number, name (60 letters) | – | `no_song` | Ready | 1 |
| `song.remove_loop` | Removes a loop | number | – | `no_song`, `last_loop` | Ready | 1 |
| `song.set_speed` | Sets the speed. The pitch stays | 25 to 200 percent | Speed as set, in whole percents | `no_song` | Ready | 1 |
| `song.set_trainer` | Sets the Speed Trainer | on, from, to, step (1 to 50 percent), every (1 to 99 times round) | The speeds it will go through | `no_song` | Ready | 1 |

`channels` is for a file with more than two of them: play the first two, or mix them all to stereo.
Without it, the first two play and the answer says so.

One project has one song. `song.open` in a project that has another song replaces it, and its loops
go, so make a project for each song.

## 4. Tracks, mixer and routing (`wren_edit`)

| Operation | Does | Inputs | Errors | State | Phase |
|---|---|---|---|---|---|
| `track.add` | Adds a track. Gives its ID | name, colour, place, folder | – | Ready | 2, built |
| `track.set` | Sets any of these at once | name, colour, volume, pan, mute, solo | – | Small | 2, built |
| `track.change_volume` | Moves several tracks by the same dB | tracks, dB | – | Ready | 2 |
| `track.move` | Moves a track | before, or into a folder | `not_possible` | Ready | 2 |
| `track.remove` | Removes a track and its items. The files stay | track | – | Ready | 2, built |
| `track.copy_effects` | Copies effects, with a plugin's own settings, from another track or project | from, to, which effects | `plugin_missing` | Small | 2 |
| `track.set_input` | Chooses the input it records | input number, mono or stereo | – | Ready | 4 |
| `folder.add` | Makes a folder around tracks | tracks, name | – | Ready | 2 |
| `folder.remove` | Removes a folder. Its tracks stay | folder | – | Ready | 2 |
| `folder.collapse` | Opens or closes a folder in the list | folder, on | – | Ready | 2 |
| `route.set_output` | Sends a track to another instead of the master | track, to | `makes_a_circle` | Ready | 2 |
| `route.add_send` | Sends a copy to another track | from, to, volume, before the fader | `makes_a_circle`, `exists` | Ready | 2 |
| `route.set_send` | Changes a send | from, to, volume, before the fader | – | Ready | 2 |
| `route.remove_send` | Removes a send | from, to | – | Ready | 2 |
| `master.set` | Sets the master's volume | volume | – | Ready | 2, built |

Arming and monitoring are not here: they open an input. See part 9.

## 5. Audio items, takes and markers (`wren_edit`)

| Operation | Does | Inputs | Errors | State | Phase |
|---|---|---|---|---|---|
| `item.import` | Copies an audio file in and places it. Gives its ID | file, track (else a new one), at, channels | `unreadable` | Small | 2 |
| `item.set` | Sets any of these at once | name, volume (up to +24 dB), fade in, fade out | – | Small | 2, built |
| `item.move` | Moves items, keeping their distances | items, at, or by, track | – | Ready | 2, built |
| `item.copy` | Copies items | items, at, track | – | Ready | 2 |
| `item.repeat` | Puts copies one after another | item, times | – | Ready | 2 |
| `item.split` | Cuts an item in two. Gives both IDs | item, at | `outside_item` | Ready | 2, built |
| `item.trim` | Changes where it starts or ends | item, start, end | `nothing_left` | Ready | 2 |
| `item.slip` | Moves the sound inside the item | item, by | – | Small | 2 |
| `item.set_speed` | Speeds up or slows down, same pitch | item, 25 to 400 percent | `not_audio` | Ready | 2 |
| `item.set_pitch` | Changes the pitch, same speed | item, -24 to 24 semitones | `not_audio` | Ready | 2 |
| `item.remove` | Removes items. The files stay | items | – | Ready | 2, built |
| `take.use` | Plays one whole take | track, take | – | Ready | 2 |
| `take.use_part` | Plays part of a take | track, take, from, to | `nothing_there` | Ready | 2 |
| `take.remove` | Removes a take. Its file stays | track, take | – | Ready | 2 |
| `take.keep_chosen` | Keeps only the parts that play | track | – | Ready | 2 |
| `marker.add` | Adds a marker | at, name | – | Ready | 1 |
| `marker.set` | Moves or renames a marker | marker, at, name | – | Small | 2, built |
| `marker.remove` | Removes a marker | marker | – | Ready | 2, built |
| `loop.set` | Sets the timeline's loop, and turns it on or off | from, to, on | – | Ready | 1 |

A practice song sets the timeline's loop itself, so use `song.set_loop` there.

## 6. Notes and instruments (`wren_edit`)

| Operation | Does | Inputs | Errors | State | Phase |
|---|---|---|---|---|---|
| `midi.import` | Places a MIDI file, one track for each part, with the built-in synth | file, at | `unreadable` | Ready | 2 |
| `midi.add_item` | Makes an item of notes. Gives its ID | track, at, length, notes | – | Ready | 2, built |
| `midi.set_notes` | Replaces the notes of an item, or those in a part of it | item, from, to, notes | `not_midi` | Ready | 2 |
| `midi.set_controls` | Replaces the pedal, bend and controllers | item, values | `not_midi` | Ready | 2 |
| `instrument.set` | Gives a track the synth, the sampler or a plugin | track, instrument, ready-made sound | `plugin_missing` | Ready | 2 |
| `instrument.set_sample` | Gives the sampler its sound | track, file (up to a minute) | `unreadable`, `too_long` | Small | 2 |
| `instrument.remove` | Takes the instrument away | track | – | Ready | 2 |

A note is `{"pitch": "E2", "at": 0.0, "length": 0.5, "velocity": 100}`, with the time counted from the
start of the item. The pitch can also be a MIDI number: 60 is C4. Notes on a track without an
instrument make no sound, and the answer warns of it.

An assistant can write a drum part or a bass line as notes. Wren has no drum sounds of its own: that
takes a drum plugin, or a sampler track for each sound.

## 7. Effects and automation (`wren_edit`)

| Operation | Does | Inputs | Errors | State | Phase |
|---|---|---|---|---|---|
| `effect.add` | Adds a built-in effect to a track or the master. Gives its ID | track, kind, settings, place | – | Ready | 2, built |
| `effect.set` | Changes settings, in their own units | effect, settings | `use_plugin_set` | Small | 2, built |
| `effect.bypass` | Switches one off or on | effect, on | – | Ready | 2, built |
| `effect.move` | Changes its place in the chain | effect, place | – | Ready | 2 |
| `effect.remove` | Removes it | effect | – | Ready | 2, built |
| `effect.set_key` | Lets another track drive a compressor (sidechain) | effect, track | `makes_a_circle`, `no_key_input` | Ready | 2 |
| `plugin.add` | Adds a plugin from the scanned list | track, plugin, place | `plugin_missing`, `more_than_one` (gives the choices) | Ready | 2 |
| `automation.set` | Replaces a curve, or part of it | track or master, target, from, to, points | `cannot_automate` | Small | 2 |
| `automation.clear` | Removes a curve | track or master, target | – | Ready | 2 |

An automation target is `volume`, `pan`, a send, or a setting of a **built-in** effect that moves
smoothly. The master has volume and effects only. Curves for volume, pan and sends are **added** to
the fader. Curves for effect settings **replace** the setting.

The built-in effects and their settings:

| Effect | `kind` | Settings |
|---|---|---|
| Gain | `gain` | `gain_db` -60 to 24 · `invert` |
| Parametric EQ | `eq` | `low_freq` 20 to 1000 Hz · `low_gain` · `mid1_freq` 40 to 8000 · `mid1_gain` · `mid1_q` · `mid2_freq` 200 to 16000 · `mid2_gain` · `mid2_q` · `high_freq` 1000 to 20000 · `high_gain`. Gains ±18 dB, Q 0.1 to 10 |
| High/Low-pass Filter | `filter` | `mode` High-pass, Low-pass · `cutoff` 20 to 20000 Hz · `q` 0.3 to 10 |
| Compressor | `compressor` | `threshold` -60 to 0 dB · `ratio` 1 to 20 · `attack` 0.1 to 200 ms · `release` 5 to 2000 ms · `knee` 0 to 24 dB · `makeup` 0 to 24 dB |
| Limiter | `limiter` | `input` 0 to 24 dB · `ceiling` -24 to 0 dB · `release` 1 to 1000 ms |
| Delay | `delay` | `sync` · `time` 1 to 2000 ms · `feedback` 0 to 95 % · `tone` 500 to 20000 Hz · `ping_pong` · `mix` % |
| Stereo double | `double` | `delay` 5 to 40 ms · `side` Right, Left · `level` ±6 dB |
| Reverb | `reverb` | `room` · `damping` · `width` · `mix`, all in % |
| Synth | `synth` | `wave` · `wave2` · `detune` · `sub` · `attack_ms` · `decay_ms` · `sustain` · `release_ms` · `cutoff` · `resonance` · `tone_env` · `vibrato` · `width` · `volume_db`. Sounds: Keys, Pluck, Lead, Pad, Bass, Organ, Strings, Bell |
| Sampler | `sampler` | `root` · `follow` · `plays` · `start_ms` · `attack_ms` · `release_ms` · `volume_db` |

`effect.list` gives every range and choice, taken from the program itself, so it is right even when this
table is old.

## 8. Exporting (`wren_make`)

| Operation | Does | Inputs | Gives back | Errors | State | Phase |
|---|---|---|---|---|---|---|
| `export.start` | Makes an audio file of a project | file, type, quality, sample rate, all or the loop, tail | A job number | `nothing_to_export`, `too_long` (a WAV file over 4 GB), `missing_audio`, `plugin_failed`, `no_mp3_encoder`, `busy` (two at once) | Small | 1 |
| `export.status` | Says how far it is | job | Percent, or the finished file, its length and its loudest peak in dBFS | – | Small | 1 |
| `export.cancel` | Stops it | job | – | – | Small | 1 |

- Types: WAV (16, 24 or 32-bit float), FLAC (16 or 24), MP3 (128, 192, 256 or 320 kbps, at 32, 44.1 or
  48 kHz).
- A file that exists is never replaced. The new one gets a free name, and the answer gives it.
- A track that is muted is not in the export, just as it is not heard.
- With a practice song, "the loop" is one time round at the chosen speed. "All" is the same, as the
  timeline holds no more of the song than its chosen loop.

## 9. In the open window (`wren_play`, `wren_ask`)

| Operation | Does | Inputs | Errors | State | Phase |
|---|---|---|---|---|---|
| `app.show_project` | Opens Wren with a project, in a window of its own | project | `project_open` | Ready | 1 |
| `live.play`, `live.stop` | Plays from a place, stops | from, loop on | `no_device`, `not_allowed` | Large | 3, built |
| `live.go_to` | Moves the cursor | at, or a marker | – | Large | 3, built |
| `live.select` | Selects items or tracks, to show the user what is meant | items, tracks | – | Large | 3 |
| `live.show` | Switches to Arrange or Practice | screen | – | Large | 3 |
| `metronome.set` | Sets the practice click | 20 to 300 BPM, beats 1 to 16, subdivision, accent, sound, volume | – | Large | 3 |
| `metronome.set_trainer` | Sets its Speed Trainer | on, start, target, step, every so many bars or seconds | – | Large | 3 |
| `metronome.start`, `metronome.stop` | Starts and stops it | – | `no_device`, `not_allowed` | Large | 3 |
| `plugin.show` | Opens a plugin's own window | effect | `not_running`, `no_window` | Large | 4 |
| `plugin.settings` | Lists a plugin's settings by name | effect, search | `not_running` | Large | 4 |
| `plugin.set` | Changes them | effect, settings | `not_running` | Large | 4 |
| `project.open` **asks** | Opens a project in this window. Asks about unsaved changes | project | – | Large | 3 |
| `record.prepare` **asks** | Sets up a recording. The user presses **Record** | tracks, inputs, count-in 0, 1, 2 or 4 bars, from, only this part (punch), round the loop | `no_input_device`, `no_midi_input` | Large | 4 |
| `project.clean_up` **asks** | Opens Clean-up with its list. The user moves the files | – | `not_saved`, `no_recycle_bin` | Large | 4 |

The metronome's settings belong to Wren, not to a project, so they need the open window.

Why plugin settings by name are late: Wren's plugin host knows each setting's name, range and unit, and
`PluginHost::change_setting` changes one. But the plugin must be running, the names are the maker's
own (an amp sim can have hundreds), and it has to be found out how well real plugins follow.

## 10. Help (`wren_help`)

| Operation | Does | Inputs | Gives back | State | Phase |
|---|---|---|---|---|---|
| `help.guide` | Gives the guide, or one recipe | topic | Text | Small | 1 |
| `help.operation` | Gives an operation's exact inputs | name, or part of one | Inputs, ranges, errors, an example | Small | 1 |

## Not offered, on purpose

| | Why |
|---|---|
| Starting a recording, arming, monitoring | The user decides when the microphone opens |
| Deleting audio files, emptying the Recycle Bin, deleting a project | Recordings cannot be made again |
| Replacing a file | A new name does the job |
| Changing the audio driver, buffer or plugin crash protection | It can leave the user without sound, and the assistant would not hear it |
| Installing an update, scanning for plugins | The first closes Wren, the second runs every plugin. The user starts them |
| Reading a plugin's raw saved settings | A block of data only the plugin understands. `track.copy_effects` copies it |

## The same from the command line

```powershell
wren-cli do list.json
```

`list.json` holds one request: a list of changes as in
[AI-DESIGN.md](AI-DESIGN.md#six-tools-not-a-hundred), where `revision` may be left out, or a single
operation such as `{"do": "project.list"}`. The answer is JSON, and an export is waited for. With `-` in place of the file name, the list is read from standard input.
`wren-cli ops` lists the operations and `wren-cli ops song.set_loop` explains one. The commands that
`wren-cli` has now stay as they are.
