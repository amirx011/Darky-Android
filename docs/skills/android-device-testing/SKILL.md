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

Reference coordinates for a 1080×2340 layout (verify against the current UI
before relying on them):

- Keybar row 1, y≈1165: `Esc` x62, `Ctrl` x168, `Alt` x272, `Shift` x384,
  `Tab` x498, left x603, up x705, down x806, right x908, `Kbd` x1014.
- Keybar row 2, y≈1269: `Home` x84, `End` x219, `PgUp` x349, `PgDn` x491,
  `Del` x618, `Copy` x743, `Paste` x884, more x1013.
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
