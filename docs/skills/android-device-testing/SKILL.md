---
name: android-device-testing
description: Build, install, and verify Darky Android on a device or Waydroid, including IME composing edge cases, keybar interactions, fastfetch guest config, and known Android-specific pitfalls.
---

# Android device testing and IME verification

Use this workflow when changing Android UI/input, IME bridges, guest
provisioning, or release packaging for Darky.

## Build and test commands

```bash
PATH="$HOME/.cargo/bin:$PATH" cargo test --workspace --locked
PATH="$HOME/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --locked -- -D warnings
bash tests/java/run-java-tests.sh
git diff --check

PATH="$HOME/.cargo/bin:$PATH" scripts/build-android-release.sh \
  --target aarch64-linux-android \
  --out packaging/out/darky-android-release.apk
adb install -r packaging/out/darky-android-release.apk
```

Notes:

- `PATH="$HOME/.cargo/bin:$PATH"` is required when the system cargo lacks
  Android target std libraries.
- Do not run `cargo fmt --all`: the repository has pre-existing formatting drift
  and CI does not run `fmt --check`.
- Run the full Rust/Java test suite before rebuilding the release APK after any
  code change.
- Use a physical device or Waydroid for manual testing. CI has a separate
  headless x86_64 emulator job for scripted smoke checks only.
- Clean up temporary screenshots, logs and APKs after verification.
- For Android dock/palette/settings changes, verify the dock checklist above
  and check both touch and hardware/keyboard input; `cargo test` covers layout,
  routing and rendering headlessly but not real device insets/IME/gestures.

## IME composing lifecycle invariants

These behaviors are intentional and covered by unit tests:

- `Esc` is the only keybar action that silently drops an active preedit.
- Every other keybar action (Ctrl/Alt/Shift, Tab, arrows, Del, Paste, symbols,
  etc.) flushes the active preedit to the active PTY before acting.
- Closing a tab resets IME input only when closing the **active** tab (or the
  last remaining tab). Closing an inactive tab preserves the active tab's
  preedit.
- `restartImeInput()` / reset flows must not be called when there is no preedit
  and no reset is needed; avoid unnecessary keyboard layout/Shift flicker.
- Enter/Done confirm actions after a recent IME commit are paced by at least
  `IME_COMMIT_CONFIRM_GAP_MS = 80ms` (`confirmActionDelayMs()`), even when
  `hadComposing` is false. This prevents control-byte commits (for example
  Ctrl-C) from racing bash readline cleanup.
- Clear composing state on **every live** `DarkyInputConnection`, not just the
  newest one. Some IMEs keep calling an older connection briefly after
  `restartInput()`. A stale connection can otherwise re-commit old composing
  text; with a latched Ctrl modifier this turns `abc` into `01 02 03`
  (including Ctrl-C), causing truncated commands to execute.
- `notifyCommit()` records the last commit timestamp; `notifyImePreedit()` and
  `notifyImeCommit()` carry preedit/commit events to Rust where
  `flush_and_reset_ime_state()` clears `pending_commit` and resets IME state.

## On-device verification checklist

After changes to IME/input behavior, verify:

1. **Confirm action with command:** run a harmless command with spaces (use
   `alias apt=echo` instead of real `apt` if testing `apt upgrade`), tap
   `Done`, then type another command; the commands must not concatenate
   (`upgradels` is a failure). Avoid real network operations during UI tests.
2. **Preedit + Tab:** type a partial preedit, tap keybar `Tab`; preedit must be
   flushed and completed rather than dropped.
3. **Preedit + Ctrl + letter + Done:** type `abc`, tap keybar `Ctrl`, tap `c`,
   tap `Done`; expected terminal output is `abc^C` with a fresh prompt. A
   stray `c`/`bc` command or duplicate `abc` indicates stale connection or
   timing regressions. Run several consecutive iterations on a fresh shell.
4. **Held arrows / Del:** put the soft keyboard in Shift/uppercase, hold keybar
   `Left` and `Del`; cursor movement/delete must repeat and the keyboard layout
   must stay uppercase without flicker or falling back to lowercase.
5. **Tab close semantics:** with at least two tabs, create an underlined
   preedit on the active tab; close an inactive tab (preedit must remain), then
   close the active tab (preedit must be discarded/reset, not committed).
