# Darky Android threat model

This document states what Darky protects, what it explicitly does not protect,
and which component owns each trust boundary. It is the reference for security
reviews, MASTG checks, and user-facing security documentation.

## 1. System summary

Darky is a native Android terminal app (`dev.darky.darky`) with:

- an Android Java shell (`DarkyActivity`, services, receivers, providers,
  notifications) hosting the Rust `libdarky_app.so` native library;
- a Rust terminal/UI workspace (`darky-app`, `darky-core`, `darky-term`,
  `darky-render`);
- a bundled Debian 13 guest rootfs run under `proot` (no root), with a static
  C helper (`darky-helper`) and guest-side `darky-*` wrapper scripts talking to
  the Android host over a Unix socket in a `0700` guest directory;
- GitHub Actions release builds that cross-compile Rust, stage proot/talloc
  and the Debian rootfs, sign APKs, and publish checksums, SBOMs, and
  attestations.

## 2. Assets

| Asset | Location | Why it matters |
|---|---|---|
| Guest rootfs and `/root` files | App-private storage `files/home`, exposed to SAF | User documents, SSH keys, tokens, shell history, workspace data |
| Remote-control (RC) `RUN_COMMAND` token | `SharedPreferences` (`darky`) | Grants command execution in the terminal if enabled |
| Internal notification/exit nonce | `SharedPreferences` (`darky_internal`) | Authenticates internal PendingIntents |
| Clipboard cache | Process memory in `DarkyActivity` | May contain passwords, 2FA codes, private text |
| Terminal output / PTY streams | Process memory | May contain secrets displayed by user commands |
| Guest helper socket and IPC | Guest filesystem / abstract path owned by the app UID | Controls clipboard, notifications, sharing, dialogs, storage setup, package installs |
| Release signing key | Protected GitHub `release` environment secret `DARKY_ANDROID_KEYSTORE_BASE64` (plus local `~/.config/darky-android-release/env.sh`) | Authenticates APK updates and sideload trust |
| APK artifacts, checksums, SBOMs, attestations | GitHub Releases / Actions artifacts | Integrity and provenance of distributed builds |
| Build inputs (crates, Debian packages, proot/talloc, QEMU) | Cargo.lock, scripts, cache | Supply-chain integrity |

## 3. Adversaries

1. **Malicious or curious app on the same device** — sends Intents/broadcasts,
   queries content providers, tries to launch exported components or read
   clipboard/notifications.
2. **Malicious terminal output** — escape sequences from remote servers,
   SSH sessions, or files (`cat`) attempting OSC 52 clipboard reads/writes,
   OSC 9/99/777 notifications, OSC 8 links, Kitty graphics/Sixel bombs,
   ZModem auto-transfer, or paste/hyperlink injection.
3. **Untrusted guest code** — scripts, packages, binaries, or an attacker who
   gains code execution inside the Debian rootfs (e.g. via a compromised
   package or pasted command). Guest code runs as the same Android UID as the
   app and can invoke helper commands and inspect app-private files reachable
   through the proot binds.
4. **Network attacker** — attempts to tamper with downloads (Debian mirrors,
   proot/talloc/QEMU, Starship, crate/index traffic) or intercept terminal
   traffic.
5. **Supply-chain attacker** — compromised dependency, GitHub Action tag,
   maintainer account, release credential, or build cache.
6. **Backup/physical access** — adb backup, cloud backup, device-to-device
   transfer, or someone with the unlocked device or app-private storage.
7. **Denial-of-service** — oversized share/pick imports, notification/toast/
   vibration floods, terminal parser/escape-sequence resource exhaustion,
   disk fill, or package install lock abuse.

## 4. Trust boundaries and controls

