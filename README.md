<p align="center"><img src="assets/icon.svg" width="120" height="120" alt="Darky Android icon" /></p>

<h1 align="center">Darky for Android</h1>

<p align="center">Native Rust + GPU-accelerated Android terminal with bundled Debian 13 (trixie) Linux — no root required.</p>

<p align="center">
  <a href="https://amirx011.github.io/root-hub/#app-darky-android"><img src="https://amirx011.github.io/root-hub/badge.svg" alt="Download on roothub"></a>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg" alt="GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/Android-8.0%2B%20(API%2026%2B)-3ddc84.svg">
  <img src="https://img.shields.io/badge/ABIs-arm64--v8a%20%7C%20x86__64-555.svg">
  <a href="https://github.com/amirx011/Darky"><img src="https://img.shields.io/badge/desktop-amirx011%2FDarky-555.svg"></a>
</p>

<p align="center"><a href="#features">Features</a> · <a href="#install">Install</a> · <a href="#getting-started">Getting Started</a> · <a href="#helper-cli">Helper CLI</a> · <a href="#controls">Controls</a> · <a href="#build-from-source">Build from Source</a> · <a href="#architecture">Architecture</a></p>

<p align="center">
  <img src="assets/banner.png" width="100%" alt="Darky for Android — a Linux environment built for Android" />
</p>

## Features

### Debian 13 without root
- Debian 13 (trixie) via `proot`: `apt`, `git`, `openssh-client`, `curl`,
  `mosh`, `starship`, `lrzsz`, `/sdcard`, persistent rootfs, backup/restore.
- OAuth-ready browser handoff: the guest exports
  `BROWSER=/usr/local/bin/darky-open-url` and an `xdg-open` alias that open
  `http://`, `https://` and `mailto:` URLs in Android while rejecting
  `file://`, `javascript:`, `intent:` and `content://`.
- SSH defaults in `/etc/ssh/ssh_config.d/10-darky.conf` (keepalive 30s ×3,
  `ControlMaster auto`, 60s persist) without touching `~/.ssh/config`.
- `darky install-pack dev`: `rg`, `fd`, `bat`, `tmux`, `mosh`, `zsh`, `nano`,
  `less`, `htop`, `jq`, `fastfetch`.
- `darky install-pack agents`: `nodejs`, `npm`, `python3`, `python3-venv`,
  `ripgrep`, `fd-find`, `jq`, `tmux`, `mosh`, `git`, `openssh-client`, `curl`,
  `ca-certificates`.
- `darky install-pack gui`: XWayland, xauth, XKB data and Mesa GL/Vulkan
  drivers for running Linux GUI apps on the embedded local display.

### Wayland / XWayland embedded local display
- Pure-Rust in-process Wayland compositor (no external Weston/Android display
  server) with a GPU display surface, `xdg-shell`, `wl_shm`, pointer/keyboard/
  touch, text-input, clipboard policy, and a lazy **XWayland** bridge on `:0`.
- Guest environment wiring: every guest shell receives
  `XDG_RUNTIME_DIR=/run/darky`, `WAYLAND_DISPLAY=wayland-0`, `DISPLAY=:0` and
  `XAUTHORITY=/run/darky/Xauthority`, so shells opened before
  `darky display start` or `darky xwayland start` can launch GUI apps without
  being reopened (the sockets only exist while their servers are running).
- Display tabs render the compositor surface with direct touch or trackpad
  input, pinch zoom/pan, physical keyboard/evdev + IME, and a collapsible
  floating mobile bar (Touch/Trackpad, Keyboard, Keybar, Right-Click, Reset
  zoom, Close).
- Start/stop the compositor manually from Settings → Terminal,
  `darky display start|stop|status`, or enable auto-start at launch (auto-start
  starts the Wayland compositor, not XWayland). Closing the last display tab or
  exiting Android stops XWayland and the compositor and clears the runtime
  sockets.
