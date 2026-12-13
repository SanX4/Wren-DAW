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
- The update check is the only thing that goes online. It asks `api.github.com` for the latest
  release, naming only the program and its version, and never downloads or runs anything.
- Releases are not code-signed. Check downloads against `SHA256SUMS.txt` from the release.
