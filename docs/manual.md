# Kodi Zero manual

The short version is in the [README](../README.md). Fn+H shows the keys on the
device.

## Connect

Open Kodi Zero and wait a second. Every Kodi that announces itself on this
network appears in a list. Pick one with R/X and F, check the filled-in form
and press Enter. If yours is missing, pick **Enter address**, type its host
name or IP address and press Enter. Esc goes back to the list.

The search goes on while the list is open, so a Kodi that starts later still
appears. Kodi has to run and to announce itself: in Kodi see **Settings →
Services → General → Announce services to other systems**. The search stays
within the local network. It does not reach Kodi over a VPN, in another subnet
or on Wi-Fi that isolates its clients. It uses multicast DNS and probes no
addresses or ports.

**Connection refused** means that the host answers but nothing accepts
connections on the TCP port. Either Kodi is not running, or **Settings →
Services → Control → Allow remote control from applications on other systems**
is off. Kodi announces itself even then, so it still appears in the list.

The app saves the IP address of a found Kodi. If the router gives it another
one later, reserve the address in the router or change the host under **P**.

In the form Tab cycles through host, TCP port (9090) and seek step (10 seconds, range
1–600). Settings live in `~/.local/share/kodi-zero/settings.json`.
Later launches connect directly to the last selected Kodi. Older settings load
automatically. While offline, only Wake on LAN sends a command.
The remote reconnects after about 10 seconds of silence while waiting for
a TCP reply. HTTP requests have separate time limits.

## One set of keys

The same letters work on the remote, in every list, in the Kodi log and in
confirmations. Their places on the keyboard form a cross.

| Left | Centre | Right |
| --- | --- | --- |
| | **R** ↑ | |
| **D** ← | **F** OK | **G** → |
| **Z** Back | **X** ↓ | **C** Context menu |

Hold a direction to repeat. In lists D and G move by a page. Enter and
Backspace also work on the remote, Enter and Esc in lists.

Letters type only in text fields and in a list's filter. In add-ons,
folders, favourites and channels press **T** to start the filter. **Enter**
ends typing and keeps the filter, so the letters move again. **Esc** while
typing clears it. Digits go to the filter at once, without T. The bottom
line shows the current filter next to T.

The arrows printed on the keys (Fn+F/X/Z/C) still work as arrows. Fn does
not combine with the cross: Fn+D is the volume of the device itself.

Menu 8 is the exception. The printed arrows work there without Fn: **F** ↑,
**X** ↓, **Z** and **C** by a page. **Enter** picks a row, **Esc** or **8**
closes the menu. R, D and G move there as well.

Press **4** in the menu to find a row by its name. Type a part of it, or
parts of more words, such as `sub off`. Accents do not matter. The best match
comes first and **Enter** runs it. **Fn+F** and **Fn+X** move to another one.
**Esc** ends the search and shows the whole menu on the row it found, where
**6** can pin it.

Press **6** on a row of the menu to pin it, and again to unpin it. Hold **8**
for 0.7 seconds and only the pinned rows stay. A short press still opens the
whole menu. These pins have nothing to do with Kodi's own favourites on **0**.

## More actions on 4 to 7

The bottom line shows what **4** to **7** do. Press a modifier and it shows
another set. **8** is always the menu.

