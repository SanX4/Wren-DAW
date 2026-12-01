Wren {VERSION} for 64-bit Windows
A small, free multitrack studio and practice room for guitarists.

START
  Open Wren from the Start menu, or run wren.exe in the portable copy.
  To hear something: File > Open demo project, then press Space.

PLAY YOUR GUITAR THROUGH AN AMP SIM
  1. Options > Audio settings: choose ASIO, pick your interface's driver, Apply.
  2. Ctrl+T makes a track. Click FX on it, then + Add effect > VST3 plugins.
  3. Click the track's R button, pick your input under In, switch on Mon.
     Use headphones.
  No sound? The track's M (mute) button must be off. Try the other inputs.

PRACTISE
  Ctrl+P opens the metronome and the Speed Trainer.

KNOW BEFORE YOU START
  A plugin that crashes while in use closes Wren. Wren keeps a recovery copy of
  unsaved work every 30 seconds and offers it back the next time it starts, so a
  crash can lose the latest changes. Save your project often all the same.

wren-cli.exe is the command-line tool (render, plugins, demo, devices,
check-audio).

More help: https://github.com/SanX4/Wren-DAW

LICENSE AND SOURCE CODE
  Copyright (c) 2026 SanX4. Wren is free software under the GNU General Public
  License, version 3 (file LICENSE.txt). It comes with NO WARRANTY.
  Other software in these programs: THIRD-PARTY-LICENSES.txt.

  The complete source code for this version is at
    https://github.com/SanX4/Wren-DAW/tree/v{VERSION}
  The programs also include code from Steinberg's ASIO SDK 2.3.4, used under its
  GPL version 3 option. Steinberg provides that source at
    https://download.steinberg.net/sdk_downloads/ASIO-SDK_2.3.4_2025-10-15.zip
  Building also needs Rust, the MSVC build tools, the Windows SDK and LLVM's
  libclang; the steps are in the project's README.

ASIO is a registered trademark of Steinberg Media Technologies GmbH.
VST is a registered trademark of Steinberg Media Technologies GmbH.
