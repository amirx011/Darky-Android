# Darky Android — design notes

## Architecture overview

Darky for Android reuses the desktop Rust terminal engine, renderer and
application state machine with a deliberately thin Java bootstrap layer. There
is no Gradle project and no Kotlin:

- `crates/darky-app` is built as an `rlib` + `cdylib` (`libdarky_app.so`) and
  loaded by `android.app.NativeActivity` through `android-activity`.
- `packaging/android/src/dev/darky/darky/` contains eight Java classes
  compiled directly with `javac -source 8 -target 8` and dexed with `d8`:
  `DarkyActivity` (the `NativeActivity` host, JNI callbacks, clipboard
  marshalling, inbound `ACTION_SEND` handling and native bridges for toasts,
  notifications, battery/network status, media scan, dialogs, vibration,
  pointer icon, storage/system settings, diagnostics and share intents; it
  also hosts the custom `DarkyImeView`/`DarkyInputConnection`, reports IME
  insets and forwards IME commit/preedit/delete/key/action callbacks),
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
  the offline SSH/SFTP bookmark CLI lives in `cli.rs`.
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
  whose surface format matches the offscreen render format render directly to
  the swapchain; transparent or other-format frames render to the offscreen
  texture and are composited afterwards. Terminal rows additionally carry a
  monotonic content `generation` with per-row dirty tracking; shaped rows are
  looked up by that generation and style/theme/font `ShapeTag` inputs instead
  of cloning and hashing row text every frame (plain text and overlay runs
  still use the hash-validated text key).
- **Fonts.** `fontdb` does not scan Android's font directories, so Android
  builds embed JetBrains Mono (regular, medium, bold, italic, bold-italic),
  Vazirmatn from `assets/fonts/` with their OFL licences and select them by
  default (`JetBrains Mono` for mono, `Vazirmatn` for UI). The first frame
  renders immediately with those bundled faces. In parallel, a background
  loader scans `/system/fonts`, `/system_ext/fonts`, `/product/fonts`,
  `/vendor/fonts` and `/odm/fonts` for regular `.ttf/.otf/.ttc/.otc` files,
  prioritising emoji, CJK/fallback, symbol/nerd then Arabic faces, with
  per-file (48 MiB), total (64 MiB), file-count (16) and per-priority (2)
  ceilings. When the bounded set arrives the `FontSystem` is rebuilt with
  ordered fallback and shaped text is invalidated. The font-family selector is
  hidden on Android because bundled faces are always used.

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
tab chips, new tab, search, command palette and settings; when tabs do not fit
at the 56dp floor they collapse behind a `⋯` button that opens a scrollable
tab list instead of clipping them. The bottom keybar is loaded from
`keybar.properties` (`extra-keys` syntax similar to `termux.properties`, or
`DARKY_KEYBAR_CONFIG`) and supports 1–4 rows per page, custom `Char` keys,
whitespace tokens and mapping of named keys. Wide rows scroll horizontally;
when multiple pages are configured (`extra-keys-2`, `extra-keys-3`, …), a
horizontal swipe on the bar changes pages instead of drawing a numbered page
switch. Without a config it has one page: `Esc`, `Ctrl`, `Alt`, `Shift`,
`Tab`, arrows, `Kbd`, and a second row with `Home`, `End`, `PgUp`, `PgDn`,
`Del`, localized `Copy`/`Paste` and `More` (palette). `Ctrl`/`Alt`/`Shift`
latch for the next key or IME commit. Repeatable keys (arrows, Home/End,
PgUp/PgDn, Del) auto-repeat every 65 ms while held. On Android, Volume Down
toggles Ctrl and Volume Up toggles Alt. Touch gestures distinguish tap
(open keyboard / clear selection), vertical drag (scrollback or settings
panel), horizontal drag (selection), two-finger pinch (live font-size zoom in
the 10–22 range), long press (word selection), double tap (word) and triple
tap (line). Long-press and flexible selections expose draggable start/end
handles and a floating **Copy** / **Paste** / **Select all** / **Block**
toolbar; when applicable it adds **Open URL**, **Select Output** and, on
Android, **Share**. Touch selection still works while a program requests mouse
reporting (long press selects, dragging forwards mouse events). Selection
uses the active theme's selection colours. The floating Paste action routes
through `HitAction::PasteClipboard` -> `paste_into_terminal()`, keeping the
same bracketed-paste and unsafe-paste confirmation guards as desktop.
Hardware keyboards can use configurable `Ctrl+Shift+C`/`Ctrl+Shift+V` or the
classic `Ctrl+Insert`/`Shift+Insert` aliases. The search bar has `↑`/`↓`
result navigation, `×` to close, and `Aa`/`.*`/`W` toggles plus a result
counter; the command palette has a `×` close button. Back dismisses open
overlays, tab list, dialogs, search/palette and settings, then clears the
active selection, then hides the IME, and otherwise saves state and moves the
task to the background so the live session survives.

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
  `HELPER_REVISION=2` in the staging/build scripts. The base package set stays
  small (cached base trees are re-synced when `BASE_PACKAGES` changes and
  `EXCLUDED_BASE_PACKAGES` such as bat, zsh and fastfetch are removed);
  Starship stays in the default base set so the prompt works out of the box.
  An optional development pack (`packaging/packs/dev.txt`) is installed inside
  the guest with `darky install-pack dev` (apt update/install plus fastfetch
  configuration), and additional packs are files parsed by
  `helper_proto::pack_packages`.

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
non-interactive `policy-rc.d`, a dpkg hook, `/etc/hostname`, `/etc/hosts` and
`/etc/resolv.conf` (refreshed from Android's `ConnectivityManager` DNS servers
when valid, with `1.1.1.1`/`8.8.8.8` fallback). Shell integration hooks are
rewritten on every runtime update rather than deleted: `profile.d`/fish hooks
and `/etc/zsh/zshrc.d/00-darky-osc7.zsh`, with `/etc/zsh/zshrc` patched to
source the drop-in using `(N)` nullglob-safe iteration while preserving
dpkg-installed hooks. The bundled `darky` terminfo entries (`darky`,
`darky-256color`, `darky-truecolor`) are installed to
`/usr/share/terminfo/d/` on both fresh setup and updates (and checked in the
`UpToDate` path). The helper binary is installed to `/usr/local/bin/darky`
and linked to the 21 command names below. `ensure_helper_symlinks` also runs
when the runtime is already up to date, so new command aliases appear without
re-extracting the runtime.

