# Changelog

All notable changes to Wren are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0, any
release could change how things work.

## [Unreleased]

## [1.0.0] - 2027-01-02

### Added

- **Pick an accent colour.** **Options > Appearance** offers violet, blue, teal, green,
  orange and pink for Play, the main buttons and everything that is on or chosen.
- **Shortcuts for 21 more commands.** The metronome, punch-in, snap, mute, solo, tempo
  changes and stretch markers have keys of their own. The list is in groups now, and can be
  searched by words or by a key.
- **See a recording as it is made.** Its waveform grows on the track while you play, and
  stays until the finished take is there.
- **A sidebar with three tabs.** **Track** has a track's input, instrument, effects, sends
  and automation; **Item** has an item's place, volume, fades, speed and pitch; **Song** has
  the tempo, the count-in, the grid and the project folder. It follows what you click, and
  **Ctrl+B** hides it.
- **A song in one file.** **File > Project folder > Pack project...** puts a project and its audio in one
  `.wrenpack` file. Opening one unpacks it into a project folder of its own.
- **AI assistants can mix and edit.** They can work on tracks, the mixer, markers, items,
  notes and built-in effects. Switch it on in **Options > AI assistants**, and an assistant
  can work in the project you have open: it asks first, every change is one undo step, and
  it cannot record, open an input or use plugins.
- **Renamed audio files are found** by what is in them, and files you found can be copied
  into the project.
- **File > Project folder > Give project its folders...** copies a project from before 0.7 into a folder
  with a place for imports, recordings and saves.
- **Calibration is offered** for a new audio setup. When its figure changes, earlier
  recordings can move with it, and a MIDI keyboard has a figure of its own.
- **Write automation while playing.** Switch it on in the sidebar's **Track** tab, then move faders, pan knobs, sends and the settings of built-in effects. Each pass, from play
  to stop, is one undo step.
- **Better automation lines.** Alt+drag bends one. Ctrl+click or Ctrl+drag chooses several
  points, to move or delete together. The switches and lists of the built-in effects have
  lanes too. **Points move with items**, in a lane's right-click menu, is off until chosen.
- **Your own synth sounds.** **Save sound...** keeps one for every project, and a project
  takes a copy of those it uses along.
- **A sampler with several files**, each on keys and velocities of its own, and a loop in a
  file for as long as a note is held.
- **Bend range** for the synth and the sampler, up to 24 semitones. New ones also follow
  volume, pan and aftertouch, and the sampler the mod wheel and expression. Instruments in
  older songs keep to what they followed.
- **Opus files** open, as `.opus` and inside `.ogg`.
- **Pause where the song is.** **Enter** and the Pause button stop there, and **Enter**
  plays on from there. **Space** and Stop go back to where playing started, as before.
- **Several tracks at once.** Pan, mute, solo, arming, the mixer's faders and a track's
  menu work on all selected tracks, each change as one undo step. Drag one of them by its
  name and they all move. Naming them "Guitar" makes Guitar 1, Guitar 2 and so on, and an
  automation line can be copied from one to the others.
- **A lane for the sustain pedal, pitch bend and controllers** under the piano roll: click
  to add a point, drag to move it, right-click to delete it.
- **Aftertouch and program changes** are recorded from a keyboard, read from `.mid` files
  and played back.
- **Closed folders** show their tracks' items in their lane, where they can be selected,
  moved and edited, and fold away in the mixer.
- **Tempo changes.** **View > Tempo lane** shows the tempo under the ruler. Double-click
  it to change the tempo from a beat on, and drag a change to move it. The grid, snapping,
  the click, the count-in, the clock, the piano roll, plugins, `.mid` import and AI
  assistants follow it.
- **Items can follow the tempo.** Switch on **Follow tempo changes** in the **Item** tab to
  keep an item on its beats when the tempo changes.
- **Stretch markers.** Right-click an audio item to pin a place in it, then drag the
  marker to make each side play faster or slower.
- **Several MIDI inputs at once.** Tick them in Audio settings. An instrument track can
  listen to all of them or to one.
- **A take for each time round** when recording MIDI round a loop.
- **MIDI items can be stretched and faded.** Alt+drag the right edge, or set the speed in
  the **Item** tab. Notes that start in a fade are played softer.
