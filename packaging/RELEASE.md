# Darky Android — release and distribution strategy

This note records how Darky Android is distributed today and what is required
before publishing through additional stores. See
`DARKY_ANDROID_AUDIT_AND_ROADMAP.md` sections 8 and 9 for the Persian
evaluation of the AVF and desktop-display options and the store policy details.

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
   verifies `zipalign -c 4`, `apksigner verify` and the ABI via
   `aapt2 dump badging`, then creates the GitHub Release with
   `darky-android-<version>-arm64-v8a.apk`,
   `darky-android-<version>-x86_64.apk` and `SHA256SUMS`.
4. Never reuse or overwrite an existing release tag; bump `VERSION` instead.

The build already enforces 16 KB `PT_LOAD` alignment on every native library
and stores native libraries plus guest archives uncompressed. Local builds can
use `scripts/build-android-release.sh --allow-debug-sign` for testing, but
those APKs are not release-signed. `ci.yml` also contains an x86_64 Android 35
emulator smoke test that builds the debug APK and verifies GPU startup, guest
setup readiness and process stability; real 16 KB-page devices still need a
manual hardware check.

## F-Droid

`packaging/fdroid/metadata/dev.darky.darky.yml` is an upstream metadata
template for `dev.darky.darky` (MIT, git repo, current tagged release). It is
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
5. **Content/legal.** MIT source plus bundled Debian/proot/talloc notices are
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
