# Changelog

All notable changes to Wren are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0, any
release may change how things work.

## [Unreleased]

## [0.3.0] - 2026-12-04

### Added

- A button in Audio settings that opens the running ASIO driver's control panel.
- Undo and redo for settings changed in a plugin's window. Undoing something
  else leaves every plugin's settings as they are.
- Buses and sends. In the mixer, the list under each track's name plays the
  track into another track instead of the master, which makes that track a bus
  with its own effects and fader. **Sends** plays copies into other tracks as
  well, each with its own level, taken before or after the fader. Routing that
  would make a loop is not offered. Soloing a track keeps the tracks on its way
  to the master audible, muting a bus mutes what plays into it, and plugin delay
  is made up along every way.
- Sidechain. In the effect window, **Sidechain** picks a track to drive the
  built-in compressor or a VST3 plugin that has a sidechain input. The key is
  taken after that track's effects and before its fader, so a muted track can
  drive it.
- CLAP effect plugins, beside VST3. They are found in the standard CLAP folders
  and those in `CLAP_PATH`, and work like VST3 plugins: their own windows,
  settings saved in the project and used in export, undo, delay compensation
  and sidechain. **+ Add effect > VST3 plugins** is now **Plugins**, and lists
  both; a plugin installed in both formats says which is which.
- Windows audio in exclusive mode, for less delay without an ASIO driver. Tick
  **Exclusive (less delay)** in Audio settings and choose a buffer size. Inputs
  are opened in exclusive mode too. The toolbar shows **Exclusive** with the
  delay. `wren-cli check-audio --exclusive` tries it from the command line.

### Changed

- A file longer than five minutes is now played from disk instead of being held
  in memory, so a file is no longer limited to about 46 minutes. Wren keeps a
  working copy in the Windows temporary folder while the project is open: 23 MB
  per minute of stereo at 48 kHz.
- Playing and recording wait a moment, if they have to, until a long file has
  been read where they start.
- Opening another project frees the audio of the one before.
- A project that uses buses, sends or a sidechain is saved in a new file format
  (version 3), which earlier versions of Wren refuse to open rather than play
  wrongly. Other projects are saved as before.
- When an ASIO driver asks to be restarted, as it may after a change in its
  control panel, Wren now restarts it instead of stopping the sound.
- A newly added plugin is given its own first settings before it is used, so
  that undo can return to them. Some plugins take several seconds longer to add.

## [0.2.0] - 2026-12-01

### Added

- Autosave and crash recovery. Every 30 seconds, and before a plugin is added or
  its window opened, Wren keeps a recovery copy of unsaved work apart from the
  project file. If Wren closes without warning, it offers the work back.
- A warning when the audio driver stops asking for audio. **Apply** in Audio
  settings then restarts it.
- FLAC and MP3 export, using the encoders that come with Windows. `wren-cli
  render` writes them too, with `--kbps` for MP3.
- Files with more than two channels can have all of them mixed to stereo. Wren
  asks when you import one, and an item's properties change the choice later.
- A window for changing keyboard shortcuts, under **Options**.

### Changed

- `wren-cli render` takes the format from the output's name. A name ending in
  `.flac` or `.mp3` used to get WAV data.

## [0.1.1] - 2026-11-30

### Added

- A Windows setup program, with the license, Wren artwork in light and dark, a
  Start menu entry, an optional desktop shortcut and an uninstaller. It installs
  for you alone without administrator rights, or for everyone. It can make
  `.wren` project files open in Wren.
- A true portable mode. With `portable.txt` beside the program, Wren keeps its
  settings, plugin list, demo songs and unsaved recordings in its own folder, and
  still finds your last project there after the folder moves.
- Version details in the programs' Windows properties.
- `SHA256SUMS.txt` with every release, to check downloads.
- `installer/package.ps1`, which builds every download from the source.

### Changed

- The zip is now the portable edition,
  `Wren-<version>-windows-x64-portable.zip`. The 0.1.0 zip kept its settings in
  `%APPDATA%`. To keep using those settings, use the setup instead.

## [0.1.0] - 2026-11-30

First public release: timeline editing, mixing, built-in effects, VST 3 effect
plugins, ASIO, recording, a metronome with a Speed Trainer, and WAV export.

[Unreleased]: https://github.com/SanX4/Wren-DAW/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/SanX4/Wren-DAW/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/SanX4/Wren-DAW/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/SanX4/Wren-DAW/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/SanX4/Wren-DAW/releases/tag/v0.1.0
