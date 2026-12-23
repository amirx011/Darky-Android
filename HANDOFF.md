
# Darky Android — Work Handoff

> **Current state (December 24, 2026, latest):** Phases 6–9 are implemented and host verification is green. With explicit owner approval for the Debian apt download, the cached `amd64` base rootfs was completed with Debian `lrzsz`, x86_64 guest assets were staged, and `/tmp/darky-debug.apk` was rebuilt, aligned, signed, and verified. The headless Android 11 (API 30, x86_64) emulator interactive acceptance pass is now **complete** for all reachable Phase 10 paths: live ZModem download/upload, share/FileProvider, pick-file return and cancel, RC Intent opt-in/token validation, `10t` fullscreen, keybar swipe/latch/kitty Press+Release, OSC 22 guest emission, profiles/OSC 50 live switching and profile spawn, broadcast/read-only/flow-control, activity/finish/silence monitors and notifications, bell modes and unfocused bell notification, OSC 99 notifications and notification click focusing, hints overlay, selection context actions/share/wrap, block selection, pane zoom/swap/rotate/equalize, TXT/HTML export, snippets/SSH manager/Unicode picker. Three fixes were made during this pass: static `System.loadLibrary("darky_app")` in `DarkyActivity.java` (fixes JNI native-method lookup before `onCreate`), a wrapping mobile selection toolbar so six actions remain on-screen, and a reachable `monitor_silence` palette command cycling 10s/30s/60s/off plus Block-mode preservation on long-press selection. `/tmp/darky-debug.apk` was rebuilt/installed after these fixes and passes `zipalign`/`apksigner`. Remaining caveats are hardware/API-limited: OSC 22 pointer-glyph appearance cannot be observed through `adb` screenshots without a mouse/DeX, Android 13+ `POST_NOTIFICATIONS` runtime permission cannot be exercised on API 30, and aarch64 on-device validation/release signing/CI remain open (see below); the aarch64 debug APK has now been built and package-verified (see the latest aarch64 section). The working tree remains dirty and uncommitted; the local repo has no remote configured (`git remote -v` is empty, with two existing local commits on `main`), so no push is possible and no commit or push was performed. The emulator was shut down with `adb emu kill` after the pass. Details are below; older checkpoint sections are retained as historical context.

---

## 📌 Phase 10 aarch64 staging + APK build verification — December 24, 2026

**Status:** aarch64 packaging gate is now green for build/package checks. With explicit owner approval, `qemu-user-static-aarch64` 11.1.3 RPM (2.9 MB) was downloaded from Fedora repos and the arm64 Debian base was completed via `scripts/android-rootfs.py --abi aarch64` (9,949 kB apt index + 27.3 MB packages fetched from `deb.debian.org`; the 108 MB arm64 `debian:13-slim` base image was already cached locally in podman and exported without download). `lrzsz` and the remaining base packages (43 packages total, including git/perl/curl/nano/procps) installed successfully under qemu/proot. The aarch64 helper and runtime were cached from local offline builds (helper SHA-256 `db0c7e25...`, runtime zip 99,248 bytes), and `/tmp/darky-aarch64-debug.apk` was built offline and verified.

### ✅ Verification results

- `CARGO_NET_OFFLINE=true bash scripts/build-android.sh --target aarch64-linux-android --out /tmp/darky-aarch64-debug.apk` → APK built (347,210,923 bytes / 332 MiB; SHA-256 `eb18e7f59171a1a72b108bca03bb2ea98981e31de6fb176125b9760379ee2348`).
- `aapt2 dump badging` → package `dev.darky.darky`, version `0.4.0` (code 400), minSdk 26, targetSdk 28, native-code `arm64-v8a`, launchable `dev.darky.darky.DarkyActivity`.
- `zipalign -c -v 4` → Verification successful; `apksigner verify --verbose --print-certs` → verified (debug certificate `CN=Android Debug`).
- APK contents: `lib/arm64-v8a/libdarky_app.so` (274,924,368 bytes, ELF64 AArch64, PT_LOAD 16 KB-aligned by build script), `assets/android/aarch64/rootfs.zip` (72,128,796 bytes), `runtime.zip` (99,248 bytes), `version` marker; no x86_64 assets.
- Rootfs contents: `/usr/bin/rz` and `/usr/bin/sz` present; `/usr/local/bin/{darky-rc,darky-share,darky-pick-file}` symlinks to `darky`; `/etc/darky/rootfs-version` reports `DARKY_ROOTFS_FORMAT=2`, `DEBIAN_VERSION=13.8`, `DEBIAN_ARCH=arm64`, `HELPER_SHA256=db0c7e25...`; runtime has `bin/proot`, `lib/libandroid-shmem.so`, `lib/libtalloc.so.2`.
- `cargo test --offline --workspace` and `cargo check --offline --lib -p darky --target aarch64-linux-android` were already green from the prior checkpoint; no Rust source changes were made in this packaging step.

### ⚠️ Remaining after aarch64 packaging

- On-device validation on arm64 hardware has not been run (no arm64 device/emulator available); x86_64 API 30 emulator interactive acceptance from the section below remains the device-verified baseline.
- Release signing (`DARKY_ANDROID_KEYSTORE` path) and CI workflow remain unrun; working tree remains dirty/uncommitted with no git remote configured.

---

## 📌 Phase 10 interactive emulator acceptance — completed — December 23, 2026

**Status:** All interactive acceptance checks possible on the Android 11 (API 30, x86_64) emulator `darky30` passed after the fixes listed below. `/tmp/darky-debug.apk` was rebuilt offline and reinstalled, and the helper binary was re-pushed to `/data/local/tmp/darky`. Host tests and Android target checks remain green.

### Fixes landed during acceptance
1. **JNI native-method lookup:** added a static initializer `System.loadLibrary("darky_app");` in `packaging/android/src/dev/darky/darky/DarkyActivity.java` so `nativeOnRcIntent` / `nativeOnFilePicked` (and notification clicks) resolve when invoked before the previous load path ran. Verified RC Intent and pick-file callbacks after reinstall.
2. **Mobile selection toolbar overflow:** `draw_selection_overlay` in `crates/darky-app/src/ui.rs` now packs action chips into multiple centered rows clamped to the grid width; with six actions (`Copy / Select all / Block / Open URL / Select Output / Share`) all buttons are visible and `Share` opens `ChooserActivity`.
3. **Block selection long-press:** `trigger_touch_long_press` in `crates/darky-app/src/lib.rs` now applies `SelectionMode::Block` to the initial word selection when block mode is active, so tapping `Block` persists across later long-presses and toolbar shows `Block ✓`.
4. **Reachable silence monitor:** added palette command `monitor_silence` to `PALETTE_COMMANDS` (array length 48→49), EN/FA labels in `i18n.rs`, `next_silence_monitor()` helper cycling `None → 10s → 30s → 60s → None`, toast feedback, and a unit test assertion. Enabling resets `last_output_at`/`silence_notified`; firing posts toast + notification and shows purple tab dot.
5. Rebuilt `/tmp/darky-debug.apk` (334 MB) with `TMPDIR=/home/RooTx/.cache/darky/buildtmp CARGO_NET_OFFLINE=true bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk`.

### Verified interactive paths (API 30 emulator)
- **RC Intent bridge:** guest `darky rc-intent-enable <token>` persists prefs; valid `RUN_COMMAND` executes; wrong token and disabled state rejected; disable persisted.
- **ZModem:** guest `sz` downloaded to `/sdcard/Download/zm-resume.txt` with exact bytes and restored prompt; guest `rz` opened DocumentsUI and delivered exact bytes to guest, with prompt restored and no `.part` leftovers.
- **Share / pick-file:** `darky-share` opened `ChooserActivity` with FileProvider URI readable via `content read` (exact bytes), Messaging target launched, Back returned cleanly; `darky-pick-file` returned `/tmp/picked/<name>` collision-safe, cancel printed `Darky helper: no file picked`.
- **Fullscreen:** guest `CSI 10 t` toggled system bars; terminal rows changed 40→43→40.
- **Keybar:** horizontal swipe cycled pages `1/3→2/3→3/3→1/3`; Ctrl/Alt one-shot cleared after modified key, long-press/double-tap sticky and released on tap; guest `KITTY_KB_REPORT_EVENTS` with `cat -v` showed Esc Press+Release `^[[27;1:1u^[[27;1:3u`; reset `\033[=0u` restored.
- **OSC 22:** guest emitted pointer-shape sequences with no logcat/Darky errors; direct pointer-glyph appearance remains unobservable without hardware mouse/DeX (static caveat).
- **Profiles / OSC 50:** live `Profile=Work`, `SetProfile=Play`, `colors=green-light` changed theme/colors/font/cursor/profile and geometry; profile launch ran command with env/cwd and colored tab stripes; profile `bellMode` `haptic`/`audible`/`silent` applied via OSC 50 — haptic produced 25 ms vibrator log, audible/silent completed without errors.
- **Broadcast / read-only / flow control:** Bcast AllTabs drew amber borders, Android input reached live tabs only while skipping read-only and exited tabs; read-only rejected both RC `send-text` (`tab is read-only`) and Android input (toast `Tab is Read-Only`); Ctrl+S IXON pause showed resume banner and tap resumed output.
- **Monitors / notifications / bell:** activity monitor posted `Activity in MON`; finish monitor posted `Command finished in MON` (`Exit code 1`/`0`); silence monitor cycled toasts `Silence monitor: 10s/30s/60s/off`, fired `Tab 'sdcard' has been silent for 10s` notification with purple tab dot; OSC 99 emitted rich `CLICK_TITLE` notification; unfocused bell posted `Bell in RSWAP` (`The terminal rang the bell`); tapping/simulating notification click via `EXTRA_NOTIFICATION_ID` focused the matching tab; RC `notify`, `toast`, `vibrate` returned JSON ok.
- **Hints / selection:** hint badges on URL/path/hash/IP highlighted; tapping badge selected URL and showed `Open/Copy/Paste/Close`; Copy/Paste used exact clipboard text; selection long-press showed context toolbar with `Open URL`/`Select Output`/`Share`; `Select Output` expanded full 5-line block; `Share` opened ChooserActivity; 6-action toolbar wrapped and all visible; block selection drag produced rectangular copy `https://example.com/demo\n/etc/hosts\nroot@localhost:/sdcard#`; block long-press preserved `Block ✓`.
- **Pane ops:** split-right created 20×40 panes; zoom active pane rows/columns expanded while sibling stayed alive; swap moved active pane left; rotate switched to horizontal 45×19 panes; equalize restored dragged 27/14 columns back to 20/20.
- **Export:** palette `export_txt` wrote `/sdcard/Download/darky-export-*.txt` with screen text; `export_html` wrote self-contained styled HTML with escaped content and `<pre>` payload; both visible to `adb root` but owned by app UID as expected on scoped storage.
- **Overlays:** snippets staged (`auto_enter:false`) and ran (`auto_enter:true`); SSH manager parsed `~/.ssh/config` and launched new tab/profile (guest lacks `ssh`, exit 127); Unicode picker inserted `✓` and printed it.

