# Darky Android — release and distribution strategy

This note records how Darky Android is distributed today and what is required
before publishing through additional stores, including sideloading, signing,
CI and store-policy details.

## Current channels

| Channel | Status | Notes |
|---|---|---|
| GitHub Releases + direct APK | **Primary** | `android-release.yml` builds signed APKs for `arm64-v8a` and `x86_64`, publishes `SHA256SUMS` and refuses to overwrite an existing release. |
| F-Droid | Metadata template ready (`packaging/fdroid/metadata/dev.darky.darky.yml`); upstream buildserver work pending | The APK is not Gradle-built and the guest rootfs is staged by `scripts/android-rootfs.py`; reproducible network-free builds must be solved before official inclusion. |
| Self-hosted F-Droid repository | Optional mirror | Same signed APKs and metadata can be placed in an `fdroidserver` repo later; no such repository is configured in this tree. |
| Google Play | **Deferred** | `targetSdk = 36` now meets Play's 2026 target API requirement and avoids the deprecated-target install warning; `MANAGE_EXTERNAL_STORAGE` / `specialUse` foreground service still need policy review. |

## GitHub Releases (primary)

1. Update `VERSION` and the crate versions, then commit and tag `v<VERSION>`.
2. Provide the release signing secrets (`DARKY_ANDROID_KEYSTORE_BASE64`,
   `DARKY_ANDROID_KEY_ALIAS`, `DARKY_ANDROID_KEYSTORE_PASS` and optionally
   `DARKY_ANDROID_KEY_PASS`). Tagged builds fail when the keystore is absent;
   `allow_debug_sign` is only accepted on manual `workflow_dispatch` runs.
3. The workflow builds each ABI with `scripts/build-android.sh --release`,
   verifies `zipalign -c -P 16 4`, `apksigner verify`, the ABI and
   `targetSdkVersion:'36'` via `aapt2 dump badging`, extracts the signing
   certificate SHA-256 fingerprint (`cert-sha256.txt`), generates Rust and
   guest-rootfs CycloneDX SBOMs, scans the extracted rootfs with Trivy for
   HIGH/CRITICAL CVEs, and attests the APK build provenance plus both SBOMs.
   The publish job (protected `release` environment) then creates the GitHub
   Release with `darky-android-<version>-arm64-v8a.apk`,
   `darky-android-<version>-x86_64.apk`, `SHA256SUMS`,
   `cert-sha256-<abi>.txt`, `sbom-rust-<abi>.cdx.json`,
   `sbom-rootfs-<abi>.cdx.json`, and `cve-report-<abi>.json`.
4. Never reuse or overwrite an existing release tag; bump `VERSION` instead.
   The tag must equal `v<VERSION>`.
5. Manual `workflow_dispatch` runs can set `allow_debug_sign` (test builds
   without the keystore secret) and `publish_release` (create the GitHub
   Release for `v<VERSION>` from the built APKs). `allow_debug_sign` is
   rejected on tag builds and on `publish_release=true`; the workflow also
   checks the APK signature before publishing and refuses a debug-signed APK
   for a tag/manual public release.

### Verification

Release notes include the fingerprint and these commands:

```sh
sha256sum -c SHA256SUMS
apksigner verify --print-certs darky-android-<version>-arm64-v8a.apk
gh attestation verify darky-android-<version>-arm64-v8a.apk \
  --repo amirx011/Darky-Android
```

The guest rootfs SBOM/CVE report and rust SBOM are attached to the release;
see [`docs/security/rootfs-cve-process.md`](../docs/security/rootfs-cve-process.md)
for triage and the refresh process, and
[`docs/security/supply-chain.md`](../docs/security/supply-chain.md) for
Dependabot/Actions/dependency policy.

## Signing key custody, backup, rotation, and incident response

### Custody and backup

