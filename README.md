<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/logo/png/wren-horizontal-violet-1360.png">
    <img src="docs/logo/png/wren-horizontal-deep-violet-1360.png" alt="Wren" width="420">
  </picture>
</p>

<p align="center">
  <b>A small, free multitrack studio and practice room for guitarists.</b><br>
  Plug in, load your amp sim, play. Then turn on the Speed Trainer and get faster.
</p>

<p align="center">
  <a href="https://github.com/SanX4/Wren-DAW/releases/latest"><b>Download for Windows</b></a>
  &nbsp;·&nbsp; <a href="#how-to-use-it">How to use it</a>
  &nbsp;·&nbsp; <a href="#features">Features</a>
  &nbsp;·&nbsp; <a href="#what-it-cannot-do-yet">Limits</a>
</p>

![The Wren editor: three tracks on a timeline with the mixer below](docs/screenshots/arrange.png)

## Why Wren

Some days you only want to play. Wren is a music workstation that stays out of the
way: one window, one kind of track, and a practice room one key press away.

- **Light.** One program, about 11 MB, written in Rust.
- **Your own sounds.** It runs your VST® 3 and CLAP effect plugins, such as amp
  sims, in their own windows.
- **Low delay.** With your interface's ASIO® driver you can play through those
  plugins live.
- **Made for practice.** A metronome with a Speed Trainer that raises the tempo for
  you, and a rock-show surprise when you reach your goal. Open a song, loop the
  hard part and play it slower at the same pitch, then record yourself over it.
- **Free and open.** No account, no licence key. The source is all here.

<p>
  <img src="crates/ld-app/assets/vst-compatible.png" alt="VST Compatible" width="120">
  &nbsp;
  <img src="crates/ld-app/assets/asio-compatible.png" alt="ASIO Compatible" width="120">
</p>