### Automated verification after fixes
- `~/.cargo/bin/cargo test --offline --workspace` → `darky-app` 108, `darky-core` 16, `darky-render` 30, `darky-term` 6 unit + 88 emulator, all pass.
- `~/.cargo/bin/cargo check --offline --lib -p darky --target aarch64-linux-android` → clean.
- `/tmp/darky-debug.apk`: `zipalign -c -v 4` exit 0; `apksigner verify --verbose` → `Verifies`.

### Remaining caveats after Phase 10 pass
- OSC 22 pointer glyph appearance on real mouse/DeX is not observable via emulator screenshots; guest emission, JNI mapping and tests are the evidence.
- Android 13+ runtime `POST_NOTIFICATIONS` prompt cannot be exercised on API 30; manifest declares the permission and API 30 notifications post successfully.
- aarch64 staging/APK package verification is now complete (see the aarch64 section above); arm64 hardware on-device validation, release signing, and CI workflow remain unrun (checklist B/C).
- Working tree remains dirty/uncommitted; the repo has no git remote configured (two existing local commits on `main`), so push is not possible; commit requires explicit owner approval.

---

## 📌 Phase 10 update — staging unblocked, APK verified, emulator smoke — December 23, 2026

**Status:** Phase 10 package/rootfs staging gate is now green for `x86_64`. The owner approved the Debian apt download. `scripts/android-rootfs.py` ran non-offline inside the cached Debian 13 `amd64` base and installed `lrzsz` (`0.12.21rc-0.2+deb13u1`, 85 kB fetched from `deb.debian.org`), then staged `rootfs.zip` (72,768,221 bytes) and `runtime.zip` (107,094 bytes). `scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` then built and signed the APK (334 MB).

### ✅ Verification results

- `~/.cargo/bin/cargo test --offline --workspace` → all pass (`darky-app` 108, `darky-core` 16, `darky-render` 30, `darky-term` 6 unit + 88 emulator).
- `~/.cargo/bin/cargo check --offline --lib -p darky --target aarch64-linux-android` → clean.
- `python3 scripts/android-rootfs.py --abi x86_64 --out /tmp/opencode/darky-rootfs-stage` → staged; cached base now has Debian `lrzsz` and the staged rootfs contains `/usr/bin/rz`, `/usr/bin/sz`, `/usr/bin/rb`, `/usr/bin/sb`.
- `CARGO_NET_OFFLINE=true bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` → APK built and signed.
- `aapt2 dump badging /tmp/darky-debug.apk` → package `dev.darky.darky`, version `0.4.0` (code 400), minSdk 26, targetSdk 28, native-code `x86_64`, launchable `dev.darky.darky.DarkyActivity`.
- `zipalign -c -v 4 /tmp/darky-debug.apk` → exit 0.
- `apksigner verify --verbose --print-certs /tmp/darky-debug.apk` → verification successful (v2 + v3 signatures, debug certificate `CN=Android Debug`).
- APK contents verified: `classes.dex`, `lib/x86_64/libdarky_app.so`, `assets/android/x86_64/{rootfs.zip,runtime.zip,version}`. Rootfs `version` is `darky-debian-13+r2.rr5+rootfs.9671…+runtime.d69f…`; `usr/local/bin/{darky-rc,darky-share,darky-pick-file}` symlinks exist to `darky`; runtime has `bin/proot`, `lib/libandroid-shmem.so`, `lib/libtalloc.so.2`.
- Manifest checks: `RUN_COMMAND` Intent filter on `DarkyActivity`, `DarkyClipboardProvider` authority `dev.darky.darky.fileprovider` with `grantUriPermissions=true`, permissions including `VIBRATE`/`POST_NOTIFICATIONS`; no Gradle files present.

### ✅ Emulator smoke (headless Android 11 / API 30 / x86_64, AVD `darky30`)

- Note: `-gpu swiftshader_indirect` segfaulted (SIGSEGV 139) in this headless environment; `-gpu swangle` booted successfully.
- `adb install -r /tmp/darky-debug.apk` → Success; `am start ... DarkyActivity` launched and stayed resumed with no fatal logcat errors.
- Terminal booted inside the extracted Debian rootfs with the prompt, keybar, and OSC 133 green gutter pills. Running `false` produced the red failure pill on the next prompt.
- Guest hook files in app data contain OSC 133 markers; extracted `/usr/bin/rz` and `/usr/bin/sz` exist; helper symlinks exist.
- `darky version` → `0.4.0`; `darky rc get-text` → `{"ok":true,"data":{"extent":"screen","tab":1,...}}` over the helper socket.
- `darky-share /etc/hosts` → Android `ChooserActivity` opened with an `application/octet-stream` content clip from `dev.darky.darky`.
- `darky-pick-file` → Android DocumentsUI `com.android.documentsui/.picker.PickActivity` opened for the picker.
- Keybar page button cycled `1/3` (Core) → `2/3` (Home/End/PgUp/PgDn/Del/Ins/symbols) → `3/3` (F1–F6/Super/Hints/Zoom/Bcast/RO).

### ⚠️ Remaining work checklist

#### A. Interactive emulator/device acceptance (x86_64 APK built at `/tmp/darky-debug.apk`) — **complete on API 30 emulator**

- [x] **Live ZModem transfer**:
  - Download verified: guest `sz` → `**\x18B00` detection, PTY relay, save to `/sdcard/Download/zm-resume.txt`, exact bytes, prompt restored.
  - Upload verified: guest `rz` → `**\x18B01` detection, Android DocumentsUI picker, file arrival in guest with exact content, prompt restored, no `.part` leftovers.
- [x] **Share picker completion**: `darky-share` opened `ChooserActivity` with FileProvider URI; `content read` returned exact bytes; Messaging target launched; Back returned cleanly.
- [x] **Pick-file return path**: `darky-pick-file` copied picked document to `/tmp/picked/<filename>` (collision-safe), guest received path; cancel printed `Darky helper: no file picked`.
- [x] **RC Intent bridge**:
  - `darky rc-intent-enable <token>` persisted prefs; valid `RUN_COMMAND` executed; wrong token and disabled state rejected; disable via `darky rc-intent-disable` persisted.
- [x] **OSC 22 pointer shape**: guest emission produced no logcat/Darky errors; JNI `setPointerIcon(int)` mapping and priority/dedupe are covered by code/tests; actual pointer glyph on hardware mouse/DeX remains a static-environment caveat.
- [x] **`10t` fullscreen**: `CSI 10 t` toggled immersive bars and terminal rows 40→43→40; back/insets/resize clean.
- [x] **Keybar gestures and kitty release**:
  - Swipe cycles `1/3→2/3→3/3→1/3`.
  - Ctrl/Alt one-shot tap clears after modified key; long-press/double-tap sticky and cleared by tap.
  - `KITTY_KB_REPORT_EVENTS` verified from guest `cat -v` with Esc Press+Release `^[[27;1:1u^[[27;1:3u`; reset `\033[=0u` works.
- [x] **Other Phase 6–9 Android UI paths (device-verified on API 30 emulator)**:
  - Profiles/OSC 50 live theme/colors/font/cursor/profile switch and spawning with command/env/cwd/tab colors verified (details in the top Phase 10 acceptance section).
  - Broadcast fan-out across tabs/panes skipped read-only/exited tabs and showed amber border; read-only rejection via RC and Android input verified; Ctrl+S flow-control banner and tap resume verified.
  - Activity/silence/finish monitors and Android notifications verified; silence monitor reachable via palette `monitor_silence` (10s/30s/60s/off); bell visual badge/flash and unfocused notification verified; profile bell modes `haptic` (25 ms vibrator log), `audible`, `silent` applied; RC `notify`/`toast`/`vibrate` verified; OSC 99 rich notification and notification click focusing verified. Android 13+ runtime `POST_NOTIFICATIONS` prompt is API-gated and not testable on API 30 (manifest declares it).
  - Hints overlay touch actions, selection context actions (Open URL / Select Output / Share), six-button wrapped selection toolbar, block selection rectangular copy and Block-mode long-press preservation, pane zoom/swap/rotate/equalize all verified.
  - Scrollback TXT/HTML export to `/sdcard/Download` verified (content and HTML escaping); export saves only and does not invoke `ACTION_SEND` (blueprint allows either).
  - Snippets staged/run, SSH manager parse/launch, Unicode picker insert/copy verified.

#### B. aarch64 / release packaging

- [x] **aarch64 staging and APK**: complete — `/tmp/darky-aarch64-debug.apk` (347,210,923 bytes, SHA-256 `eb18e7f5...`) built with offline cargo, aligned, v3-signed with debug keystore, and contents verified (`native-code: arm64-v8a`, arm64 rootfs 72,128,796 bytes with `rz`/`sz` + helper symlinks, runtime 99,248 bytes). Owner approved the network downloads (`qemu-user-static-aarch64` 2.9 MB + Debian arm64 apt index/packages ~37 MB); arm64 base image itself was already cached locally in podman.
- [ ] **On-device validation on arm64 hardware** (not possible on the x86_64 emulator): install, run terminal, verify bundled rootfs/runtime/helper and the Phase 9 paths above.
- [ ] **Release APK**: release signing path (`DARKY_ANDROID_KEYSTORE`, alias/password env vars) has not been built/verified; both debug APKs were signed with `~/.android/debug.keystore`.
- [ ] **CI workflow**: GitHub Actions Android release/build workflow has not been run in this environment (and no push/commit was made).

#### C. Repo/handoff hygiene

- [ ] Working tree is still dirty/uncommitted; the repo has no remote configured (`git remote -v` is empty; two local commits exist on `main`), so push is not possible and commit should only be done with explicit owner approval. `HANDOFF.md` top section (Phase 10 interactive acceptance + aarch64 build verification) supersedes older historical sections and is updated with the latest fixes/results.
- [x] Emulator note for the next run: `-gpu swiftshader_indirect` segfaulted in this headless environment; use `-gpu swangle` with `-no-window -no-audio -no-boot-anim -no-snapshot -read-only`. `darky30` is Android 11 (API 30) x86_64. The emulator used for this pass was shut down with `adb emu kill`.

---

## 📌 Phase 6–9 implementation + verification checkpoint — December 23, 2026

**Status:** Phase 6–9 implementation and automated host tests are complete. `cargo test --offline --workspace` is green, `cargo check --offline --workspace` and both Android library target checks are clean with zero warnings, Java compiles against the installed `android-36.1` platform jar, script/helper syntax checks pass, and the static guest helper builds for `x86_64` and `aarch64`. The APK/rootfs staging and final package verification gate have **not** been run because the cached Debian base rootfs is missing `lrzsz` and `scripts/android-rootfs.py --offline` cannot install it. No commit, push, download, or upload was performed; previously dirty files were preserved.

