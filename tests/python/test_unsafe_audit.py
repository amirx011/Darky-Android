"""Guardrail: every first-party unsafe block is documented in the audit."""

from __future__ import annotations

import pathlib
import re
import unittest


ROOT = pathlib.Path(__file__).resolve().parents[2]
AUDIT = ROOT / "docs/security/unsafe-audit.md"
SCAN_ROOTS = [
    ROOT / "crates/darky-app/src",
    ROOT / "crates/darky-core/src",
    ROOT / "crates/darky-render/src",
    ROOT / "crates/darky-term/src",
    ROOT / "vendor/glyphon/src",
]
UNSAFE_RE = re.compile(r"\bunsafe\s*(?:\{|fn\b|impl\b|trait\b|extern\b)")


def rust_files() -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for root in SCAN_ROOTS:
        files.extend(sorted(root.rglob("*.rs")))
    return files


def strip_non_code(text: str) -> list[str]:
    """Drop line comments and string literals conservatively for unsafe scanning."""
    lines = []
    for line in text.splitlines():
        code = line.split("//", 1)[0]
        code = re.sub(r'"(?:\\.|[^"\\])*"', '""', code)
        lines.append(code)
    return lines


class UnsafeAuditTests(unittest.TestCase):
    def test_forbid_attrs_on_safe_crates(self) -> None:
        for path in (
            ROOT / "crates/darky-term/src/lib.rs",
            ROOT / "crates/darky-render/src/lib.rs",
        ):
            text = path.read_text(encoding="utf-8")
            self.assertIn("#![forbid(unsafe_code)]", text, f"{path} lacks forbid")
        app = (ROOT / "crates/darky-app/src/lib.rs").read_text(encoding="utf-8")
        self.assertIn('cfg_attr(not(target_os = "android"), forbid(unsafe_code))', app)

    def test_every_unsafe_site_has_safety_comment_and_audit_entry(self) -> None:
        audit = AUDIT.read_text(encoding="utf-8")
        missing_comments: list[str] = []
        audited_files: set[str] = set()
        for path in rust_files():
            lines = path.read_text(encoding="utf-8").splitlines()
            code = strip_non_code("\n".join(lines))
            for index, line in enumerate(code):
                if not UNSAFE_RE.search(line):
                    continue
                if "unsafe_code" in line or "unsafe_paste" in line:
                    continue
                audited_files.add(path.relative_to(ROOT).as_posix())
                window = "\n".join(lines[max(0, index - 7) : index + 1])
                if "SAFETY:" not in window:
                    missing_comments.append(f"{path.relative_to(ROOT)}:{index + 1}")
        self.assertEqual(
            missing_comments,
            [],
            "unsafe sites without a nearby // SAFETY: comment",
        )
        self.assertIn("crates/darky-core/src/pty.rs", audit)
        self.assertIn("crates/darky-app/src/android/helper_server.rs", audit)
        self.assertIn("crates/darky-app/src/android/jni_bridge.rs", audit)
        self.assertIn("vendor/glyphon", audit)
        for rel in sorted(audited_files):
            if rel.startswith("vendor/glyphon/"):
                continue
            self.assertIn(rel, audit, f"{rel} has unsafe code but is not in unsafe-audit.md")


if __name__ == "__main__":
    unittest.main()