- **Gradual tempo changes.** Right-click a tempo change and tick **Reach this tempo
  gradually**, and the song speeds up or slows down little by little.
- **Time signature changes.** A song can go from 4/4 to 3/4 and back, at any bar. The
  grid, the click, the clock, plugins and `.mid` import follow.
- **Automate mute, solo and a send's pan**, drawn or written while playing.
- **Automate VST3 and CLAP plugin settings.** A plugin's effect window lists its settings,
  each with a lane to draw or to write while playing, also from the plugin's own window.
- **Takes recorded together are comped together**, such as two microphones on one guitar.
  **Comp this track on its own** in a take lane's menu comps one by itself.
- **Turn items into takes** from the item menu, and **edit a take in its own lane**:
  Alt+drag moves it, its edges trim it, and its menu splits it or deletes a part.
- **Edit > Crossfade overlapping items** fades overlaps already in a project. An item
  dropped wholly inside another fades in and out of it at both ends.
- **Sends have a pan.**
- **Choose where a sidechain key is taken**: before its track's effects, after them, or
  after its fader. The gate and the limiter take keys too. A key chosen now is lined up
  with the audio it drives when plugin delay makes it late.
- **Practice with only the song and your guitar**: a switch mutes the rest of the project
  while you practise.
- **The Speed Trainer runs while you record** over the loop, and makes a take for each
  time round.

### Changed

- **Pages and switches slide.** The sidebar's tabs and the Arrange and Practice screens
  come in from the side they lie on, and the mark of a switch glides to what you choose.
- **Everything has its place.** The menus are in shorter groups, with what is done to a
  project's files under **File > Project folder**. The transport bar is in groups too, with a
  word under each switch where there is room.
- **Item properties** is now the sidebar's **Item** tab. **F2** opens it as before.
- **Less is lost in a crash.** A change reaches the recovery copy a quarter of a second
  later, and plugin settings are read every five seconds while nothing sounds.
- **Audio devices come back by themselves.** An ASIO driver or Windows audio that stops is
  started again, and a device that was unplugged is opened when it is plugged back in.
- **Long files keep playing** while a change of their speed or pitch is being made.
- An ASIO driver's control panel can be opened when the driver is not running.
- A project's folder can be renamed in Windows while the project is open.
- **Clean up** and **Rename** offer to save a new project first.
- **Count-in works for playing too.** With **Count-in** on, play counts first and the
  song starts on the beat after the last click. Turn it off for play to start at once.
- **Long exports.** An export is written as it is mixed, so it needs little memory and
  can be longer than three hours. MP3 is encoded while the song is mixed, which makes
  it quicker. A WAV file over 4 GB is refused before mixing starts.
- **CLAP plugins that ask to be restarted** are, as soon as nothing plays or records. An
  export lets them ring out for as long as they say, up to 30 seconds.
- **Turning a VST 3 plugin's sidechain on or off** no longer loads the plugin again.
- **Exporting no longer holds the window** while plugins set to **Run inside Wren**
  load. An export first tries each plugin in a process of its own.
- **Copies of one plugin are lined up as soon as playing stops**, also after a change
  made in a plugin window that is still open.
- A group of tracks pulled all the way down gets its balance back when it is brought up
  again.
- A note held over the start of a MIDI item is heard from there. Items from older projects
  leave it out as before, unless you switch it on in the **Item** tab.
- A project that uses aftertouch, program changes, such a held note or the new automation
  and instrument features is saved in a newer file format, which earlier versions of Wren refuse to open.
- `wren-cli render` runs plugins in processes of their own; `--inside` runs them inside
  the command.
- A plugin in a process of its own uses no processor time while its window is closed
  and nothing plays.
- **A stretched item keeps sounding** while its new version is made: a quick version plays
  in time until then.
- Comping keeps a take's speed and pitch.
- The **Songs** menu keeps the last 200 songs and finds them by name. A loop can be as
  short as a tenth of a second.
- Replacing a practice song's file asks whether to keep its loops.

### Fixed

- Arrow keys are shown by name in the lists of shortcuts, not as empty boxes.
- The clicks of a count-in are as late as plugins make the song, so the song comes in
  exactly one beat after the last one.
- **M4A files from iTunes start where they should.** The encoder's silence is left out
  when the file gives it in an `iTunSMPB` tag, too.
