# Privacy and data safety

Darky is a local terminal and Linux guest environment. It does not include
analytics, crash reporters, advertising SDKs, or update/telemetry endpoints.
The app does not collect or transmit personal data to the project.

## Data stored on device

- Guest Debian filesystem and `/root` files live in app-private storage
  (`files/home`, `files/rootfs`, etc.). They are not backed up or transferred
  by Android Auto Backup / device-to-device transfer; `AndroidManifest.xml`
  sets `allowBackup="false"` and excludes every backup domain in
  `res/xml/backup_rules.xml` and `res/xml/data_extraction_rules.xml`.
- `SharedPreferences`:
  - `darky` stores UI preferences and, only if the user enables the remote
    control bridge, the generated 128-bit `RUN_COMMAND` token; disabling the
    bridge removes the token.
  - `darky_internal` stores the notification/exit nonce used to authenticate
    internal PendingIntents.
- Clipboard: Android clipboard text is cached in process memory only while the
  app is focused/resumed; the cache is cleared on pause/stop and image writes.
- Logs: the app avoids logging clipboard contents, tokens, or command text;
  Android logcat may still capture system/component messages.

## Network destinations

Darky itself makes no background network requests. Network access happens
only when the user or guest initiates it:

- Debian `apt`/`curl`/`git`/`ssh` inside the guest, to destinations chosen by
  the user or package sources (Debian mirrors over HTTPS by default;
  user-added repositories are the user's responsibility).
- Guest `open-url`/links launch the user's browser for allowlisted
  `http`/`https`/`mailto` URLs; no custom network stack.

Build-time downloads occur only in developer/CI rootfs staging and are pinned
by SHA-256 or Debian archive signatures; see `scripts/android-rootfs.py` and
`packaging/RELEASE.md`.

## Permissions and rationale

| Permission | Why Darky asks for it |
|---|---|
| `INTERNET`, `ACCESS_NETWORK_STATE` | Guest package installs, SSH, git, curl, and network-status helper |
| `READ/WRITE_EXTERNAL_STORAGE`, `MANAGE_EXTERNAL_STORAGE` | Optional `/sdcard` access for the guest; file manager/terminal use case |
| `POST_NOTIFICATIONS` | Foreground session notification and guest-requested notifications |
| `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_SPECIAL_USE` | Keep the terminal/guest alive in the background |
| `WAKE_LOCK` | Optional keep-awake while a command runs |
| `VIBRATE` | User/terminal bell and explicit helper vibration |
| `RECEIVE_BOOT_COMPLETED` | Optional start-on-boot notification |

## Notifications, lock screen, and intents

- Notification contents might contain command output or remote titles (from
  OSC 9/99/777 or helper notifications). The app marks message notifications
  with `Notification.VISIBILITY_PRIVATE` and attaches a generic public version
  (title `Darky`, text `New terminal notification`) so Android hides the
  sensitive title/body on the lock screen where the platform supports it.
  The ongoing session notification is explicitly `VISIBILITY_PUBLIC` because
  it only contains fixed, non-sensitive status text (`Darky` / session active).
  Notification click intents carry the internal nonce and are `FLAG_IMMUTABLE`.
- Internal navigation intents are authenticated with a per-install nonce;
  `RUN_COMMAND` is disabled by default and requires an explicit 128-bit token.
- Share/pick imports accept user-selected content and store sanitized files in
  the guest Downloads/picked directories; stream and text imports are capped
  and free-space checked with a visible error on failure.

## Safe updates and verification

Download releases only from the project's GitHub Releases page and verify
`SHA256SUMS`, the APK signing certificate fingerprint in the release notes, and
the `gh attestation verify` provenance/SBOM attestations. See
`packaging/RELEASE.md`.

## Data removal

Uninstalling the app removes app-private storage (guest rootfs, `/root`, and
preferences) unless the device/OS preserves app data on reinstall through an
explicit user backup. Darky's own backup/restore feature creates a user-chosen
archive; treat that archive as sensitive.