### ✅ Verification run in this checkpoint

- `~/.cargo/bin/cargo test --offline --workspace` → all pass:
  - `darky-app`: **108** tests
  - `darky-core`: **16** tests
  - `darky-render`: **30** tests
  - `darky-term`: **6** unit + **88** emulator tests
- `~/.cargo/bin/cargo check --offline --workspace` → clean, **zero warnings**.
- `~/.cargo/bin/cargo check --offline --lib -p darky --target x86_64-linux-android` → clean, **zero warnings**.
- `~/.cargo/bin/cargo check --offline --lib -p darky --target aarch64-linux-android` → clean, **zero warnings**.
- Java compile: `javac -source 8 -target 8 -Xlint:-options -bootclasspath "$SDK/platforms/android-36.1/android.jar" -classpath "$SDK/platforms/android-36.1/android.jar" -d /tmp/opencode/darky-classes $(find packaging/android/src -type f -name '*.java' | sort)` → **OK** (deprecated-API notes only). Keep Java lambda-free: using `->`/`::` fails against this Android `android.jar` with `-source 8 -target 8` because `LambdaMetafactory` is absent; use anonymous `Runnable`s.
- `bash scripts/build-android-helper.sh --abi x86_64 --abi aarch64` → static helpers built at `target/android/helper/x86_64/darky` (`f697747a506cc7114a14d4d2783e9a390721995d7d803124f5d131bef07770c9`) and `target/android/helper/aarch64/darky`. The cached `~/.cache/darky/android/helper/x86_64/darky` matches the current x86_64 build. The cache has **no** `aarch64` helper yet (only needed if an aarch64 rootfs/APK is staged); the cached host-proot/revisions match the script's expected revisions.
- Scripts/helper syntax: `bash -n scripts/*.sh` OK for all three scripts; `python3 -m py_compile scripts/android-rootfs.py` OK; `cc -std=c11 -Wall -Wextra -Werror -fsyntax-only packaging/android-helper/darky.c` OK. Guest hook syntax was also checked: `sh -n` for `OSC7_SH` and `DPKG_HOOK_SH`, `zsh -n` for `OSC7_ZSH`, `fish -n` for `OSC7_FISH`.
- Offline rootfs probe: `python3 scripts/android-rootfs.py --offline --abi x86_64 --out /tmp/opencode/rootfs-offline-test` → fails with:
  `android-rootfs: cached Debian base for amd64 is missing packages (lrzsz); cannot install them in --offline mode`.
- APK build, `aapt2`/`zipalign`/`apksigner`, and on-device/emulator validation **not run** (blocked by the `lrzsz` download requirement above).

### ✅ Completed in this checkpoint

1. **Phase 6 — Profiles, broadcast, monitors/bell, read-only/names/colors/flow control**
   - Profile persistence/OSC 50 application and live profile changes, broadcast fan-out (excluding read-only/PTY-less tabs), activity/silence/finish monitors with Android bell/vibration and notifications, read-only write dropping, custom tab names, tab color cycling, and Ctrl+S/Ctrl+Q flow-control banner are wired.
   - Testable helpers added in `crates/darky-app/src/lib.rs`: `effective_tab_title`, `activity_alert_due`, `new_finish_mark`, `bell_visual_state`, `bell_notifies`, `next_tab_color`. Phase 6 acceptance tests cover broadcast fan-out/read-only skip, flow-control banner show/clear, silence deadline, monitor/bell helper triggers, tab title/color cycling, profile theme parsing, and OSC 50 queue/application.

2. **Phase 7 — Layouts/selection/hints/search/export**
   - Pane zoom (returning only the active pane while zoomed without killing siblings), swap, rotate-axis, and equalize; palette/keybinding wiring.
   - Linear/block selection with normalized reversed-row/column bounds, block extraction, configurable `Config.word_chars`, and Shift+Enter copy-path glyph behavior.
   - Hints overlay fully wired in `lib.rs`/`ui.rs`: viewport scanning (URL/OSC 8/path/hash/IPv4/IPv6/lines), typed-label filtering, Enter open/insert, Shift copy, touch `HitAction` handling, backdrop/close handling, and contextual selection actions (Open URL / Select Output / Share on Android).
   - Cross-wrap search, whole-word toggle, 20k match cap, configurable `scrollback_lines` (including cap clamp), and `export_scrollback` TXT/HTML styled export with `App::export_active_scrollback` (Android `/sdcard/Download`, host `~/Downloads`/temp).
   - Acceptance tests: pane zoom/swap/rotate/equalize, reversed block selection extraction + custom `word_chars`, hint matching/typing/tapping, cross-wrap/whole-word search, scrollback export styles/HTML escaping, configurable word/scrollback config tests.

3. **Phase 8 — Snippets/SSH manager and Unicode picker**
   - Snippets and SSH hosts persisted via `darky-core/src/snippets.rs` with read-only `~/.ssh/config` parsing; `SshHost::argv()` launches `ssh <host>` in a new tab/split.
   - Unified filterable `ListOverlay` with keyboard navigation/filtering/selection, backdrop/close handling, activation in `lib.rs` and rendering in `ui.rs`; `open_list` handles `Snippets`, `SshHosts`, and `Unicode`.
   - Unicode table/keyword/codepoint search (`U+`, `u+`, `ux`, `0x`, bare `u`/`U` prefixes, 2+ hex digits); selecting writes UTF-8 bytes to the active PTY, or copies in search/palette mode (Shift+Enter copy path). `hint_pick_for`/`hint_target_for`/`list_action`/`list_selection_step`/`list_entries_for` are pure testable helpers.
   - Mobile keybar `More` clears modifiers and opens/toggles the Command Palette, which exposes `snippets`, `ssh_manager`, `unicode_picker`, and `hints`; test asserts these palette entries exist.
   - Acceptance tests: snippet/SSH/Unicode activation and filtering, snippet insert/auto-enter, SSH argv launch, Unicode insert/copy/glyph bytes, plus module unit tests in `snippets.rs`/`unicode_picker.rs`.

4. **Phase 9 — Remote control, Android file bridge, ZModem, OSC 22, fullscreen, keybar**
   - `crates/darky-app/src/rc.rs`: serde `RcCommand`/`RcReply`/`RcEnvelope`, mpsc queue, CLI argument parser, JSON framing and tests; `lib.rs` drains RC requests from `proxy_wake_up`/`about_to_wait` and implements `Ls`, `Launch`, `SendText`, `GetText`, `FocusWindow`, `CloseWindow`, `SetTabTitle`, `SetFontSize`, `SetColors`, `Notify`, `Toast`, `Vibrate`.
   - `crates/darky-app/src/helper_proto.rs` (new): shared `DKY1` framed request/response protocol, shell-word parser, share-name sanitization, guest path expansion, and tests. `android.rs` helper dispatch supports `rc`, `share`, `pick-file`, `rc-intent-enable`, `rc-intent-disable` (plus existing helper commands); `HELPER_REVISION = 2`; helper symlinks `darky-rc`, `darky-share`, `darky-pick-file` are in `scripts/android-rootfs.py`.
   - Android: `DarkyActivity.java` handles `ACTION_OPEN_DOCUMENT` picking asynchronously and returns `/tmp/picked/<filename>`, shares via `DarkyClipboardProvider` + `ACTION_SEND`/`FLAG_GRANT_READ_URI_PERMISSION`, supports `RUN_COMMAND` RC Intent only when enabled in SharedPreferences and token matches using constant-time `MessageDigest.isEqual`, maps pointer icon codes to `PointerIcon.TYPE_*`, and implements fullscreen with `WindowInsetsController` (API 30+) / immersive sticky fallback. JNI wrappers: `shareText`, `shareFile`, `pickFile`, `configureRcIntent(Z,String)`, `setImmersiveFullscreen(Z)`, `setPointerIcon(I)`, `vibrate(J)`, `triggerBell(I)`.
   - Android manifest/provider updated (`DarkyClipboardProvider` serves only `clip.png` and `shared/<safe-name>`, rejects traversal, read-only, extension-based MIME mapping); `DarkyClipboardProvider.java` is part of the Java compile.
   - ZModem: detection markers `**\x18B00` (download) / `**\x18B01` (upload), split-prefix holdback, PTY bridge to `rz`/`sz`, Android upload picker thread/proxy wake, progress toast path, cleanup on tab close; host download fallback. `PtyManager::write_bytes_blocking` added.
   - OSC 22 pointer shape parsing/application on desktop/Android with dedupe via `last_pointer_icon`, preserving link/handle/resize priority; `PointerShape::android_icon()` -> 0..9.
   - `10t` fullscreen window-op handling wired to Android immersive API.
   - 3-page mobile keybar: page layouts, horizontal swipe cycling mod 3 (`keybar_swipe_page`), page switcher, Ctrl/Alt tap one-shot vs double-tap/long-press sticky latch, release activation, and keybar Press+Release synthesis when `KITTY_KB_REPORT_EVENTS` is set (`encode_mobile_key_bytes`/`emit_mobile_key`).
   - Acceptance tests: JSON RC command roundtrip/CLI parse/replies/timeouts/async submission, helper protocol framing/truncation/share names, ZModem header detection/split-prefix relay, OSC 22 pointer shapes/state and `10t` fullscreen emulator tests, shell exit code retention, pointer cursor/Android icon mapping, keybar swipe/page/release emission.

### ⚠️ Important caveats / still-unverified paths

- The Android APK has not been built in this checkpoint, so JNI/Java/services/FileProvider/manifest packaging and on-device behavior have not been exercised. Keep all Java lambda-free for the current Java 8 bootclasspath compile.
- `dispatch_android_helper` in `crates/darky-app/src/android.rs` is `#[cfg(target_os = "android")]`; host tests cover the pure `helper_proto.rs` protocol and `rc.rs` queue/parser, not the full socket/JNI roundtrip.
- `export_active_scrollback` writes TXT/HTML to `/sdcard/Download` on Android (or `~/Downloads`/temp on host); it does not invoke Android `ACTION_SEND` yet. The blueprint allowed saving **or** sharing, so save is implemented.
- Live ZModem transfers (`rz`/`sz`), Android `share`/`pick-file` UI flows, `RUN_COMMAND` Intent delivery, pointer icon application on DeX/mouse, immersive fullscreen visual behavior, and keybar gesture handling need device/emulator validation after the APK is built.
- The keybar `More` key exposes snippets/SSH/Unicode through the Command Palette (`open_palette`/`More` toggles palette) rather than dedicated direct keys; the palette command test asserts all four IDs (`snippets`, `ssh_manager`, `unicode_picker`, `hints`) are present.
- `HANDOFF.md` historical sections below this checkpoint are retained for context; the top current state supersedes earlier paused/blocker notes.

