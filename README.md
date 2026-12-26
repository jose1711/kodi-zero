# Kodi Zero

A keyboard remote for Kodi 21 on CardputerZero, built with Gh0st SDK v1.
Browse the selected Kodi item while a compact playback panel shows the
title, status, time and progress. Full-screen video and music visualization
give the whole screen to the current track, episode or channel.

Kodi Zero uses a built-in blue palette and leaves the system theme unchanged.
See [the SDK patch notes](vendor/README.md) for the local changes.

## Install

Copy the arm64 package to the device and run
`sudo apt install ./kodi-zero_0.8.4_arm64.deb` in its directory.
Allow remote control from other systems in Kodi. Use a trusted network.
The remote uses unencrypted TCP, UDP and HTTP. Typed text may include passwords.

Open Kodi Zero, type the Kodi host name or IP address and press Enter.
Tab cycles through host, TCP port (9090) and seek step (10 seconds, range
1–600). Settings live in `~/.local/share/kodi-zero/settings.json`.
Later launches connect directly to the last selected Kodi. Older settings load
automatically. While offline, only Wake on LAN sends a command.
The remote reconnects after about 10 seconds of silence while waiting for
a TCP reply. HTTP requests have separate time limits.

## Multiple Kodi instances

Press **P** to manage up to 12 connections. Use F/X or the arrows to select
one. Enter edits it, A or 5 adds one, S or 6 changes the shared seek step,
and D or 7 asks before deleting. Tab moves between host, TCP port,
optional name, HTTP port and optional wake MAC. Enter saves and Esc goes
back. Names can include spaces and accents
(up to 64 characters). A blank name shows the host.

Press **W** to switch, even offline. With two connections it toggles them.
With three or more, choose with F/X and Enter. The check marks the current
Kodi. Its name appears in the top bar when several connections are saved.
Switching discards the old draft, pending requests and held keys. While
editing a remote text draft, W inserts a letter and Ctrl+W switches Kodi. Cancelling the picker
keeps the draft.

## TV, power and sleep timer

Press **1** for TV and power or **2** to wake the TV and select Kodi's
HDMI input. The panel also offers TV standby and toggle. Enable HDMI-CEC
and allow remote control from other systems in Kodi. Before sending, Kodi
Zero checks EventServer, remote access and the configured UDP port
(normally 9777). A sent message confirms only local UDP transmission.

Choose **Sleep timer** for 15, 30, 60 or 90 minutes. Kodi runs two named
alarms, one to stop playback and one to put the TV on standby. They keep
running when Kodi Zero closes. Setting a new timer replaces both alarms.
Cancel timer clears both. Each action uses two separate UDP packets, so
delivery of both cannot be guaranteed.

Suspend, shutdown and reboot require confirmation. Only actions supported
by the current Kodi appear. Prefer suspend if you plan to wake Kodi later.

When Kodi is offline press **3** to wake it. The remote saves the MAC
from the local IPv4 ARP table on the first successful connection if
available. To set it manually, press P, select the host, press Enter and
Tab past HTTP. Enter 12 hex digits with optional colons or hyphens.
Changing the host clears the previous MAC unless you supply a new one.

Wake sends a magic packet to the LAN and limited broadcast addresses on
UDP port 9. Kodi Zero tries to reconnect more frequently for 90 seconds.
Wake on LAN requires support in the host, firmware and network adapter.
It may work from suspend only.

## Paging through lists

Press **Fn+Z** or **Left** to move up one page, **Fn+C** or **Right** to
move down. Hold to repeat. Each step moves by the number of visible rows
and stops at the first or last item. This works in add-ons, folders,
YouTube results, favourites, Kodi management and switching, the TV panel,
the sleep timer and menu 8.

In lists without a filter, **Z** and **C** also page. In a filter they
type letters. Typing and Backspace edit the end of the filter. Left and
Right still move the cursor in settings, Kodi text and the YouTube search
box. The remote keeps its normal navigation and seek commands.

## Add-ons and YouTube

For add-on logos, folders and YouTube search, enable remote control via HTTP in Kodi.
Check the HTTP port under **P → Enter → HTTP** (default 8080). The app
requires access without HTTP authentication. Use this only on a trusted
network. Basic remote controls work without the web server.

