---
name: darky-security
description: Security architecture, trust boundaries, storage rules, supply-chain policy, rootfs CVE process and deferred security work for Darky Android.
---

# Darky Android security rules

Use this when changing Android IPC/storage, terminal escape handling, guest
rootfs staging, supply chain, release workflows or unsafe code.

## Trust model

- `proot` is a compatibility layer, **not a security sandbox**. The guest shares
  the Android app UID and can use helper commands and app-private paths.
- Helper policy, foreground gates, rate limits and OSC 52 controls are defense
  against accidental or malicious guest scripts, not a boundary against
  untrusted guest code.
- Isolating untrusted guest code requires AVF/VM or a separate UID/service
  with capability-scoped IPC; that is deferred.
- CodeQL, fuzzing, sanitizers and Miri reduce risk but do not prove memory
  safety. Rooted devices, malicious keyboards/accessibility services and
  unlocked physical access are out of scope.

## Android boundaries

- **Remote control:** `RUN_COMMAND` is disabled by default; enabling creates a
  128-bit token compared in constant time. Internal notification/exit intents
  require a per-install nonce and immutable pending intents.
- **Share/pick imports:** accept only `ACTION_SEND`; consume extras once to
  avoid configuration-change replay. Cap streams at 128 MiB, text at 4 MiB and
  keep a 16 MiB free-space reserve. Write a synced `.part` file, atomically
  rename to a unique name, sanitize/clamp names to 255 UTF-8 bytes, and show a
  visible failure message.
- **`DarkyDocumentsProvider`:** exported but system-gated by
  `MANAGE_DOCUMENTS`. Canonical-path containment rejects traversal, absolute or
  unsafe names and symlink escapes. Residual TOCTOU exists between the
  canonical check and `ParcelFileDescriptor.open`; preferred hardening is
  `O_NOFOLLOW` plus `/proc/self/fd` verification with Android instrumentation
  tests. `DarkyClipboardProvider` is `exported=false` and uses per-share URI
  grants.
- **Backup/D2D:** `allowBackup="false"` plus `backup_rules.xml` and
  `data_extraction_rules.xml` exclude every backup and device-transfer domain.
- **Notifications/clipboard:** message notifications use
  `VISIBILITY_PRIVATE` with a generic public version (`Darky` / `New terminal
  notification`); the ongoing session notification has fixed public text.
  Clipboard cache clears on pause/stop; reads require foreground and the
  current OSC 52 policy. Cleartext traffic is disabled and URL schemes are
  allowlisted.
- **Guest backup/restore:** backup writes a temp archive and renames it into
  place. Restore validates zip entry paths and symlink targets, extracts to
  staging directories and swaps with a restore marker. Volatile paths are
  excluded. Concurrent guest writes are not serialized; stop guest processes
  before restore.
- **Terminal escapes:** OSC 52 writes are opt-in; reads are Off/Ask/On. Unsafe
  paste confirms. Kitty/Sixel/URI sizes are capped. ZModem requires
  confirmation with `rz -R`; notification/toast/vibration actions are
  rate-limited and honor focus/occasion filters.

## Phase 2–4 boundaries

- **URL/helper handoff (Phase 2):** the guest opens links through
  `BROWSER=/usr/local/bin/darky-open-url` (plus an `xdg-open` helper alias for
  CLIs that ignore `$BROWSER`). The OAuth-capable allowlist accepts
  `http://`, `https://`, `mailto:` and loopback callbacks; it rejects
  `file://`, `javascript:`, `intent:` and `content://`. Sensitive helper
  commands (`open-url`, `setup-storage`, `share`, `pick-file`, `storage-get`,
  `dialog`, `rc-intent-enable`, `rc-intent-disable`, `display`, `xwayland`)
  are foreground-gated, while non-sensitive commands (`toast`, `notification`,
  `battery-status`, `network-info`, `version`, `help`) remain allowed in the
  background. Every guest launch sets host `PROOT_NO_SECCOMP=1`: the shared
  launch environment and the foreground interactive shell launch wrapper both
  export it unconditionally. Proot's seccomp accelerator can corrupt guest
  heap state when combined with Android's outer application seccomp filter
  (observed with verbose media players such as mpv), while the bundled proot
  patch still rewrites legacy syscalls trapped by the outer filter using
  ptrace stops.
- **`darky-display` (Phase 3):** the compositor uses a private runtime
  directory (`0700`) and Wayland socket (`0600`), caps `wl_shm` mappings at
  512 MiB, rejects dimension/stride arithmetic overflow and checks `fstat`
  truncation both before and after mapping. `display` and `xwayland` helper
  commands (and `darky-display`/`darky-xwayland` symlinks) are
  foreground-gated; the generated MIT-MAGIC-COOKIE-1 Xauthority file is
  `0600`. XWayland is started only on explicit `xwayland start` as rootful
  `:0 -noreset -auth`, writes no cookies outside the runtime directory, and
  clears only Darky-owned stale guest `/tmp/.X0-lock` and
  `/tmp/.X11-unix/X0` on start/stop. Background guest children and foreground
  shells all run with host `PROOT_NO_SECCOMP=1`.