### ▶️ Must start after this work — exact resume steps

1. **Ask the owner for explicit approval** before any network access: cached Debian base at `~/.cache/darky/android/base/amd64/rootfs` has `apt-get` but lacks `/usr/bin/rz` and `/usr/bin/sz` (`lrzsz`). Either approve staging to download/install Debian `lrzsz` into that cached base, or provide an approved cached base/package. Do not run `scripts/build-android.sh` or `scripts/android-rootfs.py` without `--offline` until approved.
2. After approval, stage rootfs for the target ABI and build the APK:
   - `python3 scripts/android-rootfs.py --abi x86_64 --out <staging>` (or run through `scripts/build-android.sh`; ensure the staged helper/symlinks are revision 2 and include `darky-rc`, `darky-share`, `darky-pick-file`). If staging `aarch64`, populate/copy `~/.cache/darky/android/helper/aarch64/darky` from the already-built `target/android/helper/aarch64/darky`.
   - `CARGO_NET_OFFLINE=true bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` — the script invokes cargo without `--offline`, so set `CARGO_NET_OFFLINE=true`; it auto-selects `platforms/android-36.1` via `sort -V` (javac verified against that jar). If `sort -V` picks a different platform in another environment, re-check `javac` with it.
3. Verify the APK package/signature/alignment and contents:
   - `aapt2 dump badging /tmp/darky-debug.apk`
   - `unzip -l /tmp/darky-debug.apk` (native libs, bundled rootfs/helper, manifest/provider/Intent filters)
   - `zipalign -c -v 4 /tmp/darky-debug.apk`
   - `apksigner verify --verbose --print-certs /tmp/darky-debug.apk`
   - Confirm GLES/Naga validation tests still pass (`darky-render` naga tests) and Phase 10 invariants: no Gradle/Java UI, non-root proot, `guest_to_host`/`host_to_guest` translation, guest OS 133 hooks installed.
4. Run device/emulator acceptance checks for the paths listed under caveats (helper `rc`/`share`/`pick-file` + symlinks, RC Intent opt-in/token, FileProvider read grants, ZModem `rz`/`sz` with `/sdcard/Download` and picker, OSC 22 pointer, `10t` fullscreen, 3-page keybar swipe/latch/Press+Release).
5. Update this handoff with the APK/device results and mark the Phase 10 gate complete only after those checks pass.

### Relevant files changed/new in this checkpoint

- New: `crates/darky-app/src/helper_proto.rs`, `crates/darky-app/src/hints.rs`, `crates/darky-app/src/rc.rs`, `crates/darky-app/src/unicode_picker.rs`, `crates/darky-app/src/zmodem.rs`, `crates/darky-core/src/profiles.rs`, `crates/darky-core/src/snippets.rs`
- Modified: `crates/darky-app/src/{lib.rs,ui.rs,android.rs,i18n.rs}`, `crates/darky-core/src/{lib.rs,pty.rs}`, `crates/darky-term/src/{grid.rs,lib.rs,terminal.rs}`, `crates/darky-term/tests/emulator.rs`, `crates/darky-render/src/theme.rs`, `packaging/android/AndroidManifest.xml`, `packaging/android/src/dev/darky/darky/{DarkyActivity.java,DarkyClipboardProvider.java}`, `packaging/android-helper/darky.c`, `scripts/android-rootfs.py`, `crates/darky-app/Cargo.toml`, `crates/darky-core/Cargo.toml`, `Cargo.lock`, `HANDOFF.md`
- Artifacts (untracked build output): `target/android/helper/{x86_64,aarch64}/darky`

---

## 📌 Phase 6 (partial) & Phase 7 groundwork — Stopped mid-implementation — December 23, 2026

**Status:** Work was stopped at the user's request after implementing most of Phase 6 and the Phase 7 core data groundwork. Latest verification: `~/.cargo/bin/cargo check --offline --workspace` succeeded (host target, warnings only). The last full `~/.cargo/bin/cargo test --offline --workspace` run (before the latest UI/monitor/settings/Android edits) was green: darky-app 75, darky-core 12, darky-render 30, darky-term 6 unit + 86 emulator. **Phase 6 tests have not been added yet**, and Android-target checks/APK build were not re-run after these edits.

### ✅ Implemented so far (compiles on host)

1. **Task 6.1 — Profiles + OSC 50 (core wired, UI entries added, tests pending)**
   - New `crates/darky-core/src/profiles.rs`: `Profile { name, shell, command, initial_cwd, env, theme, font_size, cursor_style, scrollback_limit, bell_mode: BellMode(Haptic|Visual|Audible|Silent), tab_color }`, `profiles_path()` (`~/.config/darky/profiles.json`), load/save helpers; exported from `darky-core/src/lib.rs`.
   - `crates/darky-core/Cargo.toml`: added `serde 1` with `derive`; `Cargo.lock` updated offline for `--locked` builds.
   - `crates/darky-term/src/terminal.rs`: OSC 50 parsing (`Profile=`, `SetProfile=`, `colors=`) queuing `profile_changes: Vec<String>` + `take_profile_changes()`.
   - `crates/darky-app/src/lib.rs`: `Tab.profile_name`, `add_tab_with_profile` / `add_tab_at_profile` / `apply_profile_config` / `reload_profiles` / `next_profile` / `apply_profile_change` (live theme/profile re-skin); palette `new_tab_profile`, `switch_profile`.
   - Settings panel (`ui.rs`): new "Profiles" section with "New tab with profile..." and "Switch profile..." buttons via `HitAction::PaletteCommand(String)`; new `Msg.profiles` EN/FA strings.
   - **Remaining:** add profile JSON roundtrip + OSC 50 tests; verify all profile fields (shell/command/env/font/cursor/scrollback) apply when spawning.

2. **Task 6.2 — Broadcast Input (implemented, tests pending)**
   - `BroadcastMode { Off, CurrentGroupPanes, AllTabs, Custom(HashSet<usize>) }` + `App.broadcast`; helper `broadcast_target_indices` filters `read_only == false && pty.is_some()`; `send_active` fans out to all targeted PTY ids.
   - Palette `toggle_broadcast`; toolbar amber "BROADCAST" pill (`HitAction::BroadcastToggle` immediately sets `Off`) and 2px amber border around participating panes (`draw_pane_chromes`).
   - **Remaining:** tests for fan-out and read-only/no-PTY skip.

3. **Task 6.3 — Monitors + Android Bell (implemented, tests pending)**
   - `Tab` monitor fields: `monitor_activity`, `monitor_silence_secs`, `monitor_finish`, `last_output_at`, `silence_notified`, `has_unread_activity`, `has_bell_badge`, `bell_flash_until`, `seen_shell_marks`.
   - `process_tab_effects`: detects new OSC 133 `D` marks for `monitor_finish` (toast + Android notification with exit code); `on_tab_bell`: badge for inactive tab, 120ms visual flash for active tab, Android `trigger_bell(mode)`, background notification "Bell in <title>".
   - `drain_pty_events`: on `PtyEvent::Data` resets `last_output_at` / `silence_notified`; sets `has_unread_activity` and posts activity notification for inactive monitored tabs.
   - `about_to_wait`: silence monitor (`silence_due` helper) sets `silence_notified`, shows toast and posts "Tab '<title>' has been silent for Ns" notification; schedules wake deadlines; bell-flash expiry clears and redraws.
   - `crates/darky-app/src/android.rs`: `trigger_bell(BellMode)` JNI wrapper. `packaging/android/.../DarkyActivity.java`: `triggerBell(int)` (haptic: `VibrationEffect.createOneShot(25, DEFAULT_AMPLITUDE)` via VibratorManager/Vibrator; audible: `ToneGenerator(STREAM_NOTIFICATION, 60).startTone(TONE_PROP_BEEP, 80)`). `AndroidManifest.xml`: added `VIBRATE` permission.
   - UI: colored tab status dots (amber bell / blue activity / purple silence) + lock icon for read-only; active-tab 12% accent bell flash overlay.
   - **Remaining:** monitor/bell tests; Android target compile + APK rebuild (not run since edits).

4. **Task 6.4 — Read-Only / Names & Colors / Flow Control (implemented, tests pending)**
   - `Tab.read_only`, `custom_title`, `tab_color: Option<Rgb>`, `flow_paused`.
   - `send_active` drops writes to read-only tabs (keyboard/IME/paste all route through it) and toasts "Tab is Read-Only"; `broadcast_target_indices` also excludes read-only panes.
   - Flow control: `PtyManager::flow_control_enabled` (`#[cfg(unix)]`, `tcgetattr` IXON), `flow_control_transition`; Ctrl+S sets `flow_paused` and shows a dismissible banner "Output paused by Ctrl+S — Tap to resume (Ctrl+Q)" (`HitAction::FlowResume` clears and writes `0x11`); Ctrl+Q clears it.
   - Palette actions `toggle_read_only`, `rename_tab`, `set_tab_color`, `close_other_tabs`, `detach_pane_to_tab`; rename modal uses `Msg.rename_tab_placeholder`; custom titles used by `tab_display_title` in tabs/notifications; tab color bar drawn in tab chip.
   - **Remaining:** tests for read-only drop, flow banner show/clear, rename/color; double-check all write paths.

5. **Phase 7 groundwork only (not complete)**
   - `darky-render/src/theme.rs`: `Config.word_chars` (default `_-./\:@~`, JSON `wordChars`) and `Config.scrollback_lines` (default 10000, JSON `scrollbackLines`), serialize/deserialize + updated theme test.
   - `darky-app/src/lib.rs`: `SelectionMode { Linear, Block }`, `Selection.mode`, Block extraction in `selection_text_for`, word-char helpers using `config.word_chars`, constructors updated.
   - `i18n.rs`: palette labels added (EN/FA) for Phase 7/8 ids (`toggle_pane_zoom`, `equalize_splits`, `rotate_split`, `swap_pane_next`, `toggle_block_selection`, `hints`, `export_txt`, `export_html`, `snippets`, `ssh_manager`, `unicode_picker`), but most of those ids are **not yet** in `PALETTE_COMMANDS`/keybindings and have no implementation.
   - **Not yet implemented:** 7.1 zoom/equalize/rotate/swap (`zoomed_groups` field exists but `compute_pane_rects` ignores it; `SplitNode` lacks methods); 7.2 Block UI rendering / Ctrl+Alt+Drag / mobile "Block" chip; 7.3 `hints.rs` + overlay + long-press context actions; 7.4 cross-wrap/whole-word search (field `search_whole_word` exists but unused), 20k cap, `config.scrollback_lines` (constant `SCROLLBACK_LINES` still used as fallback), `export_scrollback` TXT/HTML.

