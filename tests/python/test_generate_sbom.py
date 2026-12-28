#!/usr/bin/env python3
"""Unit tests for deterministic CycloneDX SBOM generation."""

from __future__ import annotations

import importlib.util
import json
import pathlib
import re
import sys
import types
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "generate-sbom.py"


def load_sbom_module() -> types.ModuleType:
    spec = importlib.util.spec_from_file_location("darky_generate_sbom", SCRIPT)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load {SCRIPT}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


class GenerateSbomTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.sbom = load_sbom_module()

    def test_cyclonedx_document_has_required_attestation_fields(self) -> None:
        components = [
            {
                "type": "library",
                "bom-ref": "pkg:cargo/example@1.2.3",
                "name": "example",
                "version": "1.2.3",
                "purl": "pkg:cargo/example@1.2.3",
            }
        ]
        document = self.sbom.build_document("cargo", components)
        self.assertEqual(document["bomFormat"], "CycloneDX")
        self.assertEqual(document["specVersion"], "1.5")
        self.assertEqual(document["version"], 1)
        serial = document["serialNumber"]
        self.assertRegex(
            serial,
            re.compile(
                r"^urn:uuid:[0-9a-f]{8}-[0-9a-f]{4}-5[0-9a-f]{3}-"
                r"[89ab][0-9a-f]{3}-[0-9a-f]{12}$"
            ),
        )
        self.assertEqual(document["components"], components)
        self.assertEqual(document["metadata"]["component"]["type"], "application")

    def test_serial_number_is_deterministic_and_content_addressed(self) -> None:
        components = [
            {
                "type": "library",
                "bom-ref": "pkg:cargo/example@1.2.3",
                "name": "example",
                "version": "1.2.3",
                "purl": "pkg:cargo/example@1.2.3",
            }
        ]
        first = json.dumps(self.sbom.build_document("cargo", components), sort_keys=True)
        second = json.dumps(self.sbom.build_document("cargo", components), sort_keys=True)
        self.assertEqual(first, second)

        other = self.sbom.build_document(
            "rootfs",
            [
                {
                    "type": "library",
                    "bom-ref": "pkg:deb/debian/base-files@13.8?arch=arm64&distro=debian-13",
                    "name": "base-files",
                    "version": "13.8",
                    "purl": "pkg:deb/debian/base-files@13.8?arch=arm64&distro=debian-13",
                }
            ],
        )
        self.assertNotEqual(
            self.sbom.build_document("cargo", components)["serialNumber"],
            other["serialNumber"],
        )


if __name__ == "__main__":
    unittest.main()
