<p align="center">
  <img src="brand/png/wren-app-icon-256.png" width="128" height="128" alt="Wren icon: a small violet bird with its tail up, whose body is a guitar pick">
</p>

<h1 align="center">Wren DAW</h1>

<p align="center">
  <b>A free, open-source DAW for guitarists: a multitrack studio and practice room, written in Rust.</b><br>
  Plug in, load your amp sim, play. Then slow the hard part down until you have it.
</p>

<p align="center">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-b7410e?style=flat-square&logo=rust">
  <img alt="Windows 10 and 11, 64-bit" src="https://img.shields.io/badge/Windows%2010%20%C2%B7%2011-x64-2f7bf5?style=flat-square">
  <img alt="License: GPL-3.0-only" src="https://img.shields.io/badge/license-GPL--3.0--only-3a3a3a?style=flat-square">
  <br>
  <a href="https://github.com/SanX4/Wren-DAW/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/SanX4/Wren-DAW?style=flat-square&label=release&color=5b47d6"></a>
  <a href="https://github.com/SanX4/Wren-DAW/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/SanX4/Wren-DAW/total?style=flat-square&color=5b47d6"></a>
  <a href="https://github.com/SanX4/Wren-DAW/actions/workflows/checks.yml"><img alt="Checks" src="https://img.shields.io/github/actions/workflow/status/SanX4/Wren-DAW/checks.yml?style=flat-square&label=checks"></a>
  <a href="https://rustyard.store/apps/wren/"><img alt="Listed on Rustyard" src="https://rustyard.store/badge.svg"></a>
</p>

<p align="center">
  <a href="https://github.com/SanX4/Wren-DAW/releases/latest"><b>⬇ Download for Windows</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#everything-in-the-box">Everything in the box</a> ·
  <a href="#careful-with-your-recordings">Your recordings</a> ·
  <a href="#under-the-hood">Under the hood</a> ·
  <a href="#build-from-source">Build</a>
</p>

<br>

<p align="center">
  <a href="docs/video/wren-1.0.mp4?raw=true"><img src="docs/images/wren-1.0.webp" alt="Moving preview of the Wren 1.0 video: a recording's waveform grows as it is played, the sidebar slides between Track, Item and Song, the accent colour changes, and the window slides from Arrange to Practice" width="100%"></a>
  <br>
  <a href="docs/video/wren-1.0.mp4?raw=true"><b>⬇ Download the Wren 1.0 video with sound</b></a> <sub>(MP4, 38 seconds, 5.3 MB; filmed in the real app)</sub>
  <br>
  <sub><a href="docs/video/wren-ad.mp4?raw=true">The first Wren video</a> (MP4, 31 seconds, 6.4 MB; the app is redrawn for it)</sub>
</p>

<br>

<p align="center">
  <img src="docs/images/arrange.png" alt="The Wren editor: drum, bass and pad tracks on a timeline with markers, the transport bar with Record idea, count-in and punch-in, the mixer below and the sidebar with an item's settings" width="100%">
  <br>
  <sub>A song on the timeline, with the mixer below and the sidebar at the right.<br>
  Every screenshot here is the real app, playing made-up demo songs.</sub>
</p>

<br>

<table>
  <tr>
    <td width="25%" valign="top">
      <h3>🎸 Made for guitarists</h3>
      A practice room one key press away: metronome, Speed Trainer, song looper and one-press idea recording.
    </td>
    <td width="25%" valign="top">
      <h3>🔌 Your own sounds</h3>
      Runs your VST® 3 and CLAP amp sims, and plays through them live with your interface's ASIO® driver.
    </td>
    <td width="25%" valign="top">
      <h3>🛡️ Safe to use</h3>
      Each plugin runs in its own process, work is autosaved, and recording over a part keeps both versions.
    </td>
    <td width="25%" valign="top">
      <h3>🎒 Install or carry</h3>
      A setup program that needs no administrator rights, or a portable folder that keeps everything inside itself.
    </td>
  </tr>
