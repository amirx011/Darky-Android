# Darky Android — design notes

## Architecture overview

Darky for Android reuses the desktop Rust terminal engine, renderer and
application state machine with a deliberately thin Java bootstrap layer. There
is no Gradle project and no Kotlin:

- `crates/darky-app` is built as an `rlib` + `cdylib` (`libdarky_app.so`) and
  loaded by `android.app.NativeActivity` through `android-activity`.
- The workspace also contains `darky-core` (PTY/session/config helpers),
  `darky-term` (terminal engine), `darky-render` (GPU renderer),
  `darky-display` (in-process Wayland compositor) and `darky-rdp` (IronRDP
  client).
- `packaging/android/src/dev/darky/darky/` contains seventeen Java classes
  compiled directly with `javac -source 8 -target 8` and dexed with `d8`:
  `DarkyActivity` (the thin `NativeActivity` host and JNI entry points,
  delegating lifecycle, clipboard, share/pick, system/UI/session/audio and IME
  work to package-private helpers; it retains the nested `DarkyInputConnection`
  compatibility wrapper), `DarkyAudioBridge` (reads the guest ALSA FIFO and
  streams 48 kHz stereo PCM through `AudioTrack`),
  `DarkyClipboardBridge`
  (clipboard listener, cache and PNG writes), `DarkyShareBridge` (inbound
  `ACTION_SEND`, file picking and outbound sharing), `DarkySystemBridge`
  (boot prefs, session service/wake lock, battery/network/media status and
  diagnostics), `DarkyUiBridge` (dialogs, vibration, bell, pointer icon and
  system bars/fullscreen), `DarkySessionBridge` (notifications, runtime
  permission, `RUN_COMMAND` intents, foreground/network callbacks and process
  teardown/relaunch), `DarkyImeBridge` (nested `DarkyImeView`, insets and
  input connection tracking) and `DarkyInputConnectionBase` (IME edit/commit/
  preedit/delete/key/action forwarding),
  `DarkyService` (foreground session service and wake lock),
  `DarkyNotifications` (notification channel and builder helpers with stable
  ID, urgency and cancel support), `DarkyClipboardProvider` (read-only content
  provider under authority `dev.darky.darky.fileprovider` that serves
  clipboard PNGs and safe copies of shared files from `cacheDir/shared/`; it
  is not a full `FileProvider`), `DarkyDocumentsProvider` (read/write SAF
  provider under authority `dev.darky.darky.documents` exposing guest `/root`,
  i.e. `filesDir()/home`, with query/create/delete/rename and canonical
  traversal guards), `DarkyCommandReceiver` (validates the stored
  `PREF_RC_ENABLED`/`PREF_RC_TOKEN` before forwarding `RUN_COMMAND`),
  `DarkyBootReceiver` (optional start-on-boot when `PREF_BOOT_ENABLED` is set)
  and `DarkyWidgetProvider` (home-screen shortcut widget that opens Darky).
- `crates/darky-app/src/android/` is split into `bootstrap`, `helper_server`,
  `jni_bridge`, `lifecycle`, `storage` and `mod`; the shared app logic lives in
  `crates/darky-app/src/app/` and `crates/darky-app/src/ui/`. Desktop-only
  appearance, window-icon and `resvg` code is compiled only for non-Android
  targets. Rootfs helpers shared with host tests live in `rootfs_util.rs` and
  the offline SSH/SFTP/RDP bookmark CLI lives in `cli/`.
- The manifest uses `extractNativeLibs="true"`, `hasCode="true"` and
  `requestLegacyExternalStorage="true"`, declares the accessible launcher and
  `RUN_COMMAND`/`ACTION_SEND` Activity, the non-exported foreground
  `specialUse` service, the non-exported
  `dev.darky.darky.fileprovider`, the exported `MANAGE_DOCUMENTS`
  `dev.darky.darky.documents` provider, and receives `RUN_COMMAND`,
  `BOOT_COMPLETED` (`RECEIVE_BOOT_COMPLETED`) and `APPWIDGET_UPDATE` with
  widget metadata under `res/xml/darky_widget_info.xml`; it targets API 36
  with minimum API 26 and disables predictive back
  (`enableOnBackInvokedCallback="false"`) so the custom Back-key handling
  still receives legacy key events.

At startup `android_main` registers the `AndroidApp`, prepares the app-private
guest directories and launch wrapper, builds the single winit `EventLoop`,
starts the foreground session service plus the guest helper socket server, and
launches the background Debian guest setup thread. The event loop stays alive
across backgrounding so tabs and shells survive relaunch.

## Windowing, rendering and fonts

- **Windowing and GPU path.** winit's `android-native-activity` backend drives
  the event loop. On Android `can_create_surfaces` tries the `Vulkan` backend
  first and falls back to `GL`; every attempt builds a fresh instance, surface,
  adapter and device, drops failed resources inside `catch_unwind` and creates
  the surface only after backend selection so an EGL/Vulkan conflict cannot leak
  state. Android device limits request `downlevel_webgl2_defaults()` widened via
  `using_resolution`, `using_alignment` and `or_worse_values_from` to match
  phone drivers. `vendor/glyphon` carries a one-line WGSL fix removing
  `@invariant` from the position output (naga 30 otherwise emits
  `invariant gl_FragCoord`, which GLES rejects); the workspace patches
  `glyphon` to that local path.
- **Render caches and passes.** Shaped text runs are cached by an FNV-1a
  `ShapedHasher` hash of the family, size, line height, wrap width, spans and
  styles, validated against the full key and periodically swept (stale entries
  over 512 total, aggressive LRU-style bound over 2048). Background images are
  uploaded once per `generation` and skipped on unchanged frames. The
  dual-Kawase blur chain is rebuilt only when the background generation or
  effective level count changes; blur strength maps to at most six
  downsample/upsample pairs and is bounded by the surface size. Opaque frames
  on an 8-bit sRGB surface (`Rgba8UnormSrgb` or `Bgra8UnormSrgb`) render
  directly to the swapchain with a black clear, eliminating the offscreen
  render and composite pass; transparent frames or non-sRGB/other formats
  render to the offscreen texture and are composited afterwards. The scene
  pipelines, glyph atlas and offscreen texture share the scene target format
  (`Bgra8UnormSrgb` stays BGRA on Android opaque surfaces; transparent BGRA
  surfaces use an offscreen texture of the same format; non-sRGB surfaces use
  the sRGB offscreen format and the composite shader encodes once). Terminal
  rows additionally carry a monotonic content `generation` with per-row dirty
  tracking; shaped rows are looked up by that generation and
  style/theme/font `ShapeTag` inputs instead of cloning and hashing row text
  every frame (plain text and overlay runs still use the hash-validated text
  key). BiDi row layouts are cached in a bounded 256-entry LRU keyed by
  `(line_generation, cols)` so unchanged rows (including scrolled history)
  skip BiDi analysis and visual-map rebuilds; synthetic IME preedit rows are
  recomputed because their content differs from the underlying line.
