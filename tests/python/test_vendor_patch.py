"""Guards for the local glyphon patch and supply-chain metadata."""

from __future__ import annotations

import pathlib
import re
import unittest


ROOT = pathlib.Path(__file__).resolve().parents[2]


class VendorPatchTests(unittest.TestCase):
    def test_workspace_redirects_glyphon_to_vendor_copy(self) -> None:
        cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
        self.assertIn("[patch.crates-io]", cargo)
        self.assertRegex(
            cargo,
            r'(?m)^\s*glyphon\s*=\s*\{\s*path\s*=\s*"vendor/glyphon"\s*\}',
        )

    def test_vendored_shader_drops_naga_incompatible_invariant(self) -> None:
        shader = (ROOT / "vendor/glyphon/src/shader.wgsl").read_text(
            encoding="utf-8"
        )
        code = "\n".join(
            line.split("//", 1)[0] for line in shader.splitlines()
        )
        self.assertIsNone(
            re.search(r"@invariant\b", code),
            "vendor/glyphon shader must not use @invariant (naga 30 GLSL bug)",
        )
        patch_notes = (ROOT / "vendor/glyphon/PATCH.md").read_text(encoding="utf-8")
        self.assertIn("@invariant", patch_notes)
        self.assertIn("audited during security review", patch_notes)

    def test_vendored_glyphon_uses_patched_lru_floor(self) -> None:
        manifest = (ROOT / "vendor/glyphon/Cargo.toml").read_text(encoding="utf-8")
        match = re.search(
            r'(?m)^lru\s*=\s*\{[^}]*version\s*=\s*"(\d+)\.(\d+)\.(\d+)"',
            manifest,
        )
        self.assertIsNotNone(match, "vendored glyphon must declare an lru version")
        version = tuple(int(part) for part in match.groups())
        self.assertGreaterEqual(
            version,
            (0, 18, 2),
            "lru floor must stay >=0.18.2 for RUSTSEC-2026-0253",
        )
        patch_notes = (ROOT / "vendor/glyphon/PATCH.md").read_text(encoding="utf-8")
        self.assertIn("RUSTSEC-2026-0253", patch_notes)

    def test_dependabot_covers_rust_and_actions(self) -> None:
        dependabot = (ROOT / ".github/dependabot.yml").read_text(encoding="utf-8")
        found = set()
        limits = []
        for line in dependabot.splitlines():
            stripped = line.strip()
            if stripped.startswith("- "):
                stripped = stripped[2:].strip()
            if stripped.startswith("package-ecosystem:"):
                found.add(stripped.split(":", 1)[1].strip().strip("\"'"))
            elif stripped.startswith("open-pull-requests-limit:"):
                limits.append(int(stripped.split(":", 1)[1].strip()))
        self.assertEqual(found, {"cargo", "github-actions"})
        self.assertEqual(len(limits), 2)
        self.assertTrue(all(limit == 1 for limit in limits))


if __name__ == "__main__":
    unittest.main()
