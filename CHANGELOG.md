# Changelog

All notable changes to Wren are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0, any
release may change how things work.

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

[0.1.1]: https://github.com/SanX4/Wren-DAW/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/SanX4/Wren-DAW/releases/tag/v0.1.0
