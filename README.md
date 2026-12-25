# Kodi Zero

A keyboard remote for Kodi 21 on CardputerZero, built with Gh0st SDK v1.
Browse the selected Kodi item while a compact playback panel shows the
title, status, time and progress. Full-screen video and music visualization
give the whole screen to the current track, episode or channel.

Kodi Zero uses a built-in blue palette and leaves the system theme unchanged.
See [the SDK patch notes](vendor/README.md) for the local changes.

## Install

Copy the arm64 package to the device and run
`sudo apt install ./kodi-zero_0.3.0_arm64.deb` in its directory.
Allow remote control from other systems in Kodi. Use a trusted network.
Kodi Zero sends commands and text, including passwords, over plain TCP.

Open Kodi Zero, type the Kodi host name or IP address and press Enter.
Tab cycles through host, TCP port (9090) and seek step (10 seconds, range
1–600). Settings live in `~/.local/share/kodi-zero/settings.json`.
Later launches connect directly to the last selected Kodi. The first save
upgrades 0.1.0 and 0.2.0 settings automatically. Offline commands are discarded.
While Kodi is busy, polling waits for pending replies. The remote reconnects
after about 10 seconds of silence while awaiting a reply. A slow add-on
gets up to 90 seconds of silence during a favourite launch.

## Multiple Kodi instances

Press **P** to manage up to 12 connections. Use F/X or the arrows to select
one. Enter edits it, A or 5 adds one, S or 6 changes the shared seek step,
and D or 7 asks before deleting. Tab moves between host, TCP port,
optional name and HTTP port. Enter saves and Esc goes back. Names can include spaces and accents
(up to 64 characters). A blank name shows the host.

Press **W** to switch, even offline. With two connections it toggles them.
With three or more, choose with F/X and Enter. The check marks the current
Kodi. Its name appears in the top bar when several connections are saved.
Switching discards the old draft, pending requests and held keys. While
typing, W inserts a letter and Ctrl+W switches Kodi. Cancelling the picker
keeps the draft.

## Favourites and artwork

Press **R** and type any words from a title, in any order. Case and Slovak
accents are ignored. F and X type letters here. Use Fn+F/X or Up/Down
to select a row, Enter to play a file or open a folder, and Esc to return.
The list refreshes on each visit and stays in memory until you switch Kodi.
The maximum JSON reply is 1 MiB. Launches are never retried automatically.

Previews and video covers use Kodi's optional HTTP server. Set its port
under P → Enter → HTTP (default 8080). If the server requires a password
or an image fails, the remote works without artwork. Only the connected
Kodi is contacted. JPEG and PNG images are limited to 1 MiB, 4096 pixels
per side and 4 megapixels. The app decodes them in an isolated copy of
its own executable and holds at most eight small previews in RAM.

## Keys

| Key | Action |
| --- | --- |
| F X Z C, with or without Fn | Up, down, left, right |
| Enter / Backspace | Select / back |
| H / K / I / O | Home / context menu / info / on-screen controls |
| Space / S | Play or pause / stop |
| J / L | Seek back / forward |
| V / B / M | Volume down / up / mute |
| N / D / A | Next subtitle / subtitles off / next audio track |
| Y / U | Decrease / increase subtitle delay during video |
| G | Open Kodi subtitle search during video |
| R | Search favourites |
| T | Type text |
| W / P | Switch Kodi / manage connections and seek step |
| 5 / 6 / 7 / 8 | Text / home / play or pause / app menu |
| Fn+H / hold Esc for 3 seconds | Help / close |

In full-screen video, Z/C seek by the configured step, F/X jump forward
or back by Kodi's big step, and Enter opens the controls. Arrows navigate
again in dialogs and overlays. Hold arrows, J/L, V/B or Y/U to repeat.
Choose a download in Kodi’s subtitle search using the arrows and Enter.
A Kodi subtitle service add-on must be configured for downloads.

Kodi input requests open the editor automatically. If Kodi's keyboard or
number pad was already open, press T. Enter sends the line and Esc cancels
locally. A draft survives a disconnect, a failed write or a switch to another
app. Press Enter to retry once Kodi is ready. Drafts never send automatically.

When Kodi closes the field, the remote ignores typing until the keyboard
has been quiet for 650 ms. This keeps the last letters from triggering
remote commands.

## Build and test

Use the pinned Cargo dependencies and Rust toolchain. Packaging needs
Python 3, GNU tar, gzip, install and ar. The integration tests use loopback.

```sh
mkdir -p target/tmp
export TMPDIR="$PWD/target/tmp" CARGO_NET_OFFLINE=true
cargo fmt --check
cargo clippy --all-targets -- -D warnings
KODI_SHOTS=1 cargo test
./build-deb.sh
```

The script cross-builds the static musl binary and writes
`dist/kodi-zero_0.3.0_arm64.deb`. The SDK test driver saves 2× previews
of the 320×170 screen to `dist/shots/` when `KODI_SHOTS` is set.
