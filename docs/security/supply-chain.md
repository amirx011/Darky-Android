# Dependency and supply-chain policy

**Owner:** Darky maintainers
**Last reviewed:** 2026-12-29

## Rust dependencies

- **`Cargo.lock` is committed and required.** CI builds and tests use
  `--locked`; dependency updates arrive through Dependabot PRs or deliberate
  lockfile updates.
- **`cargo deny check`** (`deny.toml`, workflow job `cargo-deny`) checks
  RustSec advisories, bans (wildcards/duplicates), licenses, and allowed
  registry/git sources. Any exception must be documented in `deny.toml` with
  a justification and, for advisories, an expiration/review date.
- **`cargo audit`** runs on push/PR in the existing CI and weekly in
  `.github/workflows/supply-chain.yml` (`scheduled-audit`).
- **`cargo-vet`** (`supply-chain/config.toml`) tracks review coverage. Adoption
  is incremental: the initial configuration records explicit
  `safe-to-deploy` exemptions for the existing dependency set, and CI runs
  `cargo vet check` so **new or changed crate versions cannot be added
  silently** — they fail until either an exemption is added in review or an
  audit is imported/recorded. Ratchet process:
  1. Prefer crates already covered by trusted peer imports or audits.
  2. For a new version, review the diff/source (`cargo vet diff` /
     `cargo vet inspect`), record an audit or update the exemption in a PR
     with a short rationale.
  3. Periodically remove exemptions for security-sensitive crates as audits
     accumulate; `cargo vet suggest` lists low-hanging fruit.
- **`vendor/glyphon` patch.** `glyphon` 0.12 is patched locally only to drop
  `@invariant` from its WGSL shader (naga 30 emits invalid GLSL ES syntax for
  it). `cargo-vet` policy marks `glyphon` as `audit-as-crates-io = true`, so
  it stays on the normal crates.io audit track despite the path patch.
  `tests/python/test_vendor_patch.py` guards the shader change and
  `[patch.crates-io]` entry; `vendor/glyphon/PATCH.md` documents update steps.

## GitHub Actions and repository governance

- Every third-party Action is pinned to a full commit SHA with a version
  comment; `sha_pinning_required=true` is enforced in repository settings.
- Dependabot (`.github/dependabot.yml`) opens weekly grouped PRs for Cargo,
  GitHub Actions, and pip ecosystems; Dependabot alerts/security updates and
  private vulnerability reporting are enabled in repository settings.
- `main` is protected by a ruleset requiring CI and CodeQL, blocking deletion
  and force-pushes; the `release` environment is protected.
- `actionlint` and `zizmor` run on push, PR, and weekly
  (`.github/workflows/supply-chain.yml`). Dependency Review runs on PRs with a
  high-severity failure threshold.
- CodeQL uses the `security-extended` query suite for Rust, C/C++, Java, and
  GitHub Actions; OSSF Scorecard publishes results to code scanning weekly.

## Sboms, CVEs, and attestations

- `scripts/generate-sbom.py` emits CycloneDX SBOMs for the Cargo workspace and
  the Debian guest rootfs (from `dpkg` status in the extracted rootfs).
- `android-release.yml` scans the rootfs with Trivy (`HIGH,CRITICAL`), uploads
  the JSON report as `cve-report-<abi>.json`, and publishes `sbom-rust-*`,
  `sbom-rootfs-*`, signing-certificate fingerprints, and provenance/SBOM
  attestations with every GitHub Release.
- The rootfs refresh and CVE remediation workflow is documented in
  [`rootfs-cve-process.md`](rootfs-cve-process.md).
