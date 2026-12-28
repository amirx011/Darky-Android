# MASTG-style internal Android security assessment

**Date:** 2026-12-29
**Assessor:** Darky maintainers (internal, grey-box + dynamic black-box)
**Reference:** OWASP MASVS / MASTG (privacy, platform interaction, storage,
resilience and cryptography are out of scope beyond the checks below)

## Environment and build

- **Device:** Samsung `SM-A175F` (`RF8YA05Q1YY`), Android 17 (API 37),
  arm64-v8a, build `CP2A.260605.016.A175FXXS8DZL1`, user 0. No root, no
  emulator/AVD.
- **Darky under test:** `dev.darky.darky` 1.0.0 (versionCode 10000,
  minSdk 26, targetSdk 36) built from the current working tree with
  `scripts/build-android-release.sh --target aarch64-linux-android` and
  update-installed over the previous release build (app data preserved).
  - APK SHA-256:
    `2163a88ed5b2634f4b7edf776dc208e228b87f5b1398a02599222ca1317c690a`
  - Signer: `CN=Darky Android, OU=Release, O=Darky, L=Tehran, ST=Tehran, C=IR`,
    certificate SHA-256
    `19287981695df7a818205148977c529c5fcd15590413115b6be137ec666afdc9`
    (`apksigner verify --print-certs`).
  - Not debuggable (`run-as` unavailable), so app-private inspection was done
    through the app's own guest terminal (the documented `proot` trust model),
    not by debugging the app process.
- **Attacker test app:** `dev.darky.attacker` 1.0.0, debug-signed, a tiny
  launcher Activity plus an unexported attacker `ContentProvider` used to
  offer URI streams via `ACTION_SEND`. Source is kept at
  `tests/mastg/attacker/` only for reproducibility; it is never built into or
  shipped with Darky. APK SHA-256:
  `fbdfddc1b0f0dd973f81ee7b589df1309ddd8aba4777593d38ff5aa9eb984341`.
  The test APK was uninstalled after the run.

## Results

| # | Check | Expected | Observed on device | Status |
|---|---|---|---|---|
| 1 | `DarkyDocumentsProvider` queried/opened by an unprivileged app without a SAF grant (`root`, `document/root`, traversal `root/../../shared_prefs/darky.xml`, `root/etc/passwd`) | Denied | `SecurityException` for every `query` and `openFileDescriptor`; no rows or files returned | PASS |
| 2 | `DarkyClipboardProvider` (`exported=false`) opened by another app | Denied | `ContentResolver.openFileDescriptor` threw `SecurityException` | PASS |
| 3 | `RUN_COMMAND` Activity intent, explicit broadcast, implicit broadcast, with bridge disabled and wrong token | Rejected with no command execution | Attacker logged all sends; Darky PID/state unchanged; no marker file created | PASS |
| 4 | Spoofed internal `EXIT` and `NOTIFICATION_CLICK` intents without/with wrong nonce | Rejected; session stays alive | Darky PID unchanged and remained usable; no notification navigation/exit occurred | PASS |
| 5 | `RUN_COMMAND` with correct token via `DarkyCommandReceiver` | Accepted | Marker file `/sdcard/Download/darky-mastg-rc-ok.txt` created with `RC_OK` via RC `send-text` | PASS |
| 6 | Token rotation: enable produces a 32-hex (128-bit) token; regenerate produces a different token | Old token fails, new token works | Old token rejected (no marker); new token accepted via receiver and direct `DarkyActivity` intent (`RC_OK`) | PASS |
| 7 | Disable RC bridge | Previously valid token rejected | After `darky rc-intent-disable`, token produced no marker file; final state is disabled | PASS |
| 8 | `DarkyBootReceiver` / `DarkyWidgetProvider` abuse via explicit broadcasts from a third-party app | Rejected/no privileged action | Both broadcasts threw `SecurityException` (protected `BOOT_COMPLETED`; widget broadcast requires system/appwidget authority); app process unaffected | PASS |
| 9 | Normal Share import from another app's provider | Imported into guest `Downloads` | `attacker-share.txt` (6 bytes) present in `/root/Downloads` | PASS |
| 10 | Oversized Share import (declared/streamed 129 MiB, >128 MiB cap) | Rejected, bounded read, no file | Provider writer stopped after 134,348,800 bytes (exactly 128 MiB) with `IOException`; no `oversize.bin` in guest `Downloads` | PASS |
| 11 | Share filename traversal `../../../../sdcard/Download/darky-mastg-evil.txt` and duplicate import | Sanitized basename inside guest `Downloads`, no escape, no overwrite | Created `darky-mastg-evil.txt` then `1-darky-mastg-evil.txt` in `/root/Downloads`; no file at `/sdcard/Download/darky-mastg-evil.txt` | PASS |
| 12 | Helper `darky clipboard-get` with default `osc52ReadPolicy=off` in foreground | Denied | stderr: `Darky helper: clipboard-get requires osc52ReadPolicy=on and Darky in the foreground` | PASS |
| 13 | Helper `clipboard-get` with `osc52ReadPolicy=on` in foreground | Allowed and returns cached clipboard text | `darky clipboard-set testvalue` then `darky clipboard-get` returned `testvalue` | PASS |
| 14 | Helper `clipboard-get` with `osc52ReadPolicy=on` while Darky is in background (`HOME` launched launcher before delayed helper call) | Denied | Same “requires ... foreground” error; no text returned | PASS |
| 15 | Notification privacy (`dumpsys notification --noredact`) | Message notification private with generic public version; session notification has fixed public text | Message record `id=19596` showed `vis=PRIVATE` and `publicVersion=Notification(...)` with public `android.title=Darky`; ongoing session record `id=1001` showed `vis=PUBLIC` | PASS |
| 16 | Share text size cap / free-space / sanitizer / non-overwrite unit behavior | Rejected over cap; sanitized unique names | Host Java tests: `testShareImportSizeCap`, `testShareImportFreeSpaceCap`, `testShareImportIoError`, `testSanitizeFileName`, `testSanitizeFileNameByteCap` (11 Java tests total pass) | PASS |
| 17 | DocumentsProvider path/traversal/symlink validation | Reject traversal, absolute paths, unsafe names, symlink escape | Host Java tests: `testDocumentsProviderPaths`, `testDocumentsProviderSymlinkEscape` | PASS |
| 18 | Helper foreground gates and rate limits | Sensitive commands require foreground; UI actions rate-limited | Rust tests: `helper_policy_denies_clipboard_reads_unless_on_and_foreground` (also asserts the foreground-required and non-gated command lists), `helper_rate_limit_enforces_cooldown_windows` | PASS |