### ⚠️ Known warnings / cleanup items
- `cargo check --offline --workspace` reports unused import `save_profiles_to`, unused field `search_whole_word`, and dead code `DEFAULT_WORD_CHARS` / `is_word_char` / `word_selection_at` (helpers awaiting Phase 7 wiring).
- Existing baseline dirty files remain untouched; new/modified files in this session include `Cargo.lock`, `HANDOFF.md`, `DARKY_ANDROID_AUDIT_AND_ROADMAP.md`, `crates/darky-core/Cargo.toml`, `crates/darky-core/src/lib.rs`, `crates/darky-core/src/profiles.rs` (new), `crates/darky-core/src/pty.rs`, `crates/darky-app/src/{android.rs,i18n.rs,lib.rs,ui.rs}`, `crates/darky-render/src/theme.rs`, `crates/darky-term/src/{lib.rs,terminal.rs}`, `crates/darky-term/tests/emulator.rs`, `packaging/android/AndroidManifest.xml`, `packaging/android/src/dev/darky/darky/DarkyActivity.java`.

### ▶️ Next steps when resuming
1. Run `~/.cargo/bin/cargo test --offline --workspace`; add the Phase 6 acceptance tests (profiles roundtrip/OSC 50, broadcast fan-out/read-only skip, monitor triggers, read-only writes, flow banner show/clear).
2. Finish Phase 7 (7.1–7.4), Phase 8 (snippets/SSH + Unicode picker), Phase 9 (rc IPC/Intent bridge, share/pick/ZModem/OSC 22/10t, 3-page keybar + key release), then Phase 10 verification gate (`cargo test --workspace`, Android `cargo check` for `x86_64-linux-android` & `aarch64-linux-android`, hook syntax checks, `darky.c` build, APK build with `scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk`).

---

## 📌 Phase 5 Update — Tasks 5.1 & 5.2 (OSC 133 hooks, exit-code gutter & output actions) — December 23, 2026

**Overall status:** Phase 5 is complete. The bundled Debian guest hooks now emit OSC 7 plus full OSC 133 `A/B/C/D;<exit_code>` markers, `darky-term` preserves per-mark exit codes, and the UI draws prompt separators / exit-code gutter pills plus palette/keybinding output actions. Latest verification: `~/.cargo/bin/cargo test --offline --workspace` all pass (darky-app: 75, darky-core: 12, darky-render: 30, darky-term: 6 unit + 86 emulator); `cargo check --offline --lib -p darky` for `x86_64-linux-android` and `aarch64-linux-android` succeeded; hook scripts passed `bash -n`/`sh -n`/`fish -n`; debug APK built with `bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk`. No commit/push/download/upload was performed, and previously dirty files were preserved.

### ✅ Completed in this part

1. **Task 5.1 — OSC 133 hooks & `ShellMark` exit codes**
   - `crates/darky-app/src/android.rs`: upgraded `OSC7_SH` (bash DEBUG trap + PROMPT_COMMAND), `OSC7_ZSH`, `OSC7_FISH`, and the zsh hook embedded in `DPKG_HOOK_SH` to emit OSC 7 (CWD) and full OSC 133 markers (`A` prompt start, `B` command start, `C` output start, `D;<status>` command finished) with an idempotent zsh hook guard.
   - `crates/darky-term/src/terminal.rs` + `lib.rs`: added exported `ShellMark { kind, abs_row, exit_code }`; `shell_marks()` now returns `&[ShellMark]`; OSC 133 parsing keeps `D;<exit_code>` (tolerating extra parameters and legacy `D`), and reflow/ED3/trim/clear paths update `abs_row` and retain exit codes.
   - Tests: `shell_integration_marks_track_prompt_command_and_output` updated and `shell_integration_keeps_nonzero_exit_code` added (`D;127`, legacy `D`, extra parameters).

2. **Task 5.2 — Exit-code gutter, separators & output actions**
   - `crates/darky-app/src/ui.rs`: added `PromptGutter` states (`Running`/`Success`/`Failure`), `prompt_gutter_state`, `prompt_gutter_color`, and `draw_prompt_gutter`. The terminal view draws a subtle 1px horizontal separator above each visible `A` prompt and a 3px rounded gutter pill in the left padding (green for exit 0, red for non-zero, theme accent while running).
   - `crates/darky-app/src/lib.rs`: added palette commands and shortcut handling for `copy_last_output` (latest `C`–`D` block via `selection_text_for` + toast), `jump_prev_error` / `jump_next_error` (non-zero `D` marks only), and `open_last_output_pager` (writes last output to `guest_to_host("/tmp/darky-output.txt")`, opens a split pane, and runs `less -R /tmp/darky-output.txt`).
   - Added palette labels + toast strings in EN/FA (`i18n.rs`) and new keybinding actions/defaults in `darky-render/src/theme.rs` (`Ctrl+Shift+A`, `Ctrl+Shift+PageUp`, `Ctrl+Shift+PageDown`, `Ctrl+Shift+L`).
   - Tests: `last_output_range_and_errors_follow_shell_marks`, `last_output_text_extracts_finished_command_block`, and `prompt_gutter_maps_exit_codes_and_running_state`.

### Next step
- **Phase 6 / Task 6.1:** Konsole-style profiles system + live OSC 50 profile switching, then 6.2 broadcast input, 6.3 monitors + Android bell, and 6.4 read-only mode / tab names & colors / flow-control indicator.

## 📌 Documentation Audit & Exact Task Count (HANDOFF + `DARKY_FEATURE_PARITY_BLUEPRINT.md`) — December 23, 2026

**Scope of this section:** Documentation audit and planning only; no phase or new task has been started or implemented. The blueprint source is at `/home/RooTx/Desktop/DARKY_FEATURE_PARITY_BLUEPRINT.md` (outside the repository); there is no copy of it inside the repo.

### Exact Counts

- **Blueprint total:** **30 numbered tasks** across Phases 1–9 + **1 final Phase 10 verification gate** (a verification checklist with no numbered task).
- **Phases 1–4 (complete): 15 tasks**
  - Phase 1: 5 tasks (`1.1`–`1.5`)
  - Phase 2: 3 tasks (`2.1`–`2.3`)
  - Phase 3: 3 tasks (`3.1`–`3.3`)
  - Phase 4: 4 tasks (`4.1`–`4.4`)
- **Phases 5–9 (remaining): 13 numbered tasks** (+ Phase 10 gate)
  - Phase 5: 0 tasks (`5.1`, `5.2` complete — see top update)
  - Phase 6: 4 tasks (`6.1`–`6.4`)
  - Phase 7: 4 tasks (`7.1`–`7.4`)
  - Phase 8: 2 tasks (`8.1`, `8.2`)
  - Phase 9: 3 tasks (`9.1`–`9.3`)
- **Phase 10:** 1 final regression/verification checklist (no numbered task).
- **Remaining total:** **13 numbered tasks + the Phase 10 gate**.

> Path note: the blueprint references the legacy Java path `packaging/android/java/dev/darky/darky/DarkyActivity.java`; the actual path in the current repository is `packaging/android/src/dev/darky/darky/DarkyActivity.java`, which should be used during implementation.

### Phase 5 — Full Shell Integration (OSC 133) & Prompt Productivity (2 tasks)

- [x] **Task 5.1 — Inject OSC 133 (A/B/C/D;$?) Hooks into Bundled Debian Guest**
  - Files: `crates/darky-app/src/android.rs`, `crates/darky-term/src/terminal.rs`.
  - Upgrade the `OSC7_SH`, `OSC7_ZSH`, and `OSC7_FISH` hooks (and `DPKG_HOOK_SH` if needed) to emit both OSC 7 (CWD) and full OSC 133 markers (`A` prompt start, `B` command start, `C` output start, `D;<exit_code>` command finished).
  - In `terminal.rs`, upgrade `shell_marks` from `Vec<(char, u64)>` to `ShellMark { kind: char, abs_row: u64, exit_code: Option<i32> }` and retain `D;<exit_code>` (currently the exit code is discarded).
  - Acceptance test: `OSC 133;D;127` records and preserves the exit code, and the hooks emit A/B/C/D correctly.
  - Status: complete in the top Phase 5 update (`ShellMark` with exit codes; hooks emit OSC 7 + OSC 133 A/B/C/D).

- [x] **Task 5.2 — Exit-Code Gutter, Command Separators & Output Actions (Konsole / Kitty)**
  - Files: `crates/darky-app/src/ui.rs`, `crates/darky-app/src/lib.rs`.
  - Draw a subtle 1px horizontal separator above each `A` prompt and a 3px vertical gutter pill in the left padding next to each prompt (green for `exit_code == 0`, red for non-zero, accent while the command is still running).
  - Add Command Palette actions and shortcuts: `copy_last_output` (copy text between the most recent `C` and `D` + toast), `jump_prev_error` / `jump_next_error` (jump only to non-zero `D` marks), `open_last_output_pager` (write the last output to `$TMPDIR/darky-output.txt` and open it in a split pane with `less -R`, or share via Android).
  - Acceptance test: correct gutter color mapping and copy/jump/error/pager behavior.
  - Status: complete in the top Phase 5 update (gutter/separators, palette/keybinding output actions and tests).

### Phase 6 — Konsole Profiles, Broadcast Input, Monitors, Read-Only Mode & Bell (4 tasks)

- [x] **Task 6.1 — Konsole-Style Profiles System & OSC 50 Switching**
  - Files: `crates/darky-core/src/profiles.rs` (new), `crates/darky-term/src/terminal.rs`, `crates/darky-app/src/lib.rs`, `crates/darky-app/src/ui.rs`.
  - Define `Profile` and persist it in `~/.config/darky/profiles.json` (shell/command/initial_cwd/env/theme/font_size/cursor_style/scrollback_limit/bell_mode/tab_color).
  - Support Konsole OSC 50 (`Profile=<name>` / `SetProfile=<name>` / `colors=<theme>`) via a `ProfileChange(String)` effect applied live in `App::process_tab_effects`.
  - Add "New tab with profile..." and "Switch profile..." to the Command Palette and Settings.
  - Acceptance test: profiles file roundtrip and live profile switching via OSC 50.

- [x] **Task 6.2 — Broadcast Input (Copy Input to All Panes / All Tabs / Selected Tabs)**
  - Files: `crates/darky-app/src/lib.rs`, `crates/darky-app/src/ui.rs`.
  - Add `BroadcastMode { Off, CurrentGroupPanes, AllTabs, Custom(HashSet<usize>) }` and fan out input in `App::send_active()` to every target tab where `read_only == false` and `pty.is_some()`.
  - Draw a distinct 2px amber border around participating panes and a "BROADCAST" pill in the toolbar (tapping the pill immediately disables broadcast).
  - Acceptance test: input fan-out and skipping read-only tabs.

