<p align="center"><img src="assets/icon.svg" width="120" height="120" alt="Darky Android icon" /></p>

<h1 align="center">Darky for Android</h1>

<p align="center">Native Rust + GPU-accelerated Android terminal with bundled Debian 13 (trixie) Linux — no root required.</p>

<p align="center">
  <a href="https://github.com/amirx011/Darky-Android/releases/latest"><img src="https://img.shields.io/github/v/release/amirx011/Darky-Android?label=release"></a>
  <a href="https://github.com/amirx011/Darky-Android/releases"><img src="https://img.shields.io/badge/GitHub-Releases-181717?logo=github" alt="GitHub Releases"></a>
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
  `starship`, `lrzsz`, `/sdcard`, persistent rootfs, backup/restore.
- `darky install-pack dev`: `rg`, `fd`, `bat`, `tmux`, `zsh`, `nano`, `less`,
  `htop`, `jq`, `fastfetch`.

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
3. Optional: `darky install-pack dev` or `apt update && apt install ...`.
4. Android file managers browse `/root` via the **Darky** storage provider;
   Share saves to `/root/Downloads`.

## Helper CLI
Guest `darky <cmd>` calls Android; each has a `darky-<cmd>` symlink
(`darky help` lists all).

| Group | Commands |
|---|---|
| Clipboard | `clipboard-get`, `clipboard-set <text>` |
| Share/Pick | `share <file\|--text TEXT>`, `pick-file` |
| Notifications/UI | `notification <title> [body]`, `notification-cancel`, `toast`, `open-url` |
| Storage/System | `setup-storage`, `wake-lock`, `wake-unlock`, `battery-status`, `network-info` |
| Packages/Remote | `install-pack dev`, `rc-intent-enable`, `rc-intent-disable` |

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

### Settings
- **Appearance:** Light/Dark/System; six color families (12 palettes); reset.
- **Terminal:** typography, cursor style/blink, close-on-exit, paste guard,
  OSC 52, session restore, Bash/Zsh/Fish, Starship palettes, rootfs
  usage/backup/restore/reset, background guide, start on boot, diagnostics,
  battery, remote-control token.

<details><summary><strong>Desktop/host CLI: SSH/SFTP</strong></summary>

Host `darky` binary (not guest helper): `darky ssh` / `darky sftp`
(`list`, `add`, `remove`, `import`, `command`, `connect`); bookmarks in
`~/.config/darky/snippets.json`.
</details>

## Security & Privacy
- No telemetry/analytics; `allowBackup="false"`; cleartext disabled; `shared_prefs` isolated from guest.
- Standard Debian OpenSSH; no custom crypto.
- OSC 52 writes opt-in, reads Off/Ask/On; unsafe paste confirms.
- ZModem confirms transfers; `rz -R` restricted mode.
- `RUN_COMMAND` is off until enabled with a random 128-bit token; `darky share`
  only shares regular files from allowed paths.
- On Android 17+, cold-process `RUN_COMMAND` broadcasts may be blocked by
  background activity-launch rules (`BAL_BLOCK`); keep Darky running first.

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
crates/     darky-app, darky-core, darky-term, darky-render
assets/     fonts, icons, terminfo, presets
packaging/  android, helper, runtime, fdroid, packs
scripts/    build/install, android-rootfs.py
```
</details>

## Architecture
Thin Java `NativeActivity` (8 classes, `javac`/`d8`) hosts Rust `libdarky_app.so`.
Internals (GPU/IME/proot, guest, DKY1): [`DESIGN.md`](DESIGN.md). Signing/CI/
F-Droid/Play: [`packaging/RELEASE.md`](packaging/RELEASE.md).

## License & Third-Party Notices
Darky's Rust/Java/C code is GPL-3.0-or-later ([`LICENSE`](LICENSE)). Bundled Debian 13,
proot 5.4.0 (GPL-2.0-or-later) and talloc 2.4.3 (LGPL-3.0-or-later) keep their
licenses; see
[`packaging/android-runtime/NOTICE.txt`](packaging/android-runtime/NOTICE.txt).