- XWayland rootful `:0` requires the GUI pack: `darky install-pack gui` installs
  XWayland, `xauth`, XKB data and Mesa GL/Vulkan drivers (guest network access
  for apt packages). The embedded Wayland/SHM/input/IME and rootful XWayland
  path are verified on device (e.g. `glxgears` renders in a display tab).

### Native terminal
- Rust + `wgpu` (Vulkan/GLES fallback) + `glyphon`; bundled JetBrains Mono and
  Vazirmatn; no WebView or Gradle.
- Kitty keyboard/graphics, Sixel, truecolor, OSC 7/8/52/66/99/133, ZModem
  (confirmed), Persian/Arabic BiDi, RTL UI.

### Workspace & Android
- Tabs, split panes + zoom, command palette, regex search, link hints, SSH/SFTP.
- Background session + wake lock, SAF `/root`, Share to
  `/root/Downloads`, opt-in token-auth `RUN_COMMAND`.

## Install
[GitHub Releases](https://github.com/amirx011/Darky-Android/releases/latest):
`arm64-v8a` (phones/tablets) or `x86_64` (emulators/Waydroid).

Android 8.0+ (API 26+). Sideloads may show Play Protect's prompt;
`adb install -r` or `scripts/install-android.sh` usually avoids browser sideload warnings.

## Getting Started
1. First launch extracts Debian (progress modal); updates preserve rootfs.
2. For `/sdcard`: `darky setup-storage` or Settings → Terminal → **Grant
   storage access**.
3. Optional: `darky install-pack dev`, `darky install-pack agents`, or
   `darky install-pack gui` for Linux GUI apps (or `apt update && apt install ...`).
4. Android file managers browse `/root` via the **Darky** storage provider;
   Share saves to `/root/Downloads`.

### Linux GUI apps (Wayland / XWayland)
1. Install the GUI dependencies once: `darky install-pack gui` (XWayland,
   `xauth`, XKB data and Mesa GL/Vulkan drivers).
2. Open a display pane from the command palette (**New local display**) or run
   `darky display start`; guest shells already export
   `XDG_RUNTIME_DIR=/run/darky` and `WAYLAND_DISPLAY=wayland-0`.
3. For X11 apps, run `darky xwayland start` (starts the compositor if needed);
   guest shells already export `DISPLAY=:0` and
   `XAUTHORITY=/run/darky/Xauthority`. Then launch a Wayland or X11 app such as
   `glxgears` or `kitty` and interact with it in the display pane.
4. Check state with `darky display status`; stop with `darky xwayland stop` or
   `darky display stop` (stops both). These helper commands require the app in
   the foreground.

### Coding agents inside the guest
- Run long-lived agents in `tmux` (`tmux new -A -s agent`) or on a remote
  host over `mosh`/`ssh` so a disconnected tab or network handoff does not kill
  the session.
- `proot` intercepts syscalls with `ptrace`; avoid guest tools that spawn
  background daemons, privilege-separated helpers or nested sandboxes (for
  example local browser/daemon auto-start). Prefer foreground CLIs and remote
  ssh/mosh sessions.
- Expose a local agent server (such as `opencode serve`) from a remote machine
  with `ssh -L 4096:127.0.0.1:4096 -N user@host`, or save it as a Darky
  bookmark with `darky ssh add host -L 4096:127.0.0.1:4096`.

## Helper CLI
Guest `darky <cmd>` calls Android; each has a `darky-<cmd>` symlink
(`darky help` lists all).

| Group | Commands |
|---|---|
| Clipboard | `clipboard-get`, `clipboard-set <text>` |
| Share/Pick | `share <file\|--text TEXT>`, `pick-file` |
| Notifications/UI | `notification <title> [body]`, `notification-cancel`, `toast`, `open-url` |
| Storage/System | `setup-storage`, `wake-lock`, `wake-unlock`, `battery-status`, `network-info` |
| Packages/Remote | `install-pack dev`, `install-pack agents`, `install-pack gui`, `rc-intent-enable`, `rc-intent-disable` |
| Display | `display start`, `display stop`, `display status`, `xwayland start`, `xwayland stop` (aliases `darky-display`, `darky-xwayland`; foreground-gated) |

## Controls

### Touch and keyboard
- **Tap:** keyboard/selection; **double/triple tap:** word/line.
- **Long-press + handles:** Copy, Paste, Select all, Block, Open URL, Select
  Output, Share.
- **Drag:** vertical scroll, horizontal select; **pinch:** zoom 10–22 px.
- **Volume Down/Up:** Ctrl/Alt; **Back:** dismiss overlay/search/settings →
  selection → keyboard, else background.
- The bottom keybar ships with two default rows (Esc/Ctrl/Alt/Shift/Tab/arrows/
  Kbd and Home/End/PgUp/PgDn/Del/Copy/Paste/More); `keybar.properties`
  (`extra-keys`, Termux-style, 1–4 rows/page, plus optional `extra-keys-2`,
  `extra-keys-3`, … pages switched by horizontal swipe) customizes keys.

### Local display
- Open **New local display** from the command palette; the pane shows the
  compositor surface or a tap-to-start placeholder while stopped.
- **Mobile display bar** floats inside the pane and can collapse to **Show**:
  **Hide/Show** collapse, **Touch**/**Trackpad** mode, **Keyboard** (soft IME),
  **Keybar** show/hide, **Right click**, **Reset zoom**, **Close**.
- **Direct touch** maps taps/drags to compositor touch events; **Trackpad**
  mode moves the pointer relatively (tap = left click, two-finger tap = right
  click, two-finger drag = scroll). Pinch zooms/pans the viewport in Direct
  Touch mode.
- **Keyboard/IME:** hardware keys map to Linux evdev codes; soft-keyboard
  commit/preedit/deletion routes to Wayland text-input when the display pane is
  focused and no overlay is open.
- **Settings → Terminal → Local display:** toggle auto-start at launch
  (Wayland compositor only) and start/stop the compositor; the status line
  reports running/stopped. Use `darky xwayland start|stop` for X11 apps, and
  `darky display status` to inspect the socket, output size, client count and
  XWayland state.

### Settings
- **Appearance:** Light/Dark/System; six color families (12 palettes); reset.
- **Terminal:** typography, cursor style/blink, close-on-exit, paste guard,
  OSC 52, session restore, Bash/Zsh/Fish, Starship palettes, local display
  start/stop + auto-start, rootfs usage/backup/restore/reset, background guide,
  start on boot, diagnostics, battery, remote-control token.

<details><summary><strong>Desktop/host CLI: SSH/SFTP</strong></summary>

Host `darky` binary (not guest helper): `darky ssh` / `darky sftp`
(`list`, `add`, `remove`, `import`, `command`, `connect`); bookmarks in
`~/.config/darky/snippets.json`. Bookmarks and `add` accept `--mosh`,
`--local-forward SPEC` / `-L SPEC` (`bind_port:host:host_port` or
`bind_addr:port:host:port`), `--dynamic-port PORT` / `-D PORT`, and
`--remote-command CMD` (launched with `ssh -t`).
</details>

## Security & Privacy

- **Trust model:** `proot` is a compatibility layer, not a security sandbox;
  guest code shares the Android app UID. Treat guest scripts/packages with the
  same trust level as Darky itself.
- **Data and privacy:** no telemetry/analytics/crash reporting or background
  network calls; `allowBackup="false"` plus `backup_rules.xml` /
  `data_extraction_rules.xml` exclude every backup and device-to-device
  domain; cleartext traffic disabled; `shared_prefs` and guest files are not
  exposed to other apps except through system-gated SAF/URI grants.
  Notification contents are marked private with a redacted lock-screen public
  version; clipboard cache is cleared on pause/stop.
- **Permissions:** `MANAGE_EXTERNAL_STORAGE`/legacy storage support the
  optional `/sdcard` guest mount; notifications, foreground service, wake
  lock, vibration, boot notification, and network permissions support the
  terminal and guest runtime.
- **Terminal hardening:** OSC 52 writes opt-in, reads Off/Ask/On and honored by
  the guest helper; unsafe paste confirms; ZModem confirms transfers with
  `rz -R` restricted mode; Kitty/Sixel/URI size caps; strict URL allowlists.
  The embedded display compositor binds its guest socket under a `0700`
  runtime directory with mode `0600`, writes a `0600` Xauthority cookie, caps
  `wl_shm` pools at 512 MiB and follows the OSC 52 clipboard policy.
  `darky clipboard-get` and other sensitive helper commands require the app
  in the foreground and the relevant policy; notification/toast/vibration are
  rate-limited.
- **Android IPC:** `RUN_COMMAND` is off until enabled with a random 128-bit
  token compared in constant time; internal notification/exit intents require
  a per-install nonce; share/pick imports are capped (128 MiB stream / 4 MiB
  text) with free-space checks, sanitized unique filenames, and visible
  failure messages. On Android 17+, cold-process `RUN_COMMAND` broadcasts may
  be blocked by background activity-launch rules (`BAL_BLOCK`); keep Darky
  running first.
- **Guest updates:** Debian APT sources use HTTPS; the rootfs is refreshed per
  release, scanned with Trivy for HIGH/CRITICAL CVEs, and published with
  CycloneDX SBOMs.
- **Updates and verification:** download only from GitHub Releases; verify
  `SHA256SUMS`, the signing certificate fingerprint in release notes, and
  `gh attestation verify`. Never install a debug-signed APK as a stable
  release. See [`SECURITY.md`](SECURITY.md) and
  [`packaging/RELEASE.md`](packaging/RELEASE.md) (key backup/rotation,
  incident response, Play App Signing notes).
- **Reporting:** report vulnerabilities privately via GitHub Security
  Advisories (`SECURITY.md`).

## Build from Source
```bash
bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky.apk
bash scripts/build-android-release.sh --out packaging/out/darky-android.apk
bash scripts/install-android.sh
```
Debug defaults to `aarch64-linux-android`; `install-android.sh` installs the
newest `packaging/out` APK. Signing/CI:
[`packaging/RELEASE.md`](packaging/RELEASE.md).

<details>
<summary><strong>Prerequisites and project tree</strong></summary>

- Rust Android targets, JDK 17, Python 3; Android SDK platform-tools,
  build-tools (`aapt2`/`d8`/`zipalign`/`apksigner`), `android.jar`, NDK clang;
  `make`, C compiler, `curl`, `tar`, `patch`, `file`.
- `qemu-aarch64-static` for arm64 staging; `podman` for Debian base;
  `$DARKY_ANDROID_CACHE` cache; `android-rootfs.py --offline` avoids network.

```text
crates/     darky-app, darky-core, darky-display, darky-term, darky-render, darky-rdp
assets/     fonts, icons, terminfo, presets
packaging/  android, helper, runtime, fdroid, packs
scripts/    build/install, android-rootfs.py
```
</details>

## Architecture
Thin Java `NativeActivity` (15 classes, `javac`/`d8`) hosts Rust `libdarky_app.so`.
Internals (GPU/IME/proot, embedded Wayland/XWayland display, RDP, guest, DKY1):
[`DESIGN.md`](DESIGN.md). Signing/CI/
F-Droid/Play: [`packaging/RELEASE.md`](packaging/RELEASE.md).

## License & Third-Party Notices
Darky's Rust/Java/C code is GPL-3.0-or-later ([`LICENSE`](LICENSE)). Bundled Debian 13,
proot 5.4.0 (GPL-2.0-or-later) and talloc 2.4.3 (LGPL-3.0-or-later) keep their
licenses; see
[`packaging/android-runtime/NOTICE.txt`](packaging/android-runtime/NOTICE.txt).