- [x] **Task 6.3 — Activity, Silence & Process-Finish Monitors + Android Bell System**
  - Files: `crates/darky-app/src/lib.rs`, `crates/darky-app/src/ui.rs`, `crates/darky-app/src/android.rs`, `packaging/android/src/dev/darky/darky/DarkyActivity.java`.
  - Add monitoring fields to `Tab`: `monitor_activity`, `monitor_silence_secs`, `monitor_finish`, `last_output_at`, `silence_notified`, `has_unread_activity`, `has_bell_badge`, `bell_flash_until`.
  - Fix the ignored Bell: badge on inactive tabs, 120ms visual overlay for the active tab, JNI `Vibrator.vibrate` / `ToneGenerator`, notification while backgrounded.
  - Silence alert in `about_to_wait` and command-finish notification with exit code for `monitor_finish`; colored status dots on tab chips (amber/blue/purple/lock).
  - Acceptance test: silence/activity/finish monitor triggers and the Android bell/notification path.

- [x] **Task 6.4 — Read-Only Mode, Custom Tab Names/Colors & Flow-Control (Ctrl+S) Indicator**
  - Files: `crates/darky-app/src/lib.rs`, `crates/darky-app/src/ui.rs`.
  - Add `read_only`, `custom_title`, `tab_color`, `flow_paused` to `Tab`.
  - When `read_only` is enabled, drop keyboard/IME/paste writes to that tab's PTY and show a "Tab is Read-Only" toast (scrollback/search/copy remain enabled).
  - Palette actions: `toggle_read_only`, `rename_tab`, `set_tab_color`, `close_other_tabs`, `detach_pane_to_tab`.
  - Detect Ctrl+S (`0x13`) by checking `IXON` via `tcgetattr(master_fd)`, show a dismissible "Output paused by Ctrl+S..." banner, and clear it on Ctrl+Q (`0x11`).
  - Acceptance test: dropped writes in read-only mode, flow-control banner show/clear, tab rename/color.

### Phase 7 — Kitty Layouts, Pane Zoom, Rectangular Selection, Hints Overlay & Search/Scrollback (4 tasks)

- [x] **Task 7.1 — Pane Zoom (Stack Mode), Swap, Rotate & Equalize Splits**
  - Files: `crates/darky-app/src/lib.rs`.
  - Add `zoomed_groups: HashSet<usize>` and return only the active pane from `compute_pane_rects` while zoomed (hide siblings without killing them) + a `[ZOOM]` indicator.
  - `SplitNode` methods: `equalize()` (set ratios to 0.5), `rotate_axis(tab_id)` (swap Columns/Rows), `swap_tabs(a, b)`.
  - Add `toggle_pane_zoom`, `equalize_splits`, `rotate_split`, `swap_pane_next` to `PALETTE_COMMANDS` and keybindings.
  - Acceptance test: zoom/swap/rotate/equalize without losing panes.

- [x] **Task 7.2 — Rectangular (Block) Selection & Configurable word_chars**
  - Files: `crates/darky-app/src/lib.rs`, `crates/darky-app/src/ui.rs`, `crates/darky-render/src/theme.rs`.
  - Add `SelectionMode { Linear, Block }` and `mode` to `Selection`; render Block selection using `row` and `col` bounds of the rectangle.
  - Extract Block text in `selection_text_for` as a `[c_min..=c_max]` slice per row separated by `\n`.
  - Enable via Ctrl+Alt+Drag on desktop or a "Block" chip in the mobile floating selection toolbar.
  - Replace hardcoded `is_word_char` with `config.word_chars` (default `"_-./\\:@~"`).
  - Acceptance test: Block text extraction and configurable word_chars.

- [x] **Task 7.3 — Kitty Hints Overlay & Smart Mobile Long-Press Context Sheet**
  - Files: `crates/darky-app/src/hints.rs` (new), `crates/darky-app/src/lib.rs`, `crates/darky-app/src/ui.rs`.
  - Scan the viewport (including soft-wrapped lines) for URLs, OSC 8 hyperlinks, paths, hashes (SHA-1/SHA-256), IPv4/IPv6, and non-empty lines.
  - Assign home-row labels (`a, s, d, f, ...`) and draw high-contrast badges in `FrameBuilder::draw_hints_overlay`; typing a label filters/activates a match (Enter=open/insert, Shift=copy), and touch HitActions for mobile.
  - Improve mobile long-press: if the cell is inside a URL, OSC 8 hyperlink, or OSC 133 output block, add Open URL / Select Output / Share buttons to the floating selection toolbar.
  - Acceptance test: matching and label generation for URL/path/hash and tap/type behavior.

- [x] **Task 7.4 — Enhanced Cross-Wrap Search & Configurable/Exportable Scrollback**
  - Files: `crates/darky-app/src/lib.rs`, `crates/darky-term/src/grid.rs`.
  - Cross-wrap search: group lines with `wrapped == true` before calling `Regex::find_iter` and map byte offsets back to `(abs_row, col_start, col_end)`; add a `search_whole_word` toggle and raise the match cap from 500 to 20,000.
  - Replace hardcoded `SCROLLBACK_LINES = 10_000` with `config.scrollback_lines` (including 0 = compressed zstd/lz4 ring buffer for Unlimited).
  - Add `export_scrollback` for self-contained TXT or HTML output preserving SGR/bold/italic/underline, saved to `/sdcard/Download/darky-export-<ts>.{txt,html}` or shared via Android `ACTION_SEND`.
  - Acceptance test: multi-line cross-wrap regex, whole-word search, TXT/HTML export, and configurable scrollback.

### Phase 8 — Konsole Quick Commands / SSH Manager & Kitty Unicode Picker (2 tasks)

- [x] **Task 8.1 — Quick Commands (Snippets) & SSH Manager Overlay**
  - Files: `crates/darky-core/src/snippets.rs` (new), `crates/darky-app/src/lib.rs`, `crates/darky-app/src/ui.rs`.
  - Store categorized snippets and SSH bookmarks in `~/.config/darky/snippets.json` + auto-parse (read-only) entries from `~/.ssh/config`.
  - `Snippet { name, group, command, auto_enter }`.
  - Filterable overlay using the `draw_palette` pattern, accessible from the Command Palette (`snippets`, `ssh_manager`) and mobile keybar; selecting an SSH host opens a tab/split running `ssh <host>`.
  - Acceptance test: snippet save/load and SSH config parsing.

- [x] **Task 8.2 — Unicode / Emoji / Nerd-Icon Picker (kitten unicode_input Equivalent)**
  - Files: `crates/darky-app/src/unicode_picker.rs` (new), `crates/darky-app/src/lib.rs`, `crates/darky-app/src/ui.rs`.
  - Compact searchable table of programming symbols, arrows, math operators, box/Powerline glyphs, and emoji + hex codepoint entry such as `U+2713` → `✓`.
  - Selecting a glyph writes its UTF-8 bytes directly to the active PTY or copies it in search/palette mode.
  - Acceptance test: codepoint/name search and glyph write/copy.

### Phase 9 — Remote Control IPC, File Bridge & Expanded Mobile Keybar (3 tasks)

- [x] **Task 9.1 — Unified Remote Control Protocol over `/run/darky/am.sock` + Android Intent Automation**
  - Files: `crates/darky-app/src/rc.rs` (new), `crates/darky-app/src/android.rs`, `crates/darky-app/src/lib.rs`, `packaging/android-helper/darky.c`, `packaging/android/src/dev/darky/darky/DarkyActivity.java`.
  - mpsc channel for `RcRequest`/`RcResponse` between socket workers and the App (wake via `EventLoopProxy::wake_up()` and drain in `proxy_wake_up`).
  - `darky rc <subcommand>` command + `/usr/local/bin/darky-rc` symlink with Kitty-equivalent commands: `ls`, `launch` (tab/split-right/split-down + cwd/title/profile), `send-text`, `get-text`, `focus-window`, `close-window`, `set-tab-title`, `set-font-size`, `set-colors`, `notify`, `toast`, `vibrate`.
  - Android Intent Bridge: action `dev.darky.darky.action.RUN_COMMAND` with opt-in + token/secret, handled in `DarkyActivity` and forwarded from JNI to Rust.
  - Acceptance test: JSON command roundtrip (`ls`, `launch`, `send-text`, `get-text`) and protocol framing tests.

- [x] **Task 9.2 — Android File Share/Pick (`darky share` / `darky pick-file`), ZModem Auto-Detection, OSC 22 Pointer Icon & 10t Fullscreen**
  - Files: `crates/darky-app/src/android.rs`, `packaging/android/src/dev/darky/darky/DarkyActivity.java`, `packaging/android/AndroidManifest.xml`, `crates/darky-app/src/lib.rs`.
  - Add `share <guest_path>` and `pick-file` to helper dispatch and `HELPER_SYMLINKS` (`darky-share`, `darky-pick-file`).
  - `share`: resolve with `guest_to_host()`, copy to `cacheDir/shared/`, and share via FileProvider + `Intent.ACTION_SEND` and `FLAG_GRANT_READ_URI_PERMISSION`.
  - `pick-file`: `Intent.ACTION_OPEN_DOCUMENT` in `DarkyActivity`, copy the stream to `$HOST_TMP/picked/<filename>`, and return the guest path `/tmp/picked/<filename>` over the socket.
  - Detect ZModem streams in `PtyEvent::Data` (`**\x18B00` download / `**\x18B01` upload) and bridge rz/sz to `/sdcard/Download` or pick-file with a progress toast.
  - OSC 22 Pointer Icon: parse Kitty/XTerm pointer names into `Terminal::pointer_shape` and apply on desktop and via JNI `DarkyActivity.setPointerIcon(int)` for mouse/DeX.
  - XTWINOPS `10t` Fullscreen: JNI `DarkyActivity.setImmersiveFullscreen(boolean)` using `WindowInsetsController` (API 30+) / `SYSTEM_UI_FLAG_IMMERSIVE_STICKY` (API 28–29).
  - Acceptance test: helper share/pick roundtrip, ZModem detection, OSC 22 parsing, and 10t fullscreen.

- [x] **Task 9.3 — Swipeable 3-Page Mobile Keybar & Virtual Key-Release Synthesis**
  - Files: `crates/darky-app/src/ui.rs`, `crates/darky-app/src/lib.rs`.
  - Add `mobile_keybar_page: u8` (0..=2) to `UiState` with horizontal swipe across `layout.keybar` and a small page switcher button:
    - Page 0 (Core): Esc, Ctrl, Alt, Tab, ←, ↑, ↓, →, Copy, Paste, Kbd
    - Page 1 (Navigation & Shell Symbols): Home, End, PgUp, PgDn, Del, Ins, `|`, `/`, `~`, `-`, `•••`
    - Page 2 (Function & Productivity): F1–F6 (or F1–F12 toggle), Super, Hints, Zoom, Bcast, RO
  - Support Long-Press Latch Lock for Ctrl/Alt (tap = one-shot, double-tap or hold = sticky until the next tap).
  - When `(kitty_flags & KITTY_KB_REPORT_EVENTS) != 0`, the virtual keybar emits both `KeyEventType::Press` and `KeyEventType::Release`.
  - Acceptance test: swipe/page change and press+release emission in report-events mode.

