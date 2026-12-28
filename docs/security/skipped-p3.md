# Deferred P3 items and rationale

**Last reviewed:** 2026-12-29

The following roadmap P3 items are intentionally deferred. They are not
blocking the current security program and should be revisited if the threat
model changes (for example, if guest code must be treated as untrusted).

## 1. Real guest isolation (AVF/Linux VM)

`proot` is not a security sandbox; guest processes share the app UID and can
reach the helper socket and app-private storage via guest mounts. The roadmap
already lists this as an explicit non-guarantee in `docs/security/threat-model.md`
and user documentation. Moving to an Android Virtualization Framework (AVF)
Linux VM or a separate UID/service with capability-scoped IPC is a major
architecture change (guest image, boot/console plumbing, file sharing, GPU,
networking, and rootfs build pipeline) that cannot be completed safely in this
security pass. Current mitigations are defense-in-depth (helper foreground/
policy/rate-limit gates, OSC 52 policy, share/import limits, safe archive
handling) and clear user disclosure. Revisit if untrusted guest code becomes
a supported use case.

## 2. `MANAGE_EXTERNAL_STORAGE` migration

The app still declares `MANAGE_EXTERNAL_STORAGE` and legacy storage
permissions to support the guest `/sdcard` bind mount and terminal file-manager
workflows. The SAF `DocumentsProvider` and `ACTION_SEND` import paths reduce
the need for broad access, but migrating the entire guest `/sdcard` workflow to
SAF/per-directory scoped storage would require redesigning the guest bind
mount model and terminal tool compatibility (many Linux tools expect POSIX
paths and rename/stat semantics SAF does not provide). The privacy document
explains the permission rationale. Revisit alongside Play distribution or if
scoped storage becomes a hard requirement.

## 3. Distribution maturity (reproducible builds, F-Droid, MASVS L2/R)

- Official F-Droid inclusion requires a reproducible, network-free build
  environment and custom buildserver support for the staged Debian rootfs,
  Rust cross-compilation, and non-Gradle pipeline. `packaging/RELEASE.md`
  documents the blockers and the metadata template remains ready for future
  submission. Full reproducibility verification (bit-for-bit APK comparison
  across environments) is not yet automated; the build is deterministic in
  its staging scripts but depends on toolchain/NDK versions.
- Google Play distribution is deferred pending storage/foreground-service
  policy review; Play App Signing guidance is documented in
  `packaging/RELEASE.md` for when distribution is adopted.
- A full external MASVS L2 assessment is a future assurance step; this pass
  performs an internal MASTG-based assessment (see `mastg-assessment.md`).
  MASVS-R/obfuscation is not a priority for an open-source app with no
  proprietary assets/DRM and would hinder reproducibility and auditability.

## 4. OSS-Fuzz application

Five local `cargo-fuzz` targets run weekly in CI with corpora and crash
artifacts. Applying to OSS-Fuzz is possible once the targets have run long
enough to be stable and keep build time low; it is an operational improvement,
not an open security gap.
