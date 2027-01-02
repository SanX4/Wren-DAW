# What Wren cannot do yet

- A plugin that crashes or stops responding drops out until it is started
  again. Wren does that once by itself, and if it stops again within five
  minutes it stays quiet until **Restart**. One that stops responding drops out
  for two seconds before Wren cuts it off. A change the plugin had no time to
  report before it crashed, such as a preset loaded in the last few hundredths
  of a second, is lost.
- Two copies of one plugin that has a pitch shifter, such as an amp sim with
  **Transpose** on, drift apart when one of them changes or misses audio, and
  panned left and right they then sound as if the guitar were moving. Wren
  restarts such copies together as soon as nothing plays or records.
- An export holds the window only for a plugin that is set to **Run inside Wren**
  and does not load in a process of its own.
- Each plugin in its own process uses a little more CPU than inside Wren. A
  plugin set to **Run inside Wren** closes Wren if it crashes. With `--inside`,
  `wren-cli render` ends if a plugin crashes.
- An AI assistant can edit tracks, the mixer, markers, items, notes and built-in
  effects, set up a song to practise, and export. It works on a closed project,
  and in the open window only once you switch that on; there it cannot export or
  open another song, and plays only if you allow it. It cannot hear, record, arm
  a track, open an input, use plugins or delete files. Takes, sends, automation
  and importing audio are not among its tools.
- In a closed project an assistant can undo only its own changes, and only until
  it disconnects; after that there is the copy made before the first one.
- A project's folder cannot be renamed in Windows while a take is recorded in it.
  If you rename the folder of an open project at another time, Wren cannot save
  to the old place and asks you to use **Save as**.
- Version 0.11 and this one do not see that the other has a project open; two
  copies of this version do.
- A crash of Wren can lose the last quarter of a second of changes. Settings that
  a plugin changes without reporting them are read every five seconds while
  nothing sounds and every 30 seconds while something does.
- Wren removes files only when you ask, with **Clean up project folder**, and only
  to the Recycle Bin: a drive without one (some USB sticks and network drives)
  cannot be cleaned up from Wren. Clean-up looks at the audio folders and the
  versions saved in `Saves`, and offers nothing if one of them cannot be read.
  A project with unsaved changes or a recording under way cannot be renamed or
  cleaned up until it is saved.
- A project from before 0.7 keeps its one `audio` folder until you choose **Give
  project its folders...**, and songs saved in one folder share it.
- A pack holds a project and its audio, but not its plugins, nor the other
  versions of the project in `Saves`. It is not compressed.
- Wren reads WAV, AIFF, FLAC, MP3, Ogg Vorbis, Opus, AAC and ALAC, and the
  sound of an MP4, but not Opus inside an MP4 or WebM. An AAC file that is not
  in an M4A or MP4 starts with a few hundredths of a second of silence, as does
  an M4A that gives neither an edit list nor an `iTunSMPB` tag. An item gets a
  crossfade when it is dragged, trimmed, stretched or pasted over another, or
  dropped wholly inside one. Overlaps already in a project are faded only by
  **Edit > Crossfade overlapping items**.
- Wren is in English. Names in Latin, Greek and Cyrillic letters show properly;
  those in other scripts are saved correctly but show as empty boxes.
- A missing file that has been renamed is found by what is in it only if the
  project was saved by this version with the file in place; otherwise by name. A
  search stops after 100,000 files and folders. Files that a plugin loads itself,
  such as a sampler plugin's sounds, are not collected or packed.
- Calibration is offered once for a setup that has no figure. When the figure
  changes, only recordings made since Wren was started can be moved with it. The
  delay of a MIDI keyboard is typed by hand. A setting changed on the interface or
  in its driver that is not part of the setup's name keeps the old figure.
- Of MIDI, Wren takes notes and how hard they are played, the sustain pedal,
  pitch bend, controllers, channel and key aftertouch, and program changes. Key
  aftertouch is not shown in the piano roll and cannot be drawn there. A project
  with any of these but the notes is saved in a newer file format, which earlier versions of Wren
  refuse to open.
- The built-in synth and sampler follow the sustain pedal, pitch bend, the mod
  wheel, expression, volume, pan and aftertouch, and neither program changes nor
  any other controller. In songs made with version 0.11 or earlier the synth
  leaves out volume, pan and aftertouch, and the sampler all but the pedal and
  pitch bend, unless **All controllers** is switched on. A VST 3 plugin gets a controller only if it assigns one of its
  settings to it, and no program change; a CLAP plugin gets them only if it
  takes MIDI.
