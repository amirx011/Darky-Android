# Darky Android — design notes

## Android port

The Android build reuses the same emulator, renderer and app state machine
without Java/Kotlin UI code. `crates/darky-app` is an `rlib` + `cdylib`
(`libdarky_app.so`) loaded by `android.app.NativeActivity`; `android.rs`
provides `android_main`, sandbox environment setup, JNI clipboard access and
`content_rect()` insets.

- **Windowing and rendering.** `winit`'s `android-native-activity` backend
  drives the event loop. `wgpu` is restricted to the GL backend on Android and
  the device requests `Limits::downlevel_defaults()`, which matches GLES
  drivers. `vendor/glyphon` carries a one-line WGSL fix removing `@invariant`
  from `gl_FragCoord` (naga 30 rejects it on GLES); the workspace patches
  `glyphon` to that local path.
- **Fonts.** `fontdb` does not scan Android's `/system/fonts`, so JetBrains
  Mono (regular/medium/bold/italic) and Vazirmatn are embedded from
  `assets/fonts/` with their OFL licences and selected when `cfg!(target_os =
  "android")`.
- **System bars and IME.** The surface is full-screen; `content_rect()` is
  polled each frame and converted to `ui::Insets`. The toolbar, terminal,
  settings card and bottom keybar are laid out inside those insets, while the
  background still covers the whole surface. Android hides the IME on system
  Back without delivering a key event, so the app reconciles
  `ui.mobile_keyboard` from the bottom inset and falls back to
  `show_soft_input`/`hide_soft_input` when winit's IME state is stale.
- **Mobile layout and input.** The title bar and window controls are hidden;
  the toolbar keeps tabs, new tab, search, command palette and settings, and
  a bottom keybar adds Esc, Ctrl, Alt, Tab, arrows, Copy, Paste and Kbd.
  Ctrl/Alt latch for the next key or IME commit. Touch gestures distinguish
  tap (open keyboard / clear selection), vertical drag (scrollback or
  settings panel), horizontal drag (selection), long press (word selection),
  double tap (word) and triple tap (line). Long-press selection and any
  flexible selection show draggable start/end handles and a floating Copy /
  Select all toolbar; touch selection still works while a program requests
  mouse reporting (long press selects, drags forward mouse events). Selection
  uses the theme's `selectionBackground`/`selectionForeground`. Copy/paste
  report success or failure through a localized toast. Back dismisses open
  overlays, dialogs and the settings panel before hiding the IME, then moves
  the task to the background so the single winit `EventLoop` and live shell
  session survive relaunch.
- **Clipboard.** Android clipboard read/write goes through JNI
  `ClipboardManager`/`ClipData`; write and read failures are surfaced instead
  of silently ignored. Paste keeps the same bracketed/unsafe-paste guards as
  desktop builds.
- **Debian guest.** The APK bundles an official Debian 13 (trixie) minimal
  root filesystem and a pinned proot/libtalloc/libandroid-shmem runtime as
  `assets/android/<abi>/{rootfs.zip,runtime.zip,version}`. `android.rs`
  extracts them on a background thread with path-traversal/symlink checks
  (`rootfs-staging`/`runtime-staging`, atomic swap, version marker and a
  wait/fail wrapper for PTYs), applies runtime overrides (apt sources and
  config, `policy-rc.d`, `darky-dpkg-hook`, DNS, OSC 7 hooks, version),
  binds the guest root/home/apps/cache/tmp and Android system/storage paths,
  and launches the selected shell through proot with `--root-id`,
  `--link2symlink` and `--kill-on-exit`. Host `PROOT_LOADER`,
  `PROOT_LOADER32` and `PROOT_TMP_DIR` point at the extracted runtime. Guest
  paths follow the Debian FHS (`/`, `/root`, `/usr`, `/run/darky`,
  `/var/cache/darky`, `/tmp`, `/sdcard`). `darky-core/src/pty.rs` owns guest
  environment variables, proot binds, guest/host path translation and the
  `~/.config/darky/shell` selection symlink. Android tabs use the injected
  OSC 7 report for cwd/title/session state instead of proot's static host
  `/proc/<pid>/cwd`.
- **Guest helper protocol.** A static C helper `/usr/local/bin/darky` with
  `darky-open-url`, `darky-clipboard-get`, `darky-clipboard-set`,
  `darky-setup-storage`, `darky-wake-lock` and `darky-wake-unlock` symlinks
  talks over the NUL-framed `exit\0stdout\0stderr` Unix-socket protocol at
  `$FILES/apps/run/am.sock` (`/run/darky/am.sock` in the guest). `android.rs`
  serves `open-url`, `clipboard-get`, `clipboard-set`, `setup-storage`,
  `wake-lock`, `wake-unlock`, `version` and `help` via JNI. Automatic
  first-launch storage access requests the legacy READ/WRITE runtime
  permissions (the app targets API 28); the explicit storage command uses
  legacy permissions on API <= 29 and `MANAGE_APP_ALL_FILES_ACCESS_PERMISSION`
  on API 30+.
- **Shells and Starship.** Shell installs inside the guest run
  `apt-get update` once per app process and
  `apt-get install -y --no-install-recommends` with
  `DEBIAN_FRONTEND=noninteractive`; shell lookup checks `/usr/bin` and `/bin`
  in the guest and persists the choice in `~/.config/darky/shell`. Starship
  is downloaded from the pinned official release with SHA-256 verification,
  installed atomically to `/root/.local/bin/starship` and checked by executing
  `--version` inside the guest. Config lives at `/root/.config/starship.toml`.
- **Android filesystem access.** Tabs start at `/sdcard` (falling back to the
  guest home only when it is absent). Startup creates `~/storage/*` links to
  the real external-storage root from `Environment.getExternalStorageDirectory`
  (plus the app's external files/media directories) and requests the legacy
  READ/WRITE runtime permissions once per process, so Android's own shared
  directories are usable immediately like on a desktop shell; `darky
  setup-storage` still opens All files access on API 30+.
- **Guest packaging and licensing.** `scripts/android-rootfs.py` exports the
  pinned official Debian 13 slim image, installs the minimal base package set
  from official Debian mirrors via host proot (with qemu for arm64), builds
  the deterministic rootfs/runtime/version assets and rejects unsupported
  32-bit ABIs. Bundled Debian, proot (GPL), talloc (LGPL) and libandroid-shmem
  (BSD) stay separate works (not copied into MIT source); notices and source
  offers live in `packaging/android-runtime/NOTICE.txt` and the runtime's
  `share/doc/darky-android/`.

## Terminal behaviour

Darky's terminal engine, theme handling and selection model are shared with
the desktop code base:

- **Selection and copy/paste.** Mouse/touch selection operates on absolute
  terminal lines. Copying checks the selection, copies through the Android
  system clipboard, clears the selection on success and reports a localized
  toast for success, empty selection or clipboard failure. Paste keeps the
  bracketed/unsafe-paste confirmation guard.
- **Ctrl/Alt latches.** Tapping `Ctrl` or `Alt` in the keybar latches that
  modifier for the next key event or IME commit, then clears it.
- **Settings.** Appearance modes (Light, Dark, Follow system), twelve colour
  tables from six colour families, surface presets, typography, shell
  selection and Starship palettes are available in the settings card; the
  font-family selector is hidden on Android because bundled faces are always
  used. Settings changes apply live and save atomically.
- **Command palette.** Filterable list of 22 actions (the desktop
  `font_next` action is filtered out on Android). Search, palette, menus and
  settings are dismissed by Back before the IME or task is affected.
