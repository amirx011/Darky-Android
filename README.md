<p align="center">
  <img src="assets/icon.svg" width="132" height="132" alt="Darky Android icon" />
</p>

<h1 align="center">Darky for Android</h1>

<p align="center">
  Independent Android port of the Darky terminal emulator — a native Rust
  wgpu/glyphon renderer, a Kitty-parity VT emulator and a bundled Debian 13
  (trixie) userland running through proot, with a thin manually compiled Java
  bootstrap layer. No Gradle and no Kotlin.
</p>

## What is this?

Darky for Android reuses Darky's Rust emulator, renderer and application code.
The APK has no Gradle project and no Kotlin. A small Java layer (eight classes
under `packaging/android/src/dev/darky/darky/`, compiled directly with
`javac -source 8 -target 8` and `d8`) provides the `NativeActivity` host
(`DarkyActivity`), the foreground session service and wake lock
(`DarkyService`), notification channels/builders (`DarkyNotifications`), a
read-only share provider (`DarkyClipboardProvider`), a read/write SAF
provider exposing the guest home (`DarkyDocumentsProvider`), the remote
command receiver (`DarkyCommandReceiver`), optional start-on-boot
(`DarkyBootReceiver`) and a home-screen shortcut widget
(`DarkyWidgetProvider`). The native `libdarky_app.so` loaded by the Activity
contains the terminal emulator, renderer, UI and Android platform glue.

Unlike a bare `/system/bin/sh` shell, the app boots a bundled **Debian 13
(trixie)** minimal userland through proot: on first launch it extracts the
official Debian root filesystem from `assets/android/<abi>/rootfs.zip` and the
guest helper/notices from `runtime.zip` into the app sandbox. The pinned proot
binary, its loader and `libtalloc` ship as Android native libraries under
`lib/<abi>/` (`libdarky_proot.so`, `libdarky_proot_loader.so`,
`libtalloc.so`) and are unpacked into `nativeLibraryDir` because the APK uses
`extractNativeLibs="true"`. A login shell then runs inside proot with
`--root-id` (fake root; no root/chroot/su required), `--link2symlink` and
`--kill-on-exit`. Guest paths follow the Debian FHS: `$HOME` is `/root`,
binaries come from
`/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`, apps live in
`/run/darky`, cache in `/var/cache/darky`, and Android shared storage is bound
at `/sdcard`.

A valid existing Debian rootfs is preserved across app updates: only the host
runtime, helper and Darky-managed guest config/hooks, bundled `darky` terminfo
entries (`darky`, `darky-256color`, `darky-truecolor`) are refreshed.
Extracting `rootfs.zip` again requires a fresh install, the explicit two-step
**Reset Linux rootfs** action in Settings, or restoring a backup. Settings
also shows rootfs disk usage and runs **Back up Linux rootfs** / **Restore
rootfs backup** in the background: backups are stored as an archive under the
app data directory, exclude volatile mount paths and preserve symlinks and
Unix modes; restore is deferred through a marker processed on the next launch.
Tabs start in `/root` unless Android shared storage access is granted, in which
case they start in `/sdcard`; the Settings guide and `darky setup-storage`
open the permission flow. On the Android layer, other apps and editors can
browse `/root` through the SAF provider `dev.darky.darky.documents`, and
inbound `ACTION_SEND` shares are saved to `/root/Downloads` and reported in
the terminal.

