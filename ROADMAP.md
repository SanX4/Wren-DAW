# Roadmap

What is missing today. No dates are promised; ideas and reports are welcome in [issues](https://github.com/SanX4/Wren-DAW/issues).

Ordered by what a person using Wren would miss first. See
[architecture](docs/ARCHITECTURE.md) for where each one plugs in.

## 1. Trust it with real work

- **Tidy a project's folders:** list and remove files the song no longer
  plays, and copy a found file in when relinking.
- **Test MP3, FLAC, OGG, AAC and ALAC import** with real files.
- **Round out ASIO.** Find the smallest buffer that does not crackle with amp
  plugins and measure the round trip with a loopback cable. Then, as needed:
  - open a driver's control panel when the driver is not running;
  - restart a driver that stops asking for audio without asking for a restart;
  - open one driver without loading the ones listed before it (`cpal` offers no
    way to).
- **Round out exclusive mode.** Measure its round trip with a loopback cable on a
  few interfaces, and reopen a device that was unplugged and plugged back in.
- **Show names in any script,** such as Persian, Arabic and Japanese, which are
  empty boxes today.
- Remember window layout, snap, grid and mixer settings between runs.

## 2. Everyday editing

- Automatic crossfades where items overlap.
- Select several items by dragging a box.
- Normalise and reverse items.
- Time selection separate from the loop.

## 3. Mixing

- Folder tracks: drag several tracks at once, and show the items of a closed
  folder's tracks in its lane.
- Automation: record fader and knob moves while playing, curved lines, select
  and move several points, and let automation move with items.
- Render stems (one file per track).

## 4. MIDI

MIDI items, a piano roll, MIDI keyboard recording, `.mid` import, a built-in
synth and VST3 and CLAP instruments work today. Next:

- Sustain pedal, pitch bend and controllers, from a keyboard and in files.
- A sampler, and more sounds in the synth.
- Quantize, and drawing several notes in one drag.
- Export MIDI items as `.mid` files.

## 5. Plugins

VST3 and CLAP effects and instruments work today, each in its own process.
Next:

- Check each commonly used plugin's window.
- Keep a plugin's window above Wren's while it runs in its own process.
- Automation of plugin settings (built-in effects can be automated today).
- Restart a CLAP plugin when it asks to be, and ask CLAP plugins how long
  they ring out.
- Follow fixes to the borrowed host code (see
  [VENDORED.md](vendor/soundcraft/VENDORED.md)).

## 6. Larger projects

- Export a long mix without holding all of it in memory.
- Process independent tracks on several CPU cores while playing, as export
  already does.
- Time-stretching: items that follow a change of tempo, markers to stretch one
  part of an item, and a quicker first version while the full one is made.
- Takes: comp tracks recorded together as a group, turn imported files into
  takes, and edit takes in their lanes.
- Import of REAPER `.rpp` project files, which are plain text.
