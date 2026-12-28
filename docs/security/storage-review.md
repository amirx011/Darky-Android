# Storage, DocumentsProvider, and backup/restore review

**Reviewer:** Darky maintainers (internal review)
**Last reviewed:** 2026-12-29
**Scope:** `DarkyDocumentsProvider`, `DarkyClipboardProvider`,
`DarkyActivity` share/pick import paths, Android backup/D2D rules, and guest
rootfs backup/restore in `crates/darky-app/src/android/bootstrap.rs` and
`crates/darky-app/src/rootfs_util.rs`.

## 1. `DarkyDocumentsProvider` (SAF)

### Controls present

- Provider is `exported="true"` but protected by
  `android:permission="android.permission.MANAGE_DOCUMENTS"`; ordinary apps
  cannot query it without a system/SAF grant.
- `resolveDocument` rejects empty/unknown prefixes, split components with
  `.`/`..`, control characters, `/`, `\`, and NUL, and validates canonical
  containment of the resolved path under the canonical guest home root.
- `documentIdFor`, `isInside`, `ensureParent`, `createDocument`, `renameDocument`,
  `deleteDocument`, and `copyDocument` re-validate canonical paths and reject
  operations on the root or escaping targets.
- `openDocument` rejects directories and only accepts the documented SAF
  open modes.
- `DarkyClipboardProvider` (file sharing) is `exported="false"`; files are
  exposed only through URI grants created per share.

### TOCTOU review and residual risk

`resolveDocument` validates the canonical path and then `openDocument` calls
`ParcelFileDescriptor.open(file, mode)`. A same-UID process (the guest shares
the app UID) could replace a path component or symlink between the canonical
check and the open. This is not a boundary against a malicious guest because
proot is not a sandbox and the guest already shares the UID/app storage
reachability; it is a defense-in-depth gap against a concurrent guest process.
Cross-app attackers cannot write to app-private guest home storage, so they
cannot trigger the race without an explicit SAF write grant (and even then they
are limited to the granted document).

Preferred future hardening (tracked, not blocking): open with `O_NOFOLLOW`
for the final component via `android.system.Os.open`, then verify
`/proc/self/fd/<fd>` canonical path is inside the root (and for `O_CREAT`
re-check the created file) before returning `ParcelFileDescriptor.adoptFd`.
This requires Android-specific instrumentation tests because host JVM tests
cannot execute `android.system.Os`.

### Tests

- `tests/java/AndroidLayerTests.java`:
  - `testDocumentsProviderPaths` covers traversal (`../`), absolute paths,
    unknown IDs, unsafe display names, symlink escapes, root protection, and
    canonical document IDs.
  - `testDocumentsProviderSymlinkEscape` creates a symlink inside the root
    pointing outside and verifies `resolveDocument` rejects it.
- Dynamic MASTG check on device verifies an unprivileged app receives
  `SecurityException` querying/opening the provider without a SAF grant; see
  [`mastg-assessment.md`](mastg-assessment.md).

## 2. Share and pick imports

- `DarkyActivity.handleSendIntent` accepts only `ACTION_SEND`, takes one URI
  (clip data or `EXTRA_STREAM`) or `EXTRA_TEXT`, then strips those extras and
  clip data before dispatching so a configuration change cannot replay them.
- `copyWithLimit` enforces `MAX_IMPORT_BYTES = 128 MiB` (stream) and
  `MAX_SHARE_TEXT_BYTES = 4 MiB` (text), checks `dir.getUsableSpace()` against
  a `16 MiB` reserve before each chunk, writes to a `.part` temp file, syncs,
  then atomically moves into a unique target (`createNewFile` for the reserve
  loop) so concurrent imports cannot overwrite each other or existing files.
- Failure paths delete the partial temp file and show a user-visible toast
  (`import_too_large`, `import_no_space`, `import_failed`); file names are
  sanitized/clamped to 255 UTF-8 bytes in `sanitizeFileName`/`clampFileNameBytes`.
- `pick-file` uses `copyPickedFile`, which applies the same bounded copy and
  sanitization before returning a guest path.

### Tests

- Host Java: `testShareImportSizeCap` (exact cap accepted, cap+1 rejected with
  no bytes written), `testShareImportFreeSpaceCap`, `testShareImportIoError`,
  `testSanitizeFileName`, `testSanitizeFileNameByteCap`.
- Dynamic MASTG check sends an oversized stream (>128 MiB) from an attacker
  content provider and verifies rejection/no file creation; see MASTG doc.

## 3. Android backup / device-to-device transfer

- `AndroidManifest.xml` sets `android:allowBackup="false"` plus
  `android:fullBackupContent="@xml/backup_rules"` and
  `android:dataExtractionRules="@xml/data_extraction_rules"`.
- Both XML files exclude every domain (`root`, `file`, `database`,
  `sharedpref`, `external`, `device_root`, `device_file`, `device_database`,
  `device_sharedpref`) from both cloud backup and device transfer, and contain
  no `<include>` entries.
- This protects the RC token (`darky` prefs), internal nonce (`darky_internal`),
  and all guest files from Android backup/D2D paths. OEM-specific backup
  behavior remains outside app control.
- Tested by `android_manifest_disables_backup_cleartext_and_service_export`
  and `backup_and_data_extraction_rules_exclude_all_domains` in
  `crates/darky-app/src/security_tests.rs`, and by
  `tests/python/test_privacy_controls.py`.

## 4. Guest rootfs backup/restore races

### Controls present

- Backup writes to a `.darky-rootfs-backup-<pid>.tmp` file and renames it into
  place only after the zip finishes (`backup_guest_rootfs`), so a crash cannot
  leave a truncated archive presented as a valid backup.
- Archive entry names are validated with `safe_relative_bytes` (no absolute
  paths, `..`, NUL, drive-like prefixes) before extraction.
- `symlink_metadata` is used everywhere so symlinks are not followed during
  traversal; symlink targets are checked with `safe_zip_symlink_target`, which
  rejects targets escaping the guest root and `.l2s.` escape paths; restore
  rewrites proot `.l2s.` links via `rewrite_restored_symlink_target` with
  `/data/user/0` and `/data/data` alias normalization.
- Extraction uses staging directories (`rootfs-staging`, `home-staging`) and
  swaps them into place only after extraction completes
  (`swap_restored_rootfs`), with a restore marker driving recovery at next
  boot.
- Volatile paths (`/proc`, `/sys`, `/run`, `/tmp`, `/var/tmp`) are excluded
  from backup (`is_volatile_rootfs_path`), and disk usage counting does not
  follow symlinks.

### Residual race and operational guidance

- A guest process can modify files concurrently with backup or restore. The
  archive may capture a torn view, and restore replaces the rootfs/home only
  at the final swap; concurrent guest writes are not fully serializable.
  Backup/restore should be run with terminal processes stopped/idle; the UI
  flow blocks guest setup during restore, and users should avoid running
  writes in the guest during restore. This is documented as residual risk in
  the threat model.
- If a restore is interrupted, the staging/marker flow resumes or fails closed
  on next launch; the previous rootfs is not partially overwritten in place.

### Tests

- `crates/darky-app/src/rootfs_util.rs`: `disk_usage_counts_regular_files_without_following_symlinks`,
  `l2s_symlink_targets_round_trip_through_guest_paths`,
  `l2s_symlink_targets_normalize_android_data_aliases`,
  `l2s_symlink_targets_round_trip_through_non_utf8_tails` (non-UTF-8 paths).
- `crates/darky-app/src/security_tests.rs`:
  `archive_paths_reject_traversal_and_symlinks_stay_bounded`; coverage-guided
  target `fuzz/fuzz_targets/archive_paths.rs` fuzzes the same helpers.
- C/Android runtime tests in CI cover rootfs setup/extraction; dynamic MASTG
  checks cover the installed app's backup flags and provider boundary.