- **Fonts.** `fontdb` does not scan Android's font directories, so Android
  builds embed JetBrains Mono medium (500), bold (700), italic and
  bold-italic plus the Vazirmatn variable face from `assets/fonts/` with their
  OFL licences, and select them by default (`JetBrains Mono` for mono,
  `Vazirmatn` for UI). The renderer requests weight 500 by default and 700 for
  bold, so the unused JetBrains Mono regular (400) face is omitted (~141 KiB
  smaller bundled footprint, ~825 KiB total for the five embedded faces);
  Vazirmatn's single variable face is the nearest match for both UI weights.
  The first frame renders immediately with those bundled faces. In parallel, a
  background loader scans `/system/fonts`, `/system_ext/fonts`,
  `/product/fonts`, `/vendor/fonts` and `/odm/fonts` for regular
  `.ttf/.otf/.ttc/.otc` files, prioritising emoji, CJK/fallback, symbol/nerd
  then Arabic faces, with per-file (48 MiB), total (64 MiB), file-count (16)
  and per-priority (2) ceilings. When the bounded set arrives the
  `FontSystem` is rebuilt with ordered fallback and shaped text is invalidated.
  The font-family selector is hidden on Android because bundled faces are
  always used.

## System bars, IME, touch and selection

The surface is full-screen and the background fills all of it; the toolbar,
terminal, settings card and bottom keybar are laid out inside `ui::Insets`
derived from `content_rect()`/`content_insets()` each frame, covering display
cutouts, status/navigation bars and the soft keyboard. The Activity installs a
tiny focusable `DarkyImeView` (`onCheckIsTextEditor` true) with a
`DarkyInputConnection` that forwards commits, preedit, deletions, key events
and editor actions over JNI into a bounded Rust queue (256 entries) drained
from `proxy_wake_up`; enter/backspace/escape/tab/arrows/navigation/F1–F12 and
meta modifiers map onto Kitty key codes. Pending composing text is tracked by
`DarkyInputConnection` and committed before `finishComposingText`, editor
actions, special keys or raw key events, so predictive keyboards do not drop
uncommitted words. `DarkyActivity.showIme()`/`hideIme()`
are called directly when available and fall back to winit's
`show_soft_input`/`hide_soft_input`. WindowInsets reports from API 30+ `Type`
APIs (with a legacy bottom-inset visibility fallback) are combined with the
surface rect in Rust: an IME shrink already reflected in the surface height is
not subtracted twice. `sync_keyboard_state` prefers the reported IME
visibility and only falls back to the scaled `64.0 * scale` bottom-inset
threshold when no report exists, reconciling `ui.mobile_keyboard` because
system Back can hide the keyboard without delivering a key event.

The desktop title bar and window controls are hidden. The top toolbar keeps
tab chips, new tab, search, command palette and settings; on mobile the icon
targets are 44dp hit slots without overlap. When tabs do not fit at the 56dp
floor they collapse behind a `⋯` overflow button showing the hidden-tab count
(`…{hidden}`) that opens a scrollable tab list instead of clipping them. The
bottom keybar is loaded from `keybar.properties` (`extra-keys` syntax similar
to `termux.properties`, or `DARKY_KEYBAR_CONFIG`) and supports 1–4 rows per
page, custom `Char` keys, whitespace tokens and mapping of named keys. Wide
rows scroll horizontally; when multiple pages are configured
(`extra-keys-2`, `extra-keys-3`, …), a horizontal swipe on the bar changes
pages and small page dots in the reserved bottom margin show the active page
(omitted for single-page configs). Without a config it has one page: `Esc`,
`Ctrl`, `Alt`, `Shift`, `Tab`, arrows, `Kbd`, and a second row with `Home`,
`End`, `PgUp`, `PgDn`, `Del`, localized `Copy`/`Paste` and `More` (palette).
`Ctrl`/`Alt`/`Shift` latch for the next key or IME commit. Repeatable keys
(arrows, Home/End, PgUp/PgDn, Del) auto-repeat every 65 ms while held. On
Android, Volume Down toggles Ctrl and Volume Up toggles Alt. Touch gestures
distinguish tap (open keyboard / clear selection), vertical drag (scrollback
or settings panel), horizontal drag (selection), two-finger pinch (live
font-size zoom in the 10–22 range), long press (word selection), double tap
(word) and triple tap (line). When history is available, mobile panes paint a
thin edge scrollbar thumb; while scrolled back they also show a floating
**Jump to bottom** pill (`HitAction::ScrollToBottom`) that returns the active
terminal to the live prompt. Long-press and flexible selections expose
draggable start/end handles and a floating **Copy** / **Paste** / **Select
all** / **Block** toolbar; when applicable it adds **Open URL**, **Select
Output** and, on Android, **Share**. Touch selection still works while a
program requests mouse reporting (long press selects, dragging forwards mouse
events). Selection uses the active theme's selection colours. The floating
Paste action routes through `HitAction::PasteClipboard` ->
`paste_into_terminal()`, keeping the same bracketed-paste and unsafe-paste
confirmation guards as desktop. Hardware keyboards can use configurable
`Ctrl+Shift+C`/`Ctrl+Shift+V` or the classic `Ctrl+Insert`/`Shift+Insert`
aliases. The search bar has `↑`/`↓` result navigation, `×` to close, and
`Aa`/`.*`/`W` toggles plus a result counter, with at least 36dp touch targets
on mobile; the command palette has a `×` close button whose backdrop blocks
pointer click-through. Back dismisses open overlays, tab list, dialogs,
search/palette and settings, then clears the active selection, then hides the
IME, and otherwise saves state and moves the task to the background so the
live session survives.

## Embedded local Wayland display

Darky embeds its own in-process Wayland compositor rather than bundling an
external compositor process or using Android's display server:

