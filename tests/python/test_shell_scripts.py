#!/usr/bin/env python3
"""Shell syntax, shellcheck and OSC 7 encoding tests for packaged scripts."""

from __future__ import annotations

import importlib.util
import pathlib
import shutil
import subprocess
import tempfile
import sys
import types
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
ROOTFS_SCRIPT = ROOT / "scripts" / "android-rootfs.py"
SCRIPTS = sorted((ROOT / "scripts").glob("*.sh"))
HOOKS = sorted((ROOT / "packaging" / "hooks").glob("*.sh"))
SHELLCHECK = shutil.which("shellcheck") or str(pathlib.Path.home() / ".local/bin/shellcheck")


def load_rootfs_module() -> types.ModuleType:
    spec = importlib.util.spec_from_file_location("darky_android_rootfs_shell", ROOTFS_SCRIPT)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load {ROOTFS_SCRIPT}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


class ShellScriptTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.rootfs = load_rootfs_module()

    def script_files(self) -> list[pathlib.Path]:
        files = SCRIPTS + HOOKS
        self.assertTrue(files, "no shell scripts discovered")
        return files

    def test_scripts_have_valid_bash_syntax(self) -> None:
        for path in self.script_files():
            with self.subTest(script=path.name):
                result = subprocess.run(
                    ["bash", "-n", str(path)], capture_output=True, text=True
                )
                self.assertEqual(result.returncode, 0, result.stderr)

    def test_scripts_pass_shellcheck_warnings(self) -> None:
        if not pathlib.Path(SHELLCHECK).is_file():
            self.skipTest("shellcheck is not installed")
        result = subprocess.run(
            [SHELLCHECK, "-S", "warning", *(str(path) for path in self.script_files())],
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def encode_with_shell(self, shell: str, script: str, path: str) -> str:
        with tempfile.TemporaryDirectory(prefix="darky-osc7-") as directory:
            hook = pathlib.Path(directory) / "hook"
            hook.write_text(script, encoding="utf-8")
            command = (
                f'. "{hook}"\n'
                f'__darky_osc7_encode "{path}"\n'
            )
            result = subprocess.run(
                [shell, "-f", "-c", command],
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            return result.stdout

    def test_osc7_encodes_persian_and_special_paths_in_sh(self) -> None:
        expected = "/root/%D8%B3%D9%84%D8%A7%D9%85"
        self.assertEqual(
            self.encode_with_shell("bash", self.rootfs.OSC7_SH, "/root/سلام"),
            expected,
        )
        self.assertEqual(
            self.encode_with_shell(
                "bash", self.rootfs.OSC7_SH, "/root/space dir/file~name_1.2-a"
            ),
            "/root/space%20dir/file~name_1.2-a",
        )

    def test_osc7_zsh_hook_encodes_persian_path(self) -> None:
        if shutil.which("zsh") is None:
            self.skipTest("zsh is not installed")
        expected = "/root/%D8%B3%D9%84%D8%A7%D9%85"
        self.assertEqual(
            self.encode_with_shell("zsh", self.rootfs.OSC7_ZSH, "/root/سلام"),
            expected,
        )

    def test_osc7_emit_writes_file_uri_escape_sequence(self) -> None:
        with tempfile.TemporaryDirectory(prefix="darky-osc7-") as directory:
            hook = pathlib.Path(directory) / "hook"
            hook.write_text(self.rootfs.OSC7_SH, encoding="utf-8")
            command = (
                f'. "{hook}"\n'
                'HOSTNAME=darky\n'
                'PWD=/root/سلام\n'
                "__darky_osc7_emit\n"
            )
            result = subprocess.run(
                ["bash", "-f", "-c", command], capture_output=True
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(
                result.stdout,
                b"\x1b]7;file://darky/root/%D8%B3%D9%84%D8%A7%D9%85\x1b\\",
            )

    def test_dpkg_hook_contains_shell_integration_and_valid_zsh(self) -> None:
        hook = self.rootfs.DPKG_HOOK_SH
        self.assertIn("00-darky-osc7.zsh", hook)
        self.assertIn("__darky_osc7_encode", hook)
        result = subprocess.run(
            ["sh", "-n"], input=hook, capture_output=True, text=True
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        if shutil.which("zsh") is not None:
            # Extract the embedded ZSH heredoc and check its syntax.
            start = hook.index("<<'ZSH'\n") + len("<<'ZSH'\n")
            end = hook.index("\nZSH\n", start)
            zsh_body = hook[start:end] + "\n"
            with tempfile.TemporaryDirectory(prefix="darky-hook-") as directory:
                path = pathlib.Path(directory) / "hook.zsh"
                path.write_text(zsh_body, encoding="utf-8")
                parsed = subprocess.run(
                    ["zsh", "-n", str(path)], capture_output=True, text=True
                )
                self.assertEqual(parsed.returncode, 0, parsed.stderr)


if __name__ == "__main__":
    unittest.main()