- A preset loaded just before a plugin crashes is kept more often.
- **An MP3 no longer loses its end.** At some lengths, a few exports in a hundred stopped
  0.08 seconds early.

## [0.11.0] - 2026-12-30

### Added

- **Items that overlap crossfade.** Drag or paste one over the end of another and
  the first fades out as the second fades in. Pull them apart and the fades go.
  **Options > Crossfade overlapping items** turns this off.
- **Wren opens as you left it:** the window's size and whether it was maximized,
  the heights of the mixer and the tracks, whether the mixer is shown, Snap and its
  grid, and Follow playhead.

### Changed

- In a small window the mixer is shorter, so that two tracks stay in view above it.

### Fixed

- **M4A and MP4 audio starts where it should.** An AAC encoder adds a few
  hundredths of a second of silence before and after the sound, and Wren played it.
  It is now left out, as the file asks. In a song made with an earlier version, such
  an item therefore sounds that much earlier.

## [0.10.0] - 2026-12-30

### Added

- **AI assistants can work with Wren**, for songs to practise and for exports. Ask
  one that supports MCP, such as Claude Code or Claude Desktop, to loop a part of a
  song at 70 percent, to export a project as an MP3 or to say what is in a project
  and whether a file is missing. It works on projects that are closed in Wren, keeps
  a copy of one before its first change, and can undo. See
  [the guide](docs/GUIDE.md#let-an-ai-assistant-help).
- **Options > AI assistants** says what an assistant can and cannot do, copies the text
  that connects Claude Desktop or Claude Code, and shows whether one is connected.
  Nothing is connected until you paste it there yourself.
- `wren-cli do` does the same from a file, for scripts, and `wren-cli ops` lists what
  can be asked for.

### Fixed

- **Saving no longer wipes out a change made elsewhere.** If another program, or a
  second Wren window, has changed the project since you opened it, Wren asks whether
  to save yours as a new version or to replace the other.

## [0.9.0] - 2026-12-26

### Added

- **Select items with a box.** Drag from an empty part of the timeline: every
  recording, audio file and MIDI item the box touches is selected. Drag one of
  them and they all move together, keeping their spacing, as one undo step.
  **Ctrl** adds to what is selected, and **Esc** calls the box off.
- **The volume of several tracks at once.** Drag across the track headers on the
  left to select tracks, or click them with **Ctrl** or **Shift**. The fader of
  one then moves them all by the same number of decibels, so the balance between
  them stays. The mixer's faders still move one track each.

### Changed

- **Pause goes back to where playing started**, and the next play starts from
  there again. A click in the timeline while playing sets a new starting point.
- **The loop is marked in the ruler only.** Dragging in an empty lane used to
  mark it too, and now selects items.
- **A track is moved by its name**, or the dot before it. Dragging another empty
  part of its header now selects tracks.

### Fixed

- **The delay figure no longer jumps to a huge number and stays there.** A driver
  that reports an impossible delay is ignored, so the last good figure stands and
  a recording made meanwhile is not placed off the timeline.
- **Everything can be reached in a small window.** The bottom of Audio settings
  and of an instrument's settings, and the right side of the Practice screen,
  used to run off the edge. They scroll or fit now.
- **Right-clicking a track's name opens the track's menu**, as the rest of its
  header does. A marker's menu opens from its whole name.
- **Esc closes an open menu** and nothing else. It used to clear the loop or the
  selection and leave the menu open.
- **Renaming a loop on the Practice screen ends** with **Enter** or **Esc**. The
  field used to stay open.
- **Split at cursor says why nothing happened** when the cursor is outside the
  selected track's items, and **Paste** is off until something is copied.
- **Opening a project with lost files tells of them once**, in the Missing files
  window, not in an error message as well.
- **Long names no longer run into what is beside them**: markers, items, song
  titles, files and folders. A long path keeps its drive and its end.
- Many small things line up, keep their size and read the same everywhere: menus
  with their shortcuts in a column, fields, sliders, meters and labels.

## [0.8.2] - 2026-12-23

### Added

- **What's new.** The first time Wren opens after an update, it shows what
  changed since the version you had. **Help > What's new** shows it again.

## [0.8.1] - 2026-12-23

### Added

- **Sustain pedal, pitch bend and controllers.** A MIDI keyboard's are heard and
  recorded, `.mid` files bring theirs in, and the built-in instruments and
  plugins follow them. **Remove pedal and bend** in the piano roll takes them
  off an item. A project with any of them needs this version or a later one.
- **Several practice songs.** Each song lives in a project of its own. The
  **Songs** menu on the Practice screen lists the songs you have practised,
  opens one, makes a **New song...** project from a file, or puts another file
  in place of this song.
- **A Speed Trainer for the song.** It starts the loop slow and speeds it up a
  step every few times round, up to the speed you set. The new speed starts
  exactly where the loop begins again.
- **File > Rename project...** renames the project's folder and its file
  together, and everything the project uses follows.
- **File > Clean up project folder...** lists the audio files in the project's
  folder that no saved version, undo step or recovery copy needs, with their
  sizes, and moves the ones you tick to the Recycle Bin.
- **Eight ready sounds for the synth**: Keys, Pluck, Lead, Pad, Bass, Organ,
  Strings and Bell, from new settings: a second wave, detune, sub, resonance,
  tone envelope, vibrato and stereo width. A synth you already have sounds as
  before.
- **A sampler.** A built-in instrument that plays a sound file of up to a minute
  from the keys, at their pitch or the same on every key for drums, while a key
  is held or to its end. The file is copied into the project's folder.

### Changed

- **Plugins restart themselves.** A plugin that crashes is started again once by
  itself, with the settings it had, including a change made just before the
  crash.
- **Plugin windows stay in reach.** A plugin's window in its own process comes
  back in front when you click in Wren.
- **Your work is safe sooner.** The latest changes are in the recovery copy
  about a second after you make them, not half a minute later, and so is a take
  still being recorded and the notes being played.
- **Export says what it waits for.** Starting an export shows which plugin set
  to **Run inside Wren** is loading.
- **Copies of a plugin stay together.** Copies of one plugin are also restarted
  together after one is changed or misses audio.
- **Easier-to-read text.** In the dark theme, violet text, such as a chosen
  button's label, is nearly white instead of pale lavender, and grey labels and
  the ruler's times are brighter. In the light theme they are darker. Item names
  stand out more from their item's colour.
- **99 loops for each song.** A song keeps up to 99 loops instead of 12. A
  project with more than 12 loops, or with a sampler that has a sound, is saved
  in format 6, which Wren 0.8.0 and earlier refuse to open rather than lose
  them.
- **A lighter load when stopped.** A big song that is stopped uses far less of
  the computer: effects on tracks where nothing is sounding rest until sound or
  a note reaches them. Echoes and reverb tails still ring out, and exports stay
  exactly the same.

### Fixed

- **Clean up project folder** no longer offers a recording or imported file that
  unsaved work kept for later with **Not now** still needs.
- **The right size on a second screen.** On a second screen with another scale
  (125%, for example), the Wren window could be made so small that buttons and
  tracks no longer fitted. The smallest size now follows the screen that the
  window is on.

## [0.8.0] - 2026-12-22

### Added

- **Updates from inside Wren.** When a new version is out, **Update now**
  downloads it while you go on working, and **Restart and update** puts it in
  place and opens your project again. It works for the installed and the portable
  copy. The download is held against GitHub's checksum before it is used, and if
  anything fails you keep the version you had.

### Changed

- Wren now checks for a new version when it starts. **Help > Check for updates**
  has the switch that turns this off.

## [0.7.0] - 2026-12-22

### Added

- **New project** asks for a name and gives the project a folder of its own in
  `Documents\Wren`, with three folders in it: **Imported audio**, **Recordings**
  and **Saves**. The name starts as *Untitled*; the location, tempo and time can
  be set there too, and Wren remembers the location for the next one. Saving
  work for the first time opens the same window.
- **Light and dark looks.** Wren follows the Windows setting, and **Options >
  Appearance** keeps it dark or light instead.

### Changed

- **A new look.** Rounded panels, softer colours, new buttons, faders, knobs and
  icons, and the Inter typeface, on every screen and in every window. The
  transport has a bar of its own between the timeline and the mixer.
- **A new logo:** a wren whose body is a guitar pick.
- Waveforms are shaded by pitch: deep where the sound is low, lighter and
  brighter where it is high.
- The demo project gets a folder of its own, `Documents\Wren\Demo`.
- **Render to file** starts in the project's own folder, and **Open** in the
  folder your projects are in.
- Projects made before this version keep their single `audio` folder and work as
  they did.

### Fixed

- A message no longer covers a window that is waiting for an answer.

## [0.6.0] - 2026-12-20

### Added

- **Stereo double** effect. It plays one side a little later than the other, so a
  single amp sim on one track sounds wide. The delay is fixed and both sides have
  the same tone, so the sound does not move or lean between notes the way the
  doubler inside some amp sims does. Choose the delay, which side is delayed, and
  its level.

### Fixed

- Opening **Options > Audio settings** could freeze Wren for ten seconds or
  more, while Windows started its MIDI service. Devices are now looked up in the
  background, and a chosen MIDI input is opened there too.
- Applying audio settings, or a driver asking to be restarted, froze the window
  while every plugin was loaded again. They now load in the background.
- Comping or punching in over an item whose speed had been changed made what was
  left of it play the wrong part of its file.
- An item turned up by more than 12 dB came back at +12 dB when the project was
  opened again.
- An item removed by comping stayed selected.
- Two copies of an amp sim with a pitch shifter, such as Archetype Nolly X with
  **Transpose** on, panned left and right could sound as if the guitar were
  moving around your head. Copies of one plugin are now restarted together after
  one is added or switched back on, or its window is closed. They still drift
  apart again if one copy changes or misses audio; see **Stereo double** for a
  wide sound that cannot.
- Starting an export of a song with plugins froze the window for several seconds
  while the export's own copies of the plugins loaded. They now load in the
  background while the dialog says *Starting plugins...*, and can be cancelled.
- The timeline drew every waveform one pixel column at a time, which with many
  tracks took most of the time the window has for each picture. It is now about
  five times faster to draw, so playback with 24 or more tracks stays smooth.
- **Save as** and **Render to file** opened in whatever folder Windows used last,
  which could be another song's folder. They now start in the project's own
  folder, or `Documents\Wren` for a project never saved; **Open** starts in the
  current project's folder.
- A plugin's window opened on the main screen even when Wren was on another
  one. It now opens over Wren's window.
- On the Practice screen, a loop that covered only part of the song was still
  called *Whole song*. It is now called *Loop 1*.

## [0.5.1] - 2026-12-13

### Added

- **Help > Check for updates** asks GitHub for the latest release and, if it is
  newer, offers to open the download page. Tick **Check when Wren starts** to
  have a note appear in the menu bar when a new version is out. It is off until
  you tick it, and Wren goes online for nothing else. Nothing is downloaded or
  installed by itself.
- The setup asks where to install every time, also when updating. Choosing
  another folder removes the old copy; your settings and songs stay.

### Changed

- **About Wren** is laid out in parts: the facts, the credits and the
  trademarks. The **Options** menu has the windows it opens above a line and the
  things you switch on and off below it.

### Fixed

- The link to Wren's page in **About Wren** did nothing when clicked. It now
  opens in the web browser.

## [0.5.0] - 2026-12-13

### Added

- **Record idea**: one button that saves a riff before you forget it. It arms
  the track called **Idea** (made if there is none, with the input and effects of
  the last audio track you recorded on), turns monitoring on, starts recording at
  once and names the file by the date and time, such as `Idea 2026-12-12 14-30`.
  It is in the toolbar, in the **Track** menu and on the Practice screen, and
  **Ctrl+Shift+R** presses it. A track that is already armed is used as it is,
  and a project still never opens with a track armed.
- **Loop and slow down a song** on the Practice screen. Drop a song file there or
  press **Open a song...**, drag across its waveform to pick the hard part, and
  it loops. Play it at 50 to 100 percent, or any speed from 25 to 200, with the
  pitch unchanged. A song keeps up to 12 named loops, saved with the project
  along with the speed. **Record** puts you over the loop on the guitar track,
  arming it first if nothing is armed, and each time round is a take. Only the
  loop is slowed down, so it is ready in a moment however long the song is. **Enter** on the Practice screen plays and
  stops the loop. A project with a practice song is saved in file format 5,
  which Wren 0.4.0 and older do not open: they say it is too new instead of
  losing the loops when they save.
- A song's audio stays with the song. Imported files are copied into the `audio`
  folder beside the project file; in a song not saved yet they are copied at the
  first save, as are takes recorded before it. Originals are not moved or
  changed. **Options > Copy imported audio into the project folder** turns this
  off.
- **File > Collect files** copies all the audio the song plays from elsewhere
  into its `audio` folder and saves.
- Missing files are listed when a song is opened, and in **File > Missing
  files...**. Pick a file for each, or search a folder for them by name.
- Recording calibration. **Calibrate...** in Audio settings plays test clicks
  through a loopback cable and measures how late or early recordings land. The
  figure is kept for each audio setup.
- Wren says why you cannot hear your input. An armed track shows **Mon off**,
  **Muted**, **Rates differ** and the like beside its name, the Practice screen
  explains it in full, and Audio settings warns when the input and output run at
  different sample rates.
- **Input levels**, under **Options**, on the Practice screen and in a track's
  **In** menu: a meter for every input, to find the one your guitar is on and to
  see whether it arrives very low or hits full scale. Click an input to give it to
  the track. The input is opened for it only while the window is.

- Count-in. **Count-in** in the toolbar, beside **Click**, plays one, two or
  four bars of clicks before a recording that starts from standing still. The
  song and the recording wait for the last click, so the first note lands on the
  beat. The clicks follow the project's tempo and time signature and sound even
  with **Click** off. The clock shows **Count-in** and the beat of the bar, and
  which bar when there are more than one. Stop during it records nothing, and
  recording while the song is already playing starts at once. It is off until
  chosen, and the choice is kept.
- Punch-in, to redo part of a recording. Drag in the ruler to mark the part,
  turn **Punch** on and record. The song plays from two bars before the mark,
  the old recording is silent inside it, only the marked part is replaced and
  recording stops by itself. The old version is kept as a take. Audio tracks
  only. With **Punch** on, the mark is red, with **In** and **Out** flags and a
  red tint down through the tracks, and the clock counts the beats left to it.

### Changed

- Messages show in a box over the bottom of the timeline, in full, instead of
  in the transport bar, where a normal-sized window had no room for them.
  Problems stay 20 seconds, and the box has a close button.
- Buttons Wren draws itself, such as the loop and speed choices, show a ring
  when the keyboard is on them, and screen readers can name them.
- Copying imports is on by default. Before, Wren always used files where they
  were.
- **Save as** into another folder copies the song's audio there, unless copying
  imports is off.
- **Recording offset** is now set in the **Calibrate...** window, for each audio
  setup by itself. A figure set before is used for setups that have none.
- Less delay when playing live with the input and the output on two different
  devices, such as a guitar interface in and headphones on the computer out.
  Before, up to about 40 ms of input could wait between them. Now only a small
  margin does, and the difference between the devices' clocks is made up as it
  arises. Audio settings shows the wait. ASIO is not affected.
- The delay figure in the transport bar now counts the way in as well: the
  input, the output and any wait between two devices, as the drivers report
  them. Before an input is open it shows the output alone, marked **out**.
- **Apply** in Audio settings reopens the devices when their sample rates
  differ, which picks up a rate changed in Windows.
- Exporting is much faster. Tracks that do not hear each other are rendered side
  by side on all the computer's threads, and the plugins of an export are
  started together. The audio is exactly the same, to the last bit, as before:
  a test renders a song with buses, sends, sidechains, plugin delay and
  automation on one thread and on several, and compares every sample. WAV files
  are also written in big pieces, about twice as fast, with the same bytes as
  before. FLAC files are now made by Wren itself, with every frame encoded at the
  same time: about three times faster, with the same samples and about the same
  size. The message after an export says how long it took.
- Opening a song with plugins no longer freezes the window. The song shows and
  plays at once, and each plugin joins in when it has loaded, with **Loading...**
  in its effect window until then. The plugins load together instead of one
  after another: a song with three Archetype Nolly X took 24 to 28 seconds to
  open with the window stuck, and they are all ready after 13 to 15. Until a
  plugin has joined in, its track plays without it. Exports still wait for every
  plugin.

### Fixed

- The greyed **Mon** button now explains itself when pointed at.
- The Practice screen no longer says you hear your guitar when you cannot, and no
  longer says to press the R key, which switches looping.

## [0.4.0] - 2026-12-04

### Added

- Takes and comping. Recording over audio that is already on a track keeps both
  as takes, in lanes under the track, and plays the new one. Drag across a take
  to play that part of it, or click it to play all of it there; the pieces
  crossfade where they meet. **Use** plays a take everywhere, **X** deletes it,
  and **Crop to comp** in the track's menu keeps only what plays. **Takes** on
  the track shows and hides the lanes. Projects with takes are saved in format 4,
  which Wren 0.3.0 and older do not open.
- Automation of track volume, pan and send levels, the master's volume, and the
  settings of the built-in effects. **Automation** in a track's menu, **Master
  automation** in the timeline's menu, or **A** beside a setting in an effect
  window opens a lane; click in it to add points, drag them to move them, and
  right-click one to delete it. The fader and pan knob move the whole line. It is
  heard while playing and in export, lined up with any plugin delay. Projects
  with automation are saved in format 4, which Wren 0.3.0 and older do not open.
- Folder tracks. **Folder** in a track's menu puts it in a new folder, moves it
  into or out of one, or makes a track a folder; dragging a track's header moves
  it, and dropping it on a folder puts it inside. The tracks in a folder are
  indented under it and play into it, like a bus. The arrow beside a folder's
  name closes it to hide them. Folders can hold folders. Older versions open
  these projects and play them the same, without the folders.

- Time-stretching and pitch shift. Hold Alt and drag an item's right edge to
  play the same audio slower or faster at the same pitch, or type a speed (0.25x
  to 4x) or a pitch (up to 24 semitones either way) in the item's **Speed and
  pitch** menu or in **Item properties**. Wren makes the stretched version in
  the background and uses it when playing and in export. It uses the
  Signalsmith Stretch library. Projects with stretched items are saved in
  format 4.
- MIDI items and instruments. **Insert MIDI item** in the timeline's menu makes
  an empty item, and double-clicking one opens the piano roll: click to add a
  note, drag to move or lengthen notes, select with a box, delete, copy and
  paste, and set how hard each note plays in the velocity lane. **Instrument**
  in a track's menu picks the built-in synth or a VST3 or CLAP instrument. A MIDI
  keyboard chosen in Audio settings plays armed instrument tracks, and recording
  puts what is played in a MIDI item. `.mid` files can be imported; each part
  becomes a track. MIDI input uses the midir library. Projects with MIDI items
  are saved in format 4.
- Plugins run in their own processes. Each VST3 or CLAP effect or instrument
  runs in a helper copy of Wren, so a plugin that crashes or stops responding
  goes quiet instead of closing Wren. Its effect window then says it stopped,
  and **Restart** loads it again with its settings. **Run inside Wren** in a
  plugin's effect window runs that plugin inside Wren as before, for one that
  misbehaves in its own process.

### Changed

- Building Wren now always needs `libclang` from LLVM, not only for ASIO.
- **Move up** and **Move down** keep a track in its folder, and a folder moves
  with its tracks.
- A track added below a track in a folder goes into that folder.
- Recording with the loop on goes round the loop, and each time round becomes a
  take. Before, recording ignored the loop.
- Arming a track with an instrument does not open the audio input; that track
  records notes.
- The plugin scan keeps instruments too. They are offered under **Instrument**
  in a track's menu, not with the effects.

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

[Unreleased]: https://github.com/SanX4/Wren-DAW/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/SanX4/Wren-DAW/compare/v0.11.0...v1.0.0
[0.11.0]: https://github.com/SanX4/Wren-DAW/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/SanX4/Wren-DAW/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/SanX4/Wren-DAW/compare/v0.8.2...v0.9.0
[0.8.2]: https://github.com/SanX4/Wren-DAW/compare/v0.8.1...v0.8.2
[0.8.1]: https://github.com/SanX4/Wren-DAW/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/SanX4/Wren-DAW/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/SanX4/Wren-DAW/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/SanX4/Wren-DAW/compare/v0.5.1...v0.6.0
[0.5.1]: https://github.com/SanX4/Wren-DAW/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/SanX4/Wren-DAW/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/SanX4/Wren-DAW/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/SanX4/Wren-DAW/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/SanX4/Wren-DAW/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/SanX4/Wren-DAW/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/SanX4/Wren-DAW/releases/tag/v0.1.0
