# Darky-Android Security Roadmap

**Date:** 2026-12-28
**Scope:** Android application, Rust workspace, C helper, Debian guest rootfs, build/release pipeline, and GitHub repository settings.

## 1. Current Posture

No security program can provide an absolute guarantee. The goal is to move from a set of mostly preventive controls to a measurable security program in which every trust boundary has an owner, a control, a regression test, and a documented residual risk.

### What is already in place

- CodeQL covers Rust, C/C++, Java/Kotlin, and GitHub Actions. At the time of this review, CodeQL and the main CI workflow passed with 0 open code-scanning alerts.
- CI runs workspace tests, Clippy, `cargo audit`, host Java tests, Python tests, shell checks, Android target cross-checks, and emulator E2E.
- The C helper has host-side ASan/UBSan tests.
- Android hardening already present:
  - `RUN_COMMAND` is disabled by default and requires a random 128-bit token checked with a constant-time comparison.
  - Internal notification/exit intents use a per-process nonce.
  - `allowBackup="false"` and `usesCleartextTraffic="false"`.
  - Strict URL allowlists.
  - Kitty graphics, ZModem, and OSC 52 are constrained; unsafe paste prompts exist.
  - ZIP extraction rejects unsafe paths, entry types, and escaping symlinks.
  - The helper socket directory is `0700`, the socket is `0600`, frames are capped at 1 MiB, and I/O timeouts exist.
  - proot/talloc sources are pinned by SHA-256; the Debian base image is pinned by digest; Debian APT archives are verified with the Debian keyring; Starship downloads are pinned by SHA-256.
  - APK release builds are signed, verified with `apksigner`/`zipalign`, checked for 16 KB page alignment, and published with `SHA256SUMS`.
  - Secret scanning and push protection are enabled on the repository.

### Open gaps found during this review

1. **Android backup / device-to-device transfer:** `allowBackup="false"` is set, but there is no `dataExtractionRules`. On Android 12+, `allowBackup="false"` does not disable D2D transfer on all OEM devices, while `shared_prefs` stores the remote-control token and guest data lives in app storage.
2. **Helper clipboard access:** OSC 52 reads follow the Off/Ask/On policy, but the guest helper command `darky clipboard-get` reads the cached Android clipboard without consulting that policy. Any process inside the guest can call it while the app is running.
3. **Share import resource limits:** `DarkyActivity` is exported with an `ACTION_SEND` filter for `*/*`, and `saveSharedUri` copies the incoming stream without a size cap or free-space check. A large stream can exhaust storage or block the import worker.
4. **Repository and supply-chain governance:** Dependabot alerts/security updates are disabled, `main` has no branch protection, Actions are referenced by mutable tags/branches, and `sha_pinning_required` is disabled. `cargo audit` runs on push/PR but not on a schedule.
5. **Guest trust boundary:** `proot` is not a security sandbox. Guest processes and the Android app effectively share a UID, and any guest process can reach the helper socket. This should be an explicit part of the threat model and user documentation unless the project moves to a VM/AVF backend.

## 2. Gap Map