| Boundary | Data crossing | Controls | Residual risk |
|---|---|---|---|
| Other apps → `DarkyActivity` (`exported=true`) | `ACTION_SEND`, `ACTION_MAIN`, `RUN_COMMAND` | `RUN_COMMAND` disabled by default, 128-bit token + constant-time compare; internal exit/notification intents require per-process/persisted nonce; share/pick imports capped (128 MiB, text 4 MiB), free-space reserve, sanitized unique filenames | User can enable RC and share token; launcher/Share are intentionally public |
| Other apps → `DarkyCommandReceiver` / `DarkyBootReceiver` / widget | Broadcast intents | Receiver checks RC enabled/token; boot receiver only reacts to `BOOT_COMPLETED`; widget only updates UI | None known beyond Android broadcast semantics |
| Other apps → `DarkyDocumentsProvider` (`exported=true`, `MANAGE_DOCUMENTS` permission) | SAF file reads/writes under `/root` | System-gated `MANAGE_DOCUMENTS` permission; canonical-path containment checks; rejects traversal, unsafe names, symlink escapes | TOCTOU between canonical check and open is a hard problem in Java file APIs; see §7 |
| Other apps → `DarkyClipboardProvider` (`exported=false`, grant-URI) | Shared file URIs | Not exported; explicit URI grants only; cache file in app cache | Intent grants can leak if user shares to malicious app (Android model) |
| Guest → host helper socket | Helper commands (`clipboard-get`, `notification`, `toast`, `vibrate`, `pick-file`, `setup-storage`, `share`, `dialog`, `open-url`, `wake-lock`, `rc-intent-*`, `install-pack`) | Socket dir `0700`, socket `0600`, frames ≤1 MiB, I/O timeouts; URL allowlist; share path allowlist/canonicalization; clipboard reads honor OSC 52 policy + foreground state; notification/toast/vibration rate-limited; sensitive UI/system commands require foreground/interaction; `install-pack` serialized | **Not a sandbox**: any guest process runs as the app UID and can issue helper commands, read guest-mounted app-private paths, and bypass guest-side wrappers |
| Terminal output → host actions | OSC 52, OSC 9/99/777, OSC 8, DCS/APC sequences, Kitty/Sixel graphics, ZModem | OSC 52 writes opt-in; reads Off/Ask/On (Ask shows confirmation); notifications filtered by occasion/focus; unsafe paste confirmation; Kitty/Sixel/URI size caps; ZModem requires confirmation, `rz -R`, no overwrite | Complex parsers can still have bugs; fuzzing/Miri/CodeQL reduce but do not prove safety |
| App → Android system APIs | Clipboard, notifications, storage permissions, intents, vibrate | Clipboard cache cleared on pause/stop; reads gated by policy/foreground; URL allowlists; no cleartext traffic; backup/D2D domains excluded | Android 10+ denies background clipboard reads on some versions; user may copy sensitive text intentionally |
| Device backup/transfer | App data | `allowBackup="false"` plus `fullBackupContent` and `dataExtractionRules` excluding all domains (`root`, `file`, `database`, `sharedpref`, `external`, `device_*`) | OEM-specific backup implementations are outside app control |
| Build/release pipeline | Source, dependencies, APK, SBOM | Actions pinned to commit SHAs, least-privilege permissions, protected `release` environment, Dependabot, CodeQL/zizmor/actionlint, cargo-deny/audit, fuzzing, Miri, SBOM + provenance attestations, release signature/fingerprint verification, debug-signed releases rejected | GitHub account/runner compromise, zero-days, maintainer error |
| Network downloads | APT/rootfs/upstream source archives | HTTPS Debian mirrors; Debian archive signing key; proot/talloc/QEMU/Starship pinned by SHA-256; base image pinned by digest; `--offline` build option; rootfs refreshed per release | `Check-Valid-Until=false` during image build allows stale mirror metadata if pinned build inputs are not refreshed; release cache key includes `VERSION` to rebuild per release |

## 5. Explicit non-guarantees

### `proot` is not a security sandbox

