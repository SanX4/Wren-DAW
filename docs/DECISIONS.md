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

## 15. Each song has a project of its own
A song is practised with its loops, speed, takes and guitar sound, which are what a project already
keeps, saves, backs up and restores. Several songs in one project would mean a second kind of
project inside the first. The **Songs** menu makes moving between them one click, and each song's
takes stay in its own folder.

## 16. Clean-up only moves files to the Recycle Bin, and asks first
Recordings cannot be made again, so Wren never deletes one for good. Clean-up lists files only when
it can read every saved version of the project, and keeps anything named by any version, undo step,
the clipboard or the recovery copy. The list is worked out again just before moving, and a drive
with no Recycle Bin is refused up front.

## 17. A sampler's sound is a project file
The sampler's file is copied in and named like any imported audio, so collecting, finding missing
files and clean-up treat it the same way, with nothing to learn. The sound is held whole in memory,
so it is limited to a minute.

## 18. Tracks are selected and turned down together in the track list
The track list and the mixer both have faders. The track list is beside the items, so dragging across
it works like dragging across them, and its rows are next to each other where mixer strips can be
off-screen. The mixer stays the place to set one track without letting go of the rest. Volumes move
by the same number of decibels, not to the same level, as a balance is what a mix is.

## 19. Pause goes back to where playing started
Practising a part means hearing it again from the same place, so every way of stopping goes back
there. A separate pause that stays where it is was dropped: two kinds of stop, told apart only by
which key was pressed, are hard to predict.

## 20. AI assistants go through the command-line tool, on closed projects
An assistant starts `wren-cli mcp` and speaks MCP with it. That needs no new program, library or
network port, and the user decides by adding it. It writes a project only through Wren's own code, never
while a window has it open, because two programs writing one file is how work gets lost. Working in the
open window is a later step ([AI-DESIGN.md](AI-DESIGN.md)).

## 21. Five tools, grouped by risk
A tool for every operation would fill an assistant's memory before it began. Each tool holds the
operations that could do about the same harm, so a user can always allow looking and be asked about the
rest. `ai/catalog.rs` lists every operation once, and the tools, the help and the checks come from it.

## 22. An export runs plugins outside Wren, whatever they are set to
**Run inside Wren** is for a plugin that misbehaves in a process of its own while it is heard and its
window is used. An export's copy has no window, and loading it inside Wren holds Wren's window, one
plugin after another. So an export loads every plugin in a helper process first. A plugin is loaded
in Wren only if no helper can be started at all, or if it does not load in its helper and is set to
**Run inside Wren**. Any other plugin that fails in its helper is not tried inside Wren, which it
could close.

## 23. Enter pauses where it is; Space and Stop go back
This replaces 19. Going back to where playing started stays what Space and the Stop button do,
because practising a part means hearing it again from the same place. Listening through a long song
and stopping to fix something needs the song to stay where it was, so Enter and the Pause button do
that, and play on from there. The two keys are told apart by their names in the button hints and the
shortcut list. A recording stopped by Enter keeps the playhead where it stopped.

## 24. Selected tracks change together, in the track list and the mixer
This replaces 18. Volume, pan, mute, solo, arm and the track's menu act on every selected track
when the track used is one of them, and on that track alone when it is not, so setting one track by
itself is a click away in either place. Each change is one undo step. A group pulled to the bottom
is remembered while Wren is open, so bringing the same tracks back up brings their balance back;
it is not saved, as a project should not carry a mix it no longer plays.

## 25. Old MIDI items keep leaving out notes held over their start
A note that starts before a MIDI item and is still held at its start now sounds from the start, as a
held note should when an item is cut or slipped. Doing that for every item would change songs made
before, where such notes were silent and the part was arranged around that. So the item carries a
switch: new items have it on, and items from older files have it off, which is what they did. The
switch is saved only when it is on, and the file needs format 7 only if an item with it on really has
a note held over its start. A song that makes no use of it is saved as before. If an older build saves
the file, it drops the switch, and the item goes back to what it did there; that changes nothing that
was made with that build.

## 26. Count-in counts before playing as well as recording
It used to count only before a recording, and someone who chose it and pressed play heard nothing and
took it for broken. A count is for coming in on time, which playing along needs as much. It is off
until chosen, so play starts at once for everyone else. Loops on the Practice screen are not counted
in: a song there has a tempo of its own, which the project's clicks would not fit.

