# Security policy

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private reporting instead:
[Report a vulnerability](https://github.com/SanX4/Wren-DAW/security/advisories/new).

Say what an attacker can do, how to reproduce it and which version you tried. This is a small
project, so there is no promised response time.

## Supported versions

Only the latest release gets fixes.

## Good to know

- VST 3 and CLAP plugins are programs. Running one in its own process keeps a crash from closing
  Wren, but it does not limit what the plugin can do on your computer: install only ones you trust.
- A project file names the plugins and audio files it uses, so open projects only from people you
  trust.
- An AI assistant can use Wren only after you add `wren-cli mcp` to it yourself. It can then read your
  projects and the facts of audio files, make and change projects, export and open Wren. Those
  operations never replace or delete a file you had, open no network paths, and cannot record or play.
  The assistant itself most likely sends what it reads, such as names of songs, tracks and folders, to
  the company that makes it, and it may have other tools that Wren knows nothing about.
- Names in a project can be written to mislead an assistant. Wren tells it that they are not
  instructions, but only the limits above are sure to hold.
- Updating is the only thing in Wren that goes online. Wren asks `api.github.com` for the latest release
  when it starts, which can be switched off, naming only the program and its version.
- An update is downloaded and installed only when you press the buttons for it. It comes over HTTPS
  from this repository's releases and is used only if its SHA-256 is the one GitHub lists. That
  guards against a damaged or swapped file, not against someone who controls the repository.
- Releases are not code-signed. Check downloads against `SHA256SUMS.txt` from the release.
