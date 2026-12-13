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
Imports and takes are copied into the `audio` folder beside the `.wren` file, so moving that folder
moves the song. Wren does not remove files from it.

## 7. FLAC is written by Wren, MP3 by Windows
Wren's own FLAC writer encodes frames on all threads at once. MP3 uses the encoder that comes with
Windows, so no MP3 code is shipped.
