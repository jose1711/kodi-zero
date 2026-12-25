# Kodi Zero

A keyboard remote for Kodi 21 on CardputerZero, built with Gh0st SDK v1.
Open it to see the selected Kodi window and control, or the current track,
episode or channel.

## Install

Copy the arm64 package to the device and run
`sudo apt install ./kodi-zero_0.1.0_arm64.deb` in its directory.
Allow remote control from other systems in Kodi. Use a trusted network.
Kodi Zero sends commands and text, including passwords, over plain TCP.

Open Kodi Zero, type the Kodi host name or IP address and press Enter.
Tab cycles through host, TCP port (9090) and seek step (10 seconds, range
1–600). Settings live in `~/.local/share/kodi-zero/settings.json`.
Later launches go straight to the remote. Offline commands are discarded.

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
| T / P | Type text / settings |
| 5 / 6 / 7 / 8 | Text / home / settings / app menu |
| Fn+H / hold Esc for 3 seconds | Help / close |

In full-screen video, Z/C seek by the configured step, F/X jump forward
or back by Kodi's big step, and Enter opens the controls. Arrows navigate
again in dialogs and overlays. Hold arrows, J/L or V/B to repeat.

Kodi input requests open the editor automatically. For manual entry, open a
text field in Kodi first. Enter sends the line and Esc cancels locally.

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
`dist/kodi-zero_0.1.0_arm64.deb`. The SDK test driver saves 2× previews
of the 320×170 screen to `dist/shots/` when `KODI_SHOTS` is set.