Press **E** or **5** to browse enabled video and music plug-ins in one
alphabetical list. A musical note marks music plug-ins. **Tab** narrows the
root to Music, then Video, then back to All, together with the typed text.
The line below the list shows the current kind. The app remembers it until
you quit or switch Kodi. Tab does nothing inside a folder. Type to filter the
current list, use Fn+F/X or Up/Down to move, and press Enter to open a
folder or start playback. Esc restores the parent
list with its filter and selection. At the root, Esc returns to the remote.
After playback starts, E resumes where you left off. Switching Kodi clears
the history. It holds up to 12 levels and about 4 MiB of list data.
Long selected titles wrap beside the list, below the preview when present.

Press **Q** on the remote to search YouTube. Enter submits the query to
Kodi's YouTube add-on. Esc discards it. In the results, typing filters the
current list locally. A warning triangle marks YouTube actions such as
signing out. These require a second Enter to confirm. A search that would
exceed 12 levels starts a new history from the add-on list.

Start typing while a folder loads to filter the incoming list. Letters
and spaces stay local. Esc cancels and Ctrl+W switches Kodi during loading.

Folders and `plugin://` launches use HTTP so the TCP channel stays free
for status, text and notifications. Replies need a Content-Length header
and may take up to 90 seconds. Esc stops waiting for a folder. Kodi may
still finish the request, but the remote ignores its reply. Up to four HTTP
RPCs can run at once, including cancelled requests still finishing.

If the add-on opens a keyboard on the TV, type on the remote and press
Enter to continue the same request. Esc also closes that keyboard. Kodi
does not identify the source of a keyboard notification. After Esc the
remote dismisses one late prompt only while that folder is still pending
and no other command has intervened.

## TV and radio

Press **9** or choose **8 → Channels** in either remote layout. **Tab**
switches between TV and Radio and clears the filter. Each list has its own
numbering. The app starts on TV and remembers your choice until you quit.

Each row shows the current programme when available. The strip below the
four rows shows the selected programme's title, local start and end times,
progress and a small picture. Search matches station names only. When the
selected programme ends, the open panel refreshes once, at most once per
minute. It keeps your filter and selection.

Type a number and press **Enter**. For example, **9 → 2 → 4 → Enter**
tunes channel 24 in the current list. Exact matches come first, followed by numbers starting
with those digits. If the exact number is missing, use the arrows to pick
a suggestion. Type a name instead to filter without accents or case
(`ct24` finds `ČT24`). Use **Fn+F/X** to move, **Fn+Z/C** to page and
**Esc** to go back.

You can type while the list loads. Press Enter when the channel is visible.
An early Enter without a selection is ignored. The list refreshes on each
visit and stays in memory until you switch Kodi. Listing and tuning require
Kodi HTTP control and a configured PVR client. Hidden channels are skipped.

On full-screen PVR TV and in full-screen PVR radio visualization, **Up/Down**
change stations once per press (**F/X** in standard, **R/X** in classic).
Arrows navigate in menus and overlays. Add-on streams keep their usual
controls. The remote shows the current title below the station when space
allows. Live radio shows the station without a clock or progress bar.
Audio with no reported duration is treated as live.

## Kodi log

Open **8 → Kodi log** for the last 128 KiB of the current Kodi log.
The newest entry is at the bottom. **F/X** or Up/Down scroll one line.
**Z/C** or Left/Right move one page. Hold to repeat. **E** switches between
all entries and warnings (**W**) plus errors (**E**), including their
tracebacks. **R** refreshes and jumps to the end. **Esc** closes the panel.

Kodi HTTP control must allow range requests to the log through VFS.
The viewer checks the standard CoreELEC/LibreELEC, OSMC and Linux Kodi
paths. It remembers the working path per connection in memory. It stops
if the server ignores the range and never polls for updates.

The worker masks URL credentials, query values, stream headers, IPTV
credentials and sensitive fields before display. It may hide the rest
of a line to avoid exposing a value. Treat unfamiliar log formats as
potentially sensitive. The app drops the log on close and never saves
or forwards it.

## Favourites and artwork

Press **R** or choose **8 → Favourites** in the classic layout. Type words
from a title in any order. Case and Slovak accents are ignored.
F and X type letters here. Use Fn+F/X or Up/Down
to select a row, Enter to play a file or open a folder, and Esc to return.
The list refreshes on each visit and stays in memory until you switch Kodi.
The maximum JSON reply is 1 MiB. A plug-in favourite can still launch via
TCP if the HTTP connection could not be established. Once connected, even
a missing reply or an HTTP error never triggers a second launch.