`proot` is a `ptrace`-based path-rewriting layer for compatibility, not an
isolation mechanism. The guest and the Android app execute under the **same
Android UID**. Any process inside the guest can:

- issue any helper command over the app-owned helper socket;
- access app-private files that are bind-mounted or reachable through proot
  path mapping (guest `/root` lives inside app storage);
- influence shared process state (CPU, memory, file descriptors, signals
  within the same UID where the kernel permits);
- consume storage, CPU, and battery.

The helper capability policy (clipboard policy/foreground checks, rate limits,
sensitive-command gating) is **defense against accidental or malicious guest
scripts**, not a security boundary against a determined guest attacker.
Isolating untrusted guest code requires a VM/AVF backend or a separate
UID/process with capability-scoped IPC; that is tracked as a long-term roadmap
item and is not provided today. Users should treat guest code with the same
trust level as the Darky app itself.

### Other non-guarantees

- No absolute memory-safety guarantee: CodeQL, fuzzing, sanitizers, Miri, and
  manual unsafe-code review reduce risk but cannot prove absence of bugs.
  JNI/libc/FFI paths require human audit and dynamic testing.
- Rooted devices, malicious keyboards/accessibility services, and physical
  access to an unlocked device are outside the app's control.
- Sideloaded APKs cannot enforce updates; verification steps and release
  transparency are the practical mitigation.
- Upstream Debian package vulnerabilities are reported and tracked via the
  rootfs SBOM/CVE scan and refreshed per release, but the bundled rootfs is a
  snapshot and may temporarily contain known issues.

## 6. Data flows

1. **Startup/guest boot:** app extracts bundled `rootfs.zip`/`runtime.zip` into
   app-private storage, starts proot with bind mounts (`/root`, shared storage,
   `/tmp`, `/sdcard` when granted), launches helper socket server, starts
   foreground session service.
2. **Terminal I/O:** PTY bytes → Rust `darky-term` parser → UI; selected actions
   call host (clipboard, links, notifications, ZModem bridge).
3. **Guest helper call:** guest CLI → `DKY1` frame on Unix socket → Rust
   `dispatch_android_helper` → policy checks → JNI → Android API → reply.
4. **Share/pick import:** other app/user picker URI → `ContentResolver` stream →
   bounded copy to `/root/Downloads` or picked destination → notify Rust UI.
5. **Backup/restore:** explicit app action creates/restores archive of guest
   rootfs/home with symlink target rewriting and path checks; Android system
   backup/D2D is blocked by manifest + rules.
6. **Release:** tag/manual dispatch → CI verify → signed APK build per ABI →
   SBOM generation + CVE scan → provenance/SBOM attestation → release assets
   with `SHA256SUMS`, certificate fingerprints, and verification notes.

## 7. Known review items / residual risks

- **`DarkyDocumentsProvider` open TOCTOU:** canonical containment is checked
  before opening with `ParcelFileDescriptor.open`; a guest process with write
  access to `/root` could swap a path component/symlink between check and open
  (the guest shares the UID anyway, so this is not a boundary against guest
  code, but a same-UID race could be hardened further with open-then-verify
  using `/proc/self/fd` or `O_NOFOLLOW`-based file descriptors).
- **Backup/restore races:** restore validates and rewrites symlink targets and
  rejects escaping entries, but concurrent guest modification during restore is
  not fully serializable; restore should be performed with terminal processes
  stopped.
- **Clipboard policy:** `clipboard-get` honors the current OSC 52 read policy
  and requires the app to be foregrounded/focused; changing policy to Off
  immediately blocks guest reads and clears the cached text on pause/stop.
- **Notification/toast/vibration floods** are rate-limited in the host policy;
  normal terminal escapes also honor focus/occasion filtering.
- **Emergency fixes:** if the release key is suspected compromised, stop
  publishing, rotate the keystore, publish an advisory, and mark affected
  releases as revoked. GitHub's key backup/rotation and incident response are
  documented in `packaging/RELEASE.md`.