- The release keystore (`DARKY_ANDROID_KEYSTORE` locally,
  `DARKY_ANDROID_KEYSTORE_BASE64` in GitHub) and its alias/passwords are
  stored only as GitHub `release` environment secrets and in an encrypted
  offline backup/password manager controlled by the maintainer. They are
  never committed, printed, pasted into issues/PRs, or stored in CI artifacts
  or caches.
- Keep at least two independent encrypted backups of the keystore file and
  its alias/password (for example an offline encrypted volume and a password
  manager entry), and document the key fingerprint
  (`CN=Darky Android, OU=Release, O=Darky, L=Tehran, ST=Tehran, C=IR`).
- Periodically verify a backup by restoring it into a throwaway environment
  and building a test APK with `scripts/build-android-release.sh`, then
  comparing `apksigner verify --print-certs` against the published
  fingerprint.
- Do not rotate the signing key casually: Android only accepts updates signed
  by the same key. Losing the key means existing installs cannot update
  in place and users must uninstall/reinstall (losing app data unless they
  export a Darky backup first).

### Rotation

1. If the key is lost/expired or a deliberate rotation is required, generate
   a new keystore with a strong random password, record its fingerprint, and
   update the GitHub `release` environment secrets (and the local
   `~/.config/darky-android-release/env.sh`, mode `0600`).
2. Keep the old key only as long as needed to sign a bridge/final update;
   Android does not allow changing the signing key for an update unless the
   new key is backed by a signing lineage (API 28+) or Play App Signing key
   rotation. Without a lineage, publish a new key-signed release and clearly
   announce that users must export a Darky rootfs backup, uninstall the old
   app, install the new release, and restore their backup.
3. Run the release workflow with the new secrets, verify the published
   fingerprints match the new certificate, and update `README.md`/release
   notes/security advisory with the transition instructions.
4. Old releases remain on GitHub for verification/reproducibility but must be
   clearly marked superseded if the old key was compromised.

### Incident response

- **Signing key compromise:** disable the release workflow/secrets, rotate
  the signing key as above, remove or mark affected releases as revoked (if
  they may have been tampered with), publish a GitHub Security Advisory with
  affected versions and verification/fingerprint details, and ask users to
  verify `SHA256SUMS`, `apksigner verify --print-certs`, and
  `gh attestation verify` before installing. Prefer deleting a malicious
  asset/release over merely adding a note; preserve evidence in a private
  advisory/incident record.
- **Build/CI credential or workflow compromise:** rotate GitHub tokens and
  release environment secrets, review Actions logs for unauthorized runs,
  revoke/remove any unexpected releases or tags, and re-run the release with
  fresh keys. Because Actions are SHA-pinned and permissions are least
  privilege, prefer fixing the workflow and rotating secrets over force-pushing
  history.
- **Guest rootfs CVE:** follow
  [`docs/security/rootfs-cve-process.md`](../docs/security/rootfs-cve-process.md):
  refresh the rootfs, bump `VERSION`, rebuild, and publish a new release with
  updated SBOM/CVE report; publish an advisory when users need to update.
- **Release removal/advisory:** if a release must be withdrawn, delete or
  mark the GitHub release as pre-release/draft, keep the tag history, open a
  GitHub Security Advisory (private if not yet fixed, public once fixed), and
  publish replacement artifacts with a higher `VERSION`. Never overwrite an
  existing tag or silently replace an asset.
- **Compromised release key material in logs/artifacts:** treat as key
  compromise; rotate immediately and audit GitHub secret-scanning/audit logs.

### Play App Signing (if Play distribution is adopted)

- If Darky is later published on Google Play, enroll in **Play App Signing**.
  Google generates and holds the app signing key; the maintainer uploads
  releases signed with an **upload key** (a separate keystore stored in the
  Play Console/CI secrets). The upload key can be reset/rotated through Play
  Console without changing the app signing key, and Play provides signing
  lineage/rotation for app signing keys.