- Up to 16 MIDI inputs play at once, and they play only armed tracks with an
  instrument; a track hears all of them or the one chosen for it. A recording
  without any note makes no item, and a time round a loop without any note
  makes no take. A `.mid` file's tempo changes set when its notes play; an
  empty project takes its tempo, its tempo changes and its time signatures. A MIDI item's fades make the
  notes that start in them softer, and a note already sounding keeps its level.
  MIDI items can be stretched but not pitch-shifted. In items made with version
  0.11 or earlier, a note that starts before the item's start is not heard
  unless that is switched on in the sidebar's **Item** tab.
- The sampler plays files of up to a minute each. It does not crossfade between
  layers, zones or the ends of a loop, and always plays the same file for the
  same key and velocity. Files are added one at a time. No VST2.
- Speed and pitch are set for a whole item, from 0.25x to 4x and up to 24
  semitones either way, and stretch markers change the speed of parts of an
  audio item within the same range. An item follows a change of tempo only when
  **Follow tempo changes** is ticked for it; an audio item then changes speed
  as a whole, so a tempo change inside it is met only at its ends. Until its
  new version is made, an item plays a quick version in time but at another
  pitch.
- A change of time signature starts at a bar line. A gradual tempo change moves
  evenly in time from the change before it, or from the start of the song.
- A project holds one practice song; each song gets a project of its own, and
  the **Songs** menu lists the last 200. A loop is at least a tenth of a second
  long, and a song keeps up to 99 loops. Opening a song sets the timeline's
  loop to it, and anything else in the project plays along with the song unless
  **Only the song and your guitar** is on. The Speed Trainer needs each new
  speed to be ready before it moves on, and does not run while notes are
  recorded. If Wren crashes while recording with it, the recording is kept but
  is cut into takes by one loop length. A project with a practice song is saved
  in a newer file format, which earlier versions of Wren refuse to open.
- Automation points are drawn on one track at a time; a finished line can be
  copied to the other selected tracks. The balance of a group pulled all the way down is kept only while
  Wren is open and the project is not changed for another.
- In a closed folder's lane, items drawn too low for a name have no handles for
  fades and volume; the sidebar's **Item** tab sets those. An item dragged out
  of a closed folder goes to the track it is dropped on, and one dropped on a
  closed folder goes to the folder's own track.
- With **Points move with items** on, points go with items that are dragged, and
  to another track only those of volume, pan, mute and solo. A setting glides to a new value over a few
  milliseconds, as it does when a fader moves. A plugin is given an automated
  setting every 64 samples.
- A setting moved in a plugin's window while automation is written goes into
  its lane and is also kept as a change of the plugin's settings. While a
  plugin has an automation lane, a change it makes without reporting it, as
  some do when a preset is loaded, is not saved with the project.
- Deleting a take leaves the parts of it that play. Editing a take in its own
  lane changes what plays only when that part is comped again.
- Undo covers the changes a plugin reports, such as turned knobs. What a plugin
  changes without reporting it is saved but not undone. Ctrl+Z works in Wren's
  own window, not in a plugin's.
- Of the built-in effects the compressor, the gate and the limiter take a key.
  Turning a VST3 plugin's sidechain on or off silences that plugin for a
  moment.
- A key set in a song made with version 0.11 or earlier that goes through more
  plugin delay than the audio it drives reaches the effect late by the
  difference, unless **Line up with this track's sound** is switched on.
- Sends are stereo.
- A CLAP plugin that asks to be restarted, as some do when their delay changes,
  is restarted once nothing plays or records, at most five times while the
  project is open.
- An export gives a plugin as long to ring out as it says it needs, from two to
  30 seconds, and ten seconds if it says it never stops.
- A file of up to five minutes is held in memory, about 23 MB per minute of
  stereo at 48 kHz. A longer one is copied to the Windows temporary folder and
  played from there; the copy takes that much disk space per minute for as long
  as the project is open.
- A WAV file cannot be larger than 4 GB, which is about 3.1 hours of 32-bit float
  or 4.1 hours of 24-bit stereo at 48 kHz; FLAC and MP3 have no such limit. Wren
  plays in mono or stereo.
- ASIO uses one driver for both input and output. A driver that stops asking for
  audio is started again at most three times a minute, and so is Windows audio
  that stops. After that, **Apply** in Audio settings starts it.
- MP3 export uses the encoder that comes with Windows. Windows N editions need
  Microsoft's Media Feature Pack for it; WAV and FLAC export work without it.
- In exclusive mode Wren plays at a rate and sample format the device itself
  accepts. If the device is busy or does not allow exclusive mode, Wren says so
  and plays nothing rather than switching to shared mode.
- A Windows device chosen by name that is unplugged while Wren runs is waited
  for, and nothing plays until it is back. With the system default, Wren plays
  through the device Windows gives instead. A device that is there but does not
  open is tried five times in about half a minute.
- Windows only.
