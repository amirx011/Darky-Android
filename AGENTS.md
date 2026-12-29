# AGENTS.md

Guidance for AI agents working on Darky Android.

## Local skills and workflows

Before starting a task, check `docs/skills/` for the relevant project workflow:

- [Android device testing and IME verification](docs/skills/android-device-testing/SKILL.md):
  build/release commands, IME composing invariants, on-device verification
  checklist, ADB/long-press testing and Android/guest notes.
- [Security rules](docs/skills/security/SKILL.md):
  trust boundaries, Android IPC/storage rules, unsafe-code policy,
  supply-chain checks, guest rootfs CVE process and deferred security work.

Add or update a skill in `docs/skills/` when you establish a reusable
verification workflow or uncover an Android-specific pitfall.

## Change checklist

After any code change, run:

```bash
PATH="$HOME/.cargo/bin:$PATH" cargo test --workspace --locked
PATH="$HOME/.cargo/bin:$PATH" cargo clippy --workspace --all-targets --locked -- -D warnings
bash tests/java/run-java-tests.sh
git diff --check
```

Then rebuild and install the release APK when doing Android verification; see
the skill above for the exact command.