6. **Fastfetch:** guest `/root/.config/fastfetch/config.jsonc` must exist
   (seeded only when missing, mode `-rw-------`), and `fastfetch` must render
   the compact config without wrapping, with the logo on the left. Logo, title
   and key colors must follow the active app theme (including light/dark
   variants) and update after changing the theme. Do not overwrite an existing
   or empty user config.

## Bottom dock, palette and Settings verification

After changes to Android UI chrome, verify:

1. **Dock layout:** the bottom dock shows **Terminal · Display · Hosts ·
   Settings** with the active accent pill; it stays visible above the keybar
   and while Settings, Hosts or a non-modal overlay is open. Keybar stacks above
   the dock on terminal tabs and focused Display panes (below the single-row
   display toolbar), and is hidden while Settings or Hosts is open. On mobile
   the terminal top toolbar (tabs, new tab, search, palette) is hidden on
   full-page Settings/Hosts and focused Display, reclaiming its height, and has
   no Settings button (Settings is reached only from the dock). Labels and tap
   order mirror in Persian/RTL.
2. **Navigation:** **Terminal** returns from Display/Settings/Hosts and clears
   overlays; **Display** switches to/creates a display tab; **Hosts** opens the
   dedicated full-page Hosts manager above the dock (tapping it again keeps the
   page/query/focus); **Settings** opens/toggles the full-page opaque panel.
   Modal dialogs (storage prompt, guest setup, help, TOFU/credentials) still
   block dock taps. Back/Escape unwinds Hosts editor → search focus → page.
3. **Settings tabs:** **Appearance / Terminal / System**, with no command
   catalog. The redesigned shell has no terminal top toolbar above it, uses a
   compact app bar, slim underline tabs and
   borderless grouped lists (captions + dividers + flat 42dp+ rows) with no page
   frame line. Appearance has a compact live preview above mode/theme/Starship
   groups; Terminal groups typography/shell/terminal behaviour with collapsible
   sections; System owns Local display, Android storage/rootfs (grant/reset/
   backup/restore), maintenance/boot/diagnostics/battery, and remote control.
4. **Palette:** one searchable palette grouped as Tabs, Panes, Terminal,
   Appearance, Display, Connections, Tools with visible group headers and
   separators; search matches label/id/group. Executing a row closes the
   palette and runs the command; the old `palette` self-command is gone. Android
   hides desktop-only `font_next`; desktop keeps it.
5. **Hosts manager:** borderless page with compact header, slim SSH/RDP tabs,
   search/add row, centered empty states (both title and wrapped description are
   centered in LTR and RTL) and a compact scrollable row list; SSH shows saved
   bookmarks and a separate read-only `~/.ssh/config` group (config hosts have
   no Edit/Delete). Long names/connection strings elide instead of colliding
   with badges. Add opens the editor modal; tapping a field requests the soft
   keyboard, but opening Hosts must **not** raise it. Delete requires two taps on
   a row; Save validates and refreshes the list. Connect on an SSH host closes
   Hosts and opens a terminal tab; RDP validates and opens the credential/connect
   flow. Dock stays visible and keybar hidden while Hosts is open.
6. **IME and chrome:** while the soft keyboard is visible the dock disappears
   completely (no reserved height, drawing or hits) and the keybar sits
   directly above the IME; hiding the keyboard restores the dock with the
   keybar above it. Palette/list/tab-list/Hosts backdrops and toasts stop above
   the keybar/dock; on a Display the single-row display toolbar sits above the
   keybar/dock/IME, and the toolbar's **Keybar** chip toggles the keybar. On a
   stopped Display pane only the Start/Reconnect pill is tappable (tapping the
   empty background does nothing). On a running local Display, the toolbar's
   **Close** stops the display and returns to the stopped Start placeholder; a
   second Close closes the tab.
7. **Keybar layout:** default rows are two aligned even-column 9-key rows
   (`Esc Ctrl Alt Shift Tab Copy Paste Kbd More` and `Home End PgUp PgDn Del
   Left Up Down Right`); tapping keys still reaches the shell/IME. Terminal and
   Display panes share the keybar (RDP keeps its preset keybar); on a focused
   Display it sits directly under the seven-control single-row display toolbar
   and above the dock.

## Phase 3 and Phase 4 verification checklists

Phase 3 (`darky-display` / Wayland + XWayland) manual checks:

