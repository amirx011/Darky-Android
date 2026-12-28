# Security Policy

Darky Android is a terminal emulator and Debian guest runtime that runs
without root. We take reports about the Android app, Rust workspace, C guest
helper, guest rootfs build scripts, and release pipeline seriously.

## Supported versions

Security fixes are provided for the latest published release on the `main`
branch. Older releases do not receive backported security fixes; please update
to the latest GitHub Release. Release artifacts are signed, checksummed, and
published with GitHub build-provenance and SBOM attestations.

## Reporting a vulnerability

**Please do not open a public issue, discussion, or pull request for a
suspected vulnerability.**

Report privately through GitHub Security Advisories:

<https://github.com/amirx011/Darky-Android/security/advisories/new>

If Security Advisories are unavailable, email the maintainer through the
contact address listed on the GitHub profile
<https://github.com/amirx011> and mention that the report is security-sensitive.

Please include, when possible:

- affected version or commit and ABI/device/Android version;
- a clear description of the impact and the trust boundary crossed;
- minimal reproduction steps, proof-of-concept input, or crash log;
- whether the issue requires a malicious app, malicious terminal output, a
  local guest process, physical access, or only a network attacker;
- any suggested fix or mitigation you are comfortable sharing.

Do not include real credentials, personal data, or other people's private
information in the report.

## Scope

In scope:

- `dev.darky.darky` Android app, Java layer, exported components, intents,
  content providers, and helper protocol;
- Rust workspace (`darky-app`, `darky-core`, `darky-term`, `darky-render`),
  terminal parsers, Kitty graphics/Sixel, ZModem bridge, archive/backup
  restore handling, and configuration parsers;
- C guest helper (`packaging/android-helper`) and host/guest IPC;
- rootfs staging, pinned download verification, SBOM generation, and GitHub
  Actions release workflows in this repository.

Usually out of scope:

- vulnerabilities in upstream Debian packages or upstream Rust crates that are
  not caused by Darky's integration (please report those upstream and to
  Debian/The RustSec Advisory Database; we still welcome a heads-up so we can
  update the bundled rootfs);
- issues that require a rooted device, a malicious keyboard/accessibility
  service, or physical access to an unlocked device;
- the documented limitation that `proot` is not a security sandbox and guest
  code shares the Android app UID (see
  [`docs/security/threat-model.md`](docs/security/threat-model.md));
- reports about vulnerabilities in third-party apps opened through links or
  files shared from Darky;
- generic best-practice suggestions with no concrete impact.

## Response and coordinated disclosure

- We aim to acknowledge a report within **3 business days**.
- We aim to provide an initial assessment and severity/next steps within
  **7 business days**.
- We will coordinate a fix and public advisory with the reporter. Our default
  disclosure target is **90 days** after acknowledgement, or sooner once a fix
  is released; we can shorten or extend the window for complex issues or
  active exploitation.
- Please give us a reasonable opportunity to fix and release before public
  disclosure. We will credit reporters in the advisory unless you prefer to
  remain anonymous.

There is currently no monetary bug-bounty program.

## Safe harbor

We will not pursue legal action or ask GitHub to penalize researchers who act
in good faith, avoid privacy violations and service disruption, only test
against their own installations or data, and give us reasonable time to
remediate before disclosure.

## APK verification

Every GitHub Release includes `SHA256SUMS`, the APK signing certificate
SHA-256 fingerprint in the release notes, CycloneDX SBOMs, and GitHub artifact
attestations. Verify a download before installing:

```sh
sha256sum -c SHA256SUMS
apksigner verify --print-certs darky-android-<version>-arm64-v8a.apk
gh attestation verify darky-android-<version>-arm64-v8a.apk \
  --repo amirx011/Darky-Android
```

See [`packaging/RELEASE.md`](packaging/RELEASE.md) for the full signing,
verification, key-handling, and incident-response notes, and
[`docs/security/threat-model.md`](docs/security/threat-model.md) for the trust
model and known limitations.