- **Guest usage.** Install `darky install-pack gui` once for XWayland/xauth/XKB/
  Mesa, open **New local display** (or run `darky display start`), then open a
  display tab. Guest shells always export `WAYLAND_DISPLAY=wayland-0` and
  `DISPLAY=:0`/`XAUTHORITY=/run/darky/Xauthority`, so existing shells can
  launch clients without reopening; X11 clients still require
  `darky xwayland start` (which starts the compositor when stopped).
  `darky display status` reports socket,
  output size, client count and XWayland state; `darky display stop` stops both
  and `darky xwayland stop` stops only XWayland. All helper display commands
  are foreground-gated; CLI auto-start launches only the Wayland compositor.
- **`crates/darky-display`** is a pure-Rust Wayland server (unsafe confined to
  audited `shm.rs`/wake-pipe helpers with `// SAFETY:` comments; the other
  crates retain `#![forbid(unsafe_code)]`) providing wire encoding/decoding,
  `wl_shm` pools with `SCM_RIGHTS` descriptor passing (memfd with
  file-backed fallback under `DARKY_SHM_FALLBACK_DIR`, then `/dev/shm` and
  `/tmp`), a 512 MiB pool cap and dimension/stride/overflow/truncation
  validation, tightly packed RGBA8 `DisplayFrame` snapshots with merged
  `DamageRect`s, a compact US XKB keymap, `xdg_wm_base`/`xdg_toplevel`,
  `wl_subcompositor`/`wl_subsurface`, seat/pointer/keyboard/touch,
  `text-input` and clipboard policy. The Unix
  socket lives in a `0700` runtime directory with mode `0600`. Client commits
  mark frame damage; `mark_presented()` after the app queues its GPU frame
  clears damage and flushes frame callbacks, while later commits accumulate
  fresh damage.
- **`crates/darky-render`** owns the GPU `DisplaySurface` (reserved image id
  `DISPLAY_IMAGE_ID = u64::MAX - 1`), uploads only damaged regions with a
  full-stride `write_texture` layout (or a full frame when damage is empty),
  and provides `DisplayViewport` (1x–8x zoom/centre) plus aspect-fit,
  pixel-snapped `DisplayGeometry` (`display_geometry`, `screen_to_source`,
  `source_to_screen`, `contains_clip`/`contains_screen`). The app passes the
  focused pane's physical rect to `display_geometry`, uploads before
  `Renderer::draw`, and calls `mark_presented()` only after
  `gpu.queue.present`.
- **Tabs and UI.** `TabKind` is `Terminal`, `LocalDisplay` or `RdpSession`
  (serde camelCase, persisted in sessions); display tabs own no PTY and keep
  per-tab `DisplayTabState` (viewport, direct-touch vs trackpad mode, collapsed
  bar, pointer position, trackpad gesture state). Running display panes draw
  the reserved image through `DisplayGeometry`; stopped panes draw a
  localized tap-to-start placeholder. Display panes never draw terminal grid,
  selection, cursor, Kitty graphics or scrollback indicators. The collapsible
  floating mobile display bar sits inside the pane above the keybar with
  measured chip flow: **Hide/Show**, **Touch/Trackpad**, **Keyboard**,
  **Keybar**, **Right click**, **Reset zoom**, **Close**. The Keybar chip
  hides the bottom keybar only while a display pane is focused; switching to a
  terminal restores the terminal keybar, and the terminal bar has no display
  chrome. The palette exposes **New local display**.
- **Input.** Pointer motion/buttons/wheel map screen coordinates through
  `DisplayGeometry::screen_to_source` to compositor coordinates (clamped while
  a button is held so drags keep tracking outside the pane). Direct Touch
  sends `touch_down`/`touch_motion`/`touch_up` (single-finger pinch
  zooms/pans the viewport; right-click chip sends button `0x111`). Trackpad
  mode uses relative pointer motion (scaled by geometry scale), tap = left
  click, two-finger tap = right click, two-finger drag = horizontal/vertical
  pointer-axis scroll, and cancels stray compositor touches on mode switches.
  Physical keys map winit codes to Linux evdev codes with modifier state
  synchronized from hardware and mobile sticky modifiers; keybar special keys
  map Kitty key codes to evdev, with text commit fallback. IME commit,
  preedit and surrounding deletion route to Wayland text-input only when a
  display pane is focused and no overlay is open; terminal shortcuts and
  overlays keep priority. Trackpad/drag gestures suppress long-press
  selection.
- **RDP (IronRDP).** `TabKind::RdpSession` panes are backed by `darky-rdp`
  (pure-Rust IronRDP, rustls, CredSSP, TOFU SHA-256 pinning, `DISP` dynamic
  resize and `CLIPRDR`). `RdpTabState` owns the optional `RdpSession` and the
  optional `ssh -N -L` tunnel child. Pointer/touch/trackpad/pinch/wheel and
  keyboard/IME input route to the active RDP session only after overlay and
  modal gating; TOFU and credential prompts are modal, passwords live only in
  zeroizing buffers and are never persisted in session restore. The mobile
  keybar swaps to the RDP preset (`Esc`, `Ctrl`, `Alt`, `Super`, `Tab`,
  `Alt+Tab`, `Ctrl+Alt+Del`). Clipboard redirection is opt-in
  (`rdpClipboardEnabled`, default off), host bookmark opt-in, and
  foreground-only. RDP hosts are stored in `snippets.json` (`rdp_hosts`) and
  surfaced in the `Hosts` overlay and the localized `RDP manager` command
  palette entry; selecting one opens the credential prompt. When an RDP host
  names an SSH bookmark, Darky allocates an ephemeral loopback port unless
  `ssh_local_port` is configured, launches
  `ssh -N -L 127.0.0.1:<local>:<remote>:<rdp_port> -- <ssh-target>`, and kills
  the tunnel when the RDP tab closes.