Previews, video covers and fanart use Kodi's optional HTTP server. Set its port
under P → Enter → HTTP (default 8080). If the server requires a password
or an image fails, the remote works without artwork. Only the connected
Kodi is contacted. JPEG and PNG images are limited to 1 MiB, 4096 pixels
per side and 4 megapixels. If an original is too large or cannot be decoded,
the remote asks Kodi once for a copy that fits within 168 × 168 pixels.
All attempts for a preview share a four-second deadline.
The app decodes images in an isolated copy of
its own executable and holds at most eight small previews in RAM.

Both remote layouts show dimmed artwork during playback and pause.
Use **8 → Fanart background** to turn it off or back on for all connections.
It defaults to on. The remote asks Kodi for a 320-pixel-wide image, trying
fanart first, then a thumbnail and finally a poster. It crops to fill the
screen and darkens the picture once in the decoder. Only the current
background stays in RAM (108,800 bytes). The small cover loads separately.

For PVR TV and radio, the station logo and programme picture load
independently. The background prefers fanart, then the current programme
thumbnail. The station logo is excluded even when Kodi repeats it in
another field. With only a logo, the background stays dark.

The standard layout shows the logo on the right, with the thumbnail as
a fallback. The classic layout places a small logo beside the station
name when it fits. Long names keep the full text width. Dark logos get
a light backing. Programme changes use the existing playback refresh.

## Remote layouts

Press **Tab** on the remote or select the first item in **menu 8** to switch
layouts, even offline. Standard is the default. The choice is saved for all
Kodi connections. Lists, menus, text entry and settings keep their usual keys.

In **classic** mode the on-screen pad takes the place of the small video cover.
Its keys follow the physical keyboard.

| Left | Centre | Right |
| --- | --- | --- |
| | **R** ↑ | |
| **D** ← | **F** OK | **G** → |
| **Z** Back | **X** ↓ | **C** Context menu |

Hold a direction to repeat. In full-screen video D/G seek by the configured
step and F opens the controls. R/X jump forward or back, or change channels
once per press on full-screen PVR TV or radio. Use **menu 8** for Favourites, Subtitles off and
Find subtitles. Fn arrows, Enter,
Backspace, K and all other shortcuts still work.

## Standard keys

| Key | Action |
| --- | --- |
| Tab | Switch remote layout |
| 1 / 2 / 3 | TV and power / TV on and select Kodi / wake offline Kodi |
| F X Z C, with or without Fn | Up, down, left, right |
| Enter / Backspace | Select / back |
| H / K / I / O | Home / context menu / info / on-screen controls |
| Space / S | Play or pause / stop |
| J / L | Seek back / forward |
| V / B / M | Volume down / up / mute |
| N / D / A | Next subtitle / subtitles off / next audio track |
| Y / U | Decrease / increase subtitle delay during video |
| G | Open Kodi subtitle search during video |
| E / Q | Browse add-ons / search YouTube |
| R | Search favourites |
| T | Type text |
| W / P | Switch Kodi / manage connections and seek step |
| 4 / 5 / 6 / 7 | Back in Kodi / add-ons / home / play or pause |
| 7 held for 0.7 s | Stop |
| 8 | App menu, including Kodi log, volume, mute, TV controls and the app version |
| 9 | TV or radio by number or name, Tab switches lists |
| Fn+H / hold Esc for 3 seconds | Help / close |

The four remote shortcuts appear when Kodi is online. **4** sends the
same Back command as Backspace. Esc still handles local navigation.
Digits type normally in text and search fields.
A short press of **7** plays or pauses when you let go. Hold it until the
red bar fills to stop instead. Space still reacts at once.

The remote shows **V** (quieter), **B** (louder), **M** (mute or unmute)
and **1** (TV and power) whenever Kodi is online. The percentage is Kodi's
volume. **MUTED** means sound is off even if the level is above zero.
The app reads the level and mute state once per connection, then follows
Kodi notifications, including changes from other remotes.

In full-screen video, Z/C seek by the configured step. F/X change channels
on TV or jump by Kodi's big step in other videos. Enter opens the controls.
Arrows navigate again in dialogs and overlays. Hold arrows, J/L, V/B or
Y/U to repeat. Channel changes never repeat.
Choose a download in Kodi’s subtitle search using the arrows and Enter.
A Kodi subtitle service add-on must be configured for downloads.

Kodi input requests open the editor automatically, also when Kodi's
keyboard or number pad was open before the app connected or came back to
the front. After Esc press T to open it again. Enter sends the line and Esc cancels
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
`dist/kodi-zero_0.8.4_arm64.deb`. The SDK test driver saves 2× previews
of the 320×170 screen to `dist/shots/` when `KODI_SHOTS` is set.
