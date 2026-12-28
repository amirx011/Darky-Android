# Darky fuzz targets

Coverage-guided fuzzing uses `cargo-fuzz` (libFuzzer). The crate is excluded
from the main workspace and uses the `darky` crate's `fuzzing` feature, which
exposes read-only entry points for app-side parsers without changing
production APIs.

## Targets

| Target | Surface |
|---|---|
| `term_parser` | `darky-term` VT/CSI/OSC/DCS/APC parser + resize/alt-screen invariants |
| `helper_proto` | `DKY1` request/response framing, shell-word parser, helper argument/path helpers |
| `config_parsers` | JSON config/theme loader, Termux keybar properties, OpenSSH config parser |
| `archive_paths` | Archive member names, ZIP symlink targets, backup/restore symlink rewrites |
| `kitty_zmodem` | ZModem scanner/framing, Kitty/Sixel/OSC paths and PNG decoder |

Each target has a small checked-in seed corpus under `fuzz/corpus/<target>/`.
CI runs all targets weekly via `.github/workflows/fuzz.yml` (30 minutes per
target in a parallel matrix), uploads crash artifacts and the evolving corpus,
and fails on any crash or invariant violation. Any crash must be reproduced,
minimized, fixed with a regression test, and triaged before the next run.

## Running locally

```bash
rustup toolchain install nightly
cargo install cargo-fuzz --locked --version 0.13.2
cargo +nightly fuzz list
cargo +nightly fuzz run term_parser fuzz/corpus/term_parser -- -max_total_time=300
```

The targets only use pure Rust parsers plus `darky-app`'s read-only fuzz
module. FFI/JNI/libc code is intentionally out of scope for libFuzzer and is
covered by unit tests, the unsafe audit, Miri for `darky-term`, and the MASTG
dynamic assessment on Android.