- **Runtime and guest wiring.** `crates/darky-app/src/display.rs` owns the
  global compositor and lazy XWayland child. Default runtime directory is
  Android `<files>/apps/run` (guest `/run/darky`) or host
  `$XDG_RUNTIME_DIR/darky`, falling back to `/tmp/darky-runtime`; on Android
  relative aliases `<files>/apps/wayland-0 -> run/wayland-0` and
  `<files>/apps/Xauthority -> run/Xauthority` keep canonicalized guest paths
  working. Every guest shell always exports
  `XDG_RUNTIME_DIR=/run/darky`, `WAYLAND_DISPLAY=wayland-0`, `DISPLAY=:0` and
  `XAUTHORITY=/run/darky/Xauthority` (independent of whether the servers are
  currently running, since existing shells cannot have their environment
  refreshed after display/XWayland starts). XWayland is spawned on demand on `:0` by
  `darky xwayland start` as rootful (`:0 -noreset -auth
  /run/darky/Xauthority`; host uses its runtime `Xauthority` path) because
  rootless Xwayland 24.1.6 created no
  `xdg_toplevel` surface for mapped X windows, while rootful creates one
  fullscreen `xdg_toplevel` that follows compositor output resizes and renders
  X clients across the whole display. Android spawns it as a background guest
  child with null stdio and a dedicated process group, runs it with host
  `PROOT_NO_SECCOMP=1` like every guest launch (proot's seccomp accelerator
  can corrupt guest heap state under Android's outer application seccomp
  filter), requires guest
  `/usr/bin/Xwayland` (install via `darky install-pack gui`), and receives a
  freshly generated `0600` MIT-MAGIC-COOKIE-1 Xauthority file. Stopping sends
  `SIGTERM` to the process group first (escalating to `SIGKILL` after 500 ms)
  so Xwayland removes `/tmp/.X0-lock` and `/tmp/.X11-unix/X0`, and stale guest
  `/tmp` lock/socket files from a killed app process are cleared before spawn
  and after stop so restart always succeeds without orphans. Helper commands
  `darky display start|stop|status` and `darky xwayland start|stop` (plus the
  `darky-display`/`darky-xwayland` aliases) control the same runtime; the
  compositor wake callback wakes the winit event loop, foreground state is
  `focused && active display`, clipboard policy mirrors `allow_osc52`, and
  output size follows the active display pane rect (scale 1). Closing the last
  display tab, the final tab, or Android exit stops XWayland and the
  compositor and clears the GPU surface; `local_display_auto_start` (default
  false) starts it at launch and Settings → Terminal offers an auto-start
  toggle plus running/stopped status and Start/Stop. Guest shells always carry
  the display variables, so restored and fresh shells can launch clients
  whether the compositor/XWayland was started before or after the shell.
- **Verification.** Host tests cover socket/dir permissions, memfd and
  file-backed `SCM_RIGHTS` passing (including fallback directories), shm
  bounds, raw-wire client commits/input/IME/clipboard, GPU damage/upload logic
  and display geometry, plus headless UI rendering for the pane, placeholder,
  display bar and settings card. The real-device runtime spike passed on
  Samsung SM-A175F (Android 17/API 37, arm64-v8a): helper `display
  start|stop|status` managed `/run/darky/run/wayland-0` (`0700` dir, `0600`
  socket), guest `wl_shm` probes passed `memfd_create`, file-backed fallback
  and `/dev/shm` under `proot`/Android seccomp, and a raw-wire Wayland client
  discovered all eight globals, committed a 1280x800 buffer with buffer
  release and rendered aspect-correct in the display tab. Direct touch
  (`wl_touch` down/motion/up), trackpad pointer motion/buttons/right-click,
  keybar Esc, hardware/IME text-input preedit+commit, bar collapse/keybar
  toggles, pane-size output sync, placeholder tap-to-start, Settings
  Start/Stop/auto-start, session restore of display tabs and cleanup on close
  were exercised on device. Real XWayland/GUI-client rendering is
  device-verified: after `darky install-pack gui`, the rootful `:0` server
  authenticated with the generated Xauthority, `glxgears` rendered red/green/
  blue gears in a display tab at `1080x1765` and after stop/restart at
  `1080x892` at ~100–147 FPS, `darky display status` reported the Xwayland
  child and client, stop/restart left no processes or `/tmp/.X0-lock` /
  `/tmp/.X11-unix/X0`, and every guest shell exports
  `XDG_RUNTIME_DIR`/`WAYLAND_DISPLAY`/`DISPLAY`/`XAUTHORITY` even when opened
  before the display/XWayland servers start. The `gui` pack (`darky install-pack gui`) supplies
  XWayland/XKB/Mesa via guest apt/network, and `Xwayland` failure reports a
  clear `darky install-pack gui` hint without leaving X display env vars
  enabled. Multi-touch pinch/pan injection is covered by host geometry tests
  because `adb shell input` only injects single touch.

## Clipboard

All Android clipboard work goes through JNI calls into `DarkyActivity`.
Clipboard framework services live behind the main looper, so text store/load
and image store run through `runOnMainThreadSync`, which executes directly on
the UI thread or posts a task and waits up to two seconds, returning a safe
fallback on timeout or `RuntimeException`. Writes use `ClipData.newPlainText`;
reads walk every primary-clip item, use `getText()`, fall back to
`ClipData.Item.coerceToText(activity)` for rich items, and catch failure (for
example focus-related denials on Android 10+) rather than crashing. PNG writes
(Kitty OSC 5522) store the image in the cache directory exposed by
`DarkyClipboardProvider`. Rust logs write/read failures and the UI reports
success, empty clipboard and failure with localized toasts; paste still applies
bracketed wrapping and the unsafe-paste guard.

## Debian guest, updates and proot launch

The APK bundles an official Debian 13 (trixie) minimal root filesystem with a
small base set (apt/dpkg, bash, ca-certificates, curl, openssh-client, git,
lrzsz, starship and their required/essential dependencies) plus a pinned host
runtime:

- `packaging/android-runtime/patches/proot-android-seccomp.patch` adds Android
  application-seccomp compatibility: legacy syscalls trapped by Android's
  seccomp policy are rewritten to their `*at` equivalents and other blocked
  syscalls return `ENOSYS`. The proot build also replaces `-Ttext` with
  `--image-base` for the NDK linker so the high loader address does not create
  a sparse multi-gigabyte binary.
- `proot` 5.4.0 (GPL-2.0-or-later), its loader and `libtalloc` 2.4.3
  (LGPL-3.0-or-later) are built against the NDK with 16 KB page alignment and
  ship as native libraries `libdarky_proot.so`,
  `libdarky_proot_loader.so` and `libtalloc.so` under `lib/<abi>/`.
  `extractNativeLibs="true"` makes Android unpack them into
  `nativeLibraryDir`, where Android permits execution (app-data execution
  is blocked on Android 10+ for targetSdk 29+).