</table>

<br>

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/song.png" alt="The Practice screen with a song's waveform, the part Hard part picked out, its named loops and speed buttons with 70 percent chosen" width="100%">
      <br>
      <sub>The hard part of a song, looping at 70 percent.</sub>
      <h3>Loop it and slow it down</h3>
      Drop in a song, drag across the hard part and play it from 25 to 200 percent speed at the same pitch. Keep up to 99 named loops, let the Speed Trainer speed one up as you play it, and record yourself over them.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/practice.png" alt="The Practice screen with the metronome running at 80 BPM and the Speed Trainer set to climb to 120" width="100%">
      <br>
      <sub>The Speed Trainer on its way from 80 to 120 BPM.</sub>
      <h3>Build speed</h3>
      A metronome from 20 to 300 BPM with 8ths, triplets and 16ths. The Speed Trainer raises the tempo every few bars or seconds, and celebrates when you reach your goal.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/punch-in.png" alt="The timeline with a punch-in marked in red between In and Out flags" width="100%">
      <br>
      <sub>Two bars marked for a punch-in.</sub>
      <h3>Fix one mistake</h3>
      Mark the part, turn <b>Punch-in</b> on and play along. Only that part is replaced, recording stops by itself, and the old version is kept as a take. A count-in gets you ready.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/takes.png" alt="A bass track with three takes in lanes below it, a different part of each one playing" width="100%">
      <br>
      <sub>Three takes, with the best part of each.</sub>
      <h3>Keep the best parts</h3>
      Record a part as often as you like. Each try stays in its own lane: drag across the good bits and Wren crossfades them where they meet.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/effects.png" alt="The effect window of the drum track with the compressor's settings and sidechain choice" width="100%">
      <br>
      <sub>The compressor on a track.</sub>
      <h3>Effects and amp sims</h3>
      EQ, compressor, delay, reverb, stereo double and more are built in, and your VST 3 and CLAP plugins open in their own windows. Delay added by a plugin is compensated.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/export.png" alt="The Render to file dialog with range, file type, quality and sample rate" width="100%">
      <br>
      <sub>Exporting the song.</sub>
      <h3>Get your song out</h3>
      WAV, FLAC or MP3, the whole song or the loop, with effect tails. Tracks are rendered side by side on all your processor's threads.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/new-project.png" alt="The New project window with a name, a location, the tempo and a picture of the three folders it will make" width="100%">
      <br>
      <sub>Naming a new project.</sub>
      <h3>Every song in its place</h3>
      Name a project and it gets a folder of its own, with your imported audio, your recordings and your saves kept apart. Move the folder and the whole song goes along.
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/light.png" alt="The timeline, mixer and sidebar in the light look with a blue accent" width="100%">
      <br>
      <sub>The light look, in blue.</sub>
      <h3>Dark or light, in your colour</h3>
      Wren follows the Windows setting, or stays the way you choose in <b>Options > Appearance</b>. Six accent colours are there too.
    </td>
  </tr>
</table>

<br>

## Everything in the box

<table>
  <tr>
    <td width="33%" valign="top">
      <h4>✂️ Timeline</h4>
      Drag and drop import · move, copy, trim, split and slip · select with a box · one fader move for several tracks · fades, automatic crossfades and item volume · snap to grid · loop selection · markers · any number of tracks · stretch or pitch-shift an item · stretch markers · tempo and time signature changes
    </td>
    <td width="33%" valign="top">
      <h4>🎚️ Mixing</h4>
      Volume, balance, mute, solo · meters with clip lamps · buses and sends · folder tracks · sidechain · automation of volume, pan, sends, effects and plugin settings, drawn or written while playing
    </td>
    <td width="33%" valign="top">
      <h4>🎙️ Recording</h4>
      Mono or stereo inputs · software monitoring · click and count-in · punch-in · takes · the waveform as you play · one-press <b>Record idea</b> · loopback calibration · input levels
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h4>🎹 MIDI</h4>
      Piano roll · record from a MIDI keyboard · import <code>.mid</code> files · built-in synth with ready sounds and your own · sampler with key zones and velocity layers · sustain pedal and pitch bend · VST 3 and CLAP instruments
    </td>
    <td width="33%" valign="top">
      <h4>🔊 Audio</h4>
      ASIO drivers · Windows audio, shared or exclusive · reported delay on screen · plays long files from disk · 32-bit float recordings
    </td>
    <td width="33%" valign="top">
      <h4>💾 Projects</h4>
      Readable <code>.wren</code> files · 200 levels of undo · autosave · a tidy folder for each project · missing files finder · a song in one file to share · your own keyboard shortcuts · dark and light looks, six accent colours
    </td>
  </tr>