| Area | Open gap | Action | Phase |
|---|---|---|---|
| GitHub/CI governance | Dependabot alerts/security updates disabled; no branch protection; Actions unpinned; `cargo audit` only on push/PR | Enable alerts/security updates; add ruleset for `main`; pin Actions to full SHA and enable `sha_pinning_required`; add `zizmor`/`actionlint`; add scheduled audit | P0 |
| Backup/transfer | No `dataExtractionRules`; RC token and guest data may transfer via D2D | Add `dataExtractionRules` and `fullBackupContent` excluding all backup domains; add a manifest regression test | P0 |
| Share import | Unbounded copy in `ACTION_SEND` handling | Add a size cap, free-space check, explicit failure handling, and tests | P0 |
| Release | Signed APKs, checksums, and tag gate exist; no provenance attestation; manual debug-signed releases can be published | Add `actions/attest` for APKs; add a protected `release` environment; disallow debug-signed stable releases; publish signing-certificate fingerprint | P0/P1 |
| Helper and clipboard | `clipboard-get` bypasses the OSC 52 read policy; guest shares UID with the app | Enforce clipboard policy/foreground checks; clear cache on pause/stop; rate-limit notifications/toasts/vibration; document the trust model | P1 |
| Android IPC | Static manifest tests and self-tests exist; no cross-app dynamic abuse tests | Build a small attacker test APK and run MASTG-style scenarios on Waydroid or a real device | P1 |
| Terminal parsers | Seed-based tests exist; no coverage-guided fuzzing | Add `cargo-fuzz` targets and a weekly scheduled run | P1 |
| Unsafe/JNI/C | ~10 unsafe sites; no Miri coverage; C helper only has host ASan/UBSan | Audit every unsafe block; add `#![forbid(unsafe_code)]` where possible; run Miri on pure Rust; add JNI-wrapper tests | P1/P2 |
| Rootfs/network | APT mirrors use HTTP; rootfs cache can become stale; no CVE scan of Debian packages | Prefer HTTPS mirrors; rebuild/refresh rootfs per release; generate SBOM and scan Debian packages for CVEs | P2 |
| Rust dependencies | `cargo audit` exists; no `cargo-deny`/`cargo-vet`; local `vendor/glyphon` patch | Add `cargo-deny`; adopt `cargo-vet` incrementally; document/test the local patch | P1/P2 |
| User trust/disclosure | Only a short README section; no `SECURITY.md` or threat model | Add `SECURITY.md` and private vulnerability reporting; publish threat model, APK verification guide, privacy/data-safety notes | P0/P1 |
| Least privilege | `MANAGE_EXTERNAL_STORAGE` and legacy storage permissions | Migrate to SAF/per-directory access or document and minimize the remaining scope | P3 |

## 3. Phased Roadmap

### P0 — This week (1–3 days): close cheap, high-leverage gaps

- **GitHub governance**
  - Enable Dependabot alerts and security updates.
  - Add `.github/dependabot.yml` for `cargo` and `github-actions`.
  - Add a ruleset for `main` requiring CI and CodeQL checks and blocking force-push/deletion.
  - Pin all third-party Actions to full commit SHAs. Note that `dtolnay/rust-toolchain@stable` is a mutable ref; use a full SHA from `master` together with an explicit `toolchain` input. Set `persist-credentials: false` on checkouts where not needed.
  - Once pinned, enable the repository setting `sha_pinning_required`.
  - Add `zizmor` and/or `actionlint` to CI.
- **Security policy**
  - Add `SECURITY.md` with supported versions, in-scope/out-of-scope items, private reporting via GitHub Security Advisories, response expectations, and coordinated disclosure.
  - Enable Private Vulnerability Reporting in repository settings.
- **Backup rules**
  - Add `packaging/android/res/xml/data_extraction_rules.xml` and `backup_rules.xml` excluding all domains (`root`, `file`, `database`, `sharedpref`, `external`, `device_*`).
  - Reference both files from `AndroidManifest.xml` and extend the manifest regression test to verify them.
- **Share import limits**
  - Add a configurable size cap (e.g., 128–256 MiB), free-space check, clear user-visible failure behavior, and tests for oversized inputs.
- **Release integrity**
  - Add an `actions/attest` step for APKs with `id-token: write` and `attestations: write` scoped to the build job.
  - Publish the APK signing certificate SHA-256 fingerprint in release notes.
  - Add a protected `release` environment and prevent stable releases from being published with `allow_debug_sign`.
  - Document verification steps: `sha256sum -c SHA256SUMS`, `apksigner verify --print-certs`, and `gh attestation verify`.

### P1 — Weeks 2–4: close the main attack surface with tests

1. **Formal threat model**
   - Add `docs/security/threat-model.md` covering assets (rootfs, RC token, clipboard, `/root`, release artifacts), adversaries (malicious app, malicious terminal output, untrusted guest scripts/packages, network attackers, supply-chain attackers, backup/physical access, DoS), trust boundaries, and data flows.
   - Explicitly document that `proot` is not a security sandbox and that guest code shares the app UID.
