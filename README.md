# Kodi Zero

A keyboard remote for Kodi 21 on the M5Stack CardputerZero.

| | |
| --- | --- |
| ![Remote with the key pad](docs/images/classic-fanart-playing.png) | ![TV channels](docs/images/now-tv.png) |
| ![Favourites](docs/images/favourites-preview.png) | ![Add-ons](docs/images/addons.png) |
| ![Details of a film](docs/images/details.png) | ![TV and power](docs/images/power.png) |

- Remote with the title, time, progress, cover and dimmed fanart of what plays, or the fanart alone on the whole display
- Cast, plot, lyrics and stream details on Zero's own screen, not over the film
- Add-ons, YouTube search, favourites, recently opened items and a play queue
- TV and radio channels by number or name, with the current programme
- Typing into Kodi's text fields, also when Kodi asks first
- Choice of subtitles and audio track, jump to a time, sleep timer
- TV over HDMI-CEC, or over infrared with codes learned from the TV remote
- Wake on LAN, suspend, shutdown and reboot
- Kodi's screen shown on Zero, to control it from another room
- Every JSON-RPC method of Kodi to read about, run and see the answer
- Intercom: hold a key, speak, and the TV says it, then the film goes on
- Zero's own camera shown on the TV (not on CardputerZero Lite, which has none)
- Finds Kodi on the local network by itself
- Several Kodi instances and a viewer of the Kodi log
- Your own commands in the menu and under a modifier, from a [JSON file](docs/manual.md#custom-commands)

The **[manual](docs/manual.md)** describes all of it, including every key.

## Install

Download the package from
[Releases](https://github.com/jose1711/kodi-zero/releases), copy it to the
device and run this in its directory:

```sh
sudo apt install ./kodi-zero_0.20.0_arm64.deb
```

In Kodi, turn on these in **Settings → Services → Control**:

- **Allow remote control from applications on other systems**, required
- **Allow remote control via HTTP**, for add-ons, channels, pictures and the
  Kodi log. If it has a password, enter it in the app under **P**, after the
  HTTP port

Then open Kodi Zero and pick your Kodi from the list. If it is not there, pick
**Enter address** and type its host name or IP address.

**Use a trusted network.** The remote uses unencrypted TCP, UDP and HTTP, and
typed text may include passwords. A Kodi web server without a password is
open to everyone on that network.

## First keys

| | |
| --- | --- |
| **R** **X** **D** **G** | Up, down, left, right |
| **F** / **Z** | OK / back |
| **C** | Context menu |
| **Space** / **S** | Play or pause / stop |
| **V** / **B** / **M** | Volume down / up / mute |
| **8** | Menu with everything else. **4** finds a row by its name, **6** pins a row, holding **8** shows only pinned rows |
| **Shift** / **Fn** / **Ctrl** / **Alt** / **Sym** | Other actions on **4** to **7**, see the bottom line |
| **Fn+H** | Help |

## Status

Developed on Gh0st OS 0.7.2 with Kodi 21.3 on CoreELEC. The SDK also supports
M5's stock firmware, but Kodi Zero has not been tried there. These parts pass
the automated tests but have not been confirmed on real hardware yet:

- learning and sending infrared codes
- the sleep timer and Wake on LAN
- the shorter camera delay together with sound
- CardputerZero Lite

Known limit: for a moment after connecting the title can read "Unknown title".

## Build and test

Needs Rust through rustup, Python 3, GNU tar, gzip, install and ar.
The integration tests use loopback.

```sh
cargo fetch --locked
mkdir -p target/tmp
export TMPDIR="$PWD/target/tmp" CARGO_NET_OFFLINE=true
cargo fmt --check
cargo clippy --all-targets -- -D warnings
KODI_SHOTS=1 cargo test
./build-deb.sh
```

Only `cargo fetch` needs the network. The script cross-builds the static musl
binary and writes `dist/kodi-zero_0.20.0_arm64.deb`. With `KODI_SHOTS` set,
the tests save 2× pictures of the 320×170 screen to `dist/shots/`.

Kodi Zero is built with [Gh0st SDK](https://github.com/therezor/CardPuterZeroOS)
v1, included here with [local patches](vendor/README.md).

## Licence

[MIT](LICENSE). The package carries the licences of the libraries and fonts
it contains.

Kodi Zero is an unofficial app. It is not affiliated with or endorsed by the
Kodi Foundation, M5Stack or YouTube. Kodi® is a trademark of the Kodi
Foundation.
