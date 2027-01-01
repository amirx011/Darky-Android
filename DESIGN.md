# Darky Android — design notes

## Architecture
Darky reuses the desktop Rust terminal engine, renderer and app state machine with a thin Java bootstrap layer (no Gradle/Kotlin):
- `crates/darky-app` builds an `rlib` + `cdylib` (`libdarky_app.so`) loaded by `android.app.NativeActivity` via `android-activity`. Workspace crates: `darky-core`
  (PTY/session/config), `darky-term` (terminal engine), `darky-render` (GPU renderer), `darky-display` (in-process Wayland compositor) and `darky-rdp` (IronRDP).
- `packaging/android/src/dev/darky/darky/` holds seventeen Java classes compiled with `javac -source 8 -target 8` and dexed with `d8`: `DarkyActivity` (thin
  `NativeActivity` host/JNI boundary delegating to package-private helpers), `DarkyAudioBridge` (guest ALSA FIFO → 48 kHz stereo `AudioTrack`), `DarkyClipboardBridge`, `DarkyShareBridge`, `DarkySystemBridge`, `DarkyUiBridge`,
  `DarkySessionBridge`, `DarkyImeBridge` (nested `DarkyImeView`), `DarkyInputConnectionBase`, `DarkyService`, `DarkyNotifications`, `DarkyClipboardProvider` (read-only
  content provider `dev.darky.darky.fileprovider`), `DarkyDocumentsProvider` (SAF `dev.darky.darky.documents` exposing guest `/root` with traversal guards),
  `DarkyCommandReceiver`, `DarkyBootReceiver` and `DarkyWidgetProvider`. Manifest: target API 36/min API 26, `extractNativeLibs="true"`, legacy external storage,
  `enableOnBackInvokedCallback="false"`.
- `src/android/` splits into `bootstrap`, `helper_server`, `jni_bridge`, `lifecycle`, `storage` and `mod`; shared app/UI logic lives in `src/app/` and `src/ui/`.
  Desktop-only appearance/window-icon/`resvg` code is non-Android; rootfs helpers live in `rootfs_util.rs`, bookmark CLI in `cli/`. `android_main` prepares app-private
  guest dirs/launch wrapper, builds one winit `EventLoop`, starts the foreground session service and helper socket server, and launches background guest setup; the loop
  stays alive across backgrounding so tabs/shells survive relaunch.

## Rendering and fonts
- winit `android-native-activity` drives the loop. Android `can_create_surfaces` tries `Vulkan` then `GL`, creating fresh instance/surface/adapter/device per attempt,
  dropping failures inside `catch_unwind` and widening device limits (`downlevel_webgl2_defaults`, `using_resolution`/`using_alignment`/`or_worse_values_from`).
  `vendor/glyphon` patches out `@invariant` from WGSL position output for GLES/naga compatibility.
- Shaped text uses a bounded FNV-1a cache; background images upload once per `generation`; dual-Kawase blur rebuilds only when needed (<=6 pairs). Opaque sRGB frames draw
  directly to the swapchain; transparent/non-sRGB frames render offscreen then composite. Terminal rows use content `generation` + per-row dirty tracking and cache shaped
  rows by generation/style/font tags; BiDi row layouts use a bounded 256-entry LRU keyed by `(line_generation, cols)`, while synthetic IME preedit rows are recomputed.
- Android embeds JetBrains Mono 500/700/italic/bold-italic and Vazirmatn (OFL), requests weight 500/700 and omits unused 400. A bounded background loader
  (`/system/fonts`, `/system_ext/fonts`, `/product/fonts`, `/vendor/fonts`, `/odm/fonts`; 48 MiB/file, 64 MiB total, 16 files, 2/priority) rebuilds `FontSystem` with
  fallback ordering. Android always uses bundled faces and hides the font-family selector.

## System bars, layout, dock and input
The surface is full-screen; toolbar, terminal, settings panel, keybar and bottom dock use `ui::Insets` from `content_rect()`/`content_insets()` (cutouts,
status/navigation bars, IME). `DarkyImeView`/`DarkyInputConnection` forward commits/preedit/deletions/keys/actions over JNI into a bounded Rust queue drained from
`proxy_wake_up`; pending composing text commits before `finishComposingText`, actions or raw keys. Insets combine API 30+ `Type` reports with a legacy bottom-inset
fallback without double-subtracting IME shrink; `sync_keyboard_state` prefers reported IME visibility and reconciles `ui.mobile_keyboard` because system Back can hide the
keyboard without a key event.