- Keep Play upload-key backups separate from the GitHub release key. The
  GitHub Releases sideload APK and the Play build should be clearly identified
  in release notes; if the same package/version is published in both channels,
  signatures will differ and users cannot switch channels in place without
  uninstalling/reinstalling (unless Play App Signing is configured with the
  same signing key and lineage, which is not recommended for a self-signed
  sideload key).
- Play distribution still requires the storage, foreground-service, and
  data-safety items listed in the Google Play assessment below before
  submission.

### Versioning and release gates

- Releases start at `1.0.0` and advance as `1.0.1`, `1.0.2`, … through
  `1.0.20`, then `1.1` (with a fresh patch sequence for later minors).
- `android-release.yml` runs the reusable `verify.yml` gate first
  (`cargo test --workspace --locked`, `cargo clippy --workspace --all-targets
  --locked -- -D warnings`, security audit, C/Java/Python/shell tests, Android
  cross-checks and the emulator E2E). `build` depends on `verify`, and
  `publish` depends on `build`, so a failing test or audit always blocks
  publication.
- Pushes to `main` and pull requests run `ci.yml`, which invokes the same
  `verify.yml` gate; keep `main` green before creating a release tag.
- A tag must exactly equal `v<VERSION>`, and the publish job refuses to
  overwrite an existing GitHub Release.

The build already enforces 16 KB `PT_LOAD` alignment on every native library
and stores native libraries plus guest archives uncompressed. Local builds can
use `scripts/build-android-release.sh --allow-debug-sign` for testing, but
those APKs are not release-signed.

### Local builds, installs and sideloading

- Prerequisites: Rust Android targets (`aarch64-linux-android`,
  `x86_64-linux-android`), JDK 17 (`javac`/`jar`), Python 3 standard library;
  Android SDK `platform-tools`, `build-tools` (`aapt2`, `d8`, `zipalign`,
  `apksigner`), platform `android.jar` and NDK clang (`ANDROID_HOME` or
  `ANDROID_SDK_ROOT`, default `~/Android/Sdk`); host `make`, C compiler,
  `curl`, `tar`, `patch`/`file`; `qemu-aarch64-static` or `DARKY_QEMU_AARCH64`
  for cold arm64 Debian staging; `podman` only when the cached Debian base is
  missing. Cache `$DARKY_ANDROID_CACHE` defaults to `~/.cache/darky/android`;
  `scripts/android-rootfs.py --offline` only uses verified cached artifacts
  and never touches the network.
- Local release builds read `DARKY_ANDROID_KEYSTORE`,
  `DARKY_ANDROID_KEY_ALIAS`, `DARKY_ANDROID_KEYSTORE_PASS` and optionally
  `DARKY_ANDROID_KEY_PASS`; pass `--allow-debug-sign` only for test builds.
- Use `scripts/install-android.sh` (newest `packaging/out/darky-android-*.apk`,
  signature verified with `apksigner` before `adb install -r`) or run
  `adb install -r <apk>` directly. Installing over adb avoids the sideload
  prompt.
- Installing a GitHub-built APK from a browser or file manager may show Play
  Protect's unknown-developer / "install unknown apps" trust prompt. This is
  Android's sideloading confirmation, not a packaging defect; the APK is
  self-signed because the project does not distribute through Play.
- If installation fails with a signature mismatch (for example switching
  between a debug-signed test build and a release-signed build), back up the
  guest first, then remove the old package with
  `adb uninstall dev.darky.darky` before installing.
- The app targets API 36, which avoids the deprecated-target install warning
  and meets Play's 2026 target API requirement; predictive back is explicitly
  disabled (`enableOnBackInvokedCallback="false"`) so Back keeps its legacy
  behavior. Wider public sideload distribution through Google may still
  require Android developer/package verification or Play Store distribution.

`ci.yml` also contains an x86_64 Android 35 emulator smoke test that builds
the debug APK and verifies GPU startup, guest setup readiness and process
stability; real 16 KB-page devices still need a manual hardware check.

## F-Droid

`packaging/fdroid/metadata/dev.darky.darky.yml` is an upstream metadata
template for `dev.darky.darky` (GPL-3.0-or-later, git repo, current tagged release). It is
not submitted anywhere from this tree.