2. **Targeted fuzzing**
   - Add a `fuzz/` directory using `cargo-fuzz` with targets for:
     - `darky-term`: arbitrary input plus resize/reset/alternate-screen sequences; invariants for cursor bounds, grid consistency, hyperlink/Kitty-image caps.
     - `helper_proto`: `decode_request`, `decode_response`, and `parse_shell_words` with frames up to 1 MiB.
     - Config parsers: keybar, snippets, SSH config, JSON config.
     - Archive/path helpers: `safe_relative_bytes`, `safe_zip_symlink_target`, backup/restore symlink rewrites.
     - ZModem scanner and Kitty graphics/base64/PNG decoding.
   - Run fuzzing on a weekly schedule rather than every PR, seed corpora from existing tests, upload corpora/artifacts, and require triage of every crash.
   - Consider applying to OSS-Fuzz once targets are stable.
3. **Miri and unsafe audit**
   - Run Miri for `darky-term` and pure helper functions; mark tests that depend on FFI/files/network with `cfg_attr(miri, ignore)`.
   - Do not treat Miri as coverage for JNI/libc/FFI. Audit each unsafe block, document preconditions/lifetimes, and add tests for null/invalid JNI references.
   - Add `#![forbid(unsafe_code)]` to crates that contain no unsafe code (e.g., `darky-term`).
4. **Dynamic Android abuse tests**
   - Build a tiny debug-signed "attacker" test APK to exercise cross-app boundaries. Run scenarios on Waydroid or a real device; do not add new AVD-based tests.
   - Verify:
     - `RUN_COMMAND` is rejected while disabled and with wrong tokens, accepted with the correct token, and old tokens are invalid after rotation; direct Activity intents are rejected.
     - Spoofed exit/notification intents without the nonce are rejected.
     - `DarkyDocumentsProvider` is inaccessible without a SAF grant; path traversal and symlink-escaping document IDs are rejected.
     - Oversized Share imports are rejected; filenames are sanitized and existing files are not overwritten.
     - `clipboard-get` respects the configured clipboard-read policy.
   - Record results in a MASTG-style checklist.
5. **Helper capability policy**
   - Make `clipboard-get` honor the OSC 52 read policy and foreground state; clear the clipboard cache on pause/stop.
   - Rate-limit notification/toast/vibration operations.
   - Gate sensitive commands such as `pick-file` and `setup-storage` behind foreground/user interaction.
   - Treat this as defense against accidental or malicious guest scripts, not as a sandbox boundary.
6. **Rust dependency policy**
   - Add `cargo-deny` with `advisories`, `bans` (wildcards/duplicates), `sources`, and `licenses` checks.
   - Add a weekly scheduled `cargo audit` run.
   - Start `cargo-vet` with documented exceptions and ratchet it over time.
   - Document and test the local `vendor/glyphon` patch.
7. **User-facing trust documentation**
   - Expand Security & Privacy into a real document: what is protected, what is not, permission rationale, network destinations, no telemetry, backup behavior, and safe update instructions.
   - Document the threat model and APK verification steps. State that guest code should be treated as having the same trust level as the app unless a VM backend is used.

### P2 — Months 2–3: continuous monitoring and deeper assurance

- **Continuous monitoring**
  - Add OSSF Scorecard, `zizmor`/`actionlint`, Dependency Review on PRs, weekly `cargo audit` and fuzzing, and consider the CodeQL `security-extended` suite after triage.
- **Release and supply chain**
  - Generate an SBOM for the Rust workspace and rootfs; add SBOM attestation.
  - Keep release credentials in a protected environment; document key backup, rotation, and incident response (key compromise, CVE, release removal/advisory).
  - If distributing through Google Play, use Play App Signing.
- **Rootfs freshness**
  - Rebuild/refresh the rootfs for each release so base packages include security updates.
  - Scan Debian packages with Trivy or Grype and track CVE remediation.
  - Prefer HTTPS Debian mirrors; review and document deliberate trade-offs such as `Check-Valid-Until=false` during build.
