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
  you, and a rock-show surprise when you reach your goal.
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
| **Timeline** | Import by dialog or drag and drop. Move, copy, trim, split and slip items, fades, volume per item. Snap to grid, loop selection, markers, zoom, scrollbars, any number of tracks. A file with more than two channels can have them all mixed to stereo, or play its first two. A file longer than five minutes is played from disk. |
| **Mixing** | Volume, balance, mute, solo, meters with clip lamps, a master bus. Any track can be a bus: play other tracks into it, or send copies to it from before or after their faders. Another track can drive the built-in compressor, or a plugin's sidechain input, for ducking. |
| **Built-in effects** | Gain, parametric EQ, high-pass and low-pass filter, compressor, limiter, delay (tempo sync, ping-pong), reverb. As many as you like on each track and on the master. |
| **Plugins** | VST3 and CLAP effects with their own windows. Their settings are saved in the project and used in export, and Undo takes changes to them back. Delay added by a plugin is compensated, so tracks stay in time. |
| **Audio** | Windows audio in shared or exclusive mode, or ASIO drivers for low delay. The reported delay is shown in Audio settings, and a button there opens an ASIO driver's control panel. Wren says so if the driver stops asking for audio. |
| **Recording** | Arm tracks, pick mono or stereo inputs, software monitoring, a click. Takes are 32-bit float WAV files. They are lined up using the delay the driver reports; if they land late, set **Recording offset** in Audio settings. |
| **Practice** | A metronome from 20 to 300 BPM with time signatures, 8ths, triplets and 16ths, an accented first beat, three sounds and tap tempo. The **Speed Trainer** raises the tempo every few bars or seconds up to your target, then holds there. Reach it and Wren celebrates with a quote from a great guitarist. Play through a track's effects along with the click. |
| **Export** | WAV (16-bit, 24-bit or 32-bit float), FLAC (16 or 24-bit) or MP3 (128 to 320 kbps), at the sample rate you choose (MP3: 32, 44.1 or 48 kHz), for the whole song or the loop, with effect tails. |
| **Projects** | Readable `.wren` files, safe saving, 200 levels of undo. When you open Wren, it offers to reopen your last project. |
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

Wren points at your audio files where they are and does not copy them. To keep a
song in one folder, put the audio there before you import it.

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

**No sound?** Check that **R** and **Mon** are on, that the **M** button on the
track is *off* (M means mute), and try the other inputs under **In**. Check the
gain knob on your interface too.

Windows audio also works, but in its usual shared mode the delay is noticeable
when you play live. Without an ASIO driver, tick **Exclusive (less delay)** under
**Windows audio** in Audio settings and pick a small **Buffer size**. While Wren
runs that way, no other program can play through the same device.

**Driver settings.** With the driver running, **Options > Audio settings > Open
control panel** shows its own window, for things like buffer size. Leave Wren's
**Buffer size** on the driver's own setting, or Wren's choice replaces the
panel's. Wren restarts the driver when the driver asks for it. If a change has no
effect, or sound stops, press **Apply** there.

### Practise

1. Press **Ctrl+P** to open Practice.
2. Set the tempo, time and feel. **Space** starts and stops the click, **+** and
   **−** change the tempo, **T** taps it.
3. For speed work, switch on the **Speed Trainer**: set a start tempo, a target,
   and how fast to climb.
4. To hear your guitar here, pick your track under **Guitar**, then click the **R**
   button and **Mon**.

### Shortcuts

**Help > Shortcuts and mouse** shows them all, and **Options > Keyboard
shortcuts** changes them. Copy, cut, paste, Esc and the mouse gestures stay as they
are. These are the keys Wren starts with:

| Keys | Action |
|---|---|
| Space / Enter | Play or stop / pause |
| Ctrl+R | Record armed tracks |
| R | Loop playback on or off |
| S | Split at the edit cursor |
| M | Add a marker |
| Ctrl+T | New track |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+M | Show or hide the mixer |
| Wheel / Alt+wheel | Zoom / scroll sideways |
| Ctrl+P | Switch between Arrange and Practice |

## What it cannot do yet

- **A plugin that crashes while in use closes Wren.** Only the search for plugins
  runs in separate processes.
- Autosave runs every 30 seconds, so a crash can lose the latest changes. A take
  still being recorded is not part of the recovery copy.
- **No MIDI or virtual instruments.** VST3 and CLAP *effects* only; no VST2.
- No folder tracks, automation, takes and comping, or time-stretching.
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

288 automated tests run without a sound card: sample-exact checks of editing and
mixing, the real editor driven by simulated mouse and keyboard, the recorder fed
with generated audio, and test VST3 and CLAP plugins that are loaded, changed,
saved, reopened and exported.

On Windows 11, live guitar over ASIO works with a Focusrite Scarlett Solo and
Neural DSP Archetype Nolly X, and eight installed VST3 effects processed audio in
command-line export. Found a problem?
[Open an issue](https://github.com/SanX4/Wren-DAW/issues).

## Build it yourself

You need Rust 1.100 or newer and the MSVC build tools with the Windows SDK.

```powershell
cargo run --release --bin wren
```

That build uses Windows audio only. ASIO is a build option:

```powershell
cargo run --release --bin wren --features asio
```

The ASIO build also needs `libclang` from [LLVM](https://llvm.org/) and
Steinberg's ASIO SDK. If you do not set `CPAL_ASIO_DIR`, the `asio-sys` build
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
