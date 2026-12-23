# Wren decisions

Short records of choices that shape the program. A changed decision gets a new entry that replaces
the old one.

## 1. Rust, with an egui window
One native program with no runtime to install. The same code draws the editor and the Practice
screen.

## 2. GPL-3.0-only
The released builds include ASIO support, and Steinberg offers the ASIO SDK under GPL version 3 as
one of its two licences.

## 3. Borrowed plugin host code
VST 3 and CLAP hosting comes from SoundCraft, kept in `vendor/soundcraft` with its own licences and a
record of the changes made to it.

## 4. Each plugin in its own process
A plugin that crashes or stops responding goes quiet instead of taking Wren with it. It costs a
little processor time, so a single plugin can be set to run inside Wren.

## 5. Signalsmith Stretch for time-stretching
Speed and pitch are changed without changing each other. A stretched copy of the item is made in the
background and played from then on.

## 6. A project keeps its audio
Replaced by 8. Projects from before 0.7 still work this way: imports and takes are copied into the
`audio` folder beside the `.wren` file.

## 7. FLAC is written by Wren, MP3 by Windows
Wren's own FLAC writer encodes frames on all threads at once. MP3 uses the encoder that comes with
Windows, so no MP3 code is shipped. Bundling LAME, for the Windows N editions that lack the
encoder, was turned down: WAV and FLAC work there, and Microsoft's Media Feature Pack adds MP3.

## 8. Each project has a folder with three folders in it
A project is named when it is made, not when it is first saved, so its files have a home from the
start. `Imported audio` holds copies of what was brought in, `Recordings` what was recorded, and
`Saves` the `.wren` file and other versions of it. "Imported audio" was chosen over "Imported songs"
or "Imported voices" because it is right for any sound. New projects go in `Documents\Wren` unless
another location is chosen.

The project file names its audio relative to itself, so the folder can be moved or renamed. Projects
from before 0.7 are not rearranged: moving someone's recordings about is a risk with nothing to gain.
Wren does not remove files from any of these folders.

## 9. One window names a project, whenever that happens
Work can still be started without naming it: record first, name later. The first save then opens the
same window as **New project**, without the tempo, and sorts the audio into the new folders.

## 10. Rounded, quiet, and one accent colour
Panels float on a plain background and are told apart by shade, not by lines. Violet means "on" or
"do this", red means recording, and a track's own colour marks what belongs to it. The look is
described in [DESIGN.md](DESIGN.md).

## 11. Dark and light, following Windows
Wren starts in whichever Windows uses and changes with it; a person can fix either one. Both are full
sets of colours, checked for contrast, rather than one turned inside out.

## 12. Inter, built in
The typeface is in the program, so Wren looks the same on every computer. Inter is easy to read at
small sizes and its licence, the SIL Open Font License, allows this.

## 13. The logo is a wren that is a guitar pick
A small bird with a loud song, for a small program for guitarists. It is one shape at 16 pixels and
at any size. The files and rules are in [the logo kit](../brand/README.md).

## 14. Updates take one click, and a second to restart
Wren looks for a new version by itself but never downloads or closes by itself: a person may be on a
slow connection, or about to record. The installed copy runs the same setup program as before, so
there is one way to install. It uses what Windows already has, and no updater library.