| | 4 | 5 | 6 | 7 |
| --- | --- | --- | --- | --- |
| | Back | Add-ons | Home | Play or pause, hold to stop |
| **Shift**, places | Favourites | TV and radio | Home | Weather |
| **Fn**, what plays | Subtitles | Audio track | Go to time | Play queue |
| **Ctrl**, tools | Debug mode | Codec info | Kodi log | Update the video library |
| **Alt**, the TV | TV on | TV standby | Sleep timer | TV and power |
| **Sym**, on Zero | [Speak on the TV](#intercom) | [TV screen](#tv-screen-on-zero) | [RPC explorer](#rpc-explorer) | [Camera to TV](#camera-to-tv) |

Tap Shift, Fn, Ctrl or Sym and then the digit, or hold them together. The
keyboard keeps those four for the next key. Alt has to be held. The sets are there
while Kodi is online and no text is being typed. The same actions are in
menu 8.

**Debug mode** switches Kodi's debug log together with its overlay on the TV,
and the same key switches it off. **Codec info** works during playback.

Your own commands can take any of these 20 places, see `key` below.

## Custom commands

Your own rows appear in menu 8 under **Custom**, just above the last section,
**App**. **Up** from the first row goes round to the end. They can be pinned
like any other row. Write them on the device into `~/.local/share/kodi-zero/settings.commands.json`:

```json
[
  {"name": "Update library", "method": "VideoLibrary.Scan"},
  {"name": "Run my script", "method": "Addons.ExecuteAddon",
   "params": {"addonid": "script.example"}},
  {"name": "Open weather", "builtin": "ActivateWindow(weather)"},
  {"name": "Skin", "builtin": "ReloadSkin()", "confirm": true, "key": "Ctrl+7"}
]
```

| Key | Meaning |
| --- | --- |
| `name` | Text of the row, up to 40 characters, each only once |
| `method`, `params` | A method of the [Kodi JSON-RPC API](https://kodi.wiki/view/JSON-RPC_API) and its parameters, if any |
| `builtin` | Instead of a method, a [built-in function](https://kodi.wiki/view/List_of_built-in_functions) |
| `confirm` | `true` asks for a second Enter |
| `key` | Puts the command on **4** to **7** under Shift, Fn, Ctrl, Alt or Sym, for example `Ctrl+7`. It replaces what is [there](#more-actions-on-4-to-7). Seven or eight letters of the name fit, so a short name is best |

The app reads the file when it starts and whenever it returns to the front,
also after the screen was off. It never writes to it. A row with a mistake is
left out and a message names the first one. The limit is 50 rows, the same
for every Kodi.

For a method the app shows whether Kodi accepted it. Methods go over HTTP, so
a slow one does not hold up the remote. Without Kodi's web server they go over
TCP. There Kodi does nothing else until it is done, and the app waits up to 90
seconds.

A built-in function goes through EventServer, which needs the same settings as
[TV and power](#tv-power-and-sleep-timer) and sends no answer, so a misspelt
function does nothing.

## Multiple Kodi instances

Press **P** to manage up to 12 connections. Use R/X to select
one. F edits it, A or 5 [finds or adds](#connect) one, S or 6 changes the shared seek step,
and 7 asks before deleting. Tab moves between host, TCP port,
optional name, HTTP port, [web server login](#web-server-login) and optional
wake MAC. Enter saves and Esc goes
back. Names can include spaces and accents
(up to 64 characters). A blank name shows the host.

Press **W** to switch, even offline. With two connections it toggles them.
With three or more, choose with R/X and F. The check marks the current
Kodi. Its name appears in the top bar when several connections are saved.
Switching discards the old draft, pending requests and held keys. While
editing a remote text draft, W inserts a letter and Ctrl+W switches Kodi. Cancelling the picker
keeps the draft.

## Web server login

If Kodi has a password under **Allow remote control via HTTP**, press **P**,
pick the Kodi, press **F** and **Tab** past HTTP. Type the user name and the
password from Kodi. A blank name means `kodi`, Kodi's own default. Without
the right login add-ons, channels, pictures and the Kodi log do not load and
the app says that Kodi wants a login. The other keys work anyway, because
Kodi has no password for its TCP port.

Each Kodi has its own login, and it goes only to that Kodi. Changing the host
clears the login unless you type a new one in the same edit. It travels without
encryption, so it keeps out other users of the network but not someone who
listens on it. The settings file holds it as plain text and only your user can
read the file.

## TV buttons over infrared

**V** and **B** change Kodi's own volume. For the TV itself, Zero learns five
buttons of the TV remote and sends them over infrared.

Until volume is learned, **Shift+V** and **Shift+B** ask Kodi to pass it on
over HDMI-CEC. That needs a TV or receiver that accepts it. Kodi does not
report the level of the TV, so neither screen can show it. Without such a
device Kodi changes its own level instead. Kodi Zero then says so and does
not try again until the next connection.

| Button | Learn | Send |
| --- | --- | --- |
| Volume up / down | Ctrl+B / Ctrl+V | Shift+B / Shift+V, hold to repeat |
| Mute | Ctrl+M | Shift+M |
| Power | Ctrl+P | Shift+P |
| Input | Ctrl+I | Shift+I |

Press the learning keys, point the TV remote at Zero and press the button
briefly, twice. Some remotes (Philips and others with RC5 or RC6) need
a third press. **8 → Learn TV buttons** lists all five and shows which are
already learned.

The codes belong to the current Kodi, so another room can have another TV.
They are saved in the settings file and work while Kodi is offline.
Learning again replaces a code.

The receiver does not report the carrier frequency. Zero uses 40 kHz for
Sony, 36 kHz for RC5 and RC6 and 38 kHz for all others.

## Recently opened and the previous channel

**Shift+H** lists the last 20 videos, songs, channels and stations opened
from this app, newest first. F opens one again and T filters.

**K** works like the last-channel button of a TV remote. It opens the item
before the current one, and pressed again it comes back. When nothing or
something started elsewhere is playing, it opens the latest item. A launch
that Kodi refuses does not change the order. What you start with another remote or
change with R/X in full-screen TV is not in the list.

The list is kept per Kodi in `settings.recent.json` beside the settings.
Add-on addresses can contain access tokens, so only your user can read the
file. Folders and YouTube actions that ask first are never stored. Deleting
a Kodi or changing its address deletes its list.

## Subtitles, audio and time

**Shift+N** lists the subtitles and **Shift+A** the audio tracks of what is
playing. The check marks the current one. N and A alone still step to the
next one.

**Shift+J** goes to a typed time. In a video of an hour or more `1:23` means
hours and minutes, in a shorter one minutes and seconds. `1:23:45` and a
plain number of minutes work in both. A space or a dot can replace the colon.

## Play queue

Press **Q** on a video or song in an add-on, in favourites or in the recent
list to play it after everything already queued. **Shift+Q** shows the queue
and F plays the chosen item at once. Kodi goes on by itself when an item
ends. The list shows up to 100 items, starting 20 before the current one.
A live stream does not end, so pick the next item from the queue.
Opening anything the usual way clears the queue in Kodi.

## Camera to TV

**Shift+C** or **8 → Camera to TV** offers to show Zero's own camera in Kodi.
**Start** takes the place of what is playing. **Sound from the microphone** is
off every time and has to be switched on before the start. Here **F** and **X**
move as in menu 8, **Enter** picks and **Z** goes back. With Zero and the
TV in one room the sound comes back as an echo. **S** turns it all off. So does leaving the app,
stopping it with another remote or opening something else in Kodi. The screen
stays on meanwhile and the bar says **On air**.

The picture is 1280x720 at 25 frames per second, about 1.5 seconds behind.
**Shorter delay (experimental)** cuts that to well under a second: the first
moments carry squeezed time stamps, so Kodi plays them faster and catches up.
It leaves Kodi little in reserve, so a weak Wi-Fi may stop the picture. If
that happens within a minute, the app goes back to the normal delay. The
choice lasts until the app closes.

The camera needs the package `python3-picamera2`, which the
CardputerZero image has, and an IPv4 connection to Kodi. A helper process
serves the stream only while it is shown, only to the address of that Kodi
and under a random path. It is not encrypted and nothing is saved. Two
programs cannot use the camera at once, so close the Camera app first.

CardputerZero Lite has no camera. The row is missing from menu 8 there and
**Shift+C** only says so. Everything else works the same. USB cameras are not
supported.

After a gap in the network Kodi would show an ever older picture. The app
watches for that and opens the stream again when it is over 4 seconds behind.

## TV, power and sleep timer

Press **1** for TV and power or **2** to wake the TV and select Kodi's
HDMI input. The panel also offers TV standby and toggle. Enable HDMI-CEC
and allow remote control from other systems in Kodi. Before sending, Kodi
Zero checks EventServer, remote access and the configured UDP port
(normally 9777). A sent message confirms only local UDP transmission. If Kodi
does nothing, check that a firewall on its computer lets this UDP port in.

Choose **Sleep timer** for 15, 30, 60 or 90 minutes. Kodi runs two named
alarms, one to stop playback and one to put the TV on standby. They keep
running when Kodi Zero closes. Setting a new timer replaces both alarms.
Cancel timer clears both.
**When this ends** sets the alarms to 20 seconds after the end of the current
video. While the app is in front it moves them after a pause or a seek and
cancels them when you stop the video, open another or switch Kodi. In the
background it cannot, so a pause made with another remote then cuts the end
off. The timer is refused while the app cannot yet tell a live stream from
a video near its end. Each action uses two separate UDP packets, so
delivery of both cannot be guaranteed.

Suspend, shutdown and reboot require confirmation. Only actions supported
by the current Kodi appear. Prefer suspend if you plan to wake Kodi later.

When Kodi is offline press **3** to wake it. The remote saves the MAC
from the local IPv4 ARP table on the first successful connection if
available. To set it manually, press P, select the host, press Enter and
Tab past HTTP and the login. Enter 12 hex digits with optional colons or hyphens.
Changing the host clears the previous MAC unless you supply a new one.

Wake sends a magic packet to the LAN and limited broadcast addresses on
UDP port 9. Kodi Zero tries to reconnect more frequently for 90 seconds.
Wake on LAN requires support in the host, firmware and network adapter.
It may work from suspend only.

## Paging through lists

Press **D** to move up one page and **G** to move down. Hold to repeat.
Each step moves by the number of visible rows and stops at the first or
last item. This works in add-ons, folders, YouTube results, favourites,
channels, Kodi management and switching, the TV panel, the sleep timer and
menu 8. Typing and Backspace edit the end of the filter.

## Add-ons and YouTube

For add-on logos, folders and YouTube search, enable remote control via HTTP in Kodi.
Check the HTTP port under **P → Enter → HTTP** (default 8080), and
the [login](#web-server-login) if Kodi has one. Use this only on a trusted
network. Basic remote controls work without the web server.

Press **E** or **5** to browse enabled video and music plug-ins in one
alphabetical list. A musical note marks music plug-ins. **Tab** narrows the
root to Music, then Video, then back to All, together with the typed text.
The line below the list shows the current kind. The app remembers it until
you quit or switch Kodi. Tab does nothing inside a folder. Press T to filter
the current list, R/X to move and F to open a folder or start playback.
Z restores the parent
list with its filter and selection. At the root, Z returns to the remote.
After playback starts, E resumes where you left off. Switching Kodi clears
the history. It holds up to 12 levels and about 4 MiB of list data.
Long selected titles wrap beside the list, below the preview when present.

Press **Q** on the remote to search YouTube. Enter submits the query to
Kodi's YouTube add-on. Esc discards it. In the results, T filters the
current list locally. A warning triangle marks YouTube actions such as
signing out. These ask for confirmation. A search that would
exceed 12 levels starts a new history from the add-on list.

Press T while a folder loads to filter the incoming list. Letters
and spaces stay local. Z cancels loading and Ctrl+W switches Kodi during loading.

Folders and `plugin://` launches use HTTP so the TCP channel stays free
for status, text and notifications. Replies need a Content-Length header
and may take up to 90 seconds. Z stops waiting for a folder. Kodi may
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

Type a number and press **F**. For example, **9 → 2 → 4 → F**
tunes channel 24 in the current list. Exact matches come first, followed by numbers starting
with those digits. If the exact number is missing, use R/X to pick
a suggestion. Press **T** and type a name to filter without accents or case
(`cafe` finds `Café TV`).

You can type while the list loads. Press F when the channel is visible.
An early F without a selection is ignored. The list refreshes on each
visit and stays in memory until you switch Kodi. Listing and tuning require
Kodi HTTP control and a configured PVR client. Hidden channels are skipped.

On full-screen PVR TV and in full-screen PVR radio visualization, **R/X**
change stations once per press. They navigate in Kodi menus and overlays. Add-on streams keep their usual
controls. The remote shows the current title below the station when space
allows. Live radio shows the station without a clock or progress bar.
Audio with no reported duration is treated as live.
A channel started from an add-on looks like a plain video to Kodi. Its
length is only the buffer of the stream and keeps growing. The remote
recognises that from the second growth, usually within 25 seconds, and shows
**Live TV** without a clock or progress bar. Until then the clock stays
hidden near the end of the buffer.

## Kodi log

Open **8 → Kodi log** for the last 128 KiB of the current Kodi log.
The newest entry is at the bottom. **R/X** scroll one line.
**D/G** move one page. Hold to repeat. **E** switches between
all entries and warnings (**W**) plus errors (**E**), including their
tracebacks. **F** refreshes and jumps to the end. **Z** closes the panel.

Kodi HTTP control must allow range requests to the log through VFS.
The viewer checks the standard CoreELEC/LibreELEC, OSMC and Linux Kodi
paths. If the log is in none of them, as on a desktop, it asks Kodi where its
add-ons are and looks next to them. Kodi serves only files inside a media
source, so there the folder with the log, or one above it, has to be a
source of videos, music or pictures. It remembers the working path per
connection in memory. It stops if the server ignores the range and never
polls for updates.

The worker masks URL credentials, query values, stream headers, IPTV
credentials and sensitive fields before display. It may hide the rest
of a line to avoid exposing a value. Treat unfamiliar log formats as
potentially sensitive. The app drops the log on close and never saves
or forwards it.

## Favourites and artwork

Press **0** or choose **8 → Favourites**. After **T**, type words
from a title in any order. Case and accents are ignored.
F plays a file or opens a folder and Z returns.
The list refreshes on each visit and stays in memory until you switch Kodi.
The maximum JSON reply is 1 MiB. A plug-in item can still launch via
TCP if the HTTP connection could not be established. Once connected, even
a missing reply or an HTTP error never triggers a second launch.

Previews, video covers and fanart use Kodi's optional HTTP server. Set its port
under P → Enter → HTTP (default 8080). If the login is wrong
or an image fails, the remote works without artwork. Only the connected
Kodi is contacted. JPEG and PNG images are limited to 1 MiB, 4096 pixels
per side and 4 megapixels. If an original is too large or cannot be decoded,
the remote asks Kodi once for a copy that fits within 168 × 168 pixels.
All attempts for a preview share a four-second deadline.
The app decodes images in an isolated copy of
its own executable and holds at most eight small previews in RAM.

Both views show dimmed artwork during playback and pause.
Use **8 → Fanart background** to turn it off or back on for all connections.
It defaults to on. The remote asks Kodi for a 320-pixel-wide image, trying
fanart first, then a thumbnail and finally a poster. It crops to fill the
screen and darkens the picture once in the decoder. Only the current
background stays in RAM (108,800 bytes). The small cover loads separately.

For PVR TV and radio, the station logo and programme picture load
independently. The background prefers fanart, then the current programme
thumbnail. The station logo is excluded even when Kodi repeats it in
another field. With only a logo, the background stays dark.

The cover view shows the logo on the right, with the thumbnail as
a fallback. The key pad view places a small logo beside the station
name when it fits. Long names keep the full text width. Dark logos get
a light backing. Programme changes use the existing playback refresh.

## Details of what plays

Press **I** during playback and Zero shows the title, year, genre, rating,
length, director and actors, with the picture and sound format on the last
line. The fanart stands under the cover, or the picture of the programme under
the logo of the station. **Shift+F** shows it on the
[whole display](#fanart-on-the-whole-display). Nothing appears on the TV.

| Key | Action |
| --- | --- |
| R or X | The whole cast with roles |
| F | The plot, or the lyrics of a song |
| R X / D G | Move by a line / by a page there |
| Z | Back |
| I | Leave and show Kodi's own info on the TV |
| Space, S, J, L, V, B, M | Play or pause, stop, seek, volume and mute, as on the remote |

The app shows only what Kodi knows, and leaves out the rest. For a video from
an add-on that is what the add-on filled in. Lyrics are those stored with the
song, without their timing. For a TV channel the details describe the current
programme. When another item starts, its details replace the old ones.

While nothing plays, **I** opens Kodi's info for the selected item on the TV.

## Fanart on the whole display

Press **Shift+F** on the remote or in the details to see the fanart of what
plays on the whole display, without the dimming of the background. It works
also with the fanart background switched off.

| Key | Action |
| --- | --- |
| D or G | The other pictures that Kodi has: thumbnail and poster |
| 0 | Hide the line with the keys or show it again |
| Space, S, J, L, V, B, M | Play or pause, stop, seek, volume and mute, as on the remote |
| Z | Back |

A wide picture loses a little at the edges to fill the display, a poster is
shown whole. The pictures come over Kodi's HTTP server.

## TV screen on Zero

Press **Shift+S**, or **Sym** and **5**, to see Kodi's screen on Zero, for
example to control Kodi from another room.

| Key | Action |
| --- | --- |
| R X D G, F, Z, C, H, I, O | Control Kodi as on the remote. A new picture follows |
| Space, J, L, V, B, M, N | Playback, volume and subtitles, as on the remote |
| 1 to 9 | Look closer at one of nine parts, 1 is the top left |
| 0 | The whole screen. Pressed there, it hides the line with the keys or shows it again |
| A | Take new pictures one after another, about one a second. **A** again stops it |
| S | Save the picture on Zero in `Pictures/Kodi`, up to 1920 pixels wide |
| Tab | Take a new picture |
| Esc | Leave |

**S** does not stop the film here. Take care with **A** on battery: the display
stays on until you stop it, leave or lose the connection.

It is a picture and not a video. A new one comes about two seconds after the
last key, and a dot in the corner says that it is on its way. When Kodi asks
for text, the remote opens so that you can type.

Kodi has to allow control over HTTP and by EventServer, as for the
[TV buttons](#tv-power-and-sleep-timer). It keeps one picture, `kodi-zero.png`,
and overwrites it each time: in memory (`/dev/shm`) on Linux, otherwise in its
folder for temporary files, where **A** takes a picture only every five seconds
or so. While the
screensaver dims the TV, the picture is dark too. Some devices leave a playing
video out of the picture, so only the menus over it are visible.

## Intercom

Press **Shift+T**, or **Sym** and **4**, to say something through the
speakers of the TV. Hold **F** (or Space or Enter), wait for *Speak now*, speak
and let go. The bar shows how loud you are. A message has up to 30 seconds.
**Z** or Esc drops it while you still hold the key.

Kodi cannot play a message over a film, so the message interrupts what plays.
Afterwards Kodi goes back: to the TV channel, or to the film or song about two
seconds before the place where it stopped. A paused film is paused again.
**Z** ends a message early. If somebody chooses something else meanwhile, that
stays. Stay on this page until the message ends: leaving ends it and sends
Kodi back at once.

The microphone runs only while you hold the key and nothing is saved. Zero
offers the message to this one Kodi under an address that nobody can guess,
without encryption, and Kodi has to be able to reach Zero on the network. It
needs the package `python3-av`.

## RPC explorer

Press **Shift+R**, or **Sym** and **6**, for a list of every JSON-RPC method
that the connected Kodi has. **T** filters it and **F** opens a method: what it
does, what it takes and which permission it needs. **F** again runs it.

Type the parameters as `name=value` with spaces between them. The needed ones
are already there.

| Write | Kodi gets |
| --- | --- |
| `playerid=1 properties=title,year` | `{"playerid": 1, "properties": ["title", "year"]}` |
| `limits.end=20` | `{"limits": {"end": 20}}` |
| `item.file="/films/Long Valley.mkv"` | `{"item": {"file": "/films/Long Valley.mkv"}}` |
| `{"playerid": 1}` | The same JSON |

The answer opens in lines, **R** and **X** move by a line, **D** and **G** by a
page. An answer may have 1 MiB, so limit long lists. Only methods that read run
at once. All others ask first, because they may change or delete something in
Kodi. The explorer keeps what you typed until the app closes. A method that
you use often can become one of your [custom commands](#custom-commands).

Kodi has to allow control over HTTP.

## Cover or key pad

Press **Tab** on the remote or select the first item in **menu 8** to swap
the picture on the right between the cover and a drawing of the keys. It
also works offline and is saved for all Kodi connections. The keys are the
same in both views.

## Remote keys

| Key | Action |
| --- | --- |
| R X D G | Up, down, left, right |
| F or Enter / Z or Backspace | Select / back |
| C | Context menu |
| K | Previous channel or item |
| Tab | Show the cover or the key pad |
| 1 / 2 / 3 | TV and power / TV on and select Kodi / wake offline Kodi |
| H / I / O | Home / [details of what plays](#details-of-what-plays), I again shows Kodi's info on the TV / on-screen controls |
| Space / S | Play or pause / stop |
| J / L | Seek back / forward |
| V / B / M | Kodi volume down / up / mute |
| Shift+V / B / M / P / I | TV volume down / up / mute / power / input over infrared, volume also over HDMI-CEC |
| Ctrl+V / B / M / P / I | Learn that button from the TV remote |
| Shift+H | Recently opened |
| Shift+N / Shift+A | Choose subtitles / audio track |
| Shift+J | Go to time |
| Q in a list / Shift+Q | Add to the play queue / show it |
| N / A | Next subtitle / next audio track |
| Y / U | Decrease / increase subtitle delay during video |
| E / Q | Browse add-ons / search YouTube |
| 0 | Favourites |
| T | Type text |
| W / P | Switch Kodi / manage connections and seek step |
| 4 / 5 / 6 / 7 | Back in Kodi / add-ons / home / play or pause |
| 7 held for 0.7 s | Stop |
| 8, then 4 | Find a menu row by its name |
| 8 held for 0.7 s | Only the pinned menu rows (**6** in the menu pins one) |
| 8 | App menu (**Kodi home** is on the TV, **Home** near the end leaves to the device), including subtitle search, subtitles off, Kodi log, volume, mute, TV controls and the app version |
| 9 | TV or radio by number or name, Tab switches lists |
| Fn+H / hold Esc for 3 seconds | Help / close |

After 35 seconds without a key the device turns its screen off and pauses the
app. The first key only wakes it. An open menu then still shows the same row.

The four remote shortcuts appear when Kodi is online. **4** sends the
same Back command as Backspace. Esc still handles local navigation.
Digits type normally in text and search fields.
A short press of **7** plays or pauses when you let go. Hold it until the
red bar fills to stop instead. Space still reacts at once.

The remote shows **V** (quieter), **B** (louder), **M** (mute or unmute)
and **1** (TV and power) whenever Kodi is online. The percentage is Kodi's
volume. **MUTED** means sound is off even if the level is above zero.
The app reads the level and mute state once per connection, then follows
Kodi notifications, including changes from other remotes. Kodi does not notify
about a mute over HDMI-CEC, so after **M** the app reads the state again and
**MUTED** may take up to two seconds to change.

V and B move Kodi's level by 5% and Kodi shows the same level on the TV. They
never touch the volume of the TV, so 100% is as loud as the TV is set. For
more use **Shift+B**. M mutes the TV if Kodi controls it over HDMI-CEC,
otherwise Kodi. V and B also end a mute.

In full-screen video, D/G seek by the configured step. R/X change channels
on TV or jump by Kodi's big step in other videos. F opens the controls.
The letters navigate again in dialogs and overlays. Hold a direction, J/L, V/B or
Y/U to repeat. Channel changes never repeat.
Choose a download in Kodi’s subtitle search using the same keys.
A Kodi subtitle service add-on must be configured for downloads.

Kodi input requests open the editor automatically, also when Kodi's
keyboard or number pad was open before the app connected or came back to
the front. After Esc press T to open it again. Enter sends the line and Esc cancels
locally. A draft survives a disconnect, a failed write or a switch to another
app. Press Enter to retry once Kodi is ready. Drafts never send automatically.

When Kodi closes the field, the remote ignores typing until the keyboard
has been quiet for 650 ms. This keeps the last letters from triggering
remote commands.
