# Try Wren with your guitar

Thank you for helping. Wren is a free recording studio and practice room for
guitarists. This takes about 30 minutes, and what helps most is hearing **where you
got stuck**, even for a moment. Nothing you find is too small.

**You need:** a PC with 64-bit Windows 10 or 11, your guitar, an audio interface and
wired headphones. An amp sim plugin (VST3 or CLAP) is nice to have, not required.

Do the steps in order. If one does not work, write down what you saw and go on to the
next.

## 1. Install it

1. Download the **Setup** file from the
   [latest release](https://github.com/SanX4/Wren-DAW/releases/latest) and run it.
2. Windows may say it does not recognise the file, because Wren is not code-signed
   yet. The release page shows how to check your download. If you choose to run it,
   click **More info**, then **Run anyway**.
3. In Wren, choose **File > Open demo project** and press **Space**. You should hear a
   short song. **Space** again stops it.

## 2. Hear your guitar

1. Choose **File > New project...** and give your song a name.
2. Open **Options > Audio settings**, choose **ASIO (less delay)**, pick your
   interface's own driver and press **Apply**. If it has none, stay on **Windows
   audio**.
3. Press **Ctrl+T** for a new track. Click its round button with the dot, after **M**
   and **S**, to arm it. Click **In** and pick your guitar's input, then switch on
   **Mon**.
4. If you have an amp sim: click **FX** on the track, then **Add effect > Plugins**.

No sound? Wren writes the reason beside the track's name. Hear yourself twice? Switch off
direct monitoring on your interface.

## 3. Record a short song

1. Switch on **Options > Metronome**. Click **Count-in** (the four dots by the play
   button) and choose **1 bar**.
2. Press **Ctrl+R**, play about a minute of rhythm guitar, and press **Space** to stop.
3. Listen back. **Is your playing as tight with the click as when you played it?**
4. Press **Ctrl+T** for a second track, set it up the same way, switch off the first
   track's dot, and record a lead part over the rhythm.

## 4. Fix one mistake

1. Drag in the ruler, above the tracks, over a bar or two you want to play again.
2. Click **Punch-in** (the dot in brackets by the play button) and press **Ctrl+R**. The
   song starts two bars earlier, and only the marked part is recorded.
3. Listen to the joins, then click **Punch-in** again to switch it off.

## 5. Save, export and reopen

1. Press **Ctrl+S**. Then press **Ctrl+Alt+R** and export an MP3.
2. Play the MP3 in another program. Does it sound like it did in Wren?
3. Close Wren, open it again and open your song. Is everything as you left it?

## 6. Practise a song

1. Choose **File > New project...** again, then press **Ctrl+P**.
2. Press **Open a song...** and pick a song file you have.
3. Drag across the waveform over a hard part, choose **70%** and press **Play loop**.

## Tell us how it went

Copy this, fill it in, and send it back to whoever sent you this page. You can also
[open an issue](https://github.com/SanX4/Wren-DAW/issues), which is public and needs a
GitHub account: leave out anything private.

```text
Wren version (Help > About Wren):
Windows 10 or 11:
Audio interface, and ASIO or Windows audio:
Amp sim, if any:
Program you normally record with, if any:

1. Install it:          worked / problem:
2. Hear your guitar:    worked / problem:
3. Record a short song: worked / problem:
   In time with the click?  yes / late / early
4. Fix one mistake:     worked / problem:
5. Save and export:     worked / problem:
6. Practise a song:     worked / problem:

Where did you get stuck or have to guess?
Any crackles, freezes or crashes? What were you doing?
What annoyed you most?
Would you use it again? Why, or why not?
```

A screenshot helps when something looks wrong. **You do not need to send your
recordings.** They stay on your computer, in `Documents\Wren`.

To remove Wren, use **Settings > Apps > Installed apps** in Windows. Your songs stay.