- **Targeted code reviews**
  - Review `DarkyDocumentsProvider` for TOCTOU between canonical-path checks and file open (consider open-then-verify via `/proc/self/fd` or `O_NOFOLLOW`-based handling).
  - Review backup/restore symlink and path races.
  - Add concurrency/race tests where practical.
- **Independent review**
  - Commission or perform an independent review of exported components, helper protocol, bootstrap extraction, and terminal parsers.
  - Perform a MASTG-based internal assessment and publish a summary.
- **Privacy**
  - Review notifications on the lock screen, logs, clipboard caching, and Intent extras for sensitive data leakage under MASVS-PRIVACY.

### P3 — Long-term / only if the threat model changes

- **Real guest isolation:** If guest code must be treated as untrusted, `proot` is insufficient. Consider AVF/Linux VM or an isolated service with capability-based helper access.
- **Least privilege:** Migrate from `MANAGE_EXTERNAL_STORAGE` to SAF/per-directory access.
- **Distribution maturity:** Work toward reproducible builds and F-Droid inclusion. For stronger assurance, consider a MASVS L2 assessment; MASVS-R/obfuscation is not a priority for an open-source project without proprietary assets.

## 4. Definition of Done

- Dependabot alerts/security updates are enabled; `main` is protected; all third-party Actions are SHA-pinned; `sha_pinning_required=true`.
- 0 open High/Critical CodeQL alerts; 0 unpatched RustSec vulnerabilities (or documented exceptions); `cargo deny check` passes.
- At least 5 fuzz targets run weekly with several hours of execution per week and zero untriaged crashes.
- Every exported component and helper command has either a dynamic/MASTG test or a documented reason why it is not exploitable.
- Stable APKs are release-signed only; attestations, certificate fingerprint, `SHA256SUMS`, and SBOM are available and verifiable.
- `SECURITY.md`, threat model, privacy/data-safety page, and APK verification guide are published.
- Every unsafe block has a documented safety argument and owner; crates without unsafe code enforce `forbid(unsafe_code)`.
- All High/Critical OSSF Scorecard checks (Token-Permissions, Dangerous-Workflow, Security-Policy, Pinned-Dependencies, SAST, Signed-Releases) are green.

## 5. Residual Risks and Non-Guarantees

- **proot is not a security boundary:** Guest code shares the app UID. Only a VM/AVF-style architecture provides real isolation.
- **No absolute memory-safety guarantee:** CodeQL, fuzzing, sanitizers, and Miri reduce risk but do not prove absence of bugs; JNI/libc/FFI require human audit and dynamic testing.
- **Compromised or rooted devices, malicious keyboards/accessibility services, and physical access** are outside the app's control.
- **Update enforcement:** Sideloaded distribution cannot force updates. Clear verification and release transparency are the practical mitigations.
- **Zero-days and supply-chain attacks** can be reduced but not eliminated.

## 6. References

- OWASP MASVS: https://mas.owasp.org/MASVS/
- OWASP MASTG: https://mas.owasp.org/MASTG/
- OWASP MASTG-BEST-0052 (restricting app components): https://mas.owasp.org/MASTG/best-practices/MASTG-BEST-0052/
- Android Security Best Practices: https://developer.android.com/privacy-and-security/security-best-practices
- Android 12 backup behavior changes: https://developer.android.com/about/versions/12/behavior-changes-12#backup-restore
- RustSec / cargo-audit: https://rustsec.org/
- cargo-deny: https://embarkstudios.github.io/cargo-deny/
- cargo-vet: https://mozilla.github.io/cargo-vet/
- cargo-fuzz / Rust Fuzz Book: https://rust-fuzz.github.io/book/cargo-fuzz.html
- Miri: https://github.com/rust-lang/miri
- GitHub Actions security hardening: https://docs.github.com/en/actions/security-for-github-actions/security-guides/security-hardening-for-github-actions
- GitHub artifact attestations: https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations
- OpenSSF Scorecard: https://github.com/ossf/scorecard
- proot: https://github.com/proot-me/proot