- Wayland and XWayland sockets are `0600`; the runtime directory is `0700`.
- `darky display start|stop|status` and `darky xwayland start|stop` work only
  from the foreground session and reject background guest callers. The
  `darky-display`/`darky-xwayland` aliases behave identically.
- Every guest shell exports `XDG_RUNTIME_DIR=/run/darky`,
  `WAYLAND_DISPLAY=wayland-0`, `DISPLAY=:0` and
  `XAUTHORITY=/run/darky/Xauthority`, including shells opened **before**
  `darky display start` or `darky xwayland start` (which starts Wayland if
  stopped), so GUI clients work without reopening the shell.
- `darky install-pack gui` supplies XWayland/xauth/XKB/Mesa; missing
  `/usr/bin/Xwayland` reports the `darky install-pack gui` hint. XWayland runs
  rootful on `:0` with `-noreset -auth`, and stop/restart cleans stale guest
  `/tmp/.X0-lock` and `/tmp/.X11-unix/X0`.
- `darky display status` reports running/stopped, socket, output size, client
  count and XWayland state. Stop with `darky xwayland stop` (keeps Wayland) or
  `darky display stop` (stops both); closing the last display tab or exiting
  Android also stops both.
- Run a Wayland probe and (with GUI pack) `glxgears` in a display tab;
  touch, trackpad pointer and right-click behave correctly, including the
  display IME path.
- Guest helper binaries still run with `PT_TLS >= 64`.

Phase 4 (RDP) manual checks:

- Unknown host key shows the TOFU modal; a mismatched key is rejected; closing
  the app/dialog during TOFU does not deadlock.
- RDP credentials are zeroized after use and never appear in `session.json`.
- RDP pinch zoom and the `Alt+Tab` / `Ctrl+Alt+Del` keybar combos work.
- Clipboard `CLIPRDR` is disabled by default and only active while foregrounded.

## ADB and long-press testing

Target the device with `ANDROID_SERIAL` or `adb -s <serial>`; use plain `adb`
below for brevity.

```bash
adb exec-out screencap -p > /tmp/darky-state.png
adb shell input tap x y
adb shell input text 'foo%sbar'   # %s = space
adb shell input keyevent 66      # Enter
adb shell input keyevent 61      # Tab
```

**Long-press testing pitfall:** `adb shell input swipe X Y X Y duration` emits
movement events, which cancel the app's stationary long-press timer. Use a real
stationary press instead:

```bash
adb shell input motionevent DOWN X Y
sleep 1.2
adb exec-out screencap -p > /tmp/darky-mid.png
adb shell input motionevent UP X Y
```

The long-press threshold is `TOUCH_LONG_PRESS = 450ms`; repeatable keys repeat
every `KEYBAR_REPEAT_INTERVAL = 65ms`.

Measure tap coordinates from a fresh screenshot before relying on them; the
keybar/dock heights scale with display density and change with IME visibility.

- With the keyboard hidden the keybar sits directly above the 56dp dock, which
  splits the width into four equal slots: Terminal, Display, Hosts, Settings.
  With the IME visible the dock is gone and the keybar sits at the top of the IME.
  On a focused Display the single-row display toolbar sits directly above the
  keybar, which sits above the dock/IME; the terminal top toolbar is not shown
  on Display, Settings, or Hosts.
- Keybar defaults are two even-column 9-key rows: row 1 `Esc Ctrl Alt Shift Tab
  Copy Paste Kbd More`; row 2 `Home End PgUp PgDn Del Left Up Down Right`.
- `Del` is mapped to forward-delete: place the cursor before the text before
  testing deletion.

## Android/guest environment notes

- Guest rootfs staging uses `$DARKY_ANDROID_CACHE` (default
  `~/.cache/darky/android`); arm64 staging on x86_64 requires
  `qemu-aarch64-static`.
- `fastfetch` is not bundled in the app; it is expected in the guest. The app
  only seeds the default config file when missing.
- Keep temporary verification artifacts under `/tmp/` and remove them when
  done; do not store status or verification reports in the repository.

## Known Android limitations

- **Hardware modifiers:** `Ctrl+Shift+P` types `p` instead of opening the
  palette, and `Ctrl+A` emits `0x61` instead of `0x01`. Inspect
  `dispatchKeyEvent` / winit native input queue and `metaState` delivery.