The launch wrapper (`/system/bin/sh`) waits for the ready marker, reports the
fail marker on error, and probes proot seccomp handling once per runtime:
`PROOT_NO_SECCOMP=1` is set only when the probe fails. `darky-core` builds the
proot invocation (`--kill-on-exit`, `--link2symlink`, `--root-id`,
`--rootfs=<host rootfs>`, `--cwd=<guest cwd>`) and bind mounts. Host/guest
paths follow Debian FHS conventions: guest `/` is the extracted rootfs,
`$HOME` is `/root` (host app-private home), apps live at `/run/darky` (host
`apps`), cache at `/var/cache/darky`, `/tmp` is the app temp directory,
`/dev/shm` is a private temp subdirectory, and Android system directories plus
`/data/data/dev.darky.darky` and `/data/user/0/dev.darky.darky` are bound in.
The host environment sets `LD_LIBRARY_PATH`, `PROOT_LOADER` and
`PROOT_TMP_DIR`; guest environment sets `HOME=/root`, `USER=root`,
`LANG` (from the Android locale) and `TZ`, `TERM`, `COLORTERM=truecolor`,
`TERM_PROGRAM=darky`,
`EXTERNAL_STORAGE=/sdcard`, `DARKY_ANDROID_SOCKET=/run/darky/am.sock` and the
guest PATH with `/usr/local/{sbin,bin}` first. Because proot keeps the traced
kernel cwd at the launch directory, shell hooks report the working directory
via OSC 7 and command markers via OSC 133; Android reads those from terminal
state and never needs a periodic `/proc/<pid>/cwd` poll.

## Guest helper protocol and remote control

The static C helper installed as `/usr/local/bin/darky` has 21 symlinks:
`darky-open-url`, `darky-clipboard-get`, `darky-clipboard-set`,
`darky-setup-storage`, `darky-wake-lock`, `darky-wake-unlock`, `darky-rc`,
`darky-share`, `darky-pick-file`, `darky-storage-get`, `darky-toast`,
`darky-notification`, `darky-notification-cancel`, `darky-battery-status`,
`darky-network-info`, `darky-media-scan`, `darky-dialog`, `darky-vibrate`,
`darky-reload-settings`, `darky-rc-intent-enable` and
`darky-rc-intent-disable`. The list is shared by Rust (`HELPER_SYMLINKS`) and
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
`reload-settings`, `rc-intent-enable`, `rc-intent-disable`, `version` and
`help`. `open-url` accepts only `http://`, `https://`, `mailto:`, `tel:`,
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
Rust handles the request by flushing config, saving the session, closing all
PTYs (`close_all()` sends SIGHUP and waits up to 500 ms before SIGKILL to the
process group/child), stopping the service and exiting the process cleanly. If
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
previous session; Starship palette selection; and on Android a Bash/Zsh/Fish
shell selector plus its Android sections: rootfs disk usage, backup/restore and
two-step reset; grant storage access; background survival guide; start on boot;
background diagnostics; unrestricted-battery shortcut; and Remote control
(enable, copy/regenerate token, disable). Other terminal options remain in
`config.json` and the guest helper commands. On Android the font-family
selector is hidden (bundled faces are used) and the command palette contains
49 actions on desktop; Android filters out only the desktop `font_next` (next
font family) action.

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
(`--offline` uses only verified cached artifacts), compiles the eight Java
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

The offline CLI in `crates/darky-app/src/cli.rs` (`darky ssh ...` /
`darky sftp ...`) reuses `darky-core/src/snippets.rs` for
`list`/`add`/`remove`/`import`/`command`/`connect`, supports the `--sftp`
flag and `SshHost.sftp` field, and falls through to desktop startup when no
subcommand is recognized.

The bundled Debian root filesystem, proot (GPL-2.0-or-later with the Android
seccomp patch) and talloc (LGPL-3.0-or-later) are separate third-party works,
not linked into Darky's GPL-3.0-or-later Rust source. `packaging/android-runtime/NOTICE.txt`
records upstream URLs, SHA-256 digests, source offers and the runtime archive
manifest (`bin/darky-helper` plus notices/artifacts); the same notices are
shipped inside the guest runtime at `share/doc/darky-android/`. No
shared-memory shim is vendored: proot, its loader and libtalloc are the only
native runtime binaries, staged into `lib/<abi>/` and listed in the notices.