- `assets/android/<abi>/rootfs.zip` carries the root filesystem,
  `runtime.zip` carries only the static guest helper `bin/darky-helper` and
  `share/doc/darky-android/{THIRD_PARTY_NOTICES.txt,artifacts.txt}`, and
  `version` records the rootfs-format/runtime revisions plus archive digests.
  `scripts/android-rootfs.py` stages these with pinned Debian image/source
  digests and produces a separate `native/` directory for the build script;
  `scripts/build-android-runtime.sh` builds proot/talloc from verified sources
  and `scripts/build-android-helper.sh` builds the static C helper. Current
  revisions are `ROOTFS_FORMAT_REVISION=5`, `RUNTIME_REVISION=14` and
  `HELPER_REVISION=3` in the staging/build scripts.
  `scripts/build-android-helper.sh` also rejects static helpers whose ELF
  `PT_TLS` segment alignment is below 64 (Android's Bionic linker rejects
  alignment-8 arm64 static helpers; build with NDK 28+), and the helper cache
  stamp includes a digest of the helper build script so build-flag changes
  invalidate and re-extract the helper. The base package set stays small (cached base trees are re-synced when `BASE_PACKAGES` changes and
  `EXCLUDED_BASE_PACKAGES` such as bat, zsh and fastfetch are removed);
  Starship stays in the default base set so the prompt works out of the box.
  Optional packs (`packaging/packs/dev.txt`, `packaging/packs/agents.txt`,
  `packaging/packs/gui.txt`) are installed inside the guest with
  `darky install-pack dev|agents|gui` (apt update/install plus fastfetch
  configuration); `agents` carries the proot-friendly coding-agent toolchain
  (`nodejs`, `npm`, `python3`, `python3-venv`, `ripgrep`, `fd-find`, `jq`,
  `tmux`, `mosh`, `git`, `openssh-client`, `curl`, `ca-certificates`) and both
  `dev`/`agents` include `mosh`; `gui` carries `xwayland`, `xauth`,
  `xkb-data`, `libxkbcommon0`, `mesa-utils`, Mesa GL/EGL/GLES/Vulkan and
  Vulkan drivers for the embedded display. Packs are shared source files
  parsed by `helper_proto::pack_packages` and unit-tested in place.

Guest setup runs on a background thread and reports progress to a first-launch
modal with an error and **Retry** action; PTYs wait on the launch wrapper for
the ready or fail marker. Extraction writes into `rootfs-staging` and
`runtime-staging`, rejects path traversal, unsafe symlink targets and special
files, then swaps trees atomically and cleans up the old copies.

An app update never destroys a valid existing Debian rootfs:

- If a Debian rootfs and runtime exist and the marker matches the packaged
  version, setup seeds `~/.profile`/`~/.bashrc` when missing and refreshes the
  guest DNS configuration.
- If a valid rootfs exists but the version or runtime differs, only
  `runtime.zip` is extracted and swapped, then the helper binary, Darky-managed
  config/hooks, DNS/fastfetch configuration and rootfs version marker are
  refreshed in place. Packages, apt state and user dotfiles stay untouched.
- `rootfs.zip` is extracted only for a fresh install (no Debian rootfs) or
  after the explicit two-step **Reset Linux rootfs** action in Settings. Reset
  writes `.darky-reset-requested`; the next `prepare_environment` removes the
  guest trees and markers before fresh extraction. **Back up Linux rootfs**
  runs on a background thread and writes a zip of the rootfs (excluding
  volatile paths `dev`, `proc`, `sys`, `system`, `apex`, `vendor`, `product`,
  `system_ext`, `odm`, `storage`, `sdcard`, `mnt`, `run`, `tmp`, `var/tmp`,
  `dev/shm`, `data`, etc., and preserving Unix modes and symlinks). **Restore
  rootfs backup** validates that a backup exists, writes
  `.darky-restore-requested`, and the next launch extracts the backup into
  staging with permission-preserving extraction before swapping it in;
  background tasks report outcomes through a polling slot and update rootfs
  disk usage, which is computed by walking regular files without following
  symlinks.

Runtime overrides write official Debian apt sources, apt config, a
non-interactive `policy-rc.d`, a dpkg hook, `/etc/hostname`, `/etc/hosts`,
`/etc/resolv.conf` (refreshed from Android's `ConnectivityManager` DNS servers
when valid, with `1.1.1.1`/`8.8.8.8` fallback) and a system-wide SSH drop-in
`/etc/ssh/ssh_config.d/10-darky.conf` (`Host *` with `ServerAliveInterval 30`,
`ServerAliveCountMax 3`, `TCPKeepAlive yes`, `ControlMaster auto`,
`ControlPath /tmp/ssh-%C`, `ControlPersist 60s`). The drop-in is rewritten on
fresh setup, runtime updates, restore and the `UpToDate` path, is non-destructive
and leaves `~/.ssh/config` untouched. Shell integration hooks are
rewritten on every runtime update rather than deleted: `profile.d`/fish hooks
and `/etc/zsh/zshrc.d/00-darky-osc7.zsh`, with `/etc/zsh/zshrc` patched to
source the drop-in using `(N)` nullglob-safe iteration while preserving
dpkg-installed hooks. The bundled `darky` terminfo entries (`darky`,
`darky-256color`, `darky-truecolor`) are installed to
`/usr/share/terminfo/d/` on both fresh setup and updates (and checked in the
`UpToDate` path). The helper binary is installed to `/usr/local/bin/darky`
and linked to the 23 command names below. `ensure_helper_symlinks` also runs
when the runtime is already up to date, so new command aliases appear without
re-extracting the runtime.

