---
name: android-device-testing
description: Build, install, and verify Darky Android on a physical device, including IME composing edge cases, keybar interactions, fastfetch guest config, and known Android-specific pitfalls.
---

# Android device testing and IME verification

Use this workflow when changing Android UI/input, IME bridges, guest
provisioning, or release packaging for Darky.

## Build and test commands

```bash
cd /home/RooTx/Desktop/Darky-Android
PATH="$HOME/.cargo/bin:$PATH" cargo test --workspace --locked
PATH="$HOME/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --locked -- -D warnings
bash tests/java/run-java-tests.sh
git diff --check

# Release build with local signing env (~/.config/darky-android-release/env.sh)
PATH="$HOME/.cargo/bin:$PATH" scripts/build-android-release.sh \
  --target aarch64-linux-android \
  --out packaging/out/darky-android-ime-edge-release.apk
adb -s RF8YA05Q1YY install -r packaging/out/darky-android-ime-edge-release.apk
```

Notes:

- `PATH="$HOME/.cargo/bin:$PATH"` is required; the system cargo lacks Android
  target std libraries.
- Do not run `cargo fmt --all`: the repository has pre-existing formatting drift
  and CI does not run `fmt --check`.
- Reference device used for verification: `RF8YA05Q1YY`
  (Samsung SM-A175F, Android 17/API 37, arm64-v8a, 1080×2340).
- Run the full Rust/Java test suite before rebuilding the release APK after any
  code change.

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
   (`upgradels` is a failure). Do not run real `apt upgrade`: downloads over
   50 MB require owner approval.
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
   the compact config without wrapping. Do not overwrite an existing or empty
   user config.

## ADB and coordinate reference (1080×2340)

```bash
adb -s RF8YA05Q1YY exec-out screencap -p > /tmp/opencode/darky/state.png
adb -s RF8YA05Q1YY shell input tap x y
adb -s RF8YA05Q1YY shell input text 'foo%sbar'   # %s = space
adb -s RF8YA05Q1YY shell input keyevent 66      # Enter
adb -s RF8YA05Q1YY shell input keyevent 61      # Tab
```

Keybar (y coordinates in screen pixels):

- Row 1, y≈1165: `Esc` x62, `Ctrl` x168, `Alt` x272, `Shift` x384, `Tab` x498,
  left x603, up x705, down x806, right x908, `Kbd` x1014.
- Row 2, y≈1269: `Home` x84, `End` x219, `PgUp` x349, `PgDn` x491, `Del` x618,
  `Copy` x743, `Paste` x884, more x1013.
- `Del` is mapped to forward-delete: place the cursor before the text before
  testing deletion.

Samsung soft keyboard:

- `qwerty` row y≈1664–1712,
  x=67,172,277,382,487,592,697,802,907,1012
- `asdf` row y≈1814, x=119,224,329,434,539,644,749,854,959
- `zxcv` row y≈1964, x=224,329,434,539,644,749,855
- `Done` x≈1012 y≈2114; `Shift` x≈67 y1964

Tabs (top bar y≈163):

- `+` add tab x≈920 y163.
- Three tabs: close tab 1 x≈191, tab 2 x≈397, tab 3 x≈618.
- Two tabs: close active right tab x≈469.

**Long-press testing pitfall:** `adb shell input swipe X Y X Y duration` emits
movement events, which cancel the app's stationary long-press timer. Use a real
stationary press instead:

```bash
adb -s RF8YA05Q1YY shell input motionevent DOWN 618 1269
sleep 1.2
adb -s RF8YA05Q1YY exec-out screencap -p > /tmp/opencode/darky/mid.png
adb -s RF8YA05Q1YY shell input motionevent UP 618 1269
```

The long-press threshold is `TOUCH_LONG_PRESS = 450ms`; repeatable keys repeat
every `KEYBAR_REPEAT_INTERVAL = 65ms`.

## Android/guest environment notes

- Guest rootfs cache: `~/.cache/darky/android/base/arm64/rootfs`; qemu:
  `~/.local/bin/qemu-aarch64-static` (guest bash 5.2.37).
- `cmd clipboard` is not supported on the test device.
- A second device `192.168.240.112:5555` may be connected; target the physical
  `RF8YA05Q1YY` unless explicitly testing another device.
- `fastfetch` is not bundled in the app; it is expected in the guest
  (`/usr/bin/fastfetch` observed 2.40.4+dfsg-1). The app only seeds the default
  config file when missing.
- Temporary verification artifacts live in `/tmp/opencode/darky/` and may be
  cleared on reboot.

## Known open findings (outside the IME/fastfetch task)

- **UX-05 — hardware modifiers on Android:** still open/failing.
  `Ctrl+Shift+P` types `p` instead of opening the palette, and `Ctrl+A`
  produces byte `0x61` instead of `0x01`. Inspect `dispatchKeyEvent` / winit
  native input queue and `metaState` delivery to Rust. Previous evidence was in
  `/tmp/opencode/verify3/`.
- **Deferred P3 security/architecture items** (see
  `docs/security/skipped-p3.md` for rationale):
  - Real guest isolation via AVF/VM or separate UID/service; `proot` is not a
    security sandbox and guest shares the app UID.
  - Migrate from `MANAGE_EXTERNAL_STORAGE` to SAF / per-directory storage
    (requires breaking POSIX `/sdcard` compatibility).
  - Distribution maturity: reproducible builds, F-Droid, Play, MASVS L2 /
    obfuscation.
  - OSS-Fuzz maturation and DocumentsProvider TOCTOU hardening
    (`O_NOFOLLOW` + `/proc/self/fd`), which needs Android instrumentation
    tests.
- **Older open findings:**
  - HUP-orphan: closing a tab whose shell ignores SIGHUP can orphan the guest
    loop.
  - ZModem: a queued header can re-prompt after cancelling an upload.
  - AND-03: with Persian/RTL locale, Latin text behind the Settings overlay
    may be clipped.

## Completed verification reference (2026-12-29, commit `48eb1ba`, PR #19)

All six IME/fastfetch scenarios passed on `RF8YA05Q1YY` with the release APK
(versionName `1.0.1`, 105,821,957 bytes):

1. `apt upgrade` (harmless alias) → Done → `ls`: PASS.
2. `cd docu` preedit → keybar Tab: PASS (`64 6f 63 75 09` bytes).
3. `abc` → Ctrl → `c` → Done: PASS, 5/5 clean `abc^C` runs.
4. Held Left/Del with uppercase keyboard: PASS, no layout flicker.
5. Close inactive vs active tab preedit behavior: PASS.
6. `fastfetch` config exists and runs with compact layout: PASS.

Tests at that commit: `cargo test --workspace --locked`,
`cargo clippy --workspace --all-targets --locked -- -D warnings`,
`tests/java/run-java-tests.sh` (12/12), `git diff --check`.