### Phase 10 — Agent Verification & Test Checklist (1 final gate, no numbered task)

- [x] **Final Verification Gate** (per blueprint section 4) — **complete for host verification, x86_64 APK/rootfs package gate, and interactive API 30 emulator acceptance; hardware/API caveats and aarch64/release/CI remain open in B/C**:
  - Phases 5–8: tests for OSC 133;D;127, OSC 50 profile switching, broadcast fan-out skipping read-only tabs, silence/activity monitors, pane zoom/swap/rotate/equalize, block selection extraction, hints matching, cross-wrap/whole-word search, and TXT/HTML export.
  - Phase 9: JSON rc command roundtrip, building `darky.c` and protocol framing, APK packaging and `aapt2`/`zipalign` verification.
  - Commands: `cargo test --workspace` and `bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk`.
  - Also check GLES/Naga validation and platform invariants (no Gradle/Java UI, non-root proot, path translation via `guest_to_host`/`host_to_guest`).

**Audit summary:** at the initial audit **15 numbered tasks** (Phases 5–9) and **1 Phase 10 verification gate** remained. After the Phase 5 update above, **13 numbered tasks** (Phases 6–9) and the Phase 10 verification gate remained. As of the Phase 6–9 checkpoint, the **13 numbered tasks are implemented/host-tested**; as of the Phase 10 update at the top, the Debian `lrzsz` staging blocker is resolved with owner approval, the x86_64 APK is built and package-verified, and an emulator smoke pass succeeded; as of the latest Phase 10 interactive acceptance section above, the full interactive API 30 emulator acceptance pass is complete (including the JNI static load fix, selection-toolbar wrap, block long-press mode fix, and `monitor_silence` palette command), with only hardware/API caveats (OSC 22 pointer appearance, Android 13+ notification runtime prompt) and arm64 hardware validation/release signing/CI remaining; the aarch64 debug APK is now built and package-verified.

---

## 📌 Phase 4 Update — Tasks 4.2, 4.3 & 4.4 (Fallback fonts / BiDi / Background + Kawase blur) — December 23, 2026

**Overall status:** Phase 4 is complete. Android fallback fonts load from `/system/fonts` and vendor directories with size/count caps, multi-word Persian text is reordered at line level via BiDi, and the background image renders with two-pass Kawase blur. Latest verification: `~/.cargo/bin/cargo test --offline --workspace` all pass (darky: 72, darky-render: 30, darky-core: 12, darky-term: 6 unit + 85 emulator); `cargo check --offline --lib -p darky` for `x86_64-linux-android` and `aarch64-linux-android` succeeded; debug APK built with `scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk`. No commit/push/download/upload was performed, and previously dirty files were preserved.

### ✅ Completed in this part

1. **`crates/darky-render/src/fonts.rs` (new) and `renderer.rs`**
   - `ANDROID_FONT_DIRS`: `/system/fonts`, `/system_ext/fonts`, `/product/fonts`, `/vendor/fonts`, `/odm/fonts`.
   - Extension filter (`ttf/otf/ttc/otc`), reject symlinks/empty files, caps of 48MiB per file, 96MiB total and 32 files, priority ordering: Emoji → CJK/Droid/Fallback → Nerd/Symbol/Powerline → Arabic/Naskh/Vazir → others.
   - `OrderedFallback` (the `Fallback` trait in cosmic-text) feeds fallback families to the shaping engine in order: Vazirmatn, Emoji, CJK, Nerd/Symbol, Arabic, and the rest.
   - `android_font_system()` loads embedded fonts (JetBrains Mono + Vazirmatn), adds system fonts, and constructs `FontSystem::new_with_locale_and_db_and_fallback`; `renderer::create_font_system()` uses it on Android.
   - Added `unicode-script = "0.5"` dependency to `darky-render`.

2. **BiDi in `crates/darky-app/src/ui.rs`**
   - Added `unicode-bidi = "0.3"` dependency to `darky-app`.
   - `rtl_run_mask()` detects line direction with `BidiInfo`; it groups RTL letters, digits, internal spaces, and adjacent punctuation into one `RunKind::Rtl` run while keeping strong LTR letters or leading/trailing spaces separate.
   - `draw_terminal` computes the mask at each line level, and cells inside the run (including spaces) are shaped in the same run so Persian words do not get reordered.
   - Three new tests for multi-word RTL phrases, LTR prefixes/suffixes, and hidden digits/punctuation/spacers.

3. **Background and Kawase blur**
   - `Config` in `theme.rs`: fields `background_image` (`backgroundImage`) and `background_blur` (`backgroundBlur` clamped to `0..=1`), serialize/deserialize, and roundtrip tests.
   - `KAWASE_WGSL` (two-pass down/up) and `BACKGROUND_WGSL` (cover crop, rounded-corner mask, premultiplied output) shaders in `shaders.rs` with naga 30 validation tests.
   - `renderer.rs`: `upload_background` with generation cache, `clear_background`, blur texture chain up to 6 levels, `background`/`kawase_down`/`kawase_up` pipelines, running blur passes before the offscreen pass and drawing the background behind quads.
   - `darky-app`: `decode_background_png` with max dimension 8192 and 64MiB cap, `sync_background()` on config path change, upload/free RAM after upload, support for rendering the background on an opaque surface with quad opacity, "Background dim" slider in settings, and EN/FA strings.
   - New tests: blur levels and Kawase chain dimensions, and background PNG decoding.

### Next step
- **Phase 5:** OSC 133 hooks, exit-code gutter, and output actions (per the previous `HANDOFF.md`).

---

## 📌 Phase 4 Update — Task 4.1 (Procedural GPU glyphs + Sine Undercurl) — December 23, 2026

**Overall status:** Task 4.1 is complete. Box-Drawing, Block Elements, Braille, Powerline, and Smooth Sine Undercurl now render procedurally in the quad shader on the GPU and are font-independent. Latest verification: `~/.cargo/bin/cargo test --offline --workspace` all pass; `cargo check --offline --lib -p darky` for `x86_64-linux-android` and `aarch64-linux-android` succeeded; debug APK built with `scripts/build-android.sh`. No commit/push/download/upload was performed, and previously dirty files were preserved.

### ✅ Completed in this part

1. **`crates/darky-render/src/procedural.rs` (new)**
   - `ProceduralKind` (`BoxDrawing`/`Block`/`Braille`/`Powerline`/`Undercurl`) and `ProceduralGlyph`.
   - Classification of ranges `U+2500..=U+257F` (Box Drawing), `U+2580..=U+259F` (Block Elements), `U+2800..=U+28FF` (Braille), and `U+E0B0..=U+E0B3` (Powerline).
   - 128-entry descriptor table for light/heavy/double arms and dash counts (no font required).

2. **`crates/darky-render/src/scene.rs` and `lib.rs`**
   - Added `procedural` and `pattern` fields to `Quad`, plus the builder `Quad::procedural(kind, pattern)`.
   - Exported `procedural_glyph`, `undercurl_pattern`, `ProceduralKind`, and `ProceduralGlyph`.

3. **`crates/darky-render/src/renderer.rs`**
   - Added `pattern: [f32; 4]` to `QuadInstance`, a new vertex attribute (`offset 80`, location 6), and kind transfer in `params.w`.

4. **`crates/darky-render/src/shaders.rs`**
   - Rewrote `QUAD_WGSL` to support procedural kinds:
     - **Box Drawing:** light/heavy/double lines with correct corner joins, double/triple/quadruple dashes, rounded arcs `U+256D..=U+2570`, and diagonals `U+2571..=U+2573`.
     - **Block Elements:** half blocks, one-eighth/one-quarter/three-quarter/seven-eighth blocks, quadrants, and shades with alpha 0.25/0.5/0.75.
     - **Braille:** 8 dots using the standard bit map U+2800..U+28FF with anti-aliasing.
     - **Powerline:** solid right/left triangles (`E0B0`/`E0B2`) and outlines (`E0B1`/`E0B3`).
     - **Undercurl:** continuous anti-aliased sine wave with slope correction instead of broken segments.
   - New tests: validate all shaders with `wgpu::naga` (parse + validate) and verify procedural paths exist.

5. **`crates/darky-app/src/ui.rs`**
   - In `draw_terminal`, procedural cells are detected before text and drawn as quads on the GPU; fg/selection/reverse/dim colors and block cursor are preserved, and cell clip is applied.
   - `UnderlineStyle::Curly` now generates a single procedural sine undercurl clipped to the row.

### Tests and final verification
- `~/.cargo/bin/cargo test --offline --workspace` → all pass (darky-render: 24 tests including 3 procedural tests, 2 shader tests, 1 renderer test, and 1 scene test).
- `~/.cargo/bin/cargo check --offline --lib -p darky --target x86_64-linux-android` → succeeded.
- `~/.cargo/bin/cargo check --offline --lib -p darky --target aarch64-linux-android` → succeeded.
- `bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` → APK built.

### Next step
- **Phase 4 / Task 4.2:** Android fallback fonts (Nerd Font/Emoji/CJK/`/system/fonts`), then Task 4.3 BiDi and Task 4.4 background/Kawase blur.

---

## 📌 Phase 2 Update (Sixel + Kitty Graphics) — December 23, 2026

**Overall status:** Phase 2 (Sixel + Kitty Graphics) and Phase 3 (Tasks 3.1–3.3) are complete; UI rendering for placeholder/relative placement and all Phase 2 integration tests were added and pass. Latest verification: `~/.cargo/bin/cargo test --offline --workspace` all pass; `cargo check --offline --lib -p darky` for `x86_64-linux-android` and `aarch64-linux-android` succeeded; debug APK built with `scripts/build-android.sh`. No commit/push/download/upload was performed, and previously dirty files were preserved.

### ✅ Completed in this part

1. **`crates/darky-term/Cargo.toml`**
   - Added the `flate2 = { version = "1", default-features = false, features = ["rust_backend"] }` dependency (offline-compatible).

2. **`crates/darky-term/src/lib.rs`**
   - Added the `sixel` and `placeholder` modules and exports:
     `SixelImage`, `decode_sixel`, `PlaceholderInfo`, `PlaceholderCell`, `decode_placeholder_cell`, `decode_placeholder_cell_in_run`, and animation/placement exports.