## 27. Writing automation is a switch, and lets go of what it is not holding
Moving a fader while playing writes nothing until the red button beside Record is on, because most
fader moves are a mix being set, not a part of the song, and points written by accident are a chore
to find. While it is on the timeline has a red frame and says so. A fader or knob writes only while
held and goes back to its old line when let go, so a small change in one place does not flatten the
rest of the song. A switch or a list has no "held": it keeps what was chosen until playing stops,
which is how it would be used. Each pass is one undo step, as the user made it as one gesture.
Plugin settings are not written: Wren does not automate them yet.

## 28. Points move with items only when asked
An item moved over a fade or a filter sweep usually means the sweep should go with it, but songs made
before had their automation stay put when items moved, and a lane covers many items at once. So the
project carries a switch, off by default and saved only when on, which needs format 7. With it on,
the points over each moved item go with it, the points where it lands are replaced, and a copy made
with Ctrl leaves the points where they are.

## 29. Instruments in older songs keep to the controllers they followed
The synth and the sampler now follow volume, pan and aftertouch, and the sampler the mod wheel and
expression. A part recorded from a keyboard may hold these already, unheard, and following them would
change a song made before. So following them is a setting, **All controllers**, that is on in every new
instrument and off in one loaded from an older file, which lacks the setting. Resetting an instrument or
choosing a sound keeps it as it is.

## 30. Your own sounds are kept for you, and a copy with each project
A sound saved for the synth belongs to the person, so it is kept with Wren's settings and offered in
every project. A project holds all of its settings anyway; it also keeps a copy of each of the person's
sounds that it uses, so that on another computer the sound is named and can be added there. Copies that
no instrument uses any more are dropped when sounds are chosen or saved.

## 31. A sampler with one file is saved as before
A sampler can play several files, each on keys and velocities of its own, and loop part of one. These
are kept as zones (`FxSlot::zones`), which only a build that reads format 7 plays. A sampler whose
files come down to one, on every key and with no loop, goes back to being saved as its one file
(`FxSlot::sample`) with its Root note, so that a song which uses none of this opens in an older build
as it did. Each file is one of the project's files like the single one, so collecting, finding missing
files and clean-up treat them all the same.

## 32. A recovery copy follows changes within a quarter of a second, at a cost it limits
A change used to reach the recovery copy a second later, and plugins were asked for settings they changed
without saying so every half minute. Looking at the project costs time that grows with its size, so the next look
waits ten times as long as the last one took (never less than a quarter of a second), and writing is still on its
own thread. Plugin settings are read every five seconds while nothing plays, when reading cannot come between a
plugin and the sound, and every half minute while something does.

## 33. A renamed audio file is found by what is in it, remembered in the project
The project file keeps a fingerprint for each audio file (`Media::fingerprint`): its length, and a hash of the file
whole if it is up to a megabyte and otherwise of sixteen pieces of 64 KB spread across it. It is written when the
project is saved, from the file if it is there and from the project if it is not, so a file that is lost keeps
the one it had. It is a hint, so it needs no new format: a build that does not know it ignores it. It is left
out of undo steps and of what counts as a change. A search prefers a file with the fingerprint to one that only
has the name, and takes no file by contents alone that has another length. Sixteen pieces are not the whole file:
two files that differ only where none of them looks would be taken for one.

