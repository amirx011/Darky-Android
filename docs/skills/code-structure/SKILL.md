---
name: darky-code-structure
description: File size budget, modularization rules, test separation, Java layer boundaries and refactor safety workflow for Darky Android.
---

# Darky Android code structure rules

Use this when adding, splitting or refactoring source files, extracting tests,
or touching the Android Java layer.

## Production file size budget

- Soft target: `<= 500` lines per production source file.
- Hard maximum: `850` lines. Exceed 500 only when further splitting would
  fracture one cohesive state machine, parser or codec; never exceed 850 for
  new or refactored logic files.
- Narrow exceptions: static lookup/translation tables (`i18n.rs`,
  `unicode_picker.rs`, scancode/descriptor tables), contiguous WGSL shaders
  (`shaders.rs`), generated files (`Cargo.lock`), and standalone integration
  test files under `tests/`.

## Test separation

- Extract inline `#[cfg(test)] mod tests` blocks larger than ~150 lines into a
  sibling `tests.rs` referenced with `#[cfg(test)] mod tests;`.
- Keep small unit-test blocks next to the code they cover.

## Modularization

- One cohesive responsibility per file.
- Prefer directory modules (`foo/mod.rs` facade + domain submodules) for large
  subsystems.
- Prefer explicit imports over `use crate::*;` in newly extracted modules.
- Preserve one-way crate layering: `darky-core`, `darky-term`,
  `darky-display`, `darky-rdp`, `darky-render` -> `darky-app`.
- Isolate `unsafe` in audited modules with nearby `// SAFETY:` comments;
  `darky-term`, `darky-render`, `darky-rdp` and desktop `darky-app` keep
  `#![forbid(unsafe_code)]`.

## Java layer

- `packaging/android/src/dev/darky/darky/` keeps `DarkyActivity.java` focused
  on lifecycle and JNI entry points.
- Delegate subsystems to package-private helper classes compatible with
  `javac -source 8 -target 8` and `d8`.
- Update `DESIGN.md` class count when adding or removing classes.

## Agent anti-loop rule

- Split one file per step, then immediately run targeted `cargo test` and
  `cargo clippy --all-targets --offline --locked -- -D warnings` before moving
  to the next file.
- Never mix behavior changes with structural refactors; splits and extractions
  are strictly mechanical.

## Documentation

- Keep project docs (`README.md`, `DESIGN.md`, `SECURITY.md`, `docs/skills/`)
  up to date and moving forward with the project: whenever behavior,
  architecture, contracts, commands, configuration or UI changes, update the
  affected docs in the same change. Correct or remove stale facts instead of
  layering new notes on top.