- **Android bottom dock.** `ui/toolbar/dock.rs` draws a Material 3-style 56dp (`DOCK_BASE_H * scale`) dock with four equal 44dp+ slots: **Terminal · Display · Hosts ·
  Settings**, localized EN/FA, RTL-aware order, primitive icons, hover state and an accent pill on the active destination. `Layout.dock` is populated by
  `compute_layout`/`mobile_chrome_heights` on Android; desktop has no dock. The dock reserves no height, draws nothing and registers no hits while `ui.mobile_keyboard` is
  true; the keybar then sits directly above the IME. With the keyboard hidden the keybar stacks above the dock and hides while Settings is open so the dock remains visible.
  `bottom_chrome_limit()` keeps palette/list/tab-list backdrops, Settings backdrops and toasts above the keybar/dock.
- **Dock routing.** `HitAction::Dock(DockDestination)` → `App::handle_dock`: close transient overlays/palette/list/tabs/ hints/search, switch/create Terminal/Display
  tabs, open the unified SSH/RDP host list (**Hosts**), or toggle Settings. Tapping active **Hosts** preserves the open host list/query/selection; active **Settings** stays
  open. Pointer/touch routing lets dock taps through above non-modal overlays/settings after modal guards (help/guest-setup/storage/other modals still block the dock).
  `FrameOverlays.dock_active`: Settings when settings open, Hosts for SSH/RDP host lists, Display for a focused display tab, else Terminal.
- **Command palette split.** The main palette shows only the 10 most-used commands in `App::PALETTE_COMMON_IDS` (`new_tab`, `new_display`, `search`, `settings`, `paste`,
  `copy`, `select_all`, `clear`, `hints`, `snippets`) filtered by query. The remaining catalog (`PALETTE_COMMANDS`, 51 entries) renders in **Settings → Commands**
  (`ui/settings/commands.rs`, 44dp rows, `HitAction::SettingsCommand`); selecting a row closes Settings and executes the command. Android still filters desktop-only
  `font_next`.
- **Settings.** Full-page opaque panel from below the top toolbar to above the dock/IME on Android; 340dp side panel with translucent background on desktop. Tabs:
  Appearance (mode/12 palettes/Starship theme), Terminal (typography/cursor/paste/ OSC 52/shell/local display/rootfs/storage/background/boot/diagnostics/battery/remote
  control, collapsible sections, live preview), Commands. Changes apply live and persist atomically; open dropdowns paint in the overlay layer and receive hits first.
- **Toolbar, keybar and gestures.** Android has no desktop title bar; its top toolbar has tab chips, new tab, search and palette with 44dp hit slots (no Settings button
  because the dock owns Settings); desktop keeps the toolbar Settings toggle. Overflowing tabs collapse into a scrollable tab list (`⋯` + hidden count). Keybar loads
  `keybar.properties` (`extra-keys`-style; 1–4 rows/page, `extra-keys-2`…, swipe paging + dots). Defaults are two aligned even-column 9-key rows: `Esc Ctrl Alt Shift Tab
  Copy Paste Kbd More` and `Home End PgUp PgDn Del Left Up Down Right`; modifiers latch for the next key/IME commit; repeatables repeat every 65 ms; Volume Down/Up toggle
  Ctrl/Alt. Gestures: tap keyboard/selection, vertical drag scroll/settings, horizontal drag select, pinch font zoom 10–22, long press word, double/triple tap word/line.
  Selection handles expose Copy/Paste/Select all/Block plus Open URL/Select Output/Share; mouse-reporting apps still select on long press. Search bar has result navigation
  and 36dp+ targets. Back dismisses overlays/settings then selection then keyboard, else backgrounds the task.

## Embedded Wayland/XWayland display and RDP
- `crates/darky-display` is a pure-Rust Wayland server (unsafe confined to audited `shm.rs`/wake-pipe helpers; other crates forbid unsafe): wire codec, `wl_shm` pools
  with `SCM_RIGHTS` descriptor passing (memfd, file-backed fallback, 512 MiB cap, full stride/size validation), compact US XKB keymap, `xdg_wm_base`/`xdg_toplevel`,
  `wl_subcompositor`, viewporter scaling/cropping, single-pixel buffers, server-side decorations, presentation feedback, xdg activation, fractional scale, cursor
  shapes, idle inhibit, seat pointer/keyboard/touch, `text-input` and clipboard policy. Socket lives in a `0700` dir with mode `0600`; `mark_presented()` clears damage and
  flushes frame callbacks. `darky-render` owns `DisplaySurface` (`DISPLAY_IMAGE_ID`), damaged-region uploads, `DisplayViewport` (1x–8x) and aspect-fit `DisplayGeometry`.
