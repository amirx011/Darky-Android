# Darky-Android — Agent Handoff Log

**Current Task:** Device-recording bugfix slice (5 reported bugs on `dev.darky.darky` v1.0.2, reference device `RF8YA05Q1YY`, Android 17/API 37, 1080×2340) — **COMPLETE**
**Next Action:** Await owner review / commit permission. No commits or pushes were made.

**Constraints held:** source edits authorized by owner; no commit/push without permission; no downloads/uploads over 50 MB (and ask before any new download); `cargo fmt --all` not run; `PATH="$HOME/.cargo/bin:$PATH"` used; temporary build/review artifacts under `/tmp/opencode` cleaned before final report; report remains untracked.

**Recording:** `/home/RooTx/Desktop/darky-test-recording-2026-12-30.mp4` (614.8 s). Work artifacts under `/tmp/opencode/review*`, `/tmp/opencode/work/` were removed after verification. `photos.7z` remains restored at `/sdcard/Download/photos.7z` (1,975,956,819 bytes).

---

## Completed Fixes

1. **`git clone` into `/sdcard` fails with `invalid index-pack output`**
   - Root cause: proot `--link2symlink` renamed the original file before `symlink()` on `/sdcard` FUSE failed, losing/corrupting source files; git's pack finalization `link(tmp_pack, pack)` then failed.
   - Fixed `proot-5.4.0/src/extension/link2symlink/link2symlink.c` to preflight/stage symlink creation before renaming/moving originals and to roll back on failure, while preserving errno. Regenerated `packaging/android-runtime/patches/proot-android-seccomp.patch` and verified byte-identical build from pristine source.
   - Bumped Android runtime revision `14` → `15` in `scripts/build-android-runtime.sh` and `scripts/android-rootfs.py`; cached aarch64 runtime rebuilt at `~/.cache/darky/android/runtime/aarch64`.

2. **IME text rollback/duplication typing URLs**
   - Added `DarkyImeTextModel.java` rolling keyboard-visible context model; `getTextBeforeCursor`/`getExtractedText` now return committed tail + composing suffix with accurate selection offsets; composing state is cleared on all other live `InputConnection`s.
   - Handled Gboard's `setComposingRegion()` URL re-composition: when a replacement composing region covers already-committed text, the stale committed suffix is backspaced once before showing the replacement (fixes `github.github.com` duplication while keeping normal backspace/retype/commit clean).
   - Added wrapped IME preedit/pending overlay planning in `ui/bidi.rs` and terminal rendering/cursor support in `ui/terminal_view/terminal.rs` + `crates/darky-term/src/terminal/state.rs`; overlay wraps across rows, honors pending-wrap cursor, and updates row style generations/caches.
   - Added Java/Rust unit tests for context model, stale connections, recompose regions, and wrapped overlay plans/cursors.

3. **`mv photos.7z /Download` lost file**
   - Added `ANDROID_ROOT_STORAGE_ALIASES` and `ensure_root_storage_aliases()` in `rootfs_util.rs`: creates absolute guest root aliases (`/Download -> /sdcard/Download`, `/DCIM`, `/Music`, etc.) only when absent and never overwriting existing guest paths or user files.
   - Wired aliases into runtime overrides, fresh install/update/restore paths, environment preparation, and storage-permission grant refresh. Added unit test `root_storage_aliases_are_created_without_clobbering_guest_entries`.

4. **Startup storage prompt / graceful limited mode**
   - Added API 30+ startup storage prompt (`AndroidStorageGrant` / `AndroidStorageContinue`), EN/FA strings, modal draw above/below guest setup rules, and input guards across IME/keyboard/pointer/touch/settings.
   - Grant opens Android All-files settings and keeps prompt visible until resume; on grant/resume the prompt closes, limited state clears, root aliases refresh, and the initial tab opens at `/sdcard`. Decline closes prompt, keeps `/root` cwd, shows limited-mode notice/status/toast, and does not re-prompt that launch.
   - Added JNI storage-state refresh/wake (`take_storage_state_changed`) on `onResume`/permission result and initial-tab deferral while prompt is unanswered.

