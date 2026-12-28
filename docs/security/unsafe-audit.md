# Unsafe code audit

**Owner:** Darky maintainers
**Last reviewed:** 2026-12-29
**Scope:** all first-party Rust workspaces plus the vendored `vendor/glyphon`
patch. C helper memory safety is covered by its ASan/UBSan test suite in
`tests/c`; JNI and libc FFI cannot be checked by Miri and are covered by this
audit plus Java/Rust/dynamic tests.

## Policy

- Crates with no unsafe code enforce `#![forbid(unsafe_code)]`:
  - `crates/darky-term` (parser/terminal/Kitty/Sixel)
  - `crates/darky-render` (renderer/scene/theme)
  - `crates/darky-app` on non-Android targets
    (`#![cfg_attr(not(target_os = "android"), forbid(unsafe_code))]`)
- Every `unsafe` block must carry a `// SAFETY:` comment stating the
  preconditions, the lifetime/bounds argument, and why the preconditions hold.
- The only first-party Android `unsafe` sites are the JNI bridge, the helper
  socket `recv` peek, and libc terminal/process-group calls in `pty.rs`.
- `vendor/glyphon` has two upstream `unsafe` blocks documented below and in
  `vendor/glyphon/PATCH.md`.

## Inventory and safety arguments

### `crates/darky-core/src/pty.rs` — PTY termios and process-group signaling (owner: maintainers)

All libc calls here operate on file descriptors or process-group ids already
owned/validated by the `PtyManager` and OS; none dereference caller-controlled
memory.

| Site | Call | Preconditions / argument |
|---|---|---|
| `spawn` (after `openpty`) | `mem::zeroed::<libc::termios>`, `tcgetattr`, `tcsetattr` | `fd` comes from `pair.master.as_raw_fd()` borrowed from the live `PtyPair`. Zeroed `termios` is a valid libc struct; it is only read/mutated after `tcgetattr == 0`. `TCSANOW` writes a fully initialized termios. If the ioctl fails the code silently skips the UTF-8 preference. |
| `flow_control_enabled` | `mem::zeroed`, `tcgetattr` | `fd` is borrowed from `session.master` while `sessions` is locked. `termios` is a valid out-parameter; read only on success. |
| `utf8_input_enabled` | `mem::zeroed`, `tcgetattr` | Same as above. |
| `signal_pid_and_group` | `getpgrp`, `kill(-pid, sig)`, `kill(pid, sig)` | `pid` is checked `> 1` and `<= i32::MAX`; self and own process group are excluded before signal delivery. Signals read no memory; errors are intentionally ignored. |
| `collect_close_targets` | `getpgrp`, `tcgetpgrp` | No-pointer queries; `fd` borrowed from live `session.master`; returned ids are stored only when `> 1` and not our group. |
| `send_close_signal` | `getpgrp`, `kill` | Same validation and exclusions as `signal_pid_and_group`. |
| `close_targets_any_alive` | `kill(pid, 0)` | `pid` range-checked to fit `i32` and excludes pid 1; signal 0 only probes liveness. `EPERM` is treated as alive, other errors as not-alive. |

Residual risk: a PID can be reused between snapshot and signal delivery, and
signals can race with process exit; this is inherent to process-group cleanup
on Unix and does not affect memory safety. The PTY session locking prevents
concurrent use-after-close of `master` fds within the manager.

### `crates/darky-app/src/android/helper_server.rs` — client disconnect peek (owner: maintainers)

`client_disconnected` calls `libc::recv(fd, &mut byte, 1, MSG_PEEK | MSG_DONTWAIT)`
with `fd` from `stream.as_raw_fd()` (valid while `stream` is borrowed) and a
valid one-byte stack buffer. `MSG_PEEK` does not consume input; the return
value is interpreted with `std::io::Error::last_os_error()` and only
`WouldBlock`/`TimedOut`/`Interrupted` are treated as still-connected. The call
never produces a dangling pointer or out-of-bounds write.

### `crates/darky-app/src/android/jni_bridge.rs` — JNI raw handles (owner: maintainers)