</table>

**Works with AI assistants.** Ask Claude, or another assistant that supports MCP, to loop the solo of a
song at 70 percent or to export a project, and it does it through `wren-cli`, on your computer.
[How to connect one](docs/GUIDE.md#let-an-ai-assistant-help).

If you know REAPER, the way of working and many shortcuts will feel familiar.

<a id="how-to-use-it"></a>

## How to use it

1. Choose **File > Open demo project** and press **Space** to hear a three-track song. **Ctrl+N** starts a project of your own.
2. To play your guitar through an amp sim: **Options > Audio settings**, choose **ASIO** and your interface's driver. Press **Ctrl+T**, add your plugin with **FX**, then arm the track with its dot, pick the input with **In** and switch on **Mon**. Use headphones.
3. Press **Ctrl+P** for the practice room.

The [guide](docs/GUIDE.md) covers recording, takes, punch-in, song practice, MIDI, automation and the shortcuts.

## Careful with your recordings

A take you cannot play again matters more than any feature.

- Recording over a part **keeps both versions**, as takes.
- Each project has **its own folder**, with your imported audio, recordings and saves kept apart. Wren removes nothing from it unless you ask **Clean up**, which moves only unused audio to the Recycle Bin, and imported files are copied, so your originals stay where they are.
- **Autosave** keeps a recovery copy of your latest changes, apart from your project file, and offers it back if Wren closed without warning.
- A plugin that **crashes is started again** instead of closing Wren.
- Opening a project **never switches your input on** by itself.
- Wren goes online only to **check for updates** when it starts, which you can switch off, and to download one when you say so.

## Download

Get Wren from the [latest release](https://github.com/SanX4/Wren-DAW/releases/latest). It needs
64-bit Windows 10 or 11.

| File | What it is |
|---|---|
| `Wren-<version>-windows-x64-setup.exe` | Installs for your user in a folder you choose, without administrator rights. Adds a Start menu entry, opens `.wren` files and has an uninstaller. Settings are in `%APPDATA%\Wren`, projects and recordings in `Documents\Wren`; uninstalling keeps both. |
| `Wren-<version>-windows-x64-portable.zip` | Unzip and run `wren.exe`, also from a USB drive. While `portable.txt` is beside it, settings and projects stay in the folder. |
| `SHA256SUMS.txt` | Checksums of the files above. |

What changed in each version is in the [changelog](CHANGELOG.md). From version 0.8.0, Wren
updates itself: when a new one is out, **Update now** downloads it and **Restart and update** puts it
in place. To come from 0.7.0 or older, install the new one by hand, once.

> [!NOTE]
> The downloads are not code-signed, so Windows SmartScreen may warn the first time you run them
> ("More info", then "Run anyway"). To check a file against `SHA256SUMS.txt`, run
> `Get-FileHash` on it in PowerShell.

> [!IMPORTANT]
> Wren has been tried on Windows 11. Keep backups of recordings you cannot make again, and please
> [report what breaks](https://github.com/SanX4/Wren-DAW/issues).

<a id="what-it-cannot-do-yet"></a>

### Known gaps

- Windows only, and no code signing.
- No VST2.
- An AI assistant cannot hear, record or use plugins.

The [full list](docs/LIMITATIONS.md) says exactly where the edges are.

## Under the hood

- **Small and native:** one program of about 17 MB, written in Rust, with an [egui](https://github.com/emilk/egui) interface.
- **Real-time engine:** the audio thread neither allocates nor waits for locks, and a test checks it.
- **Plugins apart:** each VST 3 or CLAP plugin runs in a helper process, on host code borrowed from [SoundCraft](https://github.com/storytold/soundcraft).
- **Tested without a sound card:** sample-exact checks of editing and mixing, the real editor driven by simulated mouse and keyboard, and test plugins that are loaded, saved, reopened, exported and crashed on purpose.

On Windows 11, live guitar over ASIO works with a Focusrite Scarlett Solo and Neural DSP
Archetype Nolly X.

[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) describes the layout, [`docs/DESIGN.md`](docs/DESIGN.md) the look, [`docs/DECISIONS.md`](docs/DECISIONS.md) the choices behind both, and [`ROADMAP.md`](ROADMAP.md) what comes next.

## Build from source

You need Rust 1.100 or newer, the MSVC build tools with the Windows SDK, and
`libclang` from [LLVM](https://llvm.org/), which the time-stretching library needs.

```powershell
cargo run --release --bin wren
```

That build uses Windows audio only. ASIO is a build option:

```powershell
cargo run --release --bin wren --features asio
```

The ASIO build also needs Steinberg's ASIO SDK. If you do not set `CPAL_ASIO_DIR`, the `asio-sys`
build script downloads the SDK by itself. If a tool is not found, copy
[`.cargo/config.toml.example`](.cargo/config.toml.example) to `.cargo/config.toml` and set your
paths. The SDK has its own licence terms: read the `LICENSE.txt` inside it.

To make the setup program, the portable zip and `SHA256SUMS.txt` in `target\dist\release`, with
[Inno Setup](https://jrsoftware.org/isinfo.php) 6.6 or later:

```powershell
powershell -ExecutionPolicy Bypass -File installer\package.ps1
```

Run the tests with `cargo test --workspace`. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Security

Please report vulnerabilities privately; see [SECURITY.md](SECURITY.md).

## License and credits

Wren is free software under the [GNU General Public License, version 3](LICENSE) (GPL-3.0-only),
with no warranty. Copyright © 2026 SanX4. The music you make with it is yours. Version 3 was chosen
because the released program includes ASIO support, and Steinberg offers its ASIO SDK under it.

It stands on [egui](https://github.com/emilk/egui), [CPAL](https://github.com/RustAudio/cpal),
[Symphonia](https://github.com/pdeljanov/Symphonia),
[Signalsmith Stretch](https://signalsmith-audio.co.uk/code/stretch/) and the plugin host code of
[SoundCraft](https://github.com/storytold/soundcraft). See [ATTRIBUTION.md](ATTRIBUTION.md). The
full licences of everything built in are in
[`THIRD-PARTY-LICENSES.txt`](THIRD-PARTY-LICENSES.txt), which comes with each download.

The licence does not give any right to use the guitarists' names, quotes or likenesses in the
Practice celebration. They belong to their owners; the quotes are as sourced on Wikiquote. None of
these people is connected with Wren or has endorsed it.

<p>
  <img src="crates/ld-app/assets/vst-compatible.png" alt="VST Compatible" width="100">
  &nbsp;
  <img src="crates/ld-app/assets/asio-compatible.png" alt="ASIO Compatible" width="100">
</p>

<sub>Wren is an independent project, not affiliated with or endorsed by Cockos (the makers of
REAPER) or Steinberg. ASIO is a registered trademark of Steinberg Media Technologies GmbH. VST is a
registered trademark of Steinberg Media Technologies GmbH. REAPER is a trademark of Cockos
Incorporated. Other product names belong to their owners and are used only to say what Wren works
with. Wren was called LightDAW while it was being made: <code>.ldaw</code> projects still open.</sub>