5. **Fastfetch messy/unwrapped output + theme-colored left logo**
   - Redesigned `legacy/fastfetch.jsonc` compactly: small logo on the **left**, short kernel (`uname -r` truncated to 30 chars + `…`), CPU name only, compact disk `used / total (pct)`, circles color row; all lines fit unwrapped at ~52 columns.
   - Logo, title, keys and separator colors are generated from the active theme accent/secondary using 24-bit SGR colors (`38;2;r;g;b`) because guest fastfetch 2.40.4 rejects hex color literals. `apply_config()` syncs the generated config whenever the theme/mode changes, so colors follow dark/light variants live.
   - Seeding still only when missing and keeps mode `-rw-------`; exact-match migration upgrades untouched legacy defaults (`FASTFETCH_LEGACY_CONFIGS`, including the earlier logo-top/no-logo defaults) and preserves custom edits, comment changes, and empty files. Tests added in `integrations/tests.rs`.

6. **Settings polish: Starship theme placement + collapsible Terminal sections**
   - Moved the Starship theme selector from the Terminal tab to the Appearance tab directly below the Color theme selector, including its swatches, hint, install/save notice, dropdown overlay, and hit testing.
   - Added a shared collapsible settings card header (`SettingsSectionToggle`) with title, compact value/status summary, chevron, 36 dp+ hit target, and RTL-aware layout.
   - Terminal sections now collapse: Typography and Local display open by default; Terminal behavior, Rootfs & storage, Keep Darky alive in the background, and Remote control start collapsed. `UiState.settings_sections_open` persists while the panel is open and resets to defaults with "Reset to defaults"; content height/scroll/hit rects follow expansion state.
   - Added UI tests covering Starship selector placement/dropdown and Terminal section collapse/expand + scroll height.

---

## Verification (final state)

- `PATH="$HOME/.cargo/bin:$PATH" cargo test --workspace --locked` — passed.
- `PATH="$HOME/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --locked -- -D warnings` — passed.
- `bash tests/java/run-java-tests.sh` — 20 passed, 0 failed (including new IME tests).
- `git diff --check` — passed (`.gitattributes` keeps `*.patch` context whitespace exempt).
- Release APK rebuilt with runtime rev 15 and installed:
  `packaging/out/darky-android-release.apk` (`scripts/build-android-release.sh --target aarch64-linux-android`).
- Device checks on `RF8YA05Q1YY`:
  - Storage prompt appeared in limited state on launch; decline showed limited mode/settings status and `/root`; grant opened All-files settings; returning after grant closed prompt, created `/sdcard` initial tab, and refreshed root aliases (`ls -ld /Download /DCIM /Music` resolve to shared storage).
  - `touch /root/<probe> && mv /root/<probe> /Download/` landed in `/sdcard/Download/`.
  - `git clone file:///root/src /sdcard/<probe>` succeeded and source tree remained intact (probe cleaned).
  - Gboard URL typing: `echo github.com` rendered once (no `github.github.com`), backspace/delete/retype and Done committed cleanly; long 55-char preedit wrapped across two rows with cursor at wrapped end and collapsed correctly after backspaces.
  - `fastfetch` rendered compact, unwrapped output at ~52 columns with the logo on the left; guest config is mode `-rw-------` and seeded/synced from active theme. Switched Darky Blue Dark → Darky Teal Dark → Darky Teal Light → dark follow-system and verified logo/title/key/separator colors updated live (`#94B9F8` → `#5FE0D0` → teal-light `#0B7F75`/`#0F766E`); restored Follow system + Darky Blue Dark afterwards. Existing custom/empty preservation and legacy migration covered by Rust tests.
  - Settings polish verified on device: Appearance shows Starship theme directly below Color theme and its dropdown opens/scrolls with all palettes; Terminal shows Typography + Local display open and Terminal behavior/Rootfs & storage/Background/Remote control collapsed with summaries; expanding Terminal behavior and Rootfs & storage, then scrolling, rendered controls/buttons cleanly without overlap.

## Cleanup / Notes

- Removed device probes from `/sdcard`, `/sdcard/Download`, and guest `/root` visible tree (`/root/src` probe removed from `/root`; its hidden proot `.l2s` cache entries were moved to guest `/tmp/darky-probe-leftover` because proot hides internal `.l2s` entries from guest readdir/rm).
- Removed `/tmp/opencode/work`, `/tmp/opencode/review*`, and temporary build logs.
- Working tree changes remain uncommitted for owner review (33 modified files + new `.gitattributes`, `DarkyImeTextModel.java`, `app/storage.rs`).

## Previous Slices
- Earlier completed slices (15-item cleanup/backlog, Phase 3/4 display/RDP checks) are unchanged; see repository history for prior details.