- `TabKind` is `Terminal`, `LocalDisplay` or `RdpSession`; display tabs own no PTY and keep per-tab viewport/touch-mode/collapsed/ pointer state. Running panes draw the
  reserved image; stopped panes show a localized tap-to-start placeholder. The collapsible floating bar sits inside the pane above the keybar: **Hide/Show**,
  **Touch/Trackpad**, **Keyboard**, **Keybar**, **Right click**, **Reset zoom**, **Close**. **Keybar** hides the keybar only while a display pane is focused. Direct Touch
  sends compositor touch (pinch zooms/pans); Trackpad uses relative motion (tap left, two-finger tap right, two-finger drag scroll); keyboard/IME text-input applies only
  with a focused display pane and no overlay open.
- `src/display.rs` owns the global compositor and lazy rootful XWayland (`:0 -noreset -auth ...`; rootless Xwayland 24.1.6 created no `xdg_toplevel`). Runtime: Android
  `<files>/apps/run` (guest `/run/darky`) or host `$XDG_RUNTIME_DIR/darky` with `/tmp/darky-runtime` fallback; aliases keep guest paths canonical. Android runs XWayland in
  a dedicated guest process group with null stdio, `PROOT_NO_SECCOMP=1`, `0600` Xauthority cookie, `SIGTERM`→500 ms →`SIGKILL` stop, and stale guest
  `/tmp/.X0-lock`/`/tmp/.X11-unix/X0` cleanup. `darky display start|stop|status` and `xwayland start|stop` (plus aliases) are foreground-gated; closing the last
  display/final tab or exiting stops both. `local_display_auto_start` starts only Wayland at launch.
- **RDP (IronRDP).** `RdpTabState` owns the session and optional `ssh -N -L` tunnel child. Input routes only after overlay/modal gating; TOFU/credential prompts are
  modal; passwords live only in zeroizing buffers and are never persisted. Keybar swaps to the RDP preset (`Esc Ctrl Alt Super Tab Alt+Tab Ctrl+Alt+Del`). Clipboard
  redirection is opt-in (default off), host bookmark opt-in and foreground-only. RDP hosts live in `snippets.json` (`rdp_hosts`) and appear with SSH hosts in the **Hosts**
  dock list; SSH-tunneled RDP uses an ephemeral loopback port unless configured.

## Clipboard, guest and helper protocol
- Clipboard work goes through JNI (`DarkyActivity`) with `runOnMainThreadSync` (2 s timeout fallback). Text writes use `ClipData.newPlainText`; reads walk items with
  `getText()`/`coerceToText` and catch focus denials; PNG writes (OSC 5522) share via `DarkyClipboardProvider`. Toasts report success/empty/failure; paste keeps bracketed
  and unsafe-paste guards.
- The APK bundles Debian 13 trixie + pinned proot 5.4.0 (Android seccomp patch, `--image-base` for NDK) and talloc 2.4.3 built with 16 KB alignment (`libdarky_proot.so`,
  `libdarky_proot_loader.so`, `libtalloc.so`). `assets/android/<abi>/rootfs.zip` and `runtime.zip` are staged with pinned digests (`ROOTFS_FORMAT_REVISION=5`,
  `RUNTIME_REVISION=14`, `HELPER_REVISION=3`); extraction uses staging dirs, rejects traversal/unsafe symlinks/special files and swaps atomically. Updates replace only
  runtime/helper/config when a valid rootfs+marker exists; `rootfs.zip` extracts only on fresh install or explicit two-step reset. Backup/restore validate, preserve
  modes/symlinks and run in background; usage walks regular files without following symlinks.
