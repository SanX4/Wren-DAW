# What Wren cannot do yet

- A plugin that crashes or stops responding drops out until it is started
  again. Wren does that once by itself, and if it stops again within five
  minutes it stays quiet until **Restart**. One that stops responding drops out
  for two seconds before Wren cuts it off. A change the plugin had no time to
  report before it crashed, such as a preset loaded in the last tenth of a
  second, is lost.
- Two copies of one plugin that has a pitch shifter, such as an amp sim with
  **Transpose** on, drift apart when one of them changes or misses audio, and
  panned left and right they then sound as if the guitar were moving. Wren
  restarts such copies together, but not while something plays or records, and
  not for a change made in a plugin window that is still open.
- For an export, each plugin set to **Run inside Wren** loads a second time and
  holds the window while it does, one plugin after another. Plugins in their own
  processes load in the background.
- Each plugin in its own process uses a little more CPU than inside Wren. A
  plugin set to **Run inside Wren** closes Wren if it crashes. `wren-cli render`
  runs plugins inside itself.
- An AI assistant works only on a project that is closed in Wren. It can set up a
  song to practise, tempo, markers and loops, and export; it cannot add tracks,
  mix, use plugins, play or record. It can undo only its own changes, and only
  until it disconnects; after that there is the copy made before the first one.
  Its answers about an open project are of how it was last saved.
- While a project is open in Wren, its folder cannot be renamed or moved in
  Windows. Wren itself can rename it.
- A crash of Wren can lose the last second or two of changes, and up to 30
  seconds of settings that a plugin changes without reporting it.
- Wren removes files only when you ask, with **Clean up project folder**, and only
  to the Recycle Bin: a drive without one (some USB sticks and network drives)
  cannot be cleaned up from Wren. Clean-up looks at the audio folders and the
  versions saved in `Saves`, and offers nothing if one of them cannot be read.
  A project with unsaved changes or a recording under way cannot be renamed or
  cleaned up until it is saved.
  A project from before 0.7 keeps its one `audio` folder, and songs
  saved in one folder share it. There is no single-file package of a song.
- Wren reads WAV, AIFF, FLAC, MP3, Ogg Vorbis, AAC and ALAC, and the sound of
  an MP4. It does not read Opus, which some `.ogg` files hold. An AAC file that
  is not in an M4A or MP4 starts with a few hundredths of a second of silence, as
  does an M4A whose maker did not write how much to leave out in the file's edit
  list. An item gets a crossfade only when it is dragged, trimmed, stretched or
  pasted over another; one wholly inside another gets none, and MIDI items are
  not faded.
- Wren is in English. Names in Latin, Greek and Cyrillic letters show properly;
  those in other scripts are saved correctly but show as empty boxes.
- A missing file that has been renamed is found only by picking it yourself.
  A found file stays where it is until **Collect files**. Files that a plugin
  loads itself, such as a sampler's sounds, are not collected.
- Calibration is started by hand, once for each audio setup; changing the setup
  does not start it. It does not move takes already recorded, and it does not
  apply to notes recorded from a MIDI keyboard. A setting changed on the
  interface or in its driver that is not part of the setup's name keeps the old
  figure.
- Of MIDI, Wren takes notes and how hard they are played, the sustain pedal,
  pitch bend and controllers, but no program changes or aftertouch. The pedal,
  bend and controllers are not shown in the piano roll and cannot be drawn
  there; **Remove pedal and bend** takes them all off an item. A project with
  any of them is saved in a newer file format, which earlier versions of Wren
  refuse to open.
- The built-in synth follows the sustain pedal, pitch bend (two semitones each
  way), the mod wheel and expression, and no other controller; the sampler
  follows the pedal and pitch bend only. A VST 3 plugin
  gets a controller only if it assigns one of its settings to it, and a CLAP
  plugin only if it takes MIDI.
- One MIDI input works at a time, and it plays only armed tracks with an
  instrument. Recording round a loop puts every time round in one item, and a
  recording without any note makes no item. A `.mid` file's tempo changes set
  when its notes play; an empty project takes its first tempo. MIDI items are
  not stretched or faded, and a note that starts before an item's start is not
  heard.
- The built-in synth has eight ready sounds and no way to save your own as a
  ninth: a changed sound stays with its track. The sampler plays one file, of up
  to a minute, across all the keys; there are no key zones, velocity layers or
  loops inside the file. No VST2.
- Speed and pitch are set for a whole item, from 0.25x to 4x and up to 24
  semitones either way. Items do not follow a change of tempo, and there are no
  markers to stretch one part of an item. After a change, an item is silent
  until its new version is made. Comping puts the pieces of takes in at normal
  speed and pitch.
- A project holds one practice song; each song gets a project of its own, and
  the **Songs** menu lists the last 30. **Replace this song** keeps the loops
  only for the same file. A loop is at least half a second long, and a song
  keeps up to 99 loops. Opening a song sets the timeline's loop to it, and
  anything else in the project plays along with the song. The Speed Trainer
  works only while the loop plays, not while recording over it, and needs each
  new speed to be ready before it moves on. A project with a practice song is
  saved in a newer file format, which earlier versions of Wren refuse to
  open.
- Stopping and pausing go back to where playing started. There is no pause that
  leaves the playhead where the song was.
- Tracks selected together share the volume fader in the track list only. Pan,
  mute, solo, arming, the mixer's faders and the **Track** menu work on one track.
  A group whose fader was let go at the bottom keeps no balance to come back to,
  except with undo.
- Only one track is dragged at a time. A closed folder does not show the items
  of the tracks inside it. The mixer lists every track, closed folders' too.
- Automation is drawn with the mouse. Moving a fader or knob while playing does
  not record it. Points are joined by straight lines. Plugin settings cannot be
  automated, nor can the switches and lists of the built-in effects, such as the
  filter's type. Automation stays where it is when items are moved. A setting
  glides to a new value over a few milliseconds, as it does when a fader moves.
- Takes are made only by recording. A take's own lane cannot be edited: its
  pieces are moved, trimmed and faded once they are in the track. Each track is
  comped on its own, so two tracks recorded together, such as two microphones on
  one guitar, are comped one at a time. Deleting a take leaves the parts of it
  that play.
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
- MP3 export uses the encoder that comes with Windows. Windows N editions need
  Microsoft's Media Feature Pack for it; WAV and FLAC export work without it.
- In exclusive mode Wren plays at a rate and sample format the device itself
  accepts. If the device is busy or does not allow exclusive mode, Wren says so
  and plays nothing rather than switching to shared mode. When the device is
  unplugged or changed, Wren says so and does not reopen it by itself.
- Windows only.