3. **`crates/darky-term/src/sixel.rs`**
   - Sixel decoder (`Pa/Pb/Ph` parameters, raster attributes `"`, RGB `#Pc;2;r;g;b` and HLS `#Pc;1;h;l;s`, RLE `!Pn<ch>`, `$`, `-`, bitmask, transparent/opaque background, dimension cap 4096 and 64MiB).
   - Fixed an important color parser bug (missing `;` after mode).
   - Added/fixed unit tests for RGB/RLE/transparency, HLS/opaque background, and raster attributes/size cap; they pass.

4. **`crates/darky-term/src/placeholder.rs`**
   - Preserved the 297-entry diacritic table.
   - Decoding `U+10EEEE` by extracting image id from fg, placement id from underline, and row/col/MSB from diacritics.
   - Implemented `PlaceholderCell` and `decode_placeholder_cell_in_run` for inheritance rules from the previous cell (omitting row/col/MSB and color/column conditions).
   - Added unit tests for basic decoding and inheritance; they pass.

5. **`crates/darky-term/src/terminal.rs`**
   - Handle DCS Sixel (`...q...`) in `dcs_dispatch` and add raw placement via `graphics.insert_raw_placement`.
   - Update the cursor respecting `?8452` (`sixel_scrolling=false`: move to the line below the image, scrolling if needed; `true`: right of the image on the last line).
   - Add `b'S'` in `csi_private` for XTSMGRAPHICS: `CSI ? 1 ... S` replies `\x1b[?1;0;256S` and `CSI ? 2 ... S` replies with geometry using `screen_px`.

6. **`crates/darky-term/src/kitty_graphics.rs`**
   - External reads `t=f`/`t=t`/`t=s` with mock `path_resolver` hook, `tty-graphics-protocol` check for `t=t`, validation of `t=s` names, canonicalize/regular-file check/sandboxing host paths to allowed roots (`/tmp`, `/dev/shm`, `/root`, `/sdcard`, `$HOME`/TMPDIR and Android envs), temp-file cleanup after successful read, support for `S=`/`O=`.
   - `o=z` via `ZlibDecoder` with `MAX_IMAGE_BYTES` output cap to defend against zip bombs.
   - Relative placements: fixed `P`/`Q` (previously swapped), disabled cursor movement for relative placements, validated parent/cycle/depth, and cascaded deletion of children in `prune_orphan_relatives`.
   - Delete selectors `a/A`, `i/I`, `n/N`, `p/P`, `q/Q`, `r/R`, `x/X`, `y/Y`, `z/Z`, `f/F`, `c/C` with virtual placement behavior per local docs, and only freeing uppercase when the image has no other placement.
   - Animation rewrite:
     - Added public fields `root_pixels`, `root_gap_ms`, `displayed_frame`, `loading_next_tick` to `Image` (to preserve the root frame and manage loading state).
     - `a=f` with rectangle support (`x,y,w,h`), `X` compose mode, `Y` RGBA background, `c` source frame, `r` edit frame, `z` gap (including negative gapless).
     - `a=a` with `s=1/2/3`, `v`, `c`, `r+z`, and state `Stopped/Loading/Running`.
     - `a=c` with source/dest frame, `w,h,X,Y,x,y,C`, bounds checks and overlap handling.
     - `advance_animations(now)` and `next_animation_deadline()`.
   - Note: the new `Image` fields required updating `Image` literals in the app as well (below).

7. **`crates/darky-core/src/pty.rs` and `crates/darky-app/src/android.rs`**
   - Create `<host_tmp>/shm` with mode `0o700` in the Android environment.
   - Add `dev/shm` to `apply_runtime_overrides`.
   - Bind-mount `<host_tmp>/shm` to `/dev/shm` in `android_guest_bind_args`.
   - Map `/dev/shm` to `<host_tmp>/shm` in `guest_to_host`.

8. **`crates/darky-app/src/lib.rs`**
   - Set `terminal.graphics.path_resolver = Some(Box::new(|path| Some(darky_core::pty::guest_to_host(path))))` when creating a tab.
   - In `about_to_wait`: call `advance_animations(now)` for all tabs, request redraw on change, and add `next_animation_deadline()` to `wake`.
   - Update `Image` literals (along with `crates/darky-app/src/icons.rs`) for the new animation fields.

### ✅ Phase 2 Completion (UI rendering + integration tests)

1. **UI rendering in `crates/darky-app/src/ui.rs`:**
   - `FrameBuilder::draw_terminal` now calls `collect_placeholders` + `resolve_placement_origin`: relative placements resolve recursively against their parent (including a virtual parent based on the minimum placeholder position).
   - Scan `U+10EEEE` cells with `decode_placeholder_cell_in_run` and inheritance; contiguous cells with exact UV merge in `ImageDraw`.
   - `placement.virtual_placeholder` is skipped from direct drawing and placeholder cells are excluded from regular text/underline rendering.

2. **Phase 2 tests in `crates/darky-term/tests/emulator.rs`:**
   - `sixel_decodes_to_placement_and_reports_xtsmgraphics`
   - `kitty_external_file_and_shm_transmit_with_mock_resolver` (including traversal rejection and temp-file/shm unlink)
   - `kitty_zlib_payload_decodes_and_rejects_bad_stream`
   - `kitty_animation_frames_advance_with_gap`
   - `kitty_unicode_placeholders_and_relative_placements`
   - `kitty_png_grayscale_quota_enforced` and other delete/crop/scope tests.

3. **Final review and cleanup (executed):**
   - `~/.cargo/bin/cargo test --offline --workspace` → all pass (darky-term: 85 emulator tests).
   - `~/.cargo/bin/cargo check --offline --lib -p darky --target x86_64-linux-android` → succeeded.
   - `~/.cargo/bin/cargo check --offline --lib -p darky --target aarch64-linux-android` → succeeded.
   - `bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` → APK built and signed.
   - Cleared unused import/dead_code warnings in `darky-app`.
   - Preserved dirty state and did not commit/push without explicit user permission.

---

## Phase 3 (Tasks 3.1 / 3.2 / 3.3) — Complete

**Overall blueprint status:** Phases 1, 2, and 3 are complete. Phases 4–10 (Tasks 4.1–9.3 and the final Phase 10 checklist) were not yet implemented, and the next step was Task 4.1.

### Task 3.1 — Kitty keyboard
- Implemented the full Kitty keyboard protocol with canonical forms (Final/Tilde, special F3, `:event` report-events, modifier lock, media/menu/print keys) in `darky-term`.
- `named_to_kitty(key, location)` distinguishes left/right; App `handle_key` sends modifier-only keys in `KITTY_KB_ALL_KEYS` mode.

### Task 3.2 — OSC 52 read / buffers / OSC 5522 MIME clipboard
- `darky-term`: `ClipboardRequest::{Write,Read}` and `MimeClipboardRequest::{Write,Read}`, OSC 52 parsing with sanitized targets (`c p s 0..7`) and queue/size caps, and OSC 5522 parsing (`write/read/wdata/rdata`, chunking with `len`/`f`/`data=`, MIME).
- `darky-render::theme::Config`: added `osc52_read_policy` (`off` default / `ask` / `on`) with serialize/deserialize (`osc52ReadPolicy`).
- `darky-app`: `virtual_primary`, `cut_buffers[8]`, `mime_clipboard`, route `c` to the system clipboard, `p/s` to virtual PRIMARY, `0..7` to cut buffers; off/ask/on read policy and sending `OSC 52`/`OSC 5522 rdata` replies to the PTY; clipboard-read confirmation modal + settings row + EN/FA strings.
- Android: `DarkyClipboardProvider` (read-only ContentProvider for `clip.png`), provider registration in the manifest, `DarkyActivity.clipboardStoreImage(byte[])`, and JNI wrapper `android::clipboard_store_image`.

### Task 3.3 — OSC 66 & Full OSC 99
- `darky-term`: added `TextScaleMeta` and `Cell::scale_meta` field; OSC 66 parsing (`s/w/n/d/v/h`), allocating a `span_cols x span_rows` block at the cursor, origin cell + covering spacer cells, advancing the cursor, and normalize/reflow compatibility.
- `darky-app/ui.rs`: render origin cells with `font_size = font_px * (scale*num/den)`, horizontal/vertical alignment, and clipping to the multi-cell rectangle.
- Full OSC 99: `e=1` base64, `u=0|1|2`, `a=focus|report`, `c=1`, `o=always|unfocused|invisible`, `p=close/alive/?`, capability reply for `p=?`, and `NotificationEvent` with metadata (backward-compatible with `take_notifications`).
- App: filter occasions based on focus, map notification id to tab, `notification_clicked` focuses the tab and writes `\x1b]99;i={id};\x1b\\` to the PTY.
- Android: `darky_msg_low/default/high` channels, Intent extra for notification id, `DarkyActivity.nativeOnNotificationClicked(String)`, and Rust JNI export with thread-safe queue + proxy wake; `postSessionNotificationRich`.

### Tests
- `~/.cargo/bin/cargo test --offline --workspace` → all pass (darky-term: 85 emulator tests, darky: 68 tests).
- `~/.cargo/bin/cargo check --offline --lib -p darky --target x86_64-linux-android` → succeeded.
- `~/.cargo/bin/cargo check --offline --lib -p darky --target aarch64-linux-android` → succeeded.
- `bash scripts/build-android.sh --target x86_64-linux-android --out /tmp/darky-debug.apk` → APK built and signed.

### Remaining Work (Phases 4–10) — Exact Task Count

- **Phase 4:** Complete — Tasks 4.1, 4.2, 4.3, and 4.4 (4 tasks).
- **Phase 5:** 2 tasks remaining — 5.1 (OSC 133 hooks), 5.2 (exit-code gutter, command separators, and output actions).
- **Phase 6:** 4 tasks remaining — 6.1 (profiles/OSC 50), 6.2 (broadcast input), 6.3 (monitors + Android bell), 6.4 (read-only / tab names+colors / flow-control).
- **Phase 7:** 4 tasks remaining — 7.1 (pane zoom/swap/rotate/equalize), 7.2 (block selection + word_chars), 7.3 (hints overlay + long-press sheet), 7.4 (cross-wrap search + exportable scrollback).
- **Phase 8:** 2 tasks remaining — 8.1 (quick commands/SSH manager), 8.2 (unicode/emoji picker).
- **Phase 9:** 3 tasks remaining — 9.1 (remote control protocol/Intent bridge), 9.2 (file share/pick + ZModem + OSC 22 + 10t), 9.3 (swipeable 3-page keybar + key release synthesis).
- **Phase 10:** 1 final regression/verification gate (no numbered task).

**Remaining total per `DARKY_FEATURE_PARITY_BLUEPRINT.md`:** 15 numbered tasks (Phases 5–9) + the final Phase 10 gate. Full details for each task are in the "Documentation Audit & Exact Task Count" section at the top of this file.

**Preserved rules:** No commit/push/download/upload without explicit user permission; dirty state preserved; GLES/Naga 30 and no Gradle/Java UI adhered to.