The launch wrapper (`/system/bin/sh`) waits for the ready marker, reports the
fail marker on error, exports `PROOT_NO_SECCOMP=1` unconditionally and execs
proot. Every Android guest launch disables proot's seccomp accelerator because
its interaction with Android's outer application seccomp filter can corrupt
guest heap state; the bundled proot patch still rewrites legacy syscalls
trapped by the outer filter via ptrace stops. `darky-core` builds the proot
invocation (`--kill-on-exit`, `--link2symlink`, `--root-id`,
`--rootfs=<host rootfs>`, `--cwd=<guest cwd>`) and bind mounts. Host/guest
paths follow Debian FHS conventions: guest `/` is the extracted rootfs,
`$HOME` is `/root` (host app-private home), apps live at `/run/darky` (host
`apps`), cache at `/var/cache/darky`, `/tmp` is the app temp directory,
`/dev/shm` is a private temp subdirectory, and Android system directories plus
`/data/data/dev.darky.darky` and `/data/user/0/dev.darky.darky` are bound in.
The host environment sets `LD_LIBRARY_PATH`, `PROOT_LOADER`, `PROOT_TMP_DIR`
and `PROOT_NO_SECCOMP=1`; guest environment sets `HOME=/root`, `USER=root`,
`LANG=C.UTF-8` (intentionally fixed instead of derived from the Android
locale: Debian 13/trixie provides the built-in `C.UTF-8` locale without
`locale-gen`, so UTF-8 input/output works even when the device locale is not
installed in the minimal rootfs), `BROWSER=/usr/local/bin/darky-open-url` (so
CLI OAuth flows open in Android via the helper and loopback callbacks such as
`http://127.0.0.1:<port>/callback` stay on the device), and `TZ`, `TERM`,
`COLORTERM=truecolor`,
`TERM_PROGRAM=darky`,
`EXTERNAL_STORAGE=/sdcard`, `DARKY_ANDROID_SOCKET=/run/darky/am.sock` and the
guest PATH with `/usr/local/{sbin,bin}` first. Guest shells always receive
`XDG_RUNTIME_DIR=/run/darky`, `WAYLAND_DISPLAY=wayland-0`, `DISPLAY=:0` and
`XAUTHORITY=/run/darky/Xauthority` so GUI clients can be launched from any
shell regardless of when the display/XWayland servers started. Because proot keeps the traced
kernel cwd at the launch directory, shell hooks report the working directory
via OSC 7 and command markers via OSC 133; Android reads those from terminal
state and never needs a periodic `/proc/<pid>/cwd` poll.

Coding agents inside the guest should stay proot-safe: run long sessions in
`tmux` locally or on a remote host via `mosh`/`ssh`, avoid auto-starting
background daemons or privilege-separated/nested-sandbox helpers that proot's
`ptrace` injection traps or breaks, and expose remote agent servers (for
example `opencode serve`) through an SSH local forward such as
`-L 4096:127.0.0.1:4096` (saved via `darky ssh add ... -L ...`).

## Guest helper protocol and remote control

The static C helper installed as `/usr/local/bin/darky` has 24 symlinks:
`darky-open-url`, `xdg-open`, `darky-clipboard-get`, `darky-clipboard-set`,
`darky-setup-storage`, `darky-wake-lock`, `darky-wake-unlock`, `darky-rc`,
`darky-share`, `darky-pick-file`, `darky-storage-get`, `darky-toast`,
`darky-notification`, `darky-notification-cancel`, `darky-battery-status`,
`darky-network-info`, `darky-media-scan`, `darky-dialog`, `darky-vibrate`,
`darky-reload-settings`, `darky-rc-intent-enable`, `darky-rc-intent-disable`,
`darky-display` and `darky-xwayland`. The list is shared by Rust (`HELPER_SYMLINKS`) and
`scripts/android-rootfs.py`; the symlinks are refreshed on runtime install and
again on `GuestUpdate::UpToDate`, so existing installs get new commands without
a rootfs version bump. It encodes the invocation as POSIX-like shell words and
sends a request to the canonical host socket `<files-dir>/apps/run/am.sock`;
the guest reaches it at `/run/darky/am.sock` through a relative symlink alias.
New requests are `DKY1` + big-endian payload length + payload (maximum frame
1 MiB) and responses are `DKY1` + big-endian exit code + stdout length +
stderr length + raw stdout/stderr. The server also accepts the older
NUL-framed request format and replies with the matching NUL-framed response
when the request was legacy, so older helper binaries keep working. Requests
read/write timeout after 5 seconds; the server uses a bounded queue (32) and
eight worker threads, dropping a connection when full, with the socket
directory `0700` and socket `0600`. Shared argument/parser helpers live in
`crates/darky-app/src/helper_proto.rs`.

The helper commands are `open-url`, `clipboard-get`, `clipboard-set`,
`setup-storage`, `wake-lock`, `wake-unlock`, `rc`, `share`, `pick-file`,
`storage-get`, `toast`, `notification`, `notification-cancel`,
`battery-status`, `network-info`, `media-scan`, `dialog`, `vibrate`,
`install-pack`, `display`, `xwayland`, `reload-settings`,
`rc-intent-enable`, `rc-intent-disable`, `version` and `help`. `display
start|stop|status` and `xwayland start|stop` drive the embedded compositor
runtime and require the app foreground; `xwayland start` reports a clear
`darky install-pack gui` error when `/usr/bin/Xwayland` is missing. `open-url` accepts only `http://`, `https://`, `mailto:`, `tel:`,
`sms:`, `geo:` or `content://dev.darky.darky*` URLs without control
characters; `file://` is rejected on Android. `share` accepts a guest file or
`--text <text>`/`-t <text>`, copies a file to `cacheDir/shared/` under a safe
name and shares it through content URI authority `dev.darky.darky.fileprovider`
(`DarkyClipboardProvider`). `pick-file`/`storage-get` drives Android's document
picker and returns `/tmp/picked/<file>`. `notification` accepts
`--id ID`/`--urgency low|default|high` and `notification-cancel <id>` cancels
by ID. `battery-status` prints JSON with `percentage`, `status`, `plugged`,
`health`, `temperature` and `voltage`; `network-info` prints JSON with
`connected`, `validated`, `metered`, `transport` and `vpn`. `reload-settings`
asks the Rust event loop to reload config from disk and exits `1` when the
event loop/notification proxy is not connected. `rc` forwards a parsed RC
command and returns the JSON reply; `wake-lock`/`wake-unlock` toggle the
foreground wake lock; `setup-storage` refreshes the storage links and requests
approval.

The exported `dev.darky.darky.action.RUN_COMMAND` Intent bridge is opt-in.
`DarkyCommandReceiver` handles the broadcast and the Activity also accepts
the action. Java stores `rc_intent_enabled` and `rc_intent_token` in private
`SharedPreferences`, and ignores intents while disabled, when the expected
token is empty, or when the supplied token does not match (checked with
`MessageDigest.isEqual`). It accepts the command from
`dev.darky.darky.extra.COMMAND` or `"command"` and the token from
`dev.darky.darky.extra.TOKEN` or `"token"`, removes both extras, and forwards
the command to Rust; Rust parses either JSON or shell words and submits it
asynchronously to the RC dispatcher. `rc-intent-enable` takes no argument:
it generates a random 128-bit hex token internally (using `/dev/urandom` with
a fallback PRNG), persists the enabled state and token, and prints the token.
The remote-control bridge is managed from Settings → Terminal → **Remote
control** (enable, copy token, regenerate token, disable) and from the guest
helper commands `darky-rc-intent-enable` (enables and prints the generated
token) and `darky-rc-intent-disable` (clears the stored token). Notification
clicks, file-picker results and RC intents are marshalled through the same
event-loop wakeup path.