- Runtime overrides configure HTTPS apt sources, apt config, `policy-rc.d`, dpkg hook, `/etc/hostname`, `/etc/hosts`, `/etc/resolv.conf` (Android DNS, `1.1.1.1`/`8.8.8.8`
  fallback), SSH drop-in `/etc/ssh/ssh_config.d/10-darky.conf` (keepalive 30s×3, ControlMaster, ControlPath `/tmp/ssh-%C`, ControlPersist 60s), profile/fish/zsh OSC 7/133
  hooks and terminfo entries. Guest `/` is the rootfs, `$HOME=/root`, apps `/run/darky`, cache `/var/cache/darky`, `/tmp` app temp, `/dev/shm` private; system/device dirs
  are bound in. Guest env: `HOME=/root`, `LANG=C.UTF-8`, `BROWSER=/usr/local/bin/darky-open-url`, `TZ`, `TERM`, `COLORTERM=truecolor`, `TERM_PROGRAM=darky`,
  `EXTERNAL_STORAGE=/sdcard`, `DARKY_ANDROID_SOCKET=/run/darky/am.sock` and the display/XDG variables above. Launch wrapper waits for ready/fail markers, exports
  `PROOT_NO_SECCOMP=1` unconditionally, and execs proot. Guest audio uses a managed `/etc/asound.conf` FIFO read by `DarkyAudioBridge`.
- Guest helper (`/usr/local/bin/darky`, 24 symlinks shared by Rust `HELPER_SYMLINKS` and `scripts/android-rootfs.py`, refreshed on install and `UpToDate`) uses `DKY1`
  framing (max 1 MiB, legacy NUL replies, 5 s timeouts, 32-queue/8 workers, `0700` dir/`0600` socket) over `/run/darky/am.sock`. Commands: `open-url clipboard-get
  clipboard-set setup-storage wake-lock wake-unlock rc share pick-file storage-get toast notification notification-cancel battery-status network-info media-scan dialog
  vibrate install-pack display xwayland reload-settings rc-intent-enable rc-intent-disable version help`; parser helpers live in `helper_proto.rs`. URL allowlist:
  `http(s)`, `mailto:`, `tel:`, `sms:`, `geo:`, `content://dev.darky.darky*`.
- Opt-in `RUN_COMMAND` uses `SharedPreferences` `rc_intent_enabled`/`rc_intent_token` (random 128-bit hex, constant-time `MessageDigest.isEqual`) and accepts
  `command`/`token` extras before forwarding to the async RC dispatcher; `rc-intent-enable/disable` and Settings → Terminal → Remote control manage it. Android 17
  cold-start `BAL_BLOCK` can reject delivery until the process is warm. Inbound share saves text/files uniquely into guest `/root/Downloads`; SAF exposes `/root` with
  canonical guards; boot starts only when opted in; diagnostics use `ApplicationExitInfo` (API 30+) and battery-optimization state.

## Lifecycle, storage, settings and packaging
- Android callbacks replace polling: `NetworkCallback` refreshes DNS; `onConfigurationChanged` feeds `SystemAppearance`; resume/permission results refresh storage state;
  PTY drain/`about_to_wait` poll cwds, config saves debounce, background tasks wake the loop. Shutdown flushes config, saves session, stops display/XWayland, closes PTYs
  (SIGHUP then 500 ms SIGKILL), stops the service and exits; Java has a 1200 ms fallback kill and Rust waits up to 2 s for a prior loop to retire.
- Shared storage uses `MANAGE_EXTERNAL_STORAGE` (API 30+) or legacy R/W (<=29) cached in `ANDROID_STORAGE_ACCESS`; without access tabs stay in `/root`. Guest setup
  refreshes `~/storage/*` links without clobbering user files. The startup storage prompt offers grant/continue-limited and blocks input until answered; Settings → Terminal
  offers **Grant storage access**, two-step rootfs reset and backup/restore.
- Shells `bash`, `zsh`, `fish` are found in `/usr/bin` or `/bin` and stored in guest `~/.config/darky/shell`; installation uses guest `apt-get` only. Starship installs
  pinned 1.28.0 (musl, SHA-256, guest curl/tar, `/root/.local/bin/starship`, `--version` check); palette edits write atomically with backup/customisation preservation.
  Fastfetch config is seeded only when missing (mode `0600`) from active theme colors.
- `scripts/build-android.sh` rejects 32-bit ABIs, checks 16 KB `PT_LOAD` alignment, stages assets, compiles 17 Java classes, links with `aapt2` (minSdk 26/targetSdk 36),
  stores native/guest files uncompressed, zipaligns `-P 16 4` and signs with `apksigner` (explicit keystore required unless `--allow-debug-sign`). CI runs workspace tests,
  clippy, script/helper/Java checks and an x86_64 Android 35 emulator smoke test. Distribution/signing: [`packaging/RELEASE.md`](packaging/RELEASE.md); trust model:
  [`SECURITY.md`](SECURITY.md), `docs/skills/security/SKILL.md`.