It is young (still before version 1.0) and does less than a big studio program. Please read
[what it cannot do yet](#what-it-cannot-do-yet).

## Screenshots

| Effects on any track | Practice room with the Speed Trainer |
|---|---|
| ![The compressor in a track's effect window](docs/screenshots/effects.png) | ![The Practice screen while the Speed Trainer raises the tempo](docs/screenshots/practice.png) |

## Features

| Area | What you get |
|---|---|
| **Timeline** | Import by dialog or drag and drop. Move, copy, trim, split and slip items, fades, volume per item. Snap to grid, loop selection, markers, zoom, scrollbars, any number of tracks. A file with more than two channels can have them all mixed to stereo, or play its first two. A file longer than five minutes is played from disk. Stretch an item to play it from a quarter speed to four times as fast at the same pitch, or move its pitch by up to two octaves at the same speed. |
| **Mixing** | Volume, balance, mute, solo, meters with clip lamps, a master bus. Any track can be a bus: play other tracks into it, or send copies to it from before or after their faders. Folder tracks hold other tracks, which play into the folder, and close to hide them; folders can hold folders. Another track can drive the built-in compressor, or a plugin's sidechain input, for ducking. |
| **Automation** | Volume, pan and send levels, the master's volume and the settings of the built-in effects can change as the song plays. Draw points in a lane under the track; the fader still turns the whole track up or down. Heard when playing and in export. |
| **MIDI** | Draw notes in a piano roll, play and record them from a MIDI keyboard, or import `.mid` files. Move, lengthen, copy and paste notes, and set how hard each one plays. The built-in synth plays them, or any VST3 or CLAP instrument. |
| **Built-in effects** | Gain, parametric EQ, high-pass and low-pass filter, compressor, limiter, delay (tempo sync, ping-pong), reverb. As many as you like on each track and on the master. |
| **Plugins** | VST3 and CLAP effects and instruments with their own windows. Their settings are saved in the project and used in export, and Undo takes changes to them back. Delay added by a plugin is compensated, so tracks stay in time. Each plugin runs in its own process, so one that crashes goes quiet instead of closing Wren. |
| **Audio** | Windows audio in shared or exclusive mode, or ASIO drivers for low delay. The reported delay is shown in Audio settings, and a button there opens an ASIO driver's control panel. Wren says so if the driver stops asking for audio. |
| **Recording** | Arm tracks, pick mono or stereo inputs, software monitoring, a click, a count-in of one to four bars, punch-in. Recordings are 32-bit float WAV files. They are lined up using the delay the driver reports, and you can measure what that leaves out with a loopback cable. |
| **Takes and comping** | Record over a part and both versions are kept as takes, in lanes under the track. With a loop on, each time round the loop is a take. Drag across a take to play that part of it; Wren crossfades the pieces where they meet. |
| **Practice** | A metronome from 20 to 300 BPM with time signatures, 8ths, triplets and 16ths, an accented first beat, three sounds and tap tempo. The **Speed Trainer** raises the tempo every few bars or seconds up to your target, then holds there. Reach it and Wren celebrates with a quote from a great guitarist. Play through a track's effects along with the click. |
| **Record idea** | One button, **Record idea**, saves a riff before you forget it: it arms a track with the input and effects you used last time, turns monitoring on, starts recording at once and names the file by the date and time, such as `Idea 2026-12-12 14-30`. It is in the toolbar and on the Practice screen, and Ctrl+Shift+R presses it. |
| **Loop and slow a song** | Open a song file on the Practice screen and see its waveform. Drag out the hard part and it loops. Play it at 50, 60, 70, 80, 90 or 100 percent, or any speed from 25 to 200, and the pitch stays the same. Keep up to 12 named loops for each song; they are saved with the project. Record yourself over the loop with the guitar track's effects: each time round is a take. |
| **Export** | WAV (16-bit, 24-bit or 32-bit float), FLAC (16 or 24-bit) or MP3 (128 to 320 kbps), at the sample rate you choose (MP3: 32, 44.1 or 48 kHz), for the whole song or the loop, with effect tails. |
| **Projects** | Readable `.wren` files, safe saving, 200 levels of undo. Imported audio is copied into the song's folder, **Collect files** gathers audio from elsewhere, and files that have gone missing can be found again. When you open Wren, it offers to reopen your last project. |
| **Autosave** | Every 30 seconds Wren keeps a recovery copy of unsaved work, apart from your project file. If Wren closes without warning, it offers the work back the next time it starts. |
| **Shortcuts** | Give actions your own keys in **Options > Keyboard shortcuts**. Menus and hints show the keys you chose. |

If you know REAPER, the way of working and many shortcuts will feel familiar. Wren
is separate software with its own code. It is not affiliated with or endorsed by
Cockos, the makers of REAPER.

## Download and install

Get Wren from the [latest release](https://github.com/SanX4/Wren-DAW/releases/latest).
There are two editions of the same program:

| Edition | File | Choose it if you want |
|---|---|---|
| **Setup** (recommended) | `Wren-<version>-windows-x64-setup.exe` | A Start menu entry, `.wren` files that open in Wren, and an uninstaller. No administrator rights needed. |
| **Portable** | `Wren-<version>-windows-x64-portable.zip` | Nothing installed. Unzip it, also onto a USB drive, and run `wren.exe`. |

The **setup** keeps your settings in `%APPDATA%\Wren` and puts demo songs and
unsaved recordings in `Documents\Wren`. Uninstalling leaves both, so your work
stays. The **portable** edition keeps them in the `Data` and `Projects` folders
beside the program for as long as `portable.txt` is there. Keep it somewhere you
can write to. Plugins you load may keep their own settings elsewhere.

You need **64-bit Windows 10 or 11**; Wren has been tried on Windows 11 only. The
files are not code-signed, so Windows SmartScreen may say it does not recognise
them. Each release has a `SHA256SUMS.txt` so you can check your download:

```powershell
Get-FileHash .\Wren-*-setup.exe -Algorithm SHA256
```

If the result matches and you choose to run it, click **More info**, then
**Run anyway**. What changed in each version is in the [changelog](CHANGELOG.md).

## How to use it

### Hear something in one minute

1. Choose **File > Open demo project**. Wren makes a three-track song in
   `Documents\Wren` (in its `Projects` folder if it is the portable edition).
2. Press **Space** to play and stop.
3. Click **FX** on a track to change its effects.

### Make your own song

1. Press **Ctrl+T** for a new track.
2. Drag an audio file onto it, or press **Insert**.
3. Drag items to move them and drag their edges to trim them. Drag a top corner for
   a fade. Press **S** to split at the edit cursor.
4. Press **Ctrl+S** to save, and **Ctrl+Alt+R** to export a WAV, FLAC or MP3 file.

### Keep a song's audio with the song

A saved song keeps its audio in the `audio` folder beside its `.wren` file. Give
each song a folder of its own, and moving that folder moves the whole song.

- **Imports are copied** there. In a song you have not saved yet, they are copied
  when you first save it, and so are takes recorded before then. **Save as** into
  another folder copies the audio there too. Your original files stay where they
  are.
- To use files where they are instead, untick **Options > Copy imported audio into
  the project folder**.
- **File > Collect files** copies in all the audio the song plays from elsewhere,
  including takes, and saves.
- **Missing files** are listed when you open a song. **Find...** picks a file for
  one of them, and also takes any others beside it that match. **Search a
  folder...** looks by name in a folder and the folders in it, and takes a file
  only if its length and format match. **File > Missing files...** brings the
  list back, and Undo takes a choice back.

### Play your guitar through an amp sim

You need an audio interface, headphones and a VST3 or CLAP effect plugin.

1. **Options > Audio settings:** choose **ASIO**, pick your interface's own ASIO
   driver and press **Apply**.
2. Press **Ctrl+T** for a new track.
3. Click **FX** on it, choose **+ Add effect > Plugins**, and pick your amp
   sim. Its window opens.
4. Click the **R** button on the track to arm it. (The R *key* does something
   else: it turns looping on and off.)
5. Click **In** and pick the input your guitar is plugged into.
6. Switch on **Mon**. Use headphones, so the microphone or speakers do not feed
   back.

**No sound?** Once a track is armed, Wren writes beside its name what is in the
way, such as **Mon off**, **Muted** or **Rates differ**; point at the words for
more. The **Practice** screen says the same in full. If the input and output run
at different sample rates (say 44.1 kHz and 48 kHz), set both to one rate in
Windows sound settings and press **Apply** in Audio settings. If Wren shows
nothing, open **Options > Input levels**.

**Input levels** shows a meter for every input, with or without a track armed.
Pluck a string and click the input that moves to give it to your track. It also
says when the signal arrives very low, or so loud that it hits full scale and
distorts: set that with the gain knob on your interface.

**The delay figure** at the bottom right is what the drivers report, not a
measurement: from input to output once an input is open (**delay**), and the
output alone before that (**out**). Wireless headphones add delay that Wren
cannot see, so play live through wired headphones on your interface.

Windows audio also works, but in its usual shared mode the delay is noticeable
when you play live. Without an ASIO driver, tick **Exclusive (less delay)** under
**Windows audio** in Audio settings and pick a small **Buffer size**. While Wren
runs that way, no other program can play through the same device.

**Driver settings.** With the driver running, **Options > Audio settings > Open
control panel** shows its own window, for things like buffer size. Leave Wren's
**Buffer size** on the driver's own setting, or Wren's choice replaces the
panel's. Wren restarts the driver when the driver asks for it. If a change has no
effect, or sound stops, press **Apply** there.

**A plugin crashed?** Wren keeps running and that plugin goes quiet. Its effect
window says it stopped; press **Restart** there to load it again with its
settings. If a plugin misbehaves in its own process, tick **Run inside Wren** in
its effect window. That applies to every copy of that plugin, and a crash of a
plugin run that way closes Wren.

### Line up your recordings

Wren places a take using the delay your audio driver reports. If takes still land
late or early, measure the difference once for your setup. You need a cable from
an output of your interface to one of its inputs; a guitar cable works.

1. Open **Options > Audio settings** and press **Calibrate...**. Check that the
   **Setup** shown plays through your interface.
2. Switch your speakers off, take your headphones off, and switch off the
   interface's direct monitoring. Leave its output volume up.
3. Plug the cable in, say which input it goes into, and press **Start**. Wren
   plays short clicks three times over, which takes about ten seconds.
4. Press **Use it**, then unplug the cable before you close the window.

The figure is kept for that setup: its driver type, devices and sample rate, and
with ASIO or exclusive mode its buffer size. You can also type it there by hand.
Your song is not heard while the window is open.

### Get ready before a recording starts

Choose **Count-in** in the toolbar, beside **Click**: **1 bar**, **2 bars** or
**4 bars**. Then when you press record with the song standing still, Wren plays
that many bars of clicks, with a higher one on the first beat, and the clock
counts the beats of each bar (**Count-in 3**, with **bar 1/2** when there is more
than one). Nothing is recorded and the song does not
move until the last click is over, so your first note lands on the beat. The
clicks follow the project's tempo and time signature, and you hear them even with
**Click** off. Pressing stop during the count-in records nothing. Recording from
the middle of playing, with the song already running, starts at once. The choice
is kept for next time.

### Record an idea in one press

Press **Record idea** (in the toolbar, in the **Track** menu, at the top of the
Practice screen, or **Ctrl+Shift+R**). Wren does the rest:

- If a track is armed already, it records on that one.
- Otherwise it arms the track called **Idea**, or makes it (a new project's
  empty **Track 1** is renamed **Idea**). A new **Idea** track gets the input and
  effects of the last audio track you recorded on, copied. It has monitoring on,
  so you hear yourself.
- Recording starts at once, after the count-in if you set one. The file is called
  `Idea 2026-12-12 14-30.wav` (a number follows if that minute is taken) and goes
  in the project's `audio` folder. Each new idea goes after the earlier ones on
  the **Idea** track.
- Press the button, **Ctrl+Shift+R** or **Ctrl+R** again to stop.

A project you open never has a track armed, so a file cannot switch your input
on by itself: pressing the button is the yes. If the input cannot be opened, for
example because its sample rate does not fit the output's, a message above the
transport bar says why and nothing is recorded. Instrument tracks record notes and are not
used for ideas.

### Fix a mistake without recording it all again (punch-in)

1. Drag in the ruler over the part you want to redo.
2. Click **Punch** in the toolbar. The mark turns red, with **In** and **Out**
   flags and a red tint down through the tracks, and a message says which bars
   are marked.
3. Arm the track and press record. The song plays from two bars before the mark,
   so you can play along, and the clock counts the beats left to it
   (**Punch in 4**). Inside the mark the track's old recording is silent, and
   you hear only yourself.
4. Recording stops by itself just after the mark.

Only the marked part is replaced, and the old version is kept as a take in case
you like it better. Pressing stop before the mark changes nothing; stopping
inside it replaces that far. The loop does not go round during a punch-in. Punch
works on audio tracks: turn it off to record notes on an instrument track.
**Record idea** and the song on the Practice screen ignore it.

### Record several takes and keep the best parts

1. Arm a track and record a part. Record it again over the same place, as often
   as you like. Or set a loop (drag in the ruler, press **R**) and record: each
   time round the loop is a take.
2. The takes show in lanes under the track. The parts that play are drawn in
   the track's colour.
3. Drag across a take to play that part of it, or click a take to play all of
   it there. **Use** plays a take everywhere, **X** deletes it.
4. When you are happy, right-click the track and choose **Crop to comp** to keep
   only what plays. **Takes** on the track hides and shows the lanes.

### Group tracks in folders

1. Right-click a track and choose **Folder > Put in a new folder**. Or drag a
   track's header (an empty part of it, or its name) onto a folder track.
2. The tracks in a folder are indented under it and play into it, so the
   folder's fader and effects work on all of them, like a bus.
3. The arrow beside a folder's name closes it to hide its tracks. Drag a track
   between other tracks to move it, or use **Folder > Move out of folder**.
4. **Folder > Make an ordinary track** ends a folder and keeps its tracks.

### Change an item's speed or pitch

1. Hold **Alt** and drag an item's right edge. The same audio plays slower or
   faster to fill the new length, at the same pitch.
2. Or right-click the item and open **Speed and pitch** to type a speed (`2x`
   is twice as fast and half as long) or a pitch in semitones. **Item
   properties** (F2) has the same fields.
3. While Wren makes the new version, the item says *stretching...* and is
   silent for a moment. **Normal speed and pitch** in the same menu puts it
   back.

### Play notes with an instrument

1. Right-click an empty part of a track's lane and choose **Insert MIDI item**.
   The track gets the built-in synth, and the piano roll opens.
2. Click in the piano roll to add a note. Drag a note to move it, or its right
   end to lengthen it. Drag across empty space to select notes, and press
   **Delete** to remove them; right-click a note to delete just that one.
   **Ctrl+C** and **Ctrl+V** copy and paste notes. Drag up and down in the
   **Velocity** lane to set how hard notes play.
3. Double-click a MIDI item to open its notes again.
4. To use a plugin, open the track's menu and choose **Instrument**. The same
   menu goes back to the synth.
5. To play a MIDI keyboard, choose it as **MIDI input** in **Options > Audio
   settings** and arm the track (its **R** button). Recording puts what you play
   in a new MIDI item.
6. **File > Insert audio files** also takes `.mid` files: each part of the file
   becomes a track with the synth.

### Change volume, pan or an effect over time

1. Right-click a track and choose **Automation**, then tick what should change,
   such as **Volume**. A lane opens under the track. For the master, right-click
   an empty part of the timeline and choose **Master automation**. In an effect
   window, **A** beside a setting opens its lane.
2. Click in the lane to add a point, and drag a point to move it. Hold **Shift**
   to ignore the grid. Right-click a point to delete it.
3. The setting follows the line from point to point. The track's fader and pan
   knob still work: they move the whole line up or down.
4. **X** on the lane hides it; its points still play. Right-click the lane for
   **Delete all points**.

### Practise

1. Press **Ctrl+P** to open Practice.
2. Set the tempo, time and feel. **Space** starts and stops the click, **+** and
   **−** change the tempo, **T** taps it.
3. For speed work, switch on the **Speed Trainer**: set a start tempo, a target,
   and how fast to climb.
4. To hear your guitar here, pick your track under **Guitar**, then click the **R**
   button and **Mon**.

### Loop and slow down a song

1. On the Practice screen, drop a song file on the window, or press **Open a
   song...** in the **Song** part. The whole song shows as a waveform and loops.
2. Drag across the waveform to pick the part to practise. Drag the edge of the
   violet part to adjust it, scroll over the waveform to zoom, and double-click
   to take the whole song again. The **Part** boxes take exact times such as
   `1:05.3`.
3. Pick a speed: **50%** to **100%**, or type any speed from 25 to 200 in the
   **other** box. The
   pitch stays the same. For a moment after a change the loop says *Slowing the
   loop down...*; then **Play loop** (or **Enter**) plays it round and round.
4. **+ New loop** keeps this loop and starts another from it. Click a loop's
   name to use it. **Rename** (or a double-click on the name) renames it, and
   **Delete loop** removes it; undo brings it back.
5. To record yourself over it, pick your guitar track under **Guitar** and press
   **Record**, under the waveform. If no track is armed, Record arms that one
   first. Each time round the loop is a take: open the Arrange screen to pick
   the best parts.
6. The loops and the speed are saved with the project and are back when you open
   it again.

The song plays on a track of its own, as one item, from the start of the
timeline, and the timeline's loop is set to the loop you picked. Practising in
a project of its own keeps your other work out of the way.

### Shortcuts

**Help > Shortcuts and mouse** shows them all, and **Options > Keyboard
shortcuts** changes them. Copy, cut, paste, Esc and the mouse gestures stay as they
are. These are the keys Wren starts with:

| Keys | Action |
|---|---|
| Space / Enter | Play or stop / pause |
| Ctrl+R | Record armed tracks |
| Ctrl+Shift+R | Record an idea: arm a track and record at once |
| R | Loop playback on or off |
| S | Split at the edit cursor |
| M | Add a marker |
| Ctrl+T | New track |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+M | Show or hide the mixer |
| Wheel / Alt+wheel | Zoom / scroll sideways |
| Ctrl+P | Switch between Arrange and Practice |
| Enter (Practice) | Play or stop the song's loop |

## What it cannot do yet

- A plugin that crashes or stops responding stays quiet until **Restart**.
  Restart gives it the settings last read from it, which are read half a second
  after a change, so a change made just before the crash is lost. One that stops
  responding drops out for two seconds before Wren cuts it off.
- Each plugin in its own process uses a little more CPU than inside Wren, and
  its window is a window of its own that can go behind Wren's. A plugin set to
  **Run inside Wren** closes Wren if it crashes. `wren-cli` runs plugins inside
  itself.
- Autosave runs every 30 seconds, so a crash can lose the latest changes. A take
  still being recorded is not part of the recovery copy.
- Wren never removes a file from a song's `audio` folder, so copies and takes the
  song no longer plays stay there. Songs saved in one folder share its `audio`
  folder. There is no single-file package of a song.
- A missing file that has been renamed is found only by picking it yourself.
  A found file stays where it is until **Collect files**. Files that a plugin
  loads itself, such as a sampler's sounds, are not collected.
- Calibration is started by hand, once for each audio setup; changing the setup
  does not start it. It does not move takes already recorded, and it does not
  apply to notes recorded from a MIDI keyboard. A setting changed on the
  interface or in its driver that is not part of the setup's name keeps the old
  figure.
- MIDI is notes and how hard they are played. There is no sustain pedal, pitch
  bend, controllers or program changes, from a keyboard or in files. One MIDI
  input works at a time, and it plays only armed tracks with an instrument.
  Recording round a loop puts every time round in one item. A `.mid` file's
  tempo changes set when its notes play; an empty project takes its first
  tempo. MIDI items are not stretched or faded, and a note that starts before
  an item's start is not heard.
- The built-in synth is one simple sound: four wave shapes, an envelope and a
  brightness control. There is no sampler. No VST2.
- Speed and pitch are set for a whole item, from 0.25x to 4x and up to 24
  semitones either way. Items do not follow a change of tempo, and there are no
  markers to stretch one part of an item. After a change, an item is silent
  until its new version is made. Comping puts the pieces of takes in at normal
  speed and pitch.
- A project holds one practice song. Opening another replaces it and its loops
  (the same file again keeps its loops). A loop is at least half a second long,
  and a song keeps up to 12 loops. Opening a song sets the timeline's loop to
  it, and anything else in the project plays along with the song. The song's
  speed is set by hand: unlike the click, it has no Speed Trainer yet. A project
  with a practice song is saved in a newer file format, which earlier versions
  of Wren refuse to open.
- Only one track is dragged at a time. A closed folder does not show the items
  of the tracks inside it. The mixer lists every track, closed folders' too.
- Automation is drawn with the mouse. Moving a fader or knob while playing does
  not record it. Points are joined by straight lines. Plugin settings cannot be
  automated, nor can the switches and lists of the built-in effects, such as the
  filter's type. Automation stays where it is when items are moved. A setting
  glides to a new value over a few milliseconds, as it does when a fader moves.
- Takes are made only by recording. A take's own lane cannot be edited: its
  pieces are moved, trimmed and faded once they are in the track. Each track is
  comped on its own, so two tracks recorded together, such as two microphones on
  one guitar, are comped one at a time. Deleting a take leaves the parts of it
  that play.
- Undo covers the changes a plugin reports, such as turned knobs. What a plugin
  changes without reporting it is saved but not undone. Ctrl+Z works in Wren's
  own window, not in a plugin's.
- A sidechain key is taken after its track's effects and before its fader, pan,
  mute and solo; there is no choice of another point. Of the built-in effects
  only the compressor takes a key. Turning a VST3 plugin's sidechain on or off
  loads the plugin again, which takes as long as adding it.
- A key that goes through more plugin delay than the audio it drives reaches the
  effect late by the difference.
- Sends are stereo and have a level but no pan of their own.
- A CLAP plugin that asks to be restarted, as some do when their delay changes,
  is restarted only when it is loaded again, such as when the project is opened.
- An export gives a CLAP plugin two seconds after the end to ring out, as CLAP
  plugins cannot tell Wren how long they need.
- A file of up to five minutes is held in memory, about 23 MB per minute of
  stereo at 48 kHz. A longer one is copied to the Windows temporary folder and
  played from there; the copy takes that much disk space per minute for as long
  as the project is open.
- Export builds the whole mix in memory before writing it, about 23 MB per minute
  at 48 kHz, and takes at most three hours. Wren plays in mono or stereo.
- ASIO uses one driver for both input and output, and its control panel opens only
  while Wren is running that driver. When a driver stops asking for audio without
  asking to be restarted, Wren says so but does not restart it by itself.
- FLAC and MP3 export use the encoders that come with Windows. Windows N editions
  need Microsoft's Media Feature Pack for them; WAV export works without it.
- In exclusive mode Wren plays at a rate and sample format the device itself
  accepts. If the device is busy or does not allow exclusive mode, Wren says so
  and plays nothing rather than switching to shared mode. When the device is
  unplugged or changed, Wren says so and does not reopen it by itself.
- Windows only.

## Testing

394 automated tests run without a sound card: sample-exact checks of editing and
mixing, the real editor driven by simulated mouse and keyboard, the recorder fed
with generated audio, and test VST3 and CLAP plugins that are loaded, changed,
saved, reopened and exported, also in their own processes, where one is made to
crash and is restarted.

On Windows 11, live guitar over ASIO works with a Focusrite Scarlett Solo and
Neural DSP Archetype Nolly X, and eight installed VST3 effects processed audio in
command-line export. Found a problem?
[Open an issue](https://github.com/SanX4/Wren-DAW/issues).

## Build it yourself

You need Rust 1.100 or newer, the MSVC build tools with the Windows SDK, and
`libclang` from [LLVM](https://llvm.org/), which the time-stretching library
needs to build.

```powershell
cargo run --release --bin wren
```

That build uses Windows audio only. ASIO is a build option:

```powershell
cargo run --release --bin wren --features asio
```

The ASIO build also needs Steinberg's ASIO SDK. If you do not set `CPAL_ASIO_DIR`, the `asio-sys` build
script downloads the SDK by itself. If a tool is not found, copy
[`.cargo/config.toml.example`](.cargo/config.toml.example) to
`.cargo/config.toml` and set your paths. The SDK has its own licence terms: read
the `LICENSE.txt` inside it.

Run the tests with `cargo test --workspace`.

### Make the downloads

With what the ASIO build needs and [Inno Setup](https://jrsoftware.org/isinfo.php)
6.6 or newer (6.7.3 was used), this builds the setup, the portable zip and
`SHA256SUMS.txt` into `target\dist\release`:

```powershell
powershell -ExecutionPolicy Bypass -File installer\package.ps1
```

The setup is described in [installer/wren.iss](installer/wren.iss). Its pictures
come from `installer/make_images.py` (Python with Pillow).

### Command line

```powershell
cargo run --release --bin wren-cli -- render song.wren mix.wav --bits 24
```

The name decides the format: `mix.flac` takes `--bits 16` or `24`, and `mix.mp3`
takes `--kbps`.

Also `plugins [--rescan]`, `demo <folder>`, `devices` and
`check-audio [--asio DRIVER | --exclusive] [--buffer SAMPLES] [--input]`.

### Layout

| Folder | Contents |
|---|---|
| `crates/ld-core` | Project model, editing, undo, project files. No audio or UI code. |
| `crates/ld-media` | Decoding, mixing down, resampling, working copies of long files, waveform peaks, writing WAV, FLAC and MP3. |
| `crates/ld-dsp` | Effects and their parameter table. |
| `crates/ld-engine` | Real-time mixing, export, recording, devices. |
| `crates/ld-vst` | VST3 and CLAP plugins: finding them, running them, their settings and windows. |
| `crates/ld-app` | The editor (egui) and the command-line tool. |
| `installer` | The Windows setup, the portable edition's files and the packaging script. |
| `vendor/soundcraft` | VST3 and CLAP host code from SoundCraft. See [what it is and what changed](vendor/soundcraft/VENDORED.md). |

See [architecture](docs/architecture.md) for how they fit together and where new
features go, the [roadmap](docs/roadmap.md) for what comes next, and the
[logo kit](docs/logo/README.md). The `ui-test` build feature saves a picture of the
app's own window; its options are listed at the top of
`crates/ld-app/src/ui/screenshot.rs`.

*Wren was called LightDAW while it was being made: `.ldaw` projects still open.*

## License

Wren is free software under the **[GNU General Public License, version 3](LICENSE)**
(GPL-3.0-only). Copyright © 2026 SanX4. You may use, study, share and change it. If
you share it, changed or not, you must pass on the same freedoms and the source
code. It comes with **no warranty**. The music you make with it is yours.

GPL version 3 was chosen because the released program includes ASIO support, and
Steinberg offers its ASIO SDK under GPL version 3 as one of its two licences.

- The VST3 and CLAP host code in `vendor/soundcraft` comes from
  [SoundCraft](https://github.com/storytold/soundcraft) and stays under its own
  [MIT](vendor/soundcraft/LICENSE-MIT) or
  [Apache-2.0](vendor/soundcraft/LICENSE-APACHE) licence.
- Every library and font in the release, with its licence, is listed in
  [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
- The licence does **not** give any right to use the guitarists' names, quotes or
  likenesses in the Practice celebration. They belong to their owners. The quotes
  are as sourced on Wikiquote. None of these people is connected with Wren or has
  endorsed it.

## Trademarks

ASIO is a registered trademark of Steinberg Media Technologies GmbH. VST is a
registered trademark of Steinberg Media Technologies GmbH. REAPER is a trademark of
Cockos Incorporated. Other product names belong to their owners and are used only
to say what Wren works with.