**Android 17 cold-start BAL limit:** on Android 17 (API 37), sending
`RUN_COMMAND` to a cold/stopped Darky process can be rejected by the platform's
background activity-launch policy (`BAL_BLOCK`, broadcast result code `102`)
because delivering the command requires bringing up the Activity/foreground
service from the background. The command is accepted once the process is warm
(for example after opening Darky or while its foreground session service is
alive); clients should launch/keep Darky running before relying on cold
`RUN_COMMAND` delivery.

Additional Android entry points:

- **Inbound share (`ACTION_SEND`).** `DarkyActivity` accepts `text/*` and
  streams from other apps, saves text/files into guest `/root/Downloads`
  (`filesDir()/home/Downloads`, unique names via `uniqueTarget`), removes the
  consumed extras so a relaunch does not re-import, and calls
  `nativeOnSharedFile(guestPath)`; Rust queues the path and shows a localized
  saved toast on the UI thread.
- **SAF DocumentsProvider.** `DarkyDocumentsProvider` exposes guest `/root`
  through `dev.darky.darky.documents` with `queryRoots`,
  `queryDocument`, `queryChildDocuments`, `querySearchDocuments`,
  `createDocument`, `deleteDocument`, `renameDocument`, `removeDocument`,
  `openDocument`, `isChildDocument` and canonical-path checks that reject
  paths outside the provider root. `DarkyClipboardProvider.mimeForName` is
  reused for MIME guesses.
- **Boot and widget.** `DarkyBootReceiver` receives `BOOT_COMPLETED` and
  starts Darky only when the persisted boot preference (`PREF_BOOT_ENABLED`)
  is enabled (catching background-start restrictions). `DarkyWidgetProvider`
  updates the `widget_darky` layout via dynamically resolved resource IDs and
  opens Darky on tap.
- **Diagnostics.** Media/historical exit inspection uses
  `ActivityManager.getHistoricalProcessExitReasons` (`ApplicationExitInfo`)
  and `PowerManager.isIgnoringBatteryOptimizations` on API 30+; older APIs
  report that the data is unavailable. `diagnosticsReport()` summarizes SDK,
  battery optimization/power-save state, phantom process monitor (API 31+)
  and up to eight recent exit reasons. Java also exposes `isBootEnabled`/
  `setBootEnabled` through JNI for the persisted boot preference.

## Shared-storage policy

`has_all_files_access()` uses `Environment.isExternalStorageManager()` on API
30+ and the legacy READ/WRITE runtime permission below that. Its result is
stored in the thread-safe `ANDROID_STORAGE_ACCESS` atomic flag; new tabs start in `/sdcard` only
when access is granted and the guest `/sdcard` bind exists, otherwise they stay
in `/root`. On API <= 29 the app requests legacy READ/WRITE permissions once
per process; on API 30+ it does not prompt automatically and the guest stays at
`/root` until the user grants All files access via Settings or `darky
setup-storage`. `request_storage_access_settings()` opens
`MANAGE_APP_ALL_FILES_ACCESS_PERMISSION` for `package:dev.darky.darky` on API
30+ and requests legacy permissions otherwise.

Guest setup maintains standard links under the guest home's `storage`
directory: `shared`, `documents`, `downloads`, `dcim`, `pictures`, `music`,
`movies`, `podcasts`, `audiobooks`, `external-0` and `media-0`, pointing at the
Android external-storage root, the standard public directories, the app's
external files directory and its external media directory. Existing user
files and non-symlink paths are preserved; a user-provided symlink for
`~/storage` is followed if it points to a directory, and only Darky's standard
symlinks are refreshed. The Settings Terminal tab exposes **Grant storage
access** alongside the two-step rootfs reset action and backup/restore.

## Lifecycle, appearance and event-driven updates

Android uses platform callbacks instead of periodic polling:

- A `ConnectivityManager.NetworkCallback` calls
  `nativeOnNetworkChanged`; Rust refreshes guest DNS when the rootfs is ready
  and wakes the event loop.
- `DarkyActivity.onConfigurationChanged` extracts the night bits and calls
  `nativeOnUiModeChanged`; Rust sends `Some(light)`/`Some(dark)`/`None`
  through the `SystemAppearance` channel. `onResume`, surface resize/scale
  changes and focus refresh the system preference as needed.
- `onResume` and `onRequestPermissionsResult` call
  `nativeOnStorageStateChanged`, which recomputes the
  `ANDROID_STORAGE_ACCESS` atomic flag, refreshes links as appropriate and
  wakes the loop.
- On Android `next_config_poll`/`next_cwd_poll` timers are compiled out;
  PTY output drain and `about_to_wait` call `poll_cwds()`, config saves are
  debounced by the existing `save_deadline`, and background tasks such as
  Starship installation or font loading call `wake_event_loop()` on completion.
  Desktop builds keep their existing portal/appearance watcher and polling
  timers.

The `SystemAppearance` implementation itself is event-driven on Android: its
watcher thread is compiled only for desktop and Android receives values from
the Java callback channel. Icons, window icon rendering and `resvg` are
desktop-only; Android uses bundled launcher/notification assets.

Graceful shutdown is coordinated between Java and Rust. System Back with
nothing else to dismiss moves the task to the background rather than finishing
the Activity, preserving the single event loop and live shells for relaunch.
When the Activity is finishing/destroyed, Java's `exitSession()` calls
`nativeOnExitRequested`, stops the session service and finishes/removes the
task, with a 1200 ms `Process.killProcess` fallback in case the loop is stuck.
Rust handles the request by flushing config, saving the session, stopping
XWayland and the embedded display compositor, closing all PTYs (`close_all()`
sends SIGHUP and waits up to 500 ms before SIGKILL to the process group/child),
stopping the service and exiting the process cleanly. If
`libdarky_app.so` is not loaded, Java kills immediately. `android_main` waits up
to two seconds for a previous event loop to retire during Activity recreation,
avoiding process exit on EventLoop build failure, and clears the global
`AndroidApp` + stops the service when the loop ends.

## Settings, shells and Starship