| Site | Call | Safety argument |
|---|---|---|
| `with_activity_ref_checked` | `JavaVM::from_raw(vm_ptr)` | `AndroidApp` owns the VM pointer for the event loop lifetime; we reject null pointers before calling. `jni`'s wrapper does not take ownership, and `attach_current_thread` scopes the env borrow to the closure. |
| `with_activity_ref_checked` | `env.as_cast_raw::<JObject>(&activity_ptr)` | Pointer comes from `android-activity`'s `activity_as_ptr()` and is guaranteed valid until `MainEvent::Destroy`; we reject null before the cast. `JObject` is the correct type and the cast lifetime is confined to the closure. |
| `java_string` | `env.as_cast_raw::<JString>(&raw)` | Caller passes a live `JObject`; raw handle is rejected if null, then `as_cast_raw` validates the runtime type as `java.lang.String`. The `JString` borrow lives only for the `try_to_string` call. |

Invalid/null reference tests:
- `with_activity_ref_checked` now checks both VM and Activity pointers for null
  and returns `None` before any raw JNI cast.
- `java_string` returns `Error::NullPtr` for a null raw handle before the unsafe
  cast.
- Unit test `jni_entry_points_fail_closed_without_a_registered_activity`
  asserts all Activity entry points fail closed when no Activity is registered.
- Host Java tests (`tests/java/AndroidLayerTests.java`) cover null/absent
  `Intent`, null/mismatched notification nonce, null/empty document ids, and
  `tokensEqual(null, ...)`. Dynamic Android tests on a physical device exercise
  cross-app null/missing extras and spoofed intents.

Residual risk: JNI is inherently outside Rust's type system. The `jni` crate
performs runtime type checks on casts; Android framework object references
must not outlive their local/global scope (enforced by the `Cast` borrows and
closure scoping). Any new raw JNI cast must be added to this table.

### `vendor/glyphon` — two upstream `unsafe` blocks (owner: maintainers)

The local patch only removes `@invariant` from `src/shader.wgsl` (see
`vendor/glyphon/PATCH.md`). The vendored crate keeps two upstream unsafe sites:

- `src/viewport.rs` `Viewport::update`: creates a byte slice over the
  `#[repr(C)]` POD `Params` value and passes it to `queue.write_buffer`
  synchronously. Length is exactly `size_of::<Params>()`; the slice does not
  outlive the method call.
- `src/text_render.rs` `TextRenderer::prepare`: converts a live
  `&[GlyphVertex]` (POD, `#[repr(C)]`, no indirection) into a byte slice of
  exact `size_of_val` length for GPU buffer upload. The slice is consumed
  before `glyph_vertices` is mutated or dropped.

Both have `// SAFETY:` comments in the vendored source. A Python test
(`tests/python/test_vendor_patch.py`) guards the shader patch and Cargo patch
entry.

## Miri

- CI job `miri` in `.github/workflows/supply-chain.yml` runs on nightly with
  the `miri` component:
  `cargo miri test -p darky-term --lib --locked`.
- `darky-term` has `#![forbid(unsafe_code)]` and no FFI; its unit tests cover
  parser/terminal state, grid/reflow, Kitty graphics, Sixel, placeholders, and
  color handling.
- Unit tests that touch the host filesystem (temp file/Kitty allowlist tests in
  `kitty_graphics.rs`) are marked `#[cfg_attr(miri, ignore)]`.
- Integration tests (`crates/darky-term/tests/`) exercise filesystem/process
  behavior and are outside the Miri job; they run in normal CI, fuzz targets,
  and the Android E2E/MASTG checks.
- Miri does not validate `darky-core` libc/PTY calls, `darky-app` JNI/Android
  code, or the C helper. Those are covered by this audit, ASan/UBSan, unit
  tests, and dynamic device testing. Miri is a bug-finding aid, not a proof of
  memory safety.

## Change review checklist

When adding `unsafe` code:

1. Prefer a safe crate/wrapper; document why an unsafe call is unavoidable.
2. Add a `// SAFETY:` comment with preconditions and lifetimes.
3. Add this file to the inventory and update the owner.
4. Add a regression test where the precondition can be tested; for JNI/libc
   add an Android/dynamic check or explain why it cannot be automated.
5. Re-run `cargo test --workspace --locked`, `cargo clippy ...`, fuzzing, and
   the Miri job.