## 34. A pack is not compressed, and its names are never used as paths
A packed song is the project and its files one after the other, each followed by a number that stands for it.
Unpacking makes the folder itself and gives every file a name of its own from what the pack calls it: the last part
after `/` or `\`, without what Windows forbids, never a device name, never one that differs from another only in
letter case, with an extension Wren does not know changed to `.audio`. A file is created only if there is none
of that name, so nothing is written over. Because nothing is compressed, a pack that claims more than its own
length is refused before anything is written, and what is written is never more than the pack. A new folder is
the only thing that can be made: a failure removes the files it made and the empty folders, and never a folder
that was there.

## 35. Where a project is open is not marked in its folder
The mark that tells another Wren a project is open was a file beside the project, which Windows will not let
anyone rename the folder around. It is now a named lock that Windows keeps (a mutex), named after the project's full path
in lower case, so renaming a project's folder in Windows works while it is open. Windows lets go of it however the
program ends. It is not a file in the settings folder, because a program started by another app from the Microsoft
Store can be shown a copy of that folder, and an assistant would then take an open project for a closed one. The
file of older versions is still looked for. A take being recorded is a file in the folder held open, and is
the one thing that still stops the rename, which is what keeps a recording safe. A project that is saved where its
folder has gone is not saved, and the message says to use Save as, because making the folders again would leave
a project with none of its audio.

## 36. An assistant in the open window is off, asks, and is limited by a list
The link from `wren-cli` to a project that is open is off until the user switches it on in Options > AI
assistants, because anything that can talk to Wren could otherwise change the user's work. Switched on, it is
a Windows named pipe: it can be limited to one Windows user and to this computer, which a network port
cannot (AI-DESIGN.md turned a port down). Each assistant is asked once in the window, because an assistant's
own program may not ask, and the name it gives is only a label. What it may do is one list in `ai::live`, so
that something added later does not become reachable by accident. Recording, arming, inputs and plugins are
not on it: the user decides when the microphone opens, and plugin windows and settings need a person.
Undo and redo stay Wren's own, so that going back is the user's. A list of changes is one step.

## 37. Tempo changes are kept in beats, and one place turns time into beats
A tempo change is kept at a place counted in quarter notes from the start, with its tempo, in the project's
`tempo_changes`; items, markers and automation stay in seconds. Kept in beats, a change stays on its beat
when a tempo before it changes, which is what a musician means by "from bar 17". `ld_core::tempo` and
`ld_core::time` are the one place that turns seconds into beats and bars and back; the grid, snapping, the
clock, the piano roll, the AI tools and the engine's click and count-in ask them. A project without changes
takes the sums it always took, so it looks, plays and saves the same, byte for byte, and is written as format 6.
The engine gets the map as a list of steady stretches made before it is handed over, and only looks one up
while playing. Changes of time signature came after it, and are number 47.

## 38. Several MIDI inputs play at once, and a track can choose one
Every input ticked in Audio settings is opened, each in one of 16 slots of the engine's; what is played is
tagged with its slot. An armed track with an instrument hears all of them, as it heard the one before, until
the user chooses one for it, which is kept with the track by name (format 7), so it still applies when the
keyboard is plugged into another socket. A name that is not in use is kept and shown as such, not removed.
The settings file keeps the first input where older versions read it. On an instrument track the input chip
chooses the MIDI input in place of the audio input, which an instrument does not record from.
Round a loop the engine numbers each message by the time round it was played in, and records the pedal and
wheel again at the start of each one, so each time round is a take with what it needs to sound as played. The
passes go in take lanes the way audio does, and the last whole one is comped in; a pass with no notes is left
out rather than made an empty take.

## 39. Stretch markers pin places in the file to places in the item
A stretch marker holds a place in an audio item's file and where that place falls in the item's "unit time",
the time it would take at speed 1. The item's speed scales unit time, so changing the speed keeps every
part's share, and moving a marker changes only the parts on its two sides. The first marker added also pins
the item's two ends, so the item keeps its length and its end stays in place. Kept in the file's time,
markers stay with the sound when the item is split, trimmed or slipped. The stretched copy is made piece by
piece at each part's speed, in one pass, and is named by the markers as well as the speed, so a changed
marker makes a new copy. An item without markers takes every sum it took before, and a project with markers is
format 7. Until a copy is ready the item plays a quick version, its file read faster or slower between
samples, in time but at another pitch; an export never plays it and waits for the copy.

## 40. Items follow the tempo only when the user asks
An item keeps its place in seconds when the tempo changes, as it always has, unless "Follow tempo changes" is
ticked for it in the item's settings; no item is ticked for the user, so a song made before sounds the same after
any tempo edit. A ticked item is moved by the edit that changes the tempo, in the same undo step, so nothing
needs to watch for it later and playback never meets a half-moved song. An audio item keeps its beats by
playing faster or slower as a whole, with its stretched copy made as for any speed; a tempo change in the
middle of it is met at its two ends, not inside it, which stretch markers can do by hand. A MIDI item's notes
are moved one by one, so they are on their beats on both sides of a change. The flag is format 7.

## 41. A key from an older song keeps its point and its timing
A key (sidechain) can now be taken before its track's effects or after its fader, and lined up with the
audio it drives when plugin delay makes it late. A key saved before these existed is taken after its
track's effects and is not lined up, as it always was, and neither is written into its file, so an older
song sounds as it did and is saved in its old format. A key chosen now is lined up, because a ducking
effect that acts late is the more surprising result. Lining up holds the keyed track back at its start
rather than inside it, so that the track stays one piece of delay that the rest of the routing knows.

## 42. Takes recorded together are comped together, and a track can leave
Tracks armed and recorded in one pass, such as two microphones on one cabinet, are comped together, so
that picking a part on one cannot leave the others out of step and out of phase. The group is saved, and
a track can leave it from its take lane's menu. Editing a take in its own lane changes only the take:
what plays is the comp, and it is changed only by comping again, so no edit can silently change the
song. A take keeps its speed and pitch, and comping copies them.

## 43. Crossfades for overlaps are made only when asked
An item dropped wholly inside another cuts that one around it, with fades at both ends, as comping does.
Overlaps that are already in a project are faded only by Edit > Crossfade overlapping items, for the
items chosen, and never when a project is opened, because opening a song must not change how it sounds.

## 44. The pan of a send is after its level, with the track's pan law
A send's pan places its copy the way the track's pan knob places the track, so that a send at the centre
sounds as a send did before, and is not written. It has no lane yet: the send's level does.

## 45. Practice: short loops, kept loops, the trainer while recording, and hearing less
A loop may be as short as a tenth of a second; one under half a second, which older builds refused, makes
the file format 7. Replacing a song's file asks whether its loops stay, because a better recording of the
same song wants them and another song does not. The Speed Trainer runs while recording, and the
recording is cut into one take for each time round, each at the speed it was played, from what the engine
reports, never from timing on the screen. Hearing only the song and the guitar is a setting and solos a
copy of the project sent to the engine, so the project's own mute and solo never change. The Songs
menu keeps the last 200 songs and finds them by name.

## 46. Automation of a plugin's settings is on a fixed grid of the timeline
A plugin is given its lane's value at every 64th sample of the timeline, at its place in the block, and
once at the start after a jump. The grid belongs to the timeline, not to the blocks the sound card asks
for, so playing and export give a plugin the same values at the same samples, and the two agree. A value
that has not changed is not sent. VST3 gets them as parameter points, CLAP as parameter events, and a
plugin in its helper process gets the place with each value. A setting moved by automation is not the
user's: it is not stored in the project, makes no undo step and does not mark the project changed, so
automation and the project's copy of the settings do not fight. A lane is kept with its points when its
plugin is missing, restarted or crashed, and is named by the setting's id until the plugin runs again.

## 47. A time signature changes at a bar, and a gradual tempo moves evenly in time
A change of time signature is kept by the number of the bar it starts, not by a place in beats, so it always
falls on a bar line, and an earlier change of signature moves it along with the music. A gradual tempo
change belongs to the change that is arrived at: the tempo moves to it from the one before, evenly in time,
so that the sums have an exact answer both ways and the engine can look them up as it does steady ones.

## 48. Mute and solo lanes work beside the buttons
A track is muted while its button or its lane says so, and the same for solo. So the buttons always do what
they say while mixing, and a lane never has to change a button behind the user's back. Which tracks are heard
is worked out for the whole project at every point where a mute or solo lane changes, before the engine is
given the graph, as solo on one track silences others. An export with lanes sounds as playing does.

## 49. A closed folder's lane edits the tracks inside, and never moves an item by accident
An item in a closed folder's lane belongs to a track that is not shown. Dragged in time it stays on that
track, as the lane cannot say which hidden track is meant. Dragged to another lane it goes to the track
shown there. Strips too low for a name leave out the fade and volume handles, which would cover the strip.

## 50. Lost Windows audio is waited for, not replaced
When a device chosen by name goes away, Wren waits for that device and plays nothing meanwhile. Going over to
another would send a guitar meant for headphones to speakers, where an open microphone can howl. With the
system default the user has left the choice to Windows, so Wren opens what Windows gives. The tries are few
and further and further apart, so a device that does not open does not hold the window up again and again.

## 51. Six accents to choose from, not any colour

Each accent is a set of shades checked against what lies behind them, dark and light. A
free choice would allow a Play button whose sign cannot be read, or one as red as Record.

## 52. Pages slide as pictures

The sidebar's tabs and the two screens lie side by side, so turning to one moves it in from
its side. Only its picture moves, over the last picture of the page that leaves. Nothing is
drawn twice, and the page can be used before the slide is over.