Why automatic F-Droid inclusion is not ready yet:

- **No Gradle.** F-Droid normally runs a Gradle build. Darky uses a manual
  pipeline: Rust cross-compilation with the NDK, `javac -source 8 -target 8`,
  `d8`, `aapt2`, `zipalign` and `apksigner` (`scripts/build-android.sh`).
  `fdroidserver` can run a custom build command, but the environment below
  must be available on the build server.
- **Guest asset staging.** `scripts/android-rootfs.py` needs a Debian base
  image, pinned proot/talloc sources, helpers and (for arm64 on an x86_64
  builder) `qemu-aarch64-static`; it can cache them under
  `DARKY_ANDROID_CACHE` and run with `--offline` only when that cache is
  already populated. A clean F-Droid buildserver is offline during builds, so
  either the pinned staging inputs must be built in an allowed prebuild step or
  the guest assets must be produced by a reproducible, verifiable source build.
- **Signing and reproducibility.** F-Droid signs its own build unless
  reproducible builds are configured to match the upstream signature.
  `scripts/android-rootfs.py` and the zip writer are deterministic (fixed zip
  timestamps), but the full pipeline still needs to be verified on the
  buildserver.
- **Size.** The bundled Debian rootfs makes the APK large; F-Droid may require
  split/ABI-specific builds or metadata notes for the guest assets.

Until those points are resolved, GitHub Releases is the supported download
path, and the metadata file documents the intended F-Droid entry. When
submitting upstream, update the `Builds` entry to the release tag/version code
and add a matching `version` directory or `Builds` history as required by the
current `fdroidserver` schema.

## Google Play assessment (deferred)

Do **not** publish to Google Play until all of the following are addressed:

1. **Target API level.** Addressed: the APK now targets API 36
   (`minSdk 26`, `targetSdk 36`), satisfying Play's 2026 target API
   requirement and avoiding Android 16/17's deprecated-target install
   warning. The migration covers edge-to-edge insets, API 34+ foreground
   service types, API 33+ receiver flags, the wake-lock path without a
   background foreground-service start, and explicit legacy Back-key handling
   (`enableOnBackInvokedCallback="false"`). An Android 15+ (API 37 device)
   install/launch smoke run is required after changing the target.
2. **Storage policy.** `MANAGE_EXTERNAL_STORAGE` is a restricted permission.
   A Play submission would need either a declared file-manager/terminal use
   case accepted by Google or a migration to SAF / scoped storage. The SAF
   `DocumentsProvider` and `ACTION_SEND` import added in this cycle reduce the
   dependency, but the current `/sdcard` bind mount still relies on broad
   storage access.
3. **Foreground service declaration.** `foregroundServiceType="specialUse"`
   requires a Play Console declaration and justification; battery-optimization
   guidance and `POST_NOTIFICATIONS` prompts must match Play policy.
4. **Technical requirements already met.** 16 KB page alignment (`zipalign`
   and every native library), per-ABI native libs, no dynamic code loading
   from writable app data (proot/loader/talloc are packaged in
   `nativeLibraryDir`) and signed release builds are in place.
5. **Content/legal.** GPL-3.0-or-later source plus bundled Debian/proot/talloc notices are
   already shipped; a Play data-safety form and privacy policy URL would still
   be required.

Because the target-API migration and policy review are substantial, the
project keeps GitHub Releases + the prepared F-Droid metadata as its dual
release strategy and treats Google Play as an optional future track.

## Optional platform tracks (summary)

- **AVF / Android 16+ Linux VM:** evaluation only; no VM backend is bundled
  and proot remains the default. A future optional backend or SSH bridge could
  use the platform VM where `ro.virtualization.supported=true`.
- **Termux:X11 / Wayland / VNC:** not bundled; external VNC or Termux:X11
  recipes are documented as optional paths for running Debian GUI apps. No
  display server is included in the APK.
