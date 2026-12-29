# Attribution

| Component | Used for | License |
|---|---|---|
| [egui / eframe](https://github.com/emilk/egui) | The interface | MIT OR Apache-2.0 |
| [CPAL](https://github.com/RustAudio/cpal) | Audio devices | Apache-2.0 |
| [Symphonia](https://github.com/pdeljanov/Symphonia) | Reading audio files | MPL-2.0 |
| [opus-pure](https://github.com/stephenberry/opus-pure) | Reading Opus files (a Rust port of Xiph.Org's libopus) | BSD-3-Clause |
| [Signalsmith Stretch](https://signalsmith-audio.co.uk/code/stretch/) | Time-stretching and pitch shift | MIT |
| [SoundCraft](https://github.com/storytold/soundcraft) | VST 3 and CLAP host code, in `vendor/soundcraft` | MIT OR Apache-2.0 |
| [clap-sys](https://github.com/micahrj/clap-sys) | CLAP bindings | MIT OR Apache-2.0 |
| [Inter](https://github.com/rsms/inter) | The typeface, in the program and the logo | OFL-1.1 |
| Steinberg ASIO SDK | Low-delay audio in the released builds | GPL-3.0 (one of its two licences) |

What was changed in the SoundCraft code is recorded in
[`vendor/soundcraft/VENDORED.md`](vendor/soundcraft/VENDORED.md). All libraries and fonts built into a
release are listed with their licences in [`THIRD-PARTY-LICENSES.txt`](THIRD-PARTY-LICENSES.txt),
which comes with every download.

The Wren icon and logo in `brand/` were made for this project.

Wren is not affiliated with or endorsed by any of the projects above.
