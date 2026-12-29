# Gh0st SDK v1 for Kodi Zero

Source: [CardPuterZeroOS](https://github.com/therezor/CardPuterZeroOS/tree/8e5f043e84b17b750606b9b434546901fdc075d0)
at commit `8e5f043e84b17b750606b9b434546901fdc075d0` (Gh0st OS 0.7.2).

This directory contains the Rust sources and manifest of `gh0st-app` 1.0.0,
its changelog, the included `docs/sdk.md`, the upstream MIT [license](LICENSE)
and the unmodified [notices](crates/gh0st-app/NOTICES.txt) shipped in the
Debian package. The small local workspace manifest supplies the upstream
package metadata and pins the unchanged SDK dependencies to the same git
revision. Offline builds use the existing Cargo cache and root lockfile.

## Local patch

[app-palette.patch](app-palette.patch) contains the changes to the three SDK
source files. Apply with `patch -p1 < app-palette.patch` from a fresh copy
of this subset at the revision above. The copy here already has the patch.

- The root page can return a fixed palette from `Page::app_palette`.
  The device, simulator and test driver use the same runtime constructor.
  Pages that return the default `None` still follow the system palette.
- With a fixed palette, the runtime skips palette changes while continuing
  to load settings normally, including on resume. Kodi Zero defines its
  colors in [src/palette.rs](../src/palette.rs).
- The shell bar protocol carries status and tone but no palette. When the
  shell offers a bar, the fixed-palette runtime sends `bar 0` and uses the
  SDK's local status bar with the device clock, battery and link indicators.
  Shell-only badges for notices, root and network tools are unavailable on
  that bar. System overlays such as the hold-to-close strip stay with the OS.
- `Driver::with_config` starts a test with an existing scratch configuration
  so tests can check startup and reload without changing `HOME`.

## Switching remotes

Apply [reset-interaction.patch](reset-interaction.patch) after the palette
patch. It adds `Cx::reset_interaction()` to clear the SDK keyboard's held
keys and the current toast between targets. Enter on a list does not itself
cancel a repeating arrow. Without this reset a held arrow could be sent to
the newly selected Kodi. The patch is included in this copy.

## Fn arrows

[fn-keys.patch](fn-keys.patch) makes named command keys use the SDK's
`keys::layered` mapping. The keyboard driver sends an arrow code directly,
while simulator scripts send Fn plus a letter. Both now match the explicit
arrow commands before the remote's bare F, Z and C bindings.
The one-line patch is included here and applies with `patch -p1` in this directory.

## Menu paging

[menu-pages.patch](menu-pages.patch) adds Left/Right paging on action rows
in the SDK's menu. The menu handles keys before the page receives them.
It counts the rows drawn, excluding section headings. A held key continues
paging across value rows. A fresh press on a toggle or choice keeps the
SDK's value controls. The patch is included and applies with `patch -p1`
in this directory.

## Tap and hold on one chip

[hold-command.patch](hold-command.patch) adds `Chip::hold_runs`. Holding the
key for 0.7 s runs a second command. A shorter press runs the chip's own
command on release, so only one of them runs. A menu, dialog or text field
opened meanwhile drops both, and a held key does not type into it. The patch
is included, applies with `patch -p1` in this directory and does not change
chips without a second command.

## Letters that move

[cross-keys.patch](cross-keys.patch) replaces the SDK's bare F/X/Z/C arrows
with R/X/D/G, F for Enter and Z for Esc. It covers pages, menus, Help,
pickers and dialogs without a text field, so the SDK's own screens match
the remote. Fn+F/X/Z/C stay arrows as printed on the keys. A letter that
acted does not type into what it opened. `Page::digits_type` lets a page
take digits, including 4, while letters move. The SDK's unit tests in the
patched files are updated. They run in a full checkout with these patches.

## A menu that survives the dark

[keep-menu.patch](keep-menu.patch) keeps the menu open with its row when the
app leaves the front, which also happens when the screen goes dark. The SDK
closes it, so the key pressed after waking reached the page behind it. The
menu reads the page's commands again on return. Help and pickers still close.

## Printed arrows in the menu

[menu-arrows.patch](menu-arrows.patch) gives the menu back the arrows printed
on F/X/Z/C, without Fn. There F is up and Z is left, so only Enter picks and
Esc closes. R, D and G still move. Other screens keep the letters above.

## Pinned rows in the menu

[menu-pins.patch](menu-pins.patch) adds `Command::pin` and `Page::pin`. In the
menu 6 pins the selected row or lets it go, and the page keeps the choice.
Holding 8 for 0.7 s leaves only the pinned rows. The whole menu opens at once
as before, and any other key ends the hold. Pages that pin nothing work as
they did.

## Chips under a modifier

[modifier-chips.patch](modifier-chips.patch) adds `Bars::layer_chip`. While
Shift, Fn, Ctrl or Alt alone is down, the bar shows that set of chips and keys
4 to 7 run their commands. The driver sends Fn and a digit as F1 to F10, so
F4 to F8 count as well. 8 stays the menu. A page's own commands come first,
and while a page is typing the modifiers only type. Help lists the sets.
Pages without such chips work as before.

## Chips under Sym

[sym-chips.patch](sym-chips.patch) adds Sym to those modifiers. The SDK's key
does not say that Sym is down, so the runtime remembers its code 383. The
driver sends Sym and 4 to 8 as the symbols `$ % ^ & *` on codes 40, 41, 43,
51 and 52. They count as digits only while Sym is down.

## Search in the menu

[menu-find.patch](menu-find.patch) adds a search to the menu. 4 starts it and
the bar shows the query. Rows match when their label has all the typed words,
best first. Enter runs the selected row, Esc returns to the whole menu on that
row. Letters and digits, 6 and 8 too, only type meanwhile. `fold`, which drops
case and accents, is public so that the app's own lists use the same one.

Apply all patches in the order given here.