The settings card is an edge panel over the terminal with two compact tabs
that apply live and persist atomically. **Appearance** offers Light, Dark and
Follow system modes, twelve colour tables from six families (`blue`, `orange`,
`purple`, `green`, `teal`, `rose`) and Reset to defaults. **Terminal** contains
typography sliders (font size, line height, padding); cursor style
(Block/Bar/Underline) and blink; close tab when shell exits; confirm unsafe
paste; OSC 52 clipboard write opt-in and read policy (Off/Ask/On); restore
previous session; Starship palette selection; local-display auto-start toggle
with running/stopped status and manual Start/Stop; and on Android a
Bash/Zsh/Fish shell selector plus its Android sections: rootfs disk usage,
backup/restore and
two-step reset; grant storage access; background survival guide; start on boot;
background diagnostics; unrestricted-battery shortcut; and Remote control
(enable, copy/regenerate token, disable). Other terminal options remain in
`config.json` and the guest helper commands. On Android the font-family
selector is hidden (bundled faces are used) and the command palette contains
50 actions on desktop including **New local display**; Android filters out only
the desktop `font_next` (next font family) action. Typography sliders reserve 36dp touch bands on mobile,
destructive rootfs-reset and remote-disable actions use a distinct red
error-button style at rest, and a **Live Terminal Preview** card in Terminal
settings renders a compact sample that follows the active theme and
typography while values are edited. Open settings dropdowns paint in the
overlay layer so they cover body controls and receive hits first, and
confirm/cancel dialog buttons carry distinct rest styles.

Supported shell IDs are `bash`, `zsh` and `fish`; shell lookup checks `/usr/bin`
and `/bin` inside the guest and stores the chosen path in
`~/.config/darky/shell` (the guest integration symlink/config). Shell package
installs run inside the guest with `apt-get update` once per app process and
`DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends`
(no host `pkexec`/`sudo`). Starship init lines support bash (`.bashrc`), zsh
(`.zshrc`) and fish (`~/.config/fish/config.fish`), with shell-appropriate
PATH setup and idempotent insertion. Zsh
integration uses `autoload -Uz add-zsh-hook` for `precmd`/`preexec` OSC 7/133
markers and the generated `/etc/zsh/zshrc` loop is `(N)` nullglob-safe, so
apt/dpkg-installed hooks and user zshrc content are preserved.

Starship installs from the pinned official 1.28.0 release for `aarch64` or
`x86_64` (musl tarballs) with a compiled-in SHA-256 check. On Android the
download, checksum via the guest's `sha256sum`, and extraction use the guest's
`curl`, `tar` and filesystem; the binary is atomically installed to
`/root/.local/bin/starship` and verified with `--version` inside the guest.
`~/.config/starship.toml` palette edits write atomically with a backup and
preserve user customisations when the Darky palette tables are present.
Fastfetch config is generated for the phone terminal size; the bundled
templates live in `legacy/fastfetch.jsonc` and `legacy/starship.toml`.

## Packaging, build and licensing

`scripts/build-android.sh` rejects 32-bit ABIs (only `arm64-v8a` and `x86_64`
have the Debian runtime), builds each target with Cargo, checks every ELF's
`PT_LOAD` alignment is at least `0x4000` (16 KB, including
`libdarky_app.so`, `libdarky_proot.so`, `libdarky_proot_loader.so` and
`libtalloc.so`), stages guest assets with `scripts/android-rootfs.py`
(`--offline` uses only verified cached artifacts), compiles the seventeen Java
classes with `javac -source 8 -target 8` and `d8`, links resources with
`aapt2` for `minSdk 26`/`targetSdk 36`, and writes the APK with native
libraries and guest assets stored uncompressed before `zipalign -P 16 4` and
`apksigner`. Release builds require an explicit keystore unless
`--allow-debug-sign` is passed; tagged releases fail if the keystore secret is
absent. `scripts/build-android-release.sh` wraps a stripped optimized release
build; `scripts/build-android-runtime.sh` and `scripts/build-android-helper.sh`
rebuild the pinned runtime/helper; CI runs workspace tests, clippy, script,
helper and Java compilation checks plus Android target checks. A separate CI
job builds the x86_64 debug APK and runs an Android 35 x86_64 emulator smoke
test that waits for GPU initialization (Vulkan or GLES fallback) and guest
setup readiness, checks the process stays alive and rejects fatal logcat
crashes. Distribution channels (GitHub Releases as primary, F-Droid metadata template under
`packaging/fdroid/`, and the deferred Google Play requirements) are documented
in `packaging/RELEASE.md`.

The offline CLI in `crates/darky-app/src/cli/` (`darky ssh ...` /
`darky sftp ...` / `darky rdp ...`) reuses `darky-core/src/snippets/` for
`list`/`add`/`remove`/`import`/`command`/`connect`, supports the `--sftp`
flag and `SshHost.sftp` field, and falls through to desktop startup when no
subcommand is recognized. `darky rdp list|add|remove|connect` manages
`RdpHost` bookmarks in the same `snippets.json` (hostname, port, username,
domain, desktop size, clipboard policy and SSH tunnel fields), validates all
tokens before saving or connecting, and `connect` launches the desktop app
with the bookmark's credential prompt. SSH `-L` RDP tunnels use
`SshHost::rdp_tunnel_argv` with loopback-only `-L 127.0.0.1:<local>:...`,
`--` option termination and an ephemeral local port when none is configured.
`SshHost` also has backward-compatible
`#[serde(default)]` fields `use_mosh`, `local_forwards`, `dynamic_port` and
`remote_command`; command generation validates every user-supplied token
(rejecting NUL/control characters, whitespace injection and leading `-` in
targets/forward specs), keeps `--` option termination, emits `-L` local
forwards, `-D` dynamic SOCKS ports, `-t` plus remote command for `ssh`, and
`mosh` with `--ssh="ssh ..."` (never for `sftp`). Bookmark creation validates
the same fields before saving. The `ssh_config` parser strips inline `#` comments
outside single/double quotes, honors quoted paths/values, and follows local
`Include` directives relative to the including file (with `~` expansion and
`*`/`?` globs) up to four levels deep, using canonical-path cycle detection.

The bundled Debian root filesystem, proot (GPL-2.0-or-later with the Android
seccomp patch) and talloc (LGPL-3.0-or-later) are separate third-party works,
not linked into Darky's GPL-3.0-or-later Rust source. `packaging/android-runtime/NOTICE.txt`
records upstream URLs, SHA-256 digests, source offers and the runtime archive
manifest (`bin/darky-helper` plus notices/artifacts); the same notices are
shipped inside the guest runtime at `share/doc/darky-android/`. No
shared-memory shim is vendored: proot, its loader and libtalloc are the only
native runtime binaries, staged into `lib/<abi>/` and listed in the notices.
