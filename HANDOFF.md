# Darky-Android — Agent Handoff Log

**Current Task:** Final Cleanup & Bugfix Slice (5 Remaining Bugs + 10 Backlog Items) — **ALL 15 DONE**
**Next Action:** None — stop here.

**Constraints held:** `--offline --locked` only; no network/downloads; no `cargo fmt --all`; no `git commit`; `AGENTS.md` untouched; `#![forbid(unsafe_code)]` preserved on applicable crates; `unsafe` annotated with nearby `// SAFETY:`; targeted regression tests added; touched production `.rs` files `<= 850` lines; existing dirty refactor preserved.

---

## Part A — 5 Remaining Bugs (DONE)

1. **Raw IPv6 RDP SSH Tunnel** — `crates/darky-core/src/snippets/ssh.rs` + `rdp.rs`: extracted `format_forward_host`, used by both `SshHost::rdp_tunnel_argv` and `RdpHost::ssh_forward_spec`; regression test `ssh_tunnel_accepts_bare_ipv6_forward_target` (asserts `-L 127.0.0.1:41001:[::1]:3389`).
2. **Picker `requestCode` Collision & `destinationDir` Race** — `DarkyShareBridge.java` + `DarkyActivity.java`: immutable `PickSession` in `AtomicReference<PickSession> activePick`; safe per-request `pickActivityRequestCode` (`5103..=5358`); `onActivityResult` checks session/request code and clears via `compareAndSet(session, null)`; updated `testPickRequestIdGuards` covers distinct codes, stale ids, mismatched request codes, and atomic destination clearing.
3. **Wayland `MAX_CLIPBOARD_WRITERS` Exhaustion** — `crates/darky-display/src/shm.rs` + `server/mod.rs`: added `write_owned_fd_timeout` (`O_NONBLOCK` + `poll` deadline) and used 5s timeout in `spawn_clipboard_write`; regression test `write_owned_fd_timeout_times_out_on_unread_pipe`.
4. **Wayland Burst Client Drop** — `crates/darky-display/src/server/client.rs`: `read_client` processes messages inside each read chunk before enforcing `MAX_CLIENT_READ_BUF` / `MAX_CLIENT_FD_QUEUE`; tests `valid_sync_burst_over_buffer_limit_keeps_client` and `unparseable_client_data_drops_client`.
5. **Lingering Relaunch Notification** — `DarkyNotifications.java` (`cancelRelaunch`, null-safe) + `DarkyActivity.java` (`onCreate` calls it); Java test `testRelaunchNotificationCleanup` verifies null no-op and id `1002`.

## Part B — Non-Critical Backlog (DONE)

6. **D-State `wait()` & `POLLNVAL`** — `android_guest.rs`: non-Unix `kill/wait` strictly behind `#[cfg(not(unix))]`; `dispatch.rs`: bounded `wait_after_termination` in interrupted branch returns `"package command did not exit after termination"`, disconnect mask includes `POLLNVAL`; test `disconnect_mask_includes_pollnval`, `half_closed_client_is_not_treated_as_disconnected` retained.
7. **Dedicated PNG Clipboard Executor** — `DarkyActivity.java` adds `imageClipboardExecutor` (shutdown in `onDestroy`); `DarkyClipboardBridge.clipboardStoreImage` uses it.
8. **Negative `deleteSurroundingPlan` Lengths** — `DarkyInputConnectionBase.java` clamps before/after to `>=0`; `testImeDeleteSurrounding` asserts `(-2,1,0)->{0,0,1}` and `(1,-3,0)->{0,1,0}`.
9. **Temp SHM Cleanup on Fallback Error** — `shm.rs` `create_file_backed_shm` removes path on write/flush/seek error.
10. **Kerberos UDP Tries All Addresses** — `crates/darky-rdp/src/network.rs`: `send_udp` resolves all addresses and tries each via `send_udp_to`, returning first success or last error; existing UDP transport test passes.
11. **`strip_non_code` URL Comment Bug** — `tests/python/test_unsafe_audit.py`: strips double-quoted strings before `//`; regression test `test_string_url_does_not_hide_unsafe`.
12. **Dangling Symlink Storage Check** — `storage.rs` `setup_android_storage_links` uses `symlink_metadata().is_ok()`.
13. **Runtime Package Name** — `jni_bridge/mod.rs` adds `android_package_uri()` with fallback `package:dev.darky.darky`; reused by `request_storage_permission` (`storage.rs`) and `open_app_settings`.
14. **Unique `share_file` Staging Name** — `jni_bridge/mod.rs` adds `unique_share_file_name(seq, name)` using `ATOMIC_FILE_SEQUENCE`, flat `shared/<seq>-<name>` bounded to 255 bytes without separators; test `unique_share_names_are_flat_and_bounded`.
15. **Repair Shutdown Gating** — `helper_server/mod.rs` exposes `helper_shutdown_requested()`; `environment.rs` `spawn_guest_package_repair` gates steps on `guest_setup_cancelled() || exit_requested() || helper_shutdown_requested()`.

---

## Previous Slices (still DONE)
- 9-bug slice (`darky-display`, `darky-rdp`, `darky-core`, `darky-term`).
- 10-bug Android slice (`darky-core`, `darky-app`, Java packaging).

---

## Verification (Final Cleanup Slice)
- `cargo test --workspace --offline --locked` — PASS.
- `cargo clippy --workspace --all-targets --offline --locked -- -D warnings` — PASS.
- `cargo check -p darky --target aarch64-linux-android --offline --locked` (and `--tests`) — PASS.
- `cargo check -p darky --target x86_64-linux-android --offline --locked` (and `--tests`) — PASS.
- `python3 -m unittest discover -s tests/python` — PASS (27 tests, `test_unsafe_audit.py` included).
- `bash tests/java/run-java-tests.sh` — PASS (17 passed, 0 failed).
- `git diff --check` — PASS.
- Line cap: touched production `.rs` files all `<= 850` (`shm.rs` 836, `jni_bridge/mod.rs` 821, `dispatch.rs` 736, `environment.rs` 550, `client.rs` 403, `network.rs` 258, `ssh.rs` 436, `rdp.rs` 195, `android_guest.rs` 819). Pre-existing dirty `crates/darky-app/src/i18n.rs` (1038) was not touched by this slice.
