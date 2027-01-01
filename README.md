<p align="center"><img src="assets/icon.svg" width="96" height="96" alt="Darky Android icon" /></p>
<h1 align="center">Darky for Android</h1>
<p align="center">Native Rust + GPU-accelerated Android terminal with bundled Debian 13 (trixie) Linux — no root required.</p>
<p align="center"><a href="https://amirx011.github.io/root-hub/#app-darky-android"><img src="https://amirx011.github.io/root-hub/badge.svg" alt="Download on roothub"></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg" alt="GPL-3.0-or-later"></a>
<img src="https://img.shields.io/badge/Android-8.0%2B%20(API%2026%2B)-3ddc84.svg">
<img src="https://img.shields.io/badge/ABIs-arm64--v8a%20%7C%20x86__64-555.svg"></p>

## Features
- **Debian 13 without root:** `proot` with `apt`, `git`, `openssh-client`, `curl`, `mosh`, `starship`, `lrzsz`,
  `/sdcard`, persistent rootfs backup/restore/reset and `darky install-pack dev|agents|gui`; OAuth-ready URL
  handoff allows `http(s)`/`mailto` and rejects unsafe schemes.
- **Embedded Wayland/XWayland display:** pure-Rust in-process compositor (GPU surface, `xdg-shell`, `wl_shm`,
  pointer/keyboard/touch, text-input, clipboard policy) plus lazy rootful XWayland on `:0`. Guest shells set
  `XDG_RUNTIME_DIR=/run/darky`, `WAYLAND_DISPLAY=wayland-0`, `DISPLAY=:0`, `XAUTHORITY=/run/darky/Xauthority`.
- **Native terminal:** Rust + `wgpu` (Vulkan/GLES) + `glyphon`; bundled JetBrains Mono and Vazirmatn; no WebView/Gradle.
  Kitty keyboard/graphics, Sixel, truecolor, OSC 7/8/52/66/99/133, confirmed ZModem, Persian/Arabic BiDi and RTL UI.
- **Android integration:** tabs, split panes + zoom, regex search, link hints, SSH/SFTP/RDP bookmarks, background session + wake lock, SAF `/root`, Share to `/root/Downloads`, opt-in token-auth `RUN_COMMAND`.
- **UI:** Android bottom dock (**Terminal · Display · Hosts · Settings**, hidden while the soft keyboard is shown),
  10-command main palette with the rest in **Settings → Commands**, full-page Settings on Android, RTL/Persian support.

