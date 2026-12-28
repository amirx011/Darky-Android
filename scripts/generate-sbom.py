#!/usr/bin/env python3
"""Generate deterministic CycloneDX SBOMs for Darky release artifacts.

Two inventories are supported:

* ``cargo``  — every package resolved by ``cargo metadata --locked``.
* ``rootfs`` — every Debian package listed in the guest rootfs
  ``/var/lib/dpkg/status`` file, read directly from ``rootfs.zip``.

The output is CycloneDX JSON 1.5 with a deterministic content-derived
serialNumber (required by GitHub SBOM attestations) and no timestamps, so
identical inputs produce byte-identical files.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import subprocess
import sys
import uuid
import zipfile


def _normalize_license(raw: str) -> dict:
    value = raw.strip()
    if not value:
        return {}
    # Cargo manifests sometimes use the legacy slash form.
    expression = value.replace("/", " OR ")
    return {"expression": expression}


def cargo_components(project_root: pathlib.Path) -> list[dict]:
    manifest = project_root / "Cargo.toml"
    output = subprocess.run(
        [
            "cargo",
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--manifest-path",
            str(manifest),
        ],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    metadata = json.loads(output)
    components: list[dict] = []
    seen: set[tuple[str, str]] = set()
    for package in sorted(
        metadata.get("packages", []),
        key=lambda item: (item.get("name", ""), item.get("version", "")),
    ):
        name = package.get("name")
        version = package.get("version")
        if not name or not version:
            continue
        key = (name, version)
        if key in seen:
            continue
        seen.add(key)
        purl = f"pkg:cargo/{name}@{version}"
        component: dict = {
            "type": "library",
            "bom-ref": purl,
            "name": name,
            "version": version,
            "purl": purl,
        }
        license_value = package.get("license")
        if isinstance(license_value, str):
            licenses = _normalize_license(license_value)
            if licenses:
                component["licenses"] = [licenses]
        if package.get("source"):
            component["properties"] = [
                {"name": "darky:cargo-source", "value": str(package["source"])}
            ]
        components.append(component)
    return components


def _parse_dpkg_status(raw: str) -> list[dict]:
    packages: list[dict] = []
    current: dict[str, str] = {}
    last_key: str | None = None
    for line in raw.splitlines():
        if not line.strip():
            if current:
                packages.append(current)
                current = {}
                last_key = None
            continue
        if line[0] in " \t" and last_key is not None:
            current[last_key] += "\n" + line.strip()
            continue
        if ":" not in line:
            continue
        key, value = line.split(":", 1)
        last_key = key.strip()
        current[last_key] = value.strip()
    if current:
        packages.append(current)
    return packages


def rootfs_components(rootfs_zip: pathlib.Path) -> list[dict]:
    with zipfile.ZipFile(rootfs_zip) as archive:
        candidates = [
            name
            for name in archive.namelist()
            if name.lstrip("./") == "var/lib/dpkg/status"
        ]
        if not candidates:
            raise SystemExit(
                f"generate-sbom: {rootfs_zip} does not contain var/lib/dpkg/status"
            )
        raw = archive.read(candidates[0]).decode("utf-8", errors="replace")
    components: list[dict] = []
    seen: set[tuple[str, str, str]] = set()
    for entry in _parse_dpkg_status(raw):
        name = entry.get("Package", "").strip()
        version = entry.get("Version", "").strip()
        arch = entry.get("Architecture", "").strip()
        if not name or not version:
            continue
        if entry.get("Status", "").strip() not in ("", "install ok installed"):
            continue
        key = (name, version, arch)
        if key in seen:
            continue
        seen.add(key)
        qualifiers = []
        if arch:
            qualifiers.append(f"arch={arch}")
        qualifiers.append("distro=debian-13")
        purl = f"pkg:deb/debian/{name}@{version}?{'&'.join(qualifiers)}"
        component: dict = {
            "type": "library",
            "bom-ref": purl,
            "name": name,
            "version": version,
            "purl": purl,
        }
        properties = []
        source = entry.get("Source", "").strip()
        if source:
            properties.append({"name": "darky:debian-source", "value": source})
        if arch:
            properties.append({"name": "darky:architecture", "value": arch})
        if properties:
            component["properties"] = properties
        components.append(component)
    components.sort(key=lambda item: (item["name"], item["version"], item["purl"]))
    return components


def deterministic_serial_number(kind: str, components: list[dict]) -> str:
    payload = json.dumps(
        {"kind": kind, "components": components},
        sort_keys=True,
        separators=(",", ":"),
        ensure_ascii=False,
    ).encode("utf-8")
    digest = hashlib.sha256(payload).digest()
    return f"urn:uuid:{uuid.UUID(bytes=digest[:16], version=5)}"


def build_document(kind: str, components: list[dict]) -> dict:
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": deterministic_serial_number(kind, components),
        "version": 1,
        "metadata": {
            "tools": {
                "components": [
                    {
                        "type": "application",
                        "name": "darky-generate-sbom",
                        "version": "1.0.0",
                    }
                ]
            },
            "component": {
                "type": "application",
                "name": "darky-android",
                "description": f"Darky Android {kind} SBOM",
            },
        },
        "components": components,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="kind", required=True)

    cargo = subparsers.add_parser("cargo", help="Rust workspace dependency SBOM")
    cargo.add_argument("--project-root", type=pathlib.Path)
    cargo.add_argument("--out", type=pathlib.Path, required=True)

    rootfs = subparsers.add_parser("rootfs", help="Debian guest package SBOM")
    rootfs.add_argument("--rootfs-zip", type=pathlib.Path, required=True)
    rootfs.add_argument("--out", type=pathlib.Path, required=True)

    args = parser.parse_args(argv)
    if args.kind == "cargo":
        root = (args.project_root or pathlib.Path(__file__).resolve().parent.parent).resolve()
        components = cargo_components(root)
    else:
        components = rootfs_components(args.rootfs_zip)

    document = build_document(args.kind, components)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(
        json.dumps(document, indent=2, sort_keys=True, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    print(f"generate-sbom: wrote {len(components)} components to {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
