# Roadmap

Ordered by what a person using Wren would miss first. See
[architecture](architecture.md) for where each one plugs in.

## 1. Trust it with real work

- **Try recording on real hardware**, then measure latency with a loopback cable
  and add a calibration step.
- **Autosave and crash recovery.**
- **Copy imported audio into the project folder** (optional on import, plus a
  "collect files" command), and a way to relink missing files.
- **Test MP3, FLAC, OGG, AAC and ALAC import** with real files.
- **Prove ASIO with a real interface and a guitar.** Only silent output through
  ASIO4ALL has run: try arming, monitoring and recording, find the smallest
  buffer that does not crackle with amp plugins, and measure the round trip with
  a loopback cable. Then, as needed:
  - say so when a driver stops sending requests for audio (FL Studio ASIO did);
  - restart by itself when a driver asks to be restarted;
  - a button for the driver's control panel;
  - open one driver without loading the ones listed before it (`cpal` offers no
    way to).
- **Play an instrument through a plugin** and turn its knobs by hand; neither
  has been tried.
- Remember window layout, snap, grid and mixer settings between runs.

## 2. Everyday editing

- Automatic crossfades where items overlap.
- Select several items by dragging a box.
- Normalise and reverse items.
- Time selection separate from the loop.
- Editable keyboard shortcuts.

## 3. Mixing

- Sends, buses and folder tracks.
- Volume, pan and effect automation.
- Render stems (one file per track).
- MP3 or FLAC export.

## 4. MIDI

- MIDI items, a piano roll and MIDI recording.
- A simple built-in synth and sampler, so MIDI makes sound without plugins.

## 5. Plugins

VST3 effects work today. Next:

- Check each commonly used plugin's window.
- Run plugins in a separate process, so that one crashing cannot take the song
  with it. Until then, autosave (above) is the protection that matters.
- Sidechain input, and automation of plugin settings.
- Undo for settings changed in a plugin's window.
- VST3 instruments, once MIDI exists.
- CLAP.
- Follow fixes to the borrowed host code (see
  [VENDORED.md](../vendor/soundcraft/VENDORED.md)).

## 6. Larger projects

- Disk streaming instead of loading whole files.
- Process independent tracks on several CPU cores.
- Takes and comping, time-stretch and pitch shift.
- Import of REAPER `.rpp` project files, which are plain text.