## Details and evidence notes

- Before installing the attacked build, `adb shell` observations showed the
  package was still a release (non-debuggable) build; update-install preserved
  existing app data and rootfs.
- The attacker Activity logs to logcat tag `DARKY_ATTACKER`; each run was
  force-stopped first (or used fresh instances) so `am start` could not silently
  deliver to a stale top Activity instance.
- Correct-token test command was the supported RC JSON command
  `{"cmd":"send-text","text":"echo RC_OK > /sdcard/Download/darky-mastg-rc-ok.txt\n"}`;
  rejection tests used the same payload with a wrong/old/disabled token and
  checked that no marker file appeared.
- Clipboard policy test temporarily wrote
  `/data/data/dev.darky.darky/files/config/darky/config.json` with
  `{"osc52ReadPolicy":"on"}` through the guest terminal (possible because
  `proot` shares the app UID), ran `darky reload-settings`, and verified the
  foreground/background results. The config file was removed and the app was
  restarted to return to default `off`. This also illustrates the documented
  non-guarantee that guest code is not sandboxed.
- Notification test was issued through `darky notification ...`; it was
  cancelled afterward via `darky notification-cancel 4242` (helper custom ID),
  and no test notification remains.
- Test files under `/sdcard/Download`, guest `/root/Downloads`, and the stray
  test file in `/root` were removed after the run; the attacker app was
  uninstalled.

## Limitations / residual items

- `DarkyDocumentsProvider` path validation cannot be reached dynamically by a
  third-party app because access is protected by the signature-level
  `android.permission.MANAGE_DOCUMENTS`; only denial was exercised dynamically.
  Traversal/symlink checks are covered by host Java tests, and the TOCTOU
  residual risk is documented in
  [`storage-review.md`](storage-review.md).
- `RUN_COMMAND` cold-start broadcast behavior on Android 17 remains subject to
  the platform's background activity-launch restrictions (`BAL_BLOCK`); this is
  a platform behavior documented in the README, not an app bypass.
- Helper commands not exercised dynamically (`pick-file`, `setup-storage`,
  `share`, `dialog`, `notification` rate limiting, `vibrate`, `toast`, etc.) are
  covered by the Rust unit/security tests and code review; their foreground
  gates share the same central dispatch check exercised by the clipboard and
  RC tests.
- Notification visibility was inspected via `dumpsys notification`; visual
  lock-screen rendering depends on OEM/Android notification settings and was
  not photographed on a locked screen.
- This is an internal MASTG-style assessment, not a third-party MASVS L2 audit.
  MASVS-R/obfuscation and reproducible-build verification remain deferred (see
  [`skipped-p3.md`](skipped-p3.md)).