This project is maintained separately from the Linux desktop edition at
[`amirx011/Darky`](https://github.com/amirx011/Darky).

## Build requirements

- Rust Android targets, for example `rustup target add aarch64-linux-android`
  (add `x86_64-linux-android` for the emulator)
- Android SDK with `platform-tools`, `build-tools` (`aapt2`, `d8`,
  `zipalign`, `apksigner`) and a platform `android.jar`
- Android NDK (the NDK `clang` wrappers are used directly as linkers and C
  compilers). Set `ANDROID_HOME`/`ANDROID_SDK_ROOT` if the SDK is not at
  `~/Android/Sdk`.
- JDK 17 (or a JDK with `javac` and `jar`) to compile the Java layer to Java 8
  bytecode before `d8` dexes it
- `python3` (standard library only) for asset staging
- Host `make`, C compiler, `curl` and `tar` (plus `patch`/`file`) to build the
  pinned host proot/talloc runtime sources when the cache is cold, or a
  prepared `$DARKY_ANDROID_CACHE` (default `~/.cache/darky/android`).
  `qemu-aarch64-static` (or `DARKY_QEMU_AARCH64`) is required when adding
  packages to a cold arm64 Debian base, and `podman` is required only when the
  cached Debian base image is missing.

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

# Install the newest packaging/out APK over adb (verifies signature first)
bash scripts/install-android.sh
```

Installing an APK from the phone's file manager/browser may still show Google
Play Protect's unknown-developer / sideload trust prompt for locally signed
builds; that is a sideloading trust prompt, not a packaging defect. The
Android 16/17 "built for an older version of Android" install warning is
avoided because the APK targets API 36 (`minSdk 26`, `targetSdk 36`), which
also satisfies Google Play's 2026 target-API requirement; predictive back is
explicitly disabled in the manifest so the Activity keeps receiving the
legacy Back key events used by Darky. Use `scripts/install-android.sh` (or
`adb install -r`) for local/hobby builds, and remove an older debug-signed
install first if adb reports a signature mismatch
(`adb uninstall dev.darky.darky`). Public sideload distribution on Android
devices with Play Protect may additionally require Google's developer/package
verification or Play Store distribution.

Supported Android ABIs are `aarch64` (`arm64-v8a`) and `x86_64` (`x86_64`);
32-bit ABIs are rejected because the bundled Debian runtime covers only those
two. The build script compiles each selected ABI, stages the Debian rootfs,
guest runtime and helper with `scripts/android-rootfs.py` (with verified or
offline cached artifacts), compiles the Java sources and dexes them with
`d8`, packages resources with `aapt2`, stores native libraries and guest
archives uncompressed (`ZIP_STORED`) and page-aligned, aligns with
`zipalign -P 16 4` and signs the result. Every native ELF placed in `lib/<abi>/`
is checked for 16 KB-compatible `PT_LOAD` alignment (at least `0x4000`),
including `libdarky_app.so`, `libdarky_proot.so`, `libdarky_proot_loader.so`
and `libtalloc.so`. The APK uses `extractNativeLibs="true"` so proot, its
loader and `libtalloc` are unpacked into `nativeLibraryDir` and can be executed
with targetSdk 29+ (Android 10+ blocks executing app-data files).
`scripts/android-rootfs.py --offline` uses only verified cached artifacts and
never touches the network.

The runtime archive (`runtime.zip`) contains only the static guest helper
(`bin/darky-helper`), `THIRD_PARTY_NOTICES.txt` and `artifacts.txt`; the native
host binaries are packaged separately in `lib/<abi>/`. At runtime the helper is
installed as `/usr/local/bin/darky` with 21 command symlinks:
`darky-open-url`, `darky-clipboard-get`, `darky-clipboard-set`,
`darky-setup-storage`, `darky-wake-lock`, `darky-wake-unlock`, `darky-rc`,
`darky-share`, `darky-pick-file`, `darky-storage-get`, `darky-toast`,
`darky-notification`, `darky-notification-cancel`, `darky-battery-status`,
`darky-network-info`, `darky-media-scan`, `darky-dialog`, `darky-vibrate`,
`darky-reload-settings`, `darky-rc-intent-enable` and
`darky-rc-intent-disable`. The symlinks are refreshed both on a fresh runtime
install and after runtime updates (`GuestUpdate::UpToDate`), so existing
installs receive new helper commands without a rootfs version bump. The pinned
upstream runtime can be rebuilt directly with
`scripts/build-android-runtime.sh` (proot 5.4.0 with the Android seccomp
compatibility patch, and talloc 2.4.3) and
`scripts/build-android-helper.sh` (static guest helper).

For a release keystore set `DARKY_ANDROID_KEYSTORE`,
`DARKY_ANDROID_KEY_ALIAS`, `DARKY_ANDROID_KEYSTORE_PASS` and optionally
`DARKY_ANDROID_KEY_PASS`. `--release` fails when the keystore is missing unless
`--allow-debug-sign` is passed explicitly for a local test build. Tagged
releases publish signed APKs for `arm64-v8a` and `x86_64`
(`darky-android-<version>-<abi>.apk`); the workflow decodes the
`DARKY_ANDROID_KEYSTORE_BASE64` repository secret and refuses tagged releases
without it. Manual `workflow_dispatch` runs can set `allow_debug_sign` for
debug-signed test builds, and `publish_release` to create a GitHub Release for
`v<VERSION>` from the built APKs (debug-signed when the keystore secret is
absent). The `CI` workflow runs workspace tests, clippy, script/helper syntax
checks, Android target checks, Java compilation and an x86_64 Android 35
emulator smoke test (APK build, GPU/guest readiness, process liveness and
fatal-logcat rejection) on pushes and pull requests.
The distribution strategy, F-Droid metadata template
(`packaging/fdroid/metadata/dev.darky.darky.yml`) and Google Play assessment
are documented in [`packaging/RELEASE.md`](packaging/RELEASE.md).

## Offline CLI

The `darky` binary also provides a small offline SSH/SFTP bookmark CLI shared
with the in-app SSH manager:

```bash
darky ssh list
darky ssh add work --hostname example.com --user me --port 2222 --sftp
darky sftp add files --hostname files.example.com --user me
darky ssh command work          # print the ssh command line
darky sftp connect work         # launch sftp
darky ssh import ~/.ssh/config
darky ssh remove work
```

Without a recognized subcommand it continues to start the desktop terminal.
`ssh`/`sftp` commands use `~/.config/darky/snippets.json` and the bookmarks
are serde-compatible with app data (`SshHost.sftp`).

## Controls

The desktop title bar and window controls are hidden and the app fills the
screen inside the system bars and IME insets:

- Top toolbar: tab chips, **+** for a new tab, search and command-palette
  buttons, and the settings button.
- Bottom keybar is configurable via `keybar.properties` (`extra-keys` format
  similar to Termux); with no config it has a single default page and wide
  rows scroll horizontally (the page button appears only when multiple pages
  are configured):
  - Default page: `Esc`, `Ctrl`, `Alt`, `Shift`, `Tab`, arrow keys and `Kbd`,
    plus a second row with `Home`, `End`, `PgUp`, `PgDn`, `Del`, localized
    `Copy` and `Paste`, and `⋯`.
  - `Ctrl`/`Alt`/`Shift` latch until the next key and combine with
    soft-keyboard input; `Kbd` toggles the IME explicitly. Holding repeatable
    keys (arrows, Home/End, PgUp/PgDn, Del) repeats them. On Android, Volume
    Down toggles the Ctrl modifier and Volume Up toggles Alt.
- Two-finger pinch zooms the font size (10–22) and multi-touch tracks all
  active fingers without breaking the primary gesture.
- Tap the terminal to open the soft keyboard. **Back** dismisses an open
  menu, dialog, search/palette overlay, tab list or settings panel first, then
  clears the active selection, then hides the keyboard, and otherwise moves
  the task to the background so the terminal session stays alive.
- Search bar has `↑` / `↓` result navigation and `×` to close, alongside case
  (`Aa`), regex (`.*`) and whole-word (`W`) toggles and the result counter.
  The command palette has a `×` button, and overflowing tab chips collapse
  into a `⋯` button that opens a scrollable tab list.
- Drag vertically to scroll scrollback, drag horizontally to select text,
  double/triple tap to select a word or line, or **long-press** a word and drag
  the selection handles. A floating **Copy** / **Paste** / **Select all** /
  **Block** toolbar appears with the selection; when applicable it also offers
  **Open URL**, **Select Output** and, on Android, **Share**. `Copy` and
  `Paste` use the Android system clipboard marshalled onto the UI thread and
  show a toast for success, empty selection and clipboard errors. Hardware
  keyboards can also use `Ctrl+Shift+C`/`Ctrl+Shift+V` (configurable) or
  `Ctrl+Insert`/`Shift+Insert`.
- The settings panel is an edge card over the terminal and scrolls with a
  vertical drag; all controls respect display cutouts, status/navigation bars
  and the soft keyboard. It has two tabs: Appearance (light/dark/system mode,
  colour theme and reset defaults) and Terminal (typography and Starship
  palette). On Android the Terminal tab also keeps the essential rootfs
  actions: **Grant storage access**, **Back up Linux rootfs** / **Restore
  rootfs backup**, and the two-step **Reset Linux rootfs** confirmation. Other
  options remain available through `config.json` and the guest helper
  commands.
- First-launch guest setup shows a progress modal; if extraction fails it
  shows the error and a **Retry** button.
- The command palette contains 49 actions on desktop; Android filters out only
  the desktop `font_next` (next font family) action. The font-family selector
  is hidden because Android uses its bundled JetBrains Mono and Vazirmatn
  faces.
- Shell installs inside the guest run `apt-get` (no host `pkexec`/`sudo`);
  Starship downloads use the guest's `curl`, `tar` and `sha256sum`.

## Architecture

See [`DESIGN.md`](DESIGN.md) for the Android port architecture: the thin Java
layer and NativeActivity loading, Vulkan-first GPU selection with GLES
fallback, bundled fonts and bounded lazy system fallback loading, renderer
caches/direct rendering, the custom IME view and inset reporting, touch and
selection model, main-thread-safe JNI clipboard,
event-driven lifecycle callbacks, Debian guest extraction/update policy and
bind mounts, the `DKY1` guest helper protocol and remote-control Intents,
storage access policy, and packaging/alignment.

## Project layout

```
crates/
├── darky-app/       # NativeActivity app: lib.rs + app/, ui/, android/ modules
│   └── src/
│       ├── app/     # event loop, tabs, PTY, input, selection, settings, ...
│       ├── android/ # bootstrap, helper server, JNI bridge, lifecycle, storage
│       ├── ui/      # toolbar, terminal view, overlays, settings card
│       └── ...      # helper_proto, rc, i18n, integrations, appearance, ...
├── darky-core/      # PTY, guest environment/proot launch and host paths
├── darky-term/      # VT/Kitty emulator core (terminal/ parser submodules)
└── darky-render/    # wgpu/glyphon renderer, bundled fonts and GLES support
assets/
├── fonts/           # embedded Android fonts (JetBrains Mono incl. BoldItalic, Vazirmatn) + OFL licences
├── icons/           # launcher and notification icon PNGs
├── terminfo/        # embedded darky, darky-256color and darky-truecolor terminfo entries
└── presets.json     # themes and defaults
packaging/
├── android/         # manifest, resources (widget layout/xml) and 8 Java classes (compiled with javac)
├── android-helper/  # static C guest helper and DKY1 protocol client
├── android-runtime/ # NOTICE.txt and proot Android seccomp patch
├── fdroid/          # metadata template for dev.darky.darky
└── RELEASE.md       # release channels, F-Droid notes and Google Play assessment
scripts/
├── build-android.sh          # cross-build + package + sign Android APK
├── build-android-release.sh  # stripped release build wrapper (no debug info)
├── install-android.sh        # verify and install the newest APK over adb
├── build-android-runtime.sh  # cross-build pinned proot/talloc runtime
├── build-android-helper.sh   # cross-build static guest `darky` helper
└── android-rootfs.py         # Debian 13 rootfs + runtime/helper asset builder
legacy/
├── starship.toml              # bundled Starship config template
└── fastfetch.jsonc            # bundled fastfetch config template
vendor/glyphon/                # patched glyphon 0.12 (GLES-safe WGSL)
```

## Third-party notices and licensing

The bundled Debian root filesystem, proot 5.4.0 (GPL-2.0-or-later, with the
Android seccomp compatibility patch in
`packaging/android-runtime/patches/`) and talloc 2.4.3 (LGPL-3.0-or-later)
remain separate third-party works; Darky's Rust source and Java glue stay MIT.
Full attribution, exact upstream source URLs/checksums and source offers are in
[`packaging/android-runtime/NOTICE.txt`](packaging/android-runtime/NOTICE.txt)
and inside the runtime archive under `share/doc/darky-android/`
(`THIRD_PARTY_NOTICES.txt` and `artifacts.txt`).
