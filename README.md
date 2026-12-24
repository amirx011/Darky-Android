<p align="center">
  <img src="assets/icon.svg" width="132" height="132" alt="Darky Android icon" />
</p>

<h1 align="center">Darky for Android</h1>

<p align="center">
  Independent Android port of the Darky terminal emulator — a native Rust
  wgpu/glyphon renderer, a Kitty-parity VT emulator and a bundled Debian 13
  (trixie) userland running through proot. No Gradle, no Java/Kotlin app code.
</p>

## What is this?

Darky for Android reuses Darky's Rust emulator, renderer and application code.
The APK contains no Java/Kotlin application code and needs no Gradle:
`android-activity` loads `libdarky_app.so` through
`android.app.NativeActivity`. Unlike a bare `/system/bin/sh` shell, the app
boots a bundled **Debian 13 (trixie)** minimal userland through proot: on first
launch it extracts the official Debian root filesystem and a pinned
proot/libtalloc/libandroid-shmem runtime from APK assets into the app sandbox,
then runs a login shell inside proot with `--root-id` (fake root, no
root/chroot/su required). Guest paths follow the Debian FHS: `$HOME` is
`/root`, binaries come from
`/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`, apps live in
`/run/darky`, cache in `/var/cache/darky`, and Android shared storage is
mounted at `/sdcard`.

