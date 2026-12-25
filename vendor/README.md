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