- **`darky-rdp` (Phase 4):** crate is `#![forbid(unsafe_code)]`. Host keys use
  mandatory TOFU SHA-256 verification before `connect_finalize` and are stored
  atomically in `known_rdp_hosts.json`. `RdpCredentials` and `SecretBuffer`
  use `Zeroizing` buffers with redacted `Debug` and are never saved to
  `session.json`. `CLIPRDR` is opt-in, text-only and foreground-gated. The
  custom `NetworkClient` rejects HTTP/HTTPS KDC proxies. `SshHost`/`RdpHost`
  parsing honors `--` option termination and validates `-L` forward specs.
  IronRDP/sspi/picky are kept current enough to stay on patched `rsa` and
  `curve25519-dalek` releases without advisory ignores in `deny.toml`.

## Unsafe code policy

- `#![forbid(unsafe_code)]` in `darky-term`, `darky-render` and `darky-rdp`;
  `darky-app` forbids unsafe on non-Android targets.
- Every `unsafe` block needs a nearby `// SAFETY:` comment with preconditions,
  bounds/lifetime argument and why the preconditions hold. Add the site to the
  audit inventory when introducing one.
- First-party Android unsafe sites are limited to the JNI bridge, helper socket
  `recv` peek and libc PTY/process-group calls. `darky-display`'s audited
  unsafe sites are confined to `shm.rs` (memfd/shared-memory syscalls and
  SCM_RIGHTS fd passing) and the poll/wake-pipe helper in `server/`. Vendored
  `glyphon` keeps two documented upstream unsafe blocks (`viewport.rs`,
  `text_render.rs`).
- CI runs Miri for `darky-term`
  (`cargo miri test -p darky-term --lib --locked`); filesystem tests there are
  marked `#[cfg_attr(miri, ignore)]`. JNI/libc/C-helper paths are covered by
  audit, tests, ASan/UBSan and dynamic device checks.
- `tests/python/test_unsafe_audit.py` guards forbids and safety comments;
  `tests/python/test_vendor_patch.py` guards the glyphon shader patch.

## Supply chain and release integrity

- `Cargo.lock` is committed and CI uses `--locked`; dependency updates come
  through Dependabot or deliberate lockfile changes.
- `cargo deny check` enforces advisories, bans, licenses and sources; document
  exceptions in `deny.toml` with rationale and expiry/review date.
- `cargo audit` runs on push/PR and weekly without advisory ignores. The
  IronRDP/sspi/picky upgrade resolved the former `RUSTSEC-2023-0071` (`rsa`
  0.10.0) and `RUSTSEC-2026-0620` (`curve25519-dalek` 5.1.1) ignores.
  `cargo-vet` (`supply-chain/config.toml`) requires an audit or reviewed
  exemption for every new/changed crate version; ratchet exemptions down over
  time.
- `vendor/glyphon` patches `src/shader.wgsl` only to drop `@invariant` for
  naga/GLES compatibility; update steps are in `vendor/glyphon/PATCH.md`.
- Third-party GitHub Actions are pinned to full commit SHAs; Dependabot opens
  grouped Cargo (monthly, minor/patch) and Actions (weekly) updates, capped at
  one open PR per ecosystem. CI runs `actionlint`, `zizmor`,
  CodeQL `security-extended`, Dependency Review (high severity on PRs) and
  weekly Scorecard.
- Releases are built only through `android-release.yml` gated by `verify.yml`,
  with a protected `release` environment, signed release artifacts, APKs +
  `SHA256SUMS`, signing certificates, CycloneDX SBOMs, Trivy reports and
  provenance/SBOM attestations. Tags must equal `v<VERSION>`; never overwrite
  an existing release.
- Rootfs staging pins the Debian base by digest and verifies archives with the
  Debian keyring; APT sources use HTTPS by default. The release cache key
  includes `VERSION` and staging scripts so each release refreshes the rootfs.
  `Check-Valid-Until=false` is allowed only for pinned image builds, never in
  the guest runtime APT config.

## Guest CVE process

For each release ABI, `android-release.yml` generates Rust and rootfs SBOMs,
validates zip paths, extracts `rootfs.zip` to a fresh directory and runs:

```sh
trivy rootfs --quiet --scanners vuln --severity HIGH,CRITICAL \
  --format json --output trivy-rootfs.json "$scan_dir"
```

- HIGH/CRITICAL findings reachable from the guest default install must be
  fixed by refreshing the Debian base/packages, or documented as accepted
  risk with CVE ID, package/version, rationale and review date.
- A newly disclosed guest CVE after publication is handled by refreshing the
  rootfs, bumping `VERSION`, publishing a new release and advisory if needed;
  never overwrite the old tag.
- The release workflow fails if the SBOM/CVE scan fails rather than publishing
  without a report. Full signing, key rotation and incident response are in
  `packaging/RELEASE.md`.

## Deferred and known trade-offs

- **Guest isolation:** AVF/Linux VM or separate UID/service is deferred until
  untrusted guest code is a supported use case.
- **Storage scope:** `MANAGE_EXTERNAL_STORAGE` remains for POSIX `/sdcard`
  compatibility; migrating the whole guest to SAF would redesign the bind
  mount model. Revisit for Play distribution or scoped-storage requirements.
- **Distribution maturity:** reproducible builds, F-Droid buildserver support,
  Play distribution, external MASVS L2 assessment and MASVS-R/obfuscation are
  future work; see `packaging/RELEASE.md`.
- **OSS-Fuzz:** five cargo-fuzz targets run weekly; upstream OSS-Fuzz
  application is optional operational work.
- **Self-verification:** `tests/mastg/` contains the reusable attacker fixture
  for dynamic cross-app checks; unit/integration tests and the fixture should
  be updated with any boundary change.
