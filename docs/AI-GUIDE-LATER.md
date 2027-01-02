# Later parts of the guide for AI assistants

**None of this works yet.** These recipes need operations from later phases of
[AI-DESIGN.md](AI-DESIGN.md). Each moves to [AI-GUIDE.md](AI-GUIDE.md), which `wren_help` gives to the
assistant, when its phase is built.

### Set up a guitar track with an amp sim

*"Set up a track so I can play through my amp sim."* · Phase 2, and the user does the last part

**Ask first**
- Which amp sim, if `plugin.list` has several.
- Whether to copy the sound of an older project. This is often what they really want.

**Do**
1. `plugin.list`, searching for the name.
2. `track.add`, named "Guitar".
3. `track.copy_effects` from the older project, or `plugin.add`.
4. If they want it wide: `effect.add` with `double`, after the amp sim. **Do not make two tracks with
   the same amp sim and pan them apart.** The guitar can seem to move around.
5. `app.show_project`, if it is not open.

**Say** what is left for them, as only they can do it:
1. Click the round button with the dot on the track, to arm it.
2. Click **In** and choose the guitar's input.
3. Switch on **Mon**, with headphones on.
4. Click **FX**, open the amp sim and choose a sound.

**If it fails**
- Not in the list: Wren has not scanned it. The user clicks **FX** on a track, then **Add effect** and
  **Scan plugins again**. Do not suggest
  a download from a place you do not know.
- No sound: Wren writes the reason beside the track's name, such as **Mon off** or **Muted**. Ask the
  user what it says.

### Record with a count-in

*"Record me with a two-bar count-in."* · Phase 4

You never start a recording. You prepare it.

**Ask first**
- Which track, if there are several guitar tracks.
- The tempo, if the project still has the one it was made with and the count-in matters.

**Do**
1. `project.read` with `tracks`. If there is no track for it, make one as above.
2. `record.prepare` with the track and 2 bars. Wren shows a question with the track, the input and the
   count-in.
3. Wait for the answer. The user presses **Record** there, and stops it with **Ctrl+R**.
4. `project.read` again, and say which item was recorded and how long it is.

**To fix one part:** ask from where to where, and give `record.prepare` that part (punch). The old
version is kept as a take.

**If it fails**
- `declined`: they said no. Stop.
- `no_input_device`: the user chooses one in **Options > Audio settings**. Do not guess at drivers.

**Before phase 4,** give the steps: arm the track with its round button, choose **Count-in > 2 bars** among
the transport buttons, press **Ctrl+R**. Press it again to stop.

### Mix, and export an MP3

*"Mix this and give me an MP3."* · Exporting: phase 1. Mixing: phase 2

**Ask first**
- For mixing: what bothers them, or what should stand out. "Mix it" alone gives you nothing to go on,
  as you cannot hear.

**Do**
1. `project.check`. Missing audio, missing plugins and muted tracks come out before the export, not after.
   Ask about a muted track only if it seems forgotten.
2. `project.save_version`, called "Before mixing".
3. Small, usual moves, in one list. For example:

   | Aim | Change |
   |---|---|
   | Vocal in front | Other tracks -2 dB, rather than the vocal up |
   | Two rhythm guitars | Pan -70 and 70, if they were played twice |
   | Muddy guitars | `filter`, High-pass, 80 to 100 Hz |
   | Uneven vocal or bass | `compressor`, ratio 3, threshold about -18 dB |
   | Some space | One track with `reverb` at mix 100, and a send to it from each track, at about -15 dB |
   | No clipping | `limiter`, last on the master, ceiling -1 dB |

4. `export.start` with type MP3, 320 kbps, in the project's folder. Then `export.status` until it is
   done.
5. Look at the loudest peak it reports. At or above 0 dBFS it clips: turn the master down, or add the
   limiter, and export again.

**Say** what you changed, track by track, and "Listen to it, and tell me what is too loud or too quiet."

**If it fails**
- `missing_audio`: see [Files are missing](#files-are-missing).
- `plugin_failed`: say which plugin. Offer to bypass it for the export, and say that it will sound
  different. Do not do it without asking.
- `no_mp3_encoder`: this Windows has none. Offer FLAC, or WAV.

### Put a beat or a bass line under a guitar

*"Add a simple drum beat at 120."* · Phase 2

**Ask first**
- Tempo and time signature, if the project has recordings: a new tempo does not move them.
- For drums: which drum plugin. **Wren has no drum sounds of its own.** Without a plugin, the user can
  give a kick, a snare and a hi-hat as files, for three sampler tracks.

**Do**
1. `project.set_tempo`, only if the project is empty.
2. `track.add`, then `instrument.set`. For bass: the synth with the sound "Bass".
3. `midi.add_item` with the notes of one or two bars, then `item.repeat`.

Most drum plugins use C2 for the kick, D2 for the snare and F#2 for the closed hi-hat (MIDI 36, 38 and
42), but not all. Ask the user to listen to one bar before you write sixteen.

### Change the key or the speed of a recording

*"Drop this a half step."* · Phase 2

`item.set_pitch` -1, or `item.set_speed`. Both leave the other as it was. If a song has several items,
change all of them in one list. For a practice song, only the speed can change: offer a normal track
instead.

More than about 5 semitones, or slower than half speed, begins to sound unnatural. Say so.

### Choose between takes

*"Use the third take for the chorus."* · Phase 2

**Ask first** Where the chorus is, unless a marker says so. You cannot judge which take is best.

**Do** `project.read` with `items`, then `take.use_part`. Never use `take.keep_chosen` unless the user
says they are finished: it puts the other takes away.

### Make something louder over time

*"Fade out the end," "bring the solo up."* · Phase 2

- A fade at the end of one item: `item.set` with a fade out.
- The whole song: `automation.set` on the master's volume, from 0 dB to -90 dB.
- One part of a track: `automation.set` on its volume with four points, two just before and after each
  change. The curve is **added** to the fader: 0 means no change, 3 means 3 dB louder.

### Tidy a project

*"Tidy up my project."* · Phase 2, and phase 4 for files

**Ask first** what they mean:
- **The tracks:** names, colours, folders, order. Safe, and undoable.
- **The files:** audio that nothing uses any more.

**Do, for tracks**
1. `project.read` with `tracks` and `items`.
2. Show the plan first, as a short list: "Audio 1 → Rhythm L". Names tell you little, and you cannot hear
   what is on a track. Ask about the ones you are not sure of.
3. One list with `track.set`, `folder.add` and `track.move`.

Do not remove empty or muted tracks without asking.

**Do, for files**
1. `project.unused_audio`. Say how many files and how much space.
2. `project.clean_up`. Wren opens its window with the list, and the user moves the files to the Recycle
   Bin. You cannot do it for them. Before phase 4, they choose
   **File > Project folder > Clean up project folder...** themselves.

### Files are missing

*"My project says files are missing."* · Phase 2

1. `project.check` gives their names and where they used to be.
2. Ask where the files might be now: another drive, an old folder.
3. `project.find_missing` with that folder.
4. If one file fits, `project.relink`. If several do, show them with their folders and ask.
5. Then offer `project.collect`, which copies files from outside into the project, so that it does not
   happen again.

`does_not_match` means the length, sample rate or channels are different, so it is probably another file.
Do not force it.
