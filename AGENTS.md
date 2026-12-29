# AGENTS.md

Guidance for AI agents working on Darky Android.

Before starting a task, read the relevant project skills in `docs/skills/`:

- [Android device testing and IME verification](docs/skills/android-device-testing/SKILL.md):
  build/release commands, IME composing invariants, on-device verification
  checklist, ADB/long-press testing and Android/guest notes.
- [Security rules](docs/skills/security/SKILL.md):
  trust boundaries, Android IPC/storage rules, unsafe-code policy,
  supply-chain checks, guest rootfs CVE process and deferred security work.

Project-specific rules, verification workflows and important pitfalls live in
those skill files. Add or update a skill under `docs/skills/` when you
establish a reusable workflow or uncover a project-specific pitfall.