This project is maintained separately from the Linux desktop edition at
[`amirx011/Darky`](https://github.com/amirx011/Darky).

## What works in the bundled environment

- A real Debian userland with `bash`, `apt`/`apt-get`, `dpkg`, `coreutils`,
  `curl`, `git`, `wget`, `less`, `nano`, `procps` and `tar`, plus archives
  (`zip`/`unzip`, `bzip2`, `xz-utils`, `zstd`, `cpio`), networking tools
  (`iproute2`, `net-tools`, `ping`, `dig`/`host`/`nslookup`, `traceroute`,
  `mtr`, `nc`, `socat`, `whois`, `openssh-client`, `rsync`), shells and
  terminal tools (`zsh`, `fastfetch`, `starship`, `tmux`, `htop`, `ncdu`,
  `pv`, `tree`, `file`, `lsof`, `jq`, `fzf`, `ripgrep`, `fd`), `bat`, and
  any package from the official Debian repositories (`trixie`,
  `trixie-updates`, `trixie-security`) via `apt-get update` /
  `apt-get install`. `vim` is intentionally not preinstalled; `nano` is
  included, and `apt-get install vim` adds Vim when wanted.
- Host `proot` plus `libtalloc`/`libandroid-shmem` runs the guest with bind
  mounts for guest `/root`, `/run/darky`, `/tmp`, `/var/cache/darky`, `/dev`,
  `/proc`, `/sys`, `/system`, `/apex`, `/vendor`, `/product`, `/system_ext`,
  `/odm`, `/storage`, `/sdcard`, `/mnt`, and Darky's real package data path
  at `/data/data/dev.darky.darky` and `/data/user/0/dev.darky.darky`; no root
  is needed.
- Shared storage: on first launch Darky requests Android storage access and
  creates `~/storage/{shared,documents,downloads,dcim,pictures,music,movies,…}`
  symlinks automatically (also available through `darky setup-storage`).
  New tabs start in Android's shared storage (`/sdcard`) when it exists, so
  `ls`, `cd`, editors, `cp`/`mv` and other desktop-terminal workflows work
  directly on Android folders such as `/sdcard/Download` and
  `/sdcard/Documents`.
- Native guest helper `/usr/local/bin/darky` (installed by the rootfs builder)
  with symlinks `darky-open-url`, `darky-clipboard-get`, `darky-clipboard-set`,
  `darky-setup-storage`, `darky-wake-lock` and `darky-wake-unlock`. It talks
  to the app over a NUL-framed Unix-socket protocol at `/run/darky/am.sock`
  (`$DARKY_ANDROID_DATA/apps/run/am.sock` on the host) and implements URL
  opening, clipboard get/set, storage links, wake-lock acquire/release,
  `version` and `help`.
- Shell selection (Bash, Zsh, Fish) persisted in `~/.config/darky/shell`;
  shells are installed with `apt-get` from Debian. Starship is installed from
  the pinned official release into `/root/.local/bin/starship` with its
  config at `/root/.config/starship.toml`.
- Working-directory tracking for tabs and session restore uses injected
  `OSC 7` shell integration for bash, zsh and fish (proot keeps the traced
  shell's kernel cwd at its launch directory); splits and restored tabs use
  guest paths and new tabs use Android shared storage (`/sdcard`) or fall
  back to guest `$HOME`.
- Network access is declared through `INTERNET`/`ACCESS_NETWORK_STATE`.

## Build requirements

- Rust Android targets, for example `rustup target add aarch64-linux-android`
  (add `x86_64-linux-android` for the emulator)
- Android SDK with `platform-tools`, `build-tools` (`aapt2`, `zipalign`,
  `apksigner`) and a platform `android.jar`
- Android NDK (the NDK `clang` wrappers are used directly as linker and C
  compiler). Set `ANDROID_HOME`/`ANDROID_SDK_ROOT` if the SDK is not at
  `~/Android/Sdk`.
- `python3` (standard library only) for asset staging
- Host `proot` and (for `arm64`) `qemu-user-static` to install base Debian
  packages when the cache is cold, or a prepared `$DARKY_ANDROID_CACHE`
  (default `~/.cache/darky/android`); `make`, `curl` and `tar` are used when
  the pinned proot/talloc runtime sources must be built. `podman` is required
  only when the cached Debian base image is missing.

## Build and install

```bash
# Debug build for an x86_64 emulator (default target is aarch64-linux-android)
bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk
adb install -r /tmp/darky-debug.apk

# Release build for phones; repeat --target to pack several ABIs in one APK
bash scripts/build-android.sh --release --target aarch64-linux-android \
  --out packaging/out/darky-android.apk

# Shortcut wrapper for a stripped release build (no debug info)
bash scripts/build-android-release.sh --out packaging/out/darky-android.apk
```

Supported Android ABIs are `aarch64` (`arm64-v8a`) and `x86_64` (`x86_64`);
32-bit ABIs are rejected because the bundled Debian runtime covers only those
two. The script compiles each selected ABI, stages the Debian rootfs, proot
runtime and helper with `scripts/android-rootfs.py`, packages resources with
`aapt2`, stores native libraries and guest archives uncompressed
(`ZIP_STORED`) and page-aligned, aligns with `zipalign` and signs with the
debug keystore by default. `scripts/android-rootfs.py --offline` uses only
verified cached artifacts and never touches the network. The pinned upstream
runtime can also be rebuilt directly with `scripts/build-android-runtime.sh`
(proot, talloc, libandroid-shmem) and `scripts/build-android-helper.sh`
(static guest helper). For a release keystore set `DARKY_ANDROID_KEYSTORE`,
`DARKY_ANDROID_KEY_ALIAS`, `DARKY_ANDROID_KEYSTORE_PASS` and optionally
`DARKY_ANDROID_KEY_PASS`. `--release` fails when the keystore is missing unless
`--allow-debug-sign` is passed explicitly for a local test build. Tagged
releases publish signed APKs for `arm64-v8a` and `x86_64`
(`darky-android-<version>-<abi>.apk`); the workflow decodes the
`DARKY_ANDROID_KEYSTORE_BASE64` repository secret and refuses tagged releases
without it. Manual `workflow_dispatch` runs can set `allow_debug_sign` for debug-signed test
builds, and `publish_release` to create a GitHub Release for `v<VERSION>` from
the built APKs (debug-signed when the keystore secret is absent). The `CI`
workflow runs workspace tests, clippy, script/helper syntax checks, Android
target checks and Java compilation on pushes and pull requests.

The APK targets API 28 with `requestLegacyExternalStorage` for legacy storage
and W^X compatibility.

## Controls

The desktop title bar and window controls are hidden and the app fills the
screen inside the system bars and IME insets:

- Top toolbar: tab chips, **+** for a new tab, search and command-palette
  buttons, and the settings button.
- Bottom keybar: `Esc`, `Ctrl`, `Alt`, `Tab`, arrow keys, localized `Copy`
  and `Paste` buttons, and `Kbd`. `Ctrl`/`Alt` latch until the next key and
  combine with soft-keyboard input; `Kbd` toggles the IME explicitly.
- Tap the terminal to open the soft keyboard. **Back** dismisses an open
  menu, dialog, search/palette overlay or settings panel first, then hides
  the keyboard, and otherwise moves the task to the background so the
  terminal session stays alive.
- Drag vertically to scroll scrollback, drag horizontally to select text,
  double/triple tap to select a word or line, or **long-press** a word and drag
  the selection handles. A floating **Copy** / **Select all** toolbar appears
  with the selection. `Copy` and `Paste` use the Android system clipboard and
  show a toast for success, empty selection and clipboard errors.
- The settings panel is an edge card over the terminal and scrolls with a
  vertical drag; all controls respect display cutouts, status/navigation bars
  and the soft keyboard.
- The command palette contains 22 actions (the desktop `font_next` action is
  hidden on Android). The font-family selector is hidden because Android uses
  its bundled JetBrains Mono and Vazirmatn faces.
- Shell installs inside the guest run `apt-get` (no host `pkexec`/`sudo`);
  Starship downloads use the guest's `curl`, `tar` and `sha256sum`.

## Architecture

See [`DESIGN.md`](DESIGN.md) for the Android port architecture: NativeActivity
loading, GL backend selection, bundled fonts, system bar/IME insets, touch and
selection model, JNI clipboard, Debian guest extraction and bind mounts,
guest helper protocol, storage access and packaging.

## Project layout

```
crates/
├── darky-app/       # NativeActivity entry (`src/android.rs`), Rust app state, UI
├── darky-core/      # PTY, guest environment/proot launch and host paths
├── darky-term/      # VT/Kitty terminal emulator core
└── darky-render/    # wgpu/glyphon renderer, bundled fonts and GLES support
assets/
├── fonts/           # embedded Android fonts (JetBrains Mono, Vazirmatn) + OFL licences
├── icons/           # launcher and notification icon PNGs
└── presets.json     # themes and defaults
packaging/
├── android/         # NativeActivity manifest, theme, icons, resources
├── android-helper/  # static C guest helper protocol client
└── android-runtime/ # libandroid-shmem shim, NOTICE and upstream patches
scripts/
├── build-android.sh          # cross-build + package + sign Android APK
├── build-android-release.sh  # stripped release build wrapper (no debug info)
├── build-android-runtime.sh  # cross-build pinned proot/talloc/shmem runtime
├── build-android-helper.sh   # cross-build static guest `darky` helper
└── android-rootfs.py         # Debian 13 rootfs + runtime/helper asset builder
legacy/
└── starship.toml              # bundled Starship config template
vendor/glyphon/                # patched glyphon 0.12 (GLES-safe WGSL)
```

## Third-party notices and licensing

The bundled Debian root filesystem, proot (GPL-2.0-or-later), talloc
(LGPL-3.0-or-later) and libandroid-shmem (BSD-3-Clause) remain separate
third-party works; Darky's Rust source stays MIT. Full attribution, exact
upstream source URLs/checksums and source offers are in
[`packaging/android-runtime/NOTICE.txt`](packaging/android-runtime/NOTICE.txt)
and inside the runtime archive under `share/doc/darky-android/`
(`THIRD_PARTY_NOTICES.txt` and `artifacts.txt`).
