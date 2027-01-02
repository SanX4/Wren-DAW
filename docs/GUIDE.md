# How to use Wren

- [Hear something in one minute](#hear-something-in-one-minute)
- [Make your own song](#make-your-own-song)
- [Select and move several items at once](#select-and-move-several-items-at-once)
- [Change several tracks at once](#change-several-tracks-at-once)
- [Keep a song's audio with the song](#keep-a-songs-audio-with-the-song)
- [Play your guitar through an amp sim](#play-your-guitar-through-an-amp-sim)
- [Line up your recordings](#line-up-your-recordings)
- [Count in before playing or recording](#count-in-before-playing-or-recording)
- [Record an idea in one press](#record-an-idea-in-one-press)
- [Fix a mistake without recording it all again (punch-in)](#fix-a-mistake-without-recording-it-all-again-punch-in)
- [Record several takes and keep the best parts](#record-several-takes-and-keep-the-best-parts)
- [Group tracks in folders](#group-tracks-in-folders)
- [Change an item's speed or pitch](#change-an-items-speed-or-pitch)
- [Play notes with an instrument](#play-notes-with-an-instrument)
- [Change volume, pan or an effect over time](#change-volume-pan-or-an-effect-over-time)
- [Practise](#practise)
- [Loop and slow down a song](#loop-and-slow-down-a-song)
- [Let an AI assistant help](#let-an-ai-assistant-help)
- [Shortcuts](#shortcuts)
- [Get new versions](#get-new-versions)

## Hear something in one minute

1. Choose **File > Open demo project**. Wren makes a three-track song in
   `Documents\Wren\Demo` (in its `Projects` folder if it is the portable edition).
2. Press **Space** to play and stop. Stopping goes back to where playing started,
   so **Space** again plays the same part. Click in the timeline to start from
   somewhere else, also while it plays.
3. Click **FX** on a track to change its effects.

## Find your way around

The **sidebar** at the right shows the settings of what you clicked last, in three tabs:

| Tab | What is in it |
|---|---|
| **Track** | Name and colour, input and monitoring, instrument, effects, output and sends, automation, takes |
| **Item** | Name, place, volume, fades, speed and pitch, stretch markers, and the notes of a MIDI item |
| **Song** | Tempo and time signature, count-in, click and punch-in, grid and snapping, the project folder |

- **Ctrl+B**, or the button at the top right, hides it and brings it back.
- In a small window it stays hidden until you ask for it.
- With no track selected, the **Track** tab is for the master.
- The transport bar in the middle has what you need while you play. In a small window it
  leaves out what the **Song** tab has too.

## Make your own song

1. Press **Ctrl+N** for a new project. Type its name and press **Enter**. You can
   also set the tempo, the time and where its folder goes.
2. Press **Ctrl+T** for a new track.
3. Drag an audio file onto it, or press **Insert**.
4. Drag items to move them and drag their edges to trim them. Drag a top corner for
   a fade. Press **S** to split at the edit cursor. An item dragged or pasted over
   the end of another crossfades with it; **Options > Crossfade overlapping items**
   turns that off. An item dropped wholly inside another fades in and out of it
   at both ends. For items that overlapped before, choose **Edit > Crossfade
   overlapping items**: it fades the selected items, or all of them when none
   is selected.
5. Press **Ctrl+S** to save, and **Ctrl+Alt+R** to export a WAV, FLAC or MP3 file.

## Select and move several items at once

1. Hold the left mouse button on an empty part of the timeline and drag. Every
   item the box touches is selected: recordings, audio files and MIDI items, on
   any number of tracks.
2. Drag any one of them left or right. They all move, and the spacing between
   them stays. One **Ctrl+Z** takes the whole move back.

- Drag with **Ctrl** held to add to what is selected, or **Ctrl+click** an item to
  add it or take it out. **Ctrl+A** selects everything.
- Click an empty part of the timeline to select nothing.
- **Esc** while you draw the box brings back what was selected before.
- In a track's take lanes, dragging picks the parts of takes that play instead.

## Change several tracks at once

1. In the track list on the left, hold the left mouse button on an empty part of
   a track's header, or below the tracks, and drag up or down across the tracks
   you want.
   **Ctrl+click** adds or removes one, and **Shift+click** selects up to one.
   A click on a strip in the mixer selects the same way.
2. Drag the volume fader of any of them, in the track list or the mixer. The
   others change by the same number of decibels, so the balance between them
   stays. Pan moves them all by the same amount too.
3. **M**, **S** and **R** on any of them mute, solo or arm them all.
4. Right-click one of them: moving up and down, **Folder**, **Colour**,
   **Instrument**, **Crop to comp** and **Delete** work on all of them.
   **Insert tracks below** adds as many as are selected.
   **Track > Delete selected tracks** does the same from the menu bar.
5. **Rename** in that menu names them together: "Guitar" makes Guitar 1, Guitar 2
   and so on, and "Take 05" goes on from Take 05. The name at the top of the
   sidebar's **Track** tab does the same.
6. **Automation** opens or hides a lane on all of them. To give them all the same
   line, draw it on one, right-click its lane and choose **Copy the line to the
   other selected tracks**.
7. Drag one of them by its name to move them all there, in the order they were.
8. Click one track to select only that one.

Each of these is one step for **Ctrl+Z**.

- They all stop when the loudest reaches the top of its fader.
- Pulling one all the way down silences them all. Bring the same tracks back up
  and their balance comes back, even after you let go, until Wren is closed.
- A track that was all the way down already stays silent.
- With a folder and tracks inside it selected, nothing changes twice: the
  folder's fader moves for them.
- A track that is not selected moves only itself.

## Keep a song's audio with the song

Each project has a folder of its own, named after it, in `Documents\Wren`:

| Folder | What is in it |
|---|---|
| `Imported audio` | Copies of the audio you bring in |
| `Recordings` | What you record |
| `Saves` | The project file, and other versions you save |

Move or rename the project's folder, and everything in it goes along.

- **Imports are copied**, so your original files stay where they are.
- **You can start without naming anything.** The first **Ctrl+S** asks for a name,
  makes the folders, and copies in your imports and takes.
- **Save as** starts in `Saves`, for another version of the song that shares its
  audio. Saving into a folder elsewhere copies the audio there too.
- **Projects from before version 0.7** have one `audio` folder beside the `.wren`
  file instead, and keep it. **File > Project folder > Give
  project its folders...** offers them
  the three folders: it copies the project and its audio into a new folder and
  carries on there. Where they were, nothing is moved, changed or removed; other
  versions of the project beside it are not copied, and every audio file goes to
  `Imported audio`.
- To use files where they are instead, switch off **Options > Copy imported audio into
  the project folder**.
- **File > Project folder > Collect files** copies in all the audio the song plays from elsewhere,
  including takes, and saves.
- **Missing files** are listed when you open a song. **Find...** picks a file for
  one of them, and also takes any others beside it that match. **Search a
  folder...** looks by name in a folder and the folders in it, and takes a file
  only if its length and format match. A project remembers what is in each audio
  file when it is saved, so a file that was **renamed** is found by its contents
  too, and one that only has the same name and length is not taken in its place.
  Projects saved by earlier versions have no such memory until they are saved
  again with their files in place. When files you found lie outside the project's
  folder, Wren offers to copy them in. **File > Project folder >
  Missing files...** brings the list back, and Undo takes a choice back.
- **File > Project folder > Pack project...** puts the song and all the audio it plays, a
  sampler's files too, into one `.wrenpack` file to send or keep. Opening one
  asks for a name and a place and unpacks it into a new project folder of its
  own, which is never one that is there already. Plugins are not in it: a plugin
  the other computer lacks keeps its settings and stays silent.
- **File > Project folder > Rename project...** renames the project's folder and its file in one
  step. Without a saved project, Wren offers to save it first. You can also
  rename the project's folder in Windows while the project is open, except while
  a take is being recorded in it, which Windows refuses. Wren then cannot save
  where it was: **Save as...** keeps your work, and **Missing files...** finds the
  audio again.
- **File > Project folder > Clean up project folder...** lists audio that nothing in the project
  needs any more, such as takes you deleted, with each file's size and date.
  Tick what to remove and press **Move to Recycle Bin**: anything moved can be
  put back from the Recycle Bin. Files that any saved version, undo step or
  recovery copy still uses are never listed, including unsaved work you kept
  for later with **Not now**.

- Unsaved work reaches the recovery copy about a quarter of a second after a change.
  Plugin settings you changed without Wren being told are read every five
  seconds while nothing plays, and every half minute while it does.

## Play your guitar through an amp sim

You need an audio interface, headphones and a VST3 or CLAP effect plugin.

1. **Options > Audio settings:** choose **ASIO**, pick your interface's own ASIO
   driver and press **Apply**.
2. Press **Ctrl+T** for a new track.
3. Click **FX** on it, choose **Add effect > Plugins**, and pick your amp
   sim. Its window opens.
4. Click the track's round button with the dot, after **M** and **S**, to arm
   it.
5. Click **In** and pick the input your guitar is plugged into.
6. Switch on **Mon**. Use headphones, so the microphone or speakers do not feed
   back.

**No sound?** Once a track is armed, Wren writes beside its name what is in the
way, such as **Mon off**, **Muted** or **Rates differ**; point at the words for
more. The **Practice** screen says the same in full. If the input and output run
at different sample rates (say 44.1 kHz and 48 kHz), set both to one rate in
Windows sound settings and press **Apply** in Audio settings. If Wren shows
nothing, open **Options > Input levels**.

**Input levels** shows a meter for every input, with or without a track armed.
Pluck a string and click the input that moves to give it to your track. It also
says when the signal arrives very low, or so loud that it hits full scale and
distorts: set that with the gain knob on your interface.

**The delay figure** at the top right is what the drivers report, not a
measurement: from input to output once an input is open (**delay**), and the
output alone before that (**out**). Wireless headphones add delay that Wren
cannot see, so play live through wired headphones on your interface.

Windows audio also works, but in its usual shared mode the delay is noticeable
when you play live. Without an ASIO driver, switch on **Exclusive (less delay)** under
**Windows audio** in Audio settings and pick a small **Buffer size**. While Wren
runs that way, no other program can play through the same device.

**Driver settings.** With the driver running, **Options > Audio settings > Open
control panel** shows its own window, for things like buffer size. Leave Wren's
**Buffer size** on the driver's own setting, or Wren's choice replaces the
panel's. Wren restarts the driver when the driver asks for it. If a change has no
effect, or sound stops, press **Apply** there.

**A wide guitar that stays put.** Two tracks with the same amp sim and the same
input, one panned left and one right, sound like one guitar in the middle, and a
pitch shifter in the amp sim (such as **Transpose**) can make the two copies
drift apart until the guitar seems to move around your head. Use one track in
the middle instead, and add **+ Add effect > Stereo double** after the amp sim.
It plays the right side 20 ms later, which widens the sound without moving
it. Turn the amp sim's own doubler off.

**A plugin crashed?** Wren keeps running, and starts that plugin again with its
settings. If it stops again within five minutes it stays quiet: its effect window
says it stopped, and **Restart** there loads it again. If a plugin misbehaves in its own process, switch on **Run inside Wren** in
its effect window. That applies to every copy of that plugin, and a crash of a
plugin run that way closes Wren. An export first tries every plugin in a process
of its own, so that loading it does not hold the window, and loads one that is
set to **Run inside Wren** there if that fails. `wren-cli render` also runs plugins
in processes of their own; `--inside` runs them inside the command instead.

## Line up your recordings

Wren places a take using the delay your audio driver reports. If takes still land
late or early, measure the difference once for your setup. You need a cable from
an output of your interface to one of its inputs; a guitar cable works.

1. Open **Options > Audio settings** and press **Calibrate...**. Check that the
   **Setup** shown plays through your interface.
2. Switch your speakers off, take your headphones off, and switch off the
   interface's direct monitoring. Leave its output volume up.
3. Plug the cable in, say which input it goes into, and press **Start**. Wren
   plays short clicks three times over, which takes about ten seconds.
4. Press **Use it**, then unplug the cable before you close the window.

The figure is kept for that setup: its driver type, devices and sample rate, and
with ASIO or exclusive mode its buffer size. You can also type it there by hand.
Your song is not heard while the window is open.

Notes from a MIDI keyboard have a figure of their own, **Move notes from a MIDI
keyboard earlier by**, which you type there. It starts at 0.

Wren offers the calibration once when it opens a setup with no figure. If you
change the figure and have recorded in this run of Wren on that setup, it asks
whether to move those recordings by the difference. **Edit > Undo** puts them back.

<a id="get-ready-before-a-recording-starts"></a>

## Change the tempo during a song

1. **View > Tempo lane**, or its switch in the sidebar's **Song** tab, shows the tempo
   under the ruler. The line is the tempo, with its value at each point.
2. Double-click the lane to change the tempo from that beat on. Drag a point up
   or down to change its tempo, in whole beats per minute (hold **Shift** for
   tenths), or left and right to move it. Right-click it for **Remove tempo
   change**. The first point is the tempo at the start.
3. To speed up or slow down little by little, right-click the change to arrive at
   and tick **Reach this tempo gradually**. The tempo moves to it from the change
   before.
4. To change the time signature, right-click the lane in the bar where it should
   begin and choose **Change time signature from here**. The ruler shows it at
   that bar.
5. The **Song** tab lists every change, where you can set or remove it. **Tempo**
   and **Signature** beside **At cursor** add one at the edit cursor.
6. The **BPM** box in the transport shows and sets the tempo where the playhead is, and the
   time signature beside it does the same.
7. The grid, snapping, the click, the count-in, the bar and beat clock and new
   MIDI items follow the changes. A change stays on its beat when an earlier tempo
   changes. Items keep their place in seconds, unless you switch on **Follow
   tempo changes** in the sidebar's **Item** tab (F2). Such an item keeps its bars
   and beats: an audio item plays faster or slower to fit, and a MIDI item's
   notes move with the beats. It is off for every item until you switch it on.
8. Importing a `.mid` file into an empty project takes its changes of tempo and time
   signature.

## Count in before playing or recording

1. Click **Count-in** (the four dots) among the transport buttons and choose
   **1 bar** (in 4/4: 1, 2, 3, 4), **2 bars** or **4 bars**.
2. Press play or record. Wren counts first, with a higher click on the first beat
   of each bar, and the clock shows the beat (**Count-in 3**, with **bar 1/2** when
   there is more than one).
3. The song, and the recording, start on the beat after the last click.

- The clicks follow the project's tempo and time signature, and you hear them even
  with the metronome off.
- Stop during the count, and nothing is played or recorded.
- With the song already running, recording starts at once.
- **Play loop** on the Practice screen starts at once: a song there has a tempo of
  its own.
- The choice is kept for next time. **Count-in off** makes play start at once again.

## Record an idea in one press

Press **Record idea** (beside the transport buttons, in the **Track** menu, at the top of the
Practice screen, or **Ctrl+Shift+R**). Wren does the rest:

- If a track is armed already, it records on that one.
- Otherwise it arms the track called **Idea**, or makes it (a new project's
  empty **Track 1** is renamed **Idea**). A new **Idea** track gets the input and
  effects of the last audio track you recorded on, copied. It has monitoring on,
  so you hear yourself.
- Recording starts at once, after the count-in if you set one. The file is called
  `Idea 2026-12-12 14-30.wav` (a number follows if that minute is taken) and goes
  in the project's `Recordings` folder. Each new idea goes after the earlier ones on
  the **Idea** track.
- Press the button, **Ctrl+Shift+R** or **Ctrl+R** again to stop.

A project you open never has a track armed, so a file cannot switch your input
on by itself: pressing the button is the yes. If the input cannot be opened, for
example because its sample rate does not fit the output's, a message above the
transport bar says why and nothing is recorded. Instrument tracks record notes and are not
used for ideas.

## Fix a mistake without recording it all again (punch-in)

1. Drag in the ruler over the part you want to redo.
2. Click **Punch-in** (the dot in brackets) among the transport buttons. The mark turns red, with **In** and **Out**
   flags and a red tint down through the tracks, and a message says which bars
   are marked.
3. Arm the track and press record. The song plays from two bars before the mark,
   so you can play along, and the clock counts the beats left to it
   (**Punch in 4**). Inside the mark the track's old recording is silent, and
   you hear only yourself.
4. Recording stops by itself just after the mark.

Only the marked part is replaced, and the old version is kept as a take in case
you like it better. Pressing stop before the mark changes nothing; stopping
inside it replaces that far. The loop does not go round during a punch-in. Punch
works on audio tracks: turn it off to record notes on an instrument track.
**Record idea** and the song on the Practice screen ignore it.

## Record several takes and keep the best parts

1. Arm a track and record a part. Record it again over the same place, as often
   as you like. Or set a loop (drag in the ruler, press **R**) and record: each
   time round the loop is a take.
2. The takes show in lanes under the track. The parts that play are drawn in
   the track's colour.
3. Drag across a take to play that part of it, or click a take to play all of
   it there. **Use** plays a take everywhere, **X** deletes it.
4. When you are happy, right-click the track and choose **Crop to comp** to keep
   only what plays. **Takes** on the track hides and shows the lanes.
5. Tracks recorded at the same time, such as two microphones on one guitar,
   are comped together: picking a part on one picks the same part on the
   others. Right-click a take lane and choose **Comp this track on its own** to
   pick its parts by itself.
6. To edit a take, **Alt**+drag it in its lane to move it, or drag its edges to
   trim it. Right-click it for **Split here** and **Delete this part**. What
   plays stays as it was until you pick a part of the take again.
7. To turn items you have into takes, such as files of the same part recorded
   elsewhere, select them, right-click one and choose **Turn into takes**. Each
   item gets a lane, and a take keeps its speed and pitch when you pick parts
   of it.

## Group tracks in folders

1. Right-click a track and choose **Folder > Put in a new folder**. Or drag a
   track by its name, or the dot before it, onto a folder track.
2. The tracks in a folder are indented under it and play into it, so the
   folder's fader and effects work on all of them, like a bus.
3. The arrow beside a folder's name closes it to hide its tracks. Drag a track
   between other tracks to move it, or use **Folder > Move out of folder**.
   A closed folder's lane shows its tracks' items, a strip for each track in its
   own colour. Select, move, trim and open them there as on their own tracks. An
   item dragged sideways stays on its track, and one dragged up or down goes to the
   track you drop it on. Raise the track height to reach the fade and volume
   handles. In the mixer the folder's strip has
   the same arrow, and its tracks' strips fold away with it.
4. **Folder > Make an ordinary track** ends a folder and keeps its tracks.

## Send a track to another, or let it drive an effect

1. In the mixer, click **Sends** on a track and choose **Add send to**, or press **Add
   send** in the sidebar's **Track** tab, to play a copy of it into another track, such
   as a reverb bus. Each send has its own
   level, a pan knob for where the copy sits, and **Pre** to take it before the
   fader.
2. To make one track duck or open another, add a **Compressor**, **Gate** or
   **Limiter**, or a plugin with a sidechain input, to the track to be changed and choose the other under
   **Sidechain** in its window. **Taken** says where on that track its sound
   is taken: before its effects, after them, or after its fader, so that mute
   and solo silence it.
3. **Line up with this track's sound** holds the audio back when the key comes
   later through plugin delay, so the effect acts on time. It is on for keys
   chosen now; songs made before it keep the timing they had.

## Change an item's speed or pitch

1. Hold **Alt** and drag an item's right edge. The same audio plays slower or
   faster to fill the new length, at the same pitch.
2. Or right-click the item and open **Speed and pitch** to type a speed (`2x`
   is twice as fast and half as long) or a pitch in semitones. The
   sidebar's **Item** tab (F2) has the same fields.
3. While Wren makes the new version, the item says *stretching...* and plays
   a quick version in time but at another pitch, until the new one is ready.
   A file long enough to be played from disk is silent for that moment
   instead. **Normal speed and pitch** in the same menu puts it back.
4. To stretch only one part of an audio item, put the cursor where it should
   be pinned, right-click the item and choose **Add stretch marker at
   cursor**. A small handle appears at the item's foot. Drag it left or right:
   the audio before it and after it plays faster or slower to fit, and the
   item's ends stay where they are. Right-click a handle to remove that
   marker, or **Remove stretch markers** in the item's menu for all of them.
5. A MIDI item can be stretched the same way: its notes play faster or slower.
   Drag the handles in its top corners to fade it: the notes that start in a
   fade are played softer.

## Play notes with an instrument

1. Right-click an empty part of a track's lane and choose **Insert MIDI item**.
   The track gets the built-in synth, and the piano roll opens.
2. Click in the piano roll to add a note. Drag a note to move it, or its right
   end to lengthen it. Drag across empty space to select notes, and press
   **Delete** to remove them; right-click a note to delete just that one.
   **Ctrl+C** and **Ctrl+V** copy and paste notes. Drag up and down in the
   **Velocity** lane to set how hard notes play.
3. Double-click a MIDI item to open its notes again.
4. In the synth's window, the **Sound** row picks one of eight ready sounds:
   Keys, Pluck, Lead, Pad, Bass, Organ, Strings and Bell. Change any setting
   after that to make it your own; the row then says *Custom*. **Save
   sound...** keeps it under a name of your own, in the **Yours** row of every
   project. A project keeps a copy of each of your sounds it uses, so on
   another computer it plays the same and the sound is still named there:
   right-click it to **Add to your sounds**, or right-click one of yours to
   delete it.
   Under **Playing**, **Bend range** sets how far the pitch wheel bends, and
   **All controllers** makes the synth and the sampler follow volume, pan and
   aftertouch too (the sampler also the mod wheel and expression). It is on in
   every new instrument and off in instruments from songs made before, so they
   sound as they did. Choosing a sound keeps both settings.
5. To play a sound file from the keys, open the track's menu and choose
   **Instrument > Sampler**, then **Choose...** a file of up to a minute. On its
   **Root** it plays as recorded. Switch off **Follow keys** for drums, so
   every key plays it the same, and set **Plays** to **To the end** for a one-shot.
   **Add file...** plays more files beside it. Give each the **Keys** that play
   it, for a file per range of keys, and the **Velocity**, how hard they are
   played, for a soft and a loud take of the same note. Where two files share a
   key and velocity, both play. Switch on **Loop** to go round part of a file
   while the note is held, from and to the times shown; let go, it goes on
   round as it fades over the **Release**. **Remove file** takes a file away from the sampler; the file
   stays in the project folder until **File > Project folder > Clean up project
   folder** offers it.
6. To use a plugin, open the track's menu and choose **Instrument**. The same
   menu goes back to the synth.
7. To play a MIDI keyboard, tick it under **MIDI inputs** in **Options > Audio
   settings** and arm the track (its round button with the dot). Recording puts
   what you play in a new MIDI item, with the sustain pedal, pitch bend and controllers.
   Tick several to play them at once. An armed track hears every input ticked
   there until you choose one for it with its **MIDI** button; it then hears
   and records only that keyboard. Round a loop, each time round becomes a
   take, as with audio, and the last whole one plays: see **Record several takes
   and keep the best parts**.
8. **File > Import audio files** also takes `.mid` files: each part of the file
   becomes a track with the synth.
9. A pedal or wheel recorded by mistake: **Remove pedal and bend** in the piano
   roll takes them off the item and leaves the notes.
10. To draw the sustain pedal, pitch bend or a controller, choose it in the box
    above the **Velocity** lane at the bottom of the piano roll. Click to add a
    point, drag a point to move it, and right-click it to delete it. **Clear
    lane** deletes every point in that lane. Aftertouch and program changes are
    in the same list.
11. A note that starts before a MIDI item and is still held at its start plays
    from the item's start. Items made by earlier versions of Wren leave such notes out, as
    they did; **Play notes held over its start** in the sidebar's **Item** tab (F2)
    switches this for one item.

## Change volume, pan or an effect over time

1. Right-click a track and choose **Automation**, or press **Show a lane** in the
   sidebar's **Track** tab, then tick what should change, such as **Volume**. A lane opens under the track. For the master, choose
   **Track > Master automation**. In an effect
   window, **A** beside a setting opens its lane. A VST3 or CLAP plugin lists
   its settings under **Automation** in its effect window, each with its own
   **A**. Its lanes are named after the plugin, and stay, with their points,
   while the plugin is missing or has stopped.
2. Click in the lane to add a point, and drag a point to move it. Hold **Shift**
   to ignore the grid. Right-click a point to delete it.
3. The setting follows the line from point to point. The track's fader and pan
   knob still work: they move the whole line up or down.
4. Hold **Alt** and drag a line up or down to bend it.
5. **Ctrl+click** points, or hold **Ctrl** and drag a box around them, to choose
   several in one lane. Drag one of them to move them all; **Delete** deletes
   them.
6. A switch or a list, such as **Mute**, **Solo** or a filter's type, changes in
   steps: it stays as it is until the next point. A track is muted while its **M**
   button or its lane says so, and the same goes for **Solo**.
7. **X** on the lane hides it; its points still play. Right-click the lane for
   **Delete all points**.
8. To keep the points with the music when items move, right-click a lane and
   tick **Points move with items**. It is for the whole project and off until
   ticked. Moving an item then takes the points over it along, on every lane of
   its track; a copy made with **Ctrl** leaves them.

### Write automation while playing

1. Switch on **Write while playing** under **Automation** in the sidebar's **Track**
   tab, or **Options > Write automation while playing**. The timeline gets a red frame
   and says **Writing automation**, and a red button appears beside Record.
2. Play, and move a fader, a pan knob, a send or an effect setting. What you do
   is written into its lane while you hold it; let go and the lane goes back to
   what it had. A switch or a list keeps its new value until you stop. A
   setting moved in a plugin's own window is written too, until half a second
   after it stops moving.
3. While the song plays, the faders and knobs show what their lanes play.
4. Stop. **Ctrl+Z** takes back everything written in that pass at once.
5. Press the red button to switch writing off. Faders and knobs then move as
   before, even while playing.

## Practise

1. Press **Ctrl+P** to open Practice.
2. Set the tempo, time and feel. **Space** starts and stops the click, **+** and
   **−** change the tempo, **T** taps it.
3. For speed work, switch on the **Speed Trainer**: set a start tempo, a target,
   and how fast to climb.
4. To hear your guitar here, pick your track under **Your guitar**, then click
   its dot and **Mon**. Switch on **Only the song and your guitar** to mute the
   project's other tracks while you practise; the project keeps them as they
   are.

## Loop and slow down a song

1. On the Practice screen, drop a song file on the window, or press **Open a
   song...** in the **Song** part. The whole song shows as a waveform and loops.
2. Drag across the waveform to pick the part to practise. Drag the edge of the
   violet part to adjust it, scroll over the waveform to zoom, and double-click
   to take the whole song again. The **Part** boxes take exact times such as
   `1:05.3`. The first loop is called *Whole song* until it is a part of it,
   and then *Loop 1*. A loop can be as short as a tenth of a second.
3. Pick a speed: **50%** to **100%**, or type any speed from 25 to 200 in the
   **other** box. The
   pitch stays the same. For a moment after a change the loop says *Slowing the
   loop down...*; then **Play loop** (or **Enter**) plays it round and round.
4. **+ New loop** keeps this loop and starts another from it. Click a loop's
   name to use it. **Rename** (or a double-click on the name) renames it, and
   **Delete loop** removes it; undo brings it back.
5. To record yourself over it, pick your guitar track under **Guitar** and press
   **Record**, under the waveform. If no track is armed, Record arms that one
   first. Each time round the loop is a take: open the Arrange screen to pick
   the best parts.
6. To work up to speed, switch on the **Speed Trainer** under the loop. Set where
   to start (say 60%), where to end (100%), and how much faster it gets every
   few times round. **Play loop** then starts slow and steps up each time the
   loop begins again; the bar shows how far it has come, and **Start over** goes
   back to the slowest speed. It also runs while you record over the loop: each
   time round is a take at the speed it was played.
7. The loops, the speed and the trainer are saved with the project and are back
   when you open it again.

Each song has a project of its own. The **Songs** menu at the top of the Song
part lists the songs you have practised: click one to open it. **New song...**
makes a project for another file, named after it, and **Replace this song...**
puts a new file in this project. When the song has loops, Wren asks whether to
keep them at the same times in the new file, as for a better recording of the
same song, or to start with the whole song. The menu keeps the last 200 songs,
with a box to find one by its name.

The song plays on a track of its own, as one item, from the start of the
timeline, and the timeline's loop is set to the loop you picked.

## Let an AI assistant help

An AI assistant that supports MCP, such as Claude Code or Claude Desktop, can do
some of the work for you. For example:

- "Make a practice project of this song, with the solo from 2:10 to 2:35 at 70
  percent."
- "Export my project as an MP3."
- "What is in this project? Is any file missing?"

**Connect it once.** Choose **Options > AI assistants** and press **Copy** beside
the assistant you use. The text has your own Wren folder in it.

- **Claude Desktop:** choose **Settings > Developer > Edit Config** and open the file.
  Paste the text right after the first `{`, leave the rest as it is, and save. If only
  `}` follows it, delete the comma at the end of what you pasted. If the file already
  has `"mcpServers"`, add only the `"wren"` part to it. Then quit Claude Desktop
  completely and start it again.
- **Claude Code:** paste it into a terminal and press Enter.

The same window shows whether an assistant is connected now. Wren does not change
the other program's settings itself.

Any other assistant that supports MCP needs the same two things: the program
`wren-cli.exe` in Wren's folder, and the word `mcp` after it. For Claude Code that is

```powershell
claude mcp add --scope user wren -- "C:\Wren\wren-cli.exe" mcp
```

and in a settings file such as Claude Desktop's:

```json
{
  "mcpServers": {
    "wren": { "command": "C:\\Wren\\wren-cli.exe", "args": ["mcp"] }
  }
}
```

**Good to know**

- A project that is open in Wren can only be read, unless you switch on **Options >
  AI assistants > Let assistants work in the open window**. It is off until you do.
  Each assistant then asks you once. What it changes is one step in **Edit > Undo**,
  shown at the bottom of the window with an **Undo** button, and it cannot change a
  project while you record or while you are dragging or typing. It plays only if you
  allow that when it asks. Otherwise, close the project first.
- Before its first change to a project, the assistant's tools save a copy beside it,
  called "... before AI" with the date, and another one if you worked on it in
  between. **File > Open project** opens it.
- It cannot hear. It sets what you ask for, and you listen.
- It never replaces or deletes a file, and it cannot record, arm a track, open an
  input or use a plugin. In the open window it plays only if you allow it.
- It most likely sends the names of your songs, tracks and folders to the company
  that makes it. The sound itself is not given to it.
- Close the assistant before you update Wren.

For scripts, `wren-cli do list.json` does the same from a file, and `wren-cli ops`
lists what can be asked for.

## Shortcuts

**Help > Shortcuts and mouse** (**F1**) shows them all, and **Options > Keyboard
shortcuts** changes them: type a word or a key at the top to find one. Commands without
a key can be given one there. Copy, cut, paste, Esc and the mouse gestures stay as they
are. These are the keys Wren starts with:

| Keys | Action |
|---|---|
| Space | Play, or stop and go back to where it started |
| Enter | Pause where the song is, or play on from there |
| Ctrl+R | Record armed tracks |
| Ctrl+Shift+R | Record an idea: arm a track and record at once |
| R | Loop playback on or off |
| C / Shift+C | Metronome / count-in on or off |
| P | Punch-in on or off |
| S | Split at the edit cursor |
| X | Crossfade items that overlap |
| E | Edit a MIDI item's notes |
| Shift+W | Add a stretch marker at the cursor |
| M | Add a marker |
| Ctrl+T / Ctrl+Del | New track / delete the selected tracks |
| F5 / F6 / F7 | Mute / solo / arm the selected tracks |
| F | The selected track's effects |
| Alt+S | Snap to grid on or off |
| Alt+T / Shift+T | Tempo lane / a tempo change at the cursor |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+M | Show or hide the mixer |
| Ctrl+B | Show or hide the sidebar |
| F2 / F3 / F4 | The item's / track's / song's settings, in the sidebar |
| Wheel / Alt+wheel | Zoom / scroll sideways |
| Ctrl+P | Switch between Arrange and Practice |
| Enter / Shift+Enter (Practice) | Play or stop the song's loop / record over it |

## Choose dark or light

Choose **Options > Appearance**. **Match Windows** is how Wren starts out: dark
while Windows is dark, light while it is light, changing with it. **Dark** and
**Light** keep one look whatever Windows uses.

**Accent colour**, below them, is the colour of Play, the main buttons and
everything that is on or chosen: violet, blue, teal, green, orange or pink.
Recording stays red.

## Get new versions

When it starts, Wren asks GitHub whether there is a newer version. If there is,
a note appears beside the menus. **Help > Check for updates** asks at any time.

1. Press **Update now**. The new version downloads while you go on working; the
   note shows how far it is.
2. Press **Restart and update** when you are ready. If something is not saved,
   Wren asks first. Then it closes, updates and opens again with your project.
3. The first time the new version opens, it shows what changed since the one you
   had. **Help > What's new** shows it again.

- Your songs and settings stay as they are, in the installed and the portable
  copy.
- Wren does not close for an update while it is recording, while a second Wren
  window is open or while an AI assistant is connected to it.
- A copy installed for everyone on the computer needs an administrator's
  permission, which Windows asks for.
- If the download is damaged or a file is in use, nothing changes: you keep the
  version you had, and Wren says why.

To stop the check at start, switch off **Check when Wren starts** in the same
window. Wren goes online only to check for updates and to get them.