## Install
[GitHub Releases](https://github.com/amirx011/Darky-Android/releases/latest): `arm64-v8a` (phones/tablets) or
`x86_64` (emulators/Waydroid), Android 8.0+ (API 26+). Sideloads may show Play Protect's prompt; `adb install -r`
or `scripts/install-android.sh` usually avoids browser sideload warnings.

## Getting Started
1. First launch extracts Debian (progress modal); updates preserve rootfs.
2. For `/sdcard`: `darky setup-storage` or Settings → Terminal → **Grant storage access**. File managers
   browse `/root` via the Darky storage provider; Share saves to `/root/Downloads`.
3. Optional packs: `darky install-pack dev`, `agents` (proot-friendly coding agents) or `gui` (XWayland,
   xauth, XKB, Mesa GL/Vulkan). Linux GUI apps: open **Display** in the dock or **New local display** in the
   palette, then run Wayland/X11 (`darky xwayland start` for X11; `darky display status` to inspect).
4. Coding agents: prefer `tmux` (`tmux new -A -s agent`) or remote `mosh`/`ssh`; avoid guest daemons/nested sandboxes under proot, and use `ssh -L` forwards or Darky bookmarks.

## Helper CLI
Guest `darky <cmd>` calls Android; each has a `darky-<cmd>` symlink (`darky help` lists all).

| Group | Commands |
|---|---|
| Clipboard | `clipboard-get`, `clipboard-set <text>` |
| Share/Pick | `share <file\|--text TEXT>`, `pick-file` |
| Notifications/UI | `notification <title> [body]`, `notification-cancel`, `toast`, `open-url` |
| Storage/System | `setup-storage`, `wake-lock`, `wake-unlock`, `battery-status`, `network-info` |
| Packages/Remote | `install-pack dev`, `install-pack agents`, `install-pack gui`, `rc-intent-enable`, `rc-intent-disable` |
| Display | `display start\|stop\|status`, `xwayland start\|stop` (`darky-display`/`darky-xwayland` aliases, foreground-gated) |

Host `darky` binary: `darky ssh` / `darky sftp` / `darky rdp` (`list`, `add`, `remove`, `import`, `command`, `connect`);
bookmarks live in `~/.config/darky/snippets.json` with `--mosh`, `--local-forward`/`-L`, `--dynamic-port`/`-D` and `--remote-command`.

## Controls
### Bottom dock and navigation (Android)
- The dock shows **Terminal · Display · Hosts · Settings** with an accent pill on the active destination;
  **Hosts** opens the unified SSH/RDP host list. Settings is reachable only from the dock on Android (the
  mobile top toolbar has no Settings button; desktop keeps it).
- The dock disappears completely while the soft keyboard is visible, and the keybar sits directly above the
  IME. With the keyboard hidden the keybar stacks above the dock. Overlay/Settings backdrops and toasts stop
  at the keybar/dock. Keybar hides while Settings is open so the opaque full-page settings panel owns the
  body; the dock remains tappable above non-modal overlays/Settings.
- **Back:** dismiss overlay/search/settings → selection → keyboard, else background task.
  **Volume Down/Up:** Ctrl/Alt.

### Touch, keyboard and command palette
- **Tap:** keyboard/selection; **double/triple tap:** word/line. **Long-press + handles:** Copy, Paste,
  Select all, Block, Open URL, Select Output, Share. **Drag:** scroll/select; **pinch:** zoom 10–22 px.
- Keybar defaults to two aligned 9-key rows (`Esc/Ctrl/Alt/Shift/Tab/Copy/Paste/Kbd/More` and
  `Home/End/PgUp/PgDn/Del/Left/Up/Down/Right`); customize via `keybar.properties` (`extra-keys`, 1–4
  rows/page, optional `extra-keys-2`, …).
- The main palette keeps the 10 most-used commands (new tab/display, search, settings, paste, copy, select
  all, clear, hints, snippets); the remaining catalog lives in **Settings → Commands**.
- **Settings** tabs: Appearance (mode/12 palettes/Starship theme), Terminal (typography, cursor, paste/OSC
  52, shell, local display, rootfs backup/restore/reset, storage access, background survival, boot,
  diagnostics, battery, remote control), Commands. Full-page on Android; side panel on desktop.

### Local display
- Display tabs support direct touch or trackpad input, pinch zoom/pan, physical keyboard/evdev + IME, and a
  collapsible floating bar (**Touch/Trackpad**, **Keyboard**, **Keybar**, **Right-Click**, **Reset zoom**,
  **Close**). The accessory keybar sits directly below that bar; **Keybar** hides/shows it.
- `darky display start|stop|status` and `darky xwayland start|stop` control the runtime; Settings → Terminal
  auto-start starts only Wayland; closing the last display tab or exiting stops both servers.

## Security & Privacy
- **Trust model:** `proot` is a compatibility layer, not a security sandbox; guest code shares the Android
  app UID. No telemetry/analytics/crash reporting or background network calls; `allowBackup="false"` and
  backup/extraction rules exclude all domains; cleartext disabled; private notifications; clipboard cache cleared on pause/stop.
- Terminal hardening: opt-in OSC 52 writes, Off/Ask/On reads, unsafe-paste and ZModem confirm (`rz -R`),
  Kitty/Sixel/URI caps, strict URL allowlists; display sockets are `0600` in a `0700` dir, `wl_shm` capped at
  512 MiB; sensitive helper commands are foreground-gated. `RUN_COMMAND` is off until enabled with a random
  128-bit constant-time token; internal intents require a per-install nonce; share/pick imports are capped
  with free-space checks and path-safety validation.
- Install releases only; verify `SHA256SUMS`/signing fingerprint/`gh attestation verify`; report
  vulnerabilities privately via GitHub Security Advisories. See [`SECURITY.md`](SECURITY.md) and
  [`packaging/RELEASE.md`](packaging/RELEASE.md).

## Build from Source
```bash
bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky.apk
bash scripts/build-android-release.sh --out packaging/out/darky-android.apk
bash scripts/install-android.sh
```
Debug defaults to `aarch64-linux-android`; `install-android.sh` installs the newest `packaging/out` APK.
Requires Rust Android targets, JDK 17, Python 3, Android SDK build-tools/platform
(`aapt2`/`d8`/`zipalign`/`apksigner`), `android.jar`, NDK clang, `make`, C compiler, `curl`, `tar`,
`patch`, `file`; `qemu-aarch64-static` for arm64 staging on x86_64 and `podman` for Debian base (or
`android-rootfs.py --offline` with `$DARKY_ANDROID_CACHE`). CI runs workspace tests, clippy,
script/helper/Java checks and an Android smoke test. Signing/CI/F-Droid/Play: [`packaging/RELEASE.md`](packaging/RELEASE.md).

## Architecture
Thin Java `NativeActivity` (15 classes, `javac`/`d8`) hosts Rust `libdarky_app.so`. Workspace crates:
`darky-app`, `darky-core`, `darky-term`, `darky-render`, `darky-display`, `darky-rdp`; assets under
`assets/`, Android/helper/runtime/fdroid/packs under `packaging/`, build/rootfs scripts under `scripts/`.
Internals (GPU/IME/proot, dock/palette/settings UI, embedded Wayland/XWayland display, RDP, guest, DKY1
helper protocol): [`DESIGN.md`](DESIGN.md).

## License & Third-Party Notices
GPL-3.0-or-later ([`LICENSE`](LICENSE)). Bundled Debian 13, proot 5.4.0 (GPL-2.0-or-later) and talloc 2.4.3
(LGPL-3.0-or-later) keep their licenses; see [`packaging/android-runtime/NOTICE.txt`](packaging/android-runtime/NOTICE.txt).
