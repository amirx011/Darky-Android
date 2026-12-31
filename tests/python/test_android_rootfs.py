#!/usr/bin/env python3
"""Unit tests for scripts/android-rootfs.py cache invalidation and rootfs repair."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import os
import pathlib
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile
import sys
import types
import unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "android-rootfs.py"


def load_rootfs_module() -> types.ModuleType:
    spec = importlib.util.spec_from_file_location("darky_android_rootfs", SCRIPT)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load {SCRIPT}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


class AndroidRootfsTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.rootfs = load_rootfs_module()

    def make_temp_dir(self) -> pathlib.Path:
        base = "/tmp/opencode" if pathlib.Path("/tmp/opencode").is_dir() else None
        return pathlib.Path(tempfile.mkdtemp(prefix="darky-rootfs-", dir=base))

    def test_ensure_root_entry_creates_repairs_and_inserts(self) -> None:
        rootfs = self.rootfs
        directory = self.make_temp_dir()
        self.addCleanup(shutil.rmtree, directory, True)

        passwd = directory / "etc" / "passwd"
        desired = "root:x:0:0:root:/root:/bin/bash"
        rootfs.ensure_root_entry(passwd, "root:", desired, desired)
        self.assertEqual(passwd.read_text(encoding="utf-8"), desired + "\n")
        self.assertEqual(passwd.stat().st_mode & 0o777, 0o644)

        # A mismatched root line is repaired while other entries survive.
        passwd.write_text(
            "root:x:0:0:root:/root:/bin/sh\n"
            "daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin\n",
            encoding="utf-8",
        )
        rootfs.ensure_root_entry(passwd, "root:", desired, desired)
        self.assertEqual(
            passwd.read_text(encoding="utf-8"),
            desired + "\ndaemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin\n",
        )

        # A missing root entry is inserted first without dropping others.
        group = directory / "etc" / "group"
        group.write_text("daemon:x:1:\n", encoding="utf-8")
        rootfs.ensure_root_entry(group, "root:", "root:x:0:", "root:x:0:")
        self.assertEqual(
            group.read_text(encoding="utf-8"),
            "root:x:0:\ndaemon:x:1:\n",
        )

        # Idempotent on an already-correct entry.
        rootfs.ensure_root_entry(group, "root:", "root:x:0:", "root:x:0:")
        self.assertEqual(
            group.read_text(encoding="utf-8"),
            "root:x:0:\ndaemon:x:1:\n",
        )

    def test_apply_rootfs_config_repairs_root_entries_and_installs_shell_hooks(self) -> None:
        rootfs = self.rootfs
        directory = self.make_temp_dir()
        self.addCleanup(shutil.rmtree, directory, True)
        etc = directory / "etc"
        (etc / "zsh").mkdir(parents=True)
        (etc / "passwd").write_text(
            "root:x:0:0:root:/root:/bin/sh\nnobody:x:65534:65534::/nonexistent:/usr/sbin/nologin\n",
            encoding="utf-8",
        )
        (etc / "group").write_text("root:x:0:wheel\nusers:x:100:\n", encoding="utf-8")
        (etc / "zsh" / "zshrc").write_text("setopt prompt_subst", encoding="utf-8")
        rootfs.apply_rootfs_config(directory, "x86_64", "amd64")

        passwd = (etc / "passwd").read_text(encoding="utf-8").splitlines()
        self.assertEqual(passwd[0], "root:x:0:0:root:/root:/bin/bash")
        self.assertIn(
            "nobody:x:65534:65534::/nonexistent:/usr/sbin/nologin", passwd
        )
        group = (etc / "group").read_text(encoding="utf-8").splitlines()
        self.assertEqual(group[0], "root:x:0:")
        self.assertIn("users:x:100:", group)
        self.assertTrue((etc / "profile.d" / "00-darky-osc7.sh").is_file())
        self.assertTrue((etc / "zsh" / "zshrc.d" / "00-darky-osc7.zsh").is_file())
        asound = (etc / "asound.conf").read_text(encoding="utf-8")
        self.assertIn("# Darky Android audio output (managed by Darky)", asound)
        self.assertIn("pcm_type.darky", asound)
        self.assertIn(
            'lib "/usr/lib/darky/libasound_module_pcm_darky.so"', asound
        )
        self.assertIn("pcm.darky_sink", asound)
        self.assertIn("type darky", asound)
        self.assertNotIn("type file", asound)
        self.assertNotIn('slave.pcm "null"', asound)
        self.assertIn("pcm.!default darky_out", asound)
        self.assertIn("format S16_LE", asound)
        self.assertIn("rate 48000", asound)
        self.assertIn("channels 2", asound)
        self.assertIn("00-darky-osc7.zsh", (etc / "zsh" / "zshrc").read_text(encoding="utf-8"))
        self.assertTrue(directory.joinpath("usr/local/sbin/darky-dpkg-hook").is_file())
        self.assertEqual(stat.S_IMODE((directory / "data").stat().st_mode), 0o755)
        self.assertEqual(
            stat.S_IMODE((directory / "data/data/dev.darky.darky").stat().st_mode),
            0o700,
        )
        self.assertEqual(
            stat.S_IMODE((directory / "data/user/0/dev.darky.darky").stat().st_mode),
            0o700,
        )

    def test_debian_sources_use_https_mirrors(self) -> None:
        rootfs = self.rootfs
        self.assertTrue(rootfs.DEBIAN_ARCHIVE.startswith("https://"))
        self.assertTrue(rootfs.DEBIAN_SECURITY_ARCHIVE.startswith("https://"))
        self.assertNotIn("http://", rootfs.APT_SOURCES)
        self.assertIn(rootfs.DEBIAN_ARCHIVE, rootfs.APT_SOURCES)
        self.assertIn(rootfs.DEBIAN_SECURITY_ARCHIVE, rootfs.APT_SOURCES)
        # The build-time freshness bypass is deliberate and documented; keep
        # the signature requirement so stale metadata is still authenticated.
        self.assertIn(
            "Acquire::Check-Valid-Until=false",
            (ROOT / "scripts" / "android-rootfs.py").read_text(encoding="utf-8"),
        )
        self.assertIn(
            "Signed-By: /usr/share/keyrings/debian-archive-keyring.pgp",
            rootfs.APT_SOURCES,
        )

    def test_bootstrap_seeds_host_ca_bundle_for_https(self) -> None:
        rootfs = self.rootfs
        directory = self.make_temp_dir()
        self.addCleanup(shutil.rmtree, directory, True)
        tree = directory / "rootfs"
        host_bundle = directory / "host-ca.crt"
        host_bundle.write_text("-----BEGIN CERTIFICATE-----\nhost\n", encoding="utf-8")
        with mock.patch.object(rootfs, "HOST_CA_BUNDLES", (host_bundle,)):
            rootfs.seed_https_bootstrap_ca(tree)
        guest_bundle = tree / "etc/ssl/certs/ca-certificates.crt"
        self.assertEqual(guest_bundle.read_text(encoding="utf-8"), host_bundle.read_text(encoding="utf-8"))
        self.assertEqual(stat.S_IMODE(guest_bundle.stat().st_mode), 0o644)
        cert_pem = tree / "usr/lib/ssl/cert.pem"
        certs_dir = tree / "usr/lib/ssl/certs"
        self.assertTrue(cert_pem.is_symlink())
        self.assertEqual(os.readlink(cert_pem), "/etc/ssl/certs/ca-certificates.crt")
        self.assertTrue(certs_dir.is_symlink())
        self.assertEqual(os.readlink(certs_dir), "/etc/ssl/certs")

        # An already-installed guest trust store is left untouched.
        guest_bundle.write_text("guest certs\n", encoding="utf-8")
        with mock.patch.object(rootfs, "HOST_CA_BUNDLES", (host_bundle,)):
            rootfs.seed_https_bootstrap_ca(tree)
        self.assertEqual(guest_bundle.read_text(encoding="utf-8"), "guest certs\n")

        # Missing host trust anchors fail closed rather than falling back to HTTP.
        with mock.patch.object(rootfs, "HOST_CA_BUNDLES", (directory / "missing.crt",)):
            with self.assertRaises(SystemExit):
                rootfs.seed_https_bootstrap_ca(directory / "empty-rootfs")

    def test_helper_cache_stamp_tracks_revision_and_source_hash(self) -> None:
        rootfs = self.rootfs
        directory = self.make_temp_dir()
        self.addCleanup(shutil.rmtree, directory, True)
        source = directory / "packaging" / "android-helper" / "darky.c"
        source.parent.mkdir(parents=True)
        source.write_text("/* first */\n", encoding="utf-8")
        script = directory / "scripts" / "build-android-helper.sh"
        script.parent.mkdir(parents=True)
        script.write_text("#!/bin/sh\n", encoding="utf-8")

        with mock.patch.object(rootfs, "ROOT", directory):
            first = rootfs.helper_cache_stamp()
            expected_digest = hashlib.sha256(b"/* first */\n").hexdigest()
            expected_script_digest = hashlib.sha256(b"#!/bin/sh\n").hexdigest()
            self.assertEqual(
                first,
                f"helper_revision={rootfs.HELPER_REVISION}\n"
                f"helper_source_sha256={expected_digest}\n"
                f"helper_script_sha256={expected_script_digest}\n",
            )

            source.write_text("/* second */\n", encoding="utf-8")
            second = rootfs.helper_cache_stamp()
            self.assertNotEqual(first, second)
            self.assertIn(hashlib.sha256(b"/* second */\n").hexdigest(), second)

            script.write_text("#!/bin/sh\n# changed\n", encoding="utf-8")
            script_changed = rootfs.helper_cache_stamp()
            self.assertNotEqual(second, script_changed)
            self.assertIn(
                hashlib.sha256(b"#!/bin/sh\n# changed\n").hexdigest(),
                script_changed,
            )

            bumped = rootfs.HELPER_REVISION + 1
            with mock.patch.object(rootfs, "HELPER_REVISION", bumped):
                third = rootfs.helper_cache_stamp()
                self.assertNotEqual(script_changed, third)
                self.assertIn(f"helper_revision={bumped}\n", third)

    def test_ensure_helper_tree_invalidates_on_stamp_and_magic_changes(self) -> None:
        rootfs = self.rootfs
        directory = self.make_temp_dir()
        self.addCleanup(shutil.rmtree, directory, True)
        source = directory / "packaging" / "android-helper" / "darky.c"
        source.parent.mkdir(parents=True)
        source.write_text("/* v1 */\n", encoding="utf-8")
        expected_v1_digest = hashlib.sha256(b"/* v1 */\n").hexdigest()
        build_script = directory / "scripts" / "build-android-helper.sh"
        build_script.parent.mkdir(parents=True)
        build_script.write_text("#!/bin/sh\n", encoding="utf-8")
        script_digest = hashlib.sha256(b"#!/bin/sh\n").hexdigest()
        cache = directory / "cache"
        binary = cache / "helper" / "x86_64" / "darky"
        stamp = binary.with_suffix(".stamp")
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b"\x7fELFrest")
        stamp.write_text(
            f"helper_revision={rootfs.HELPER_REVISION}\n"
            f"helper_source_sha256={expected_v1_digest}\n"
            f"helper_script_sha256={script_digest}\n",
            encoding="utf-8",
        )

        with mock.patch.object(rootfs, "ROOT", directory):
            # A valid ELF with a matching stamp is reused without rebuilding.
            with mock.patch.object(rootfs.subprocess, "run") as run:
                self.assertEqual(
                    rootfs.ensure_helper_tree(cache, "x86_64", offline=True), binary
                )
                run.assert_not_called()

            # Changing darky.c makes the cache stale in offline mode.
            source.write_text("/* v2 */\n", encoding="utf-8")
            with self.assertRaises(SystemExit) as stale:
                rootfs.ensure_helper_tree(cache, "x86_64", offline=True)
            self.assertIn("stale", str(stale.exception))

            # With network allowed, the stale binary is removed and rebuilt.
            calls = []

            def fake_build(command, check=False, **kwargs):
                calls.append(command)
                self.assertIs(check, True)
                binary.write_bytes(b"\x7fELFrebuilt")
                return subprocess.CompletedProcess(command, 0)

            with mock.patch.object(rootfs.subprocess, "run", side_effect=fake_build):
                self.assertEqual(
                    rootfs.ensure_helper_tree(cache, "x86_64", offline=False), binary
                )
            self.assertEqual(len(calls), 1)
            self.assertIn("build-android-helper.sh", " ".join(calls[0]))
            self.assertIn("--abi", calls[0])
            self.assertEqual(binary.read_bytes(), b"\x7fELFrebuilt")
            self.assertEqual(stamp.read_text(encoding="utf-8"), rootfs.helper_cache_stamp())

            # A non-ELF binary is rejected even when its stamp matches.
            binary.write_bytes(b"NOPE")
            with self.assertRaises(SystemExit) as invalid:
                rootfs.ensure_helper_tree(cache, "x86_64", offline=True)
            self.assertIn("invalid", str(invalid.exception))

            # A missing cached helper fails cleanly offline.
            binary.unlink()
            with self.assertRaises(SystemExit) as missing:
                rootfs.ensure_helper_tree(cache, "x86_64", offline=True)
            self.assertIn("missing cached Android helper", str(missing.exception))

    def test_runtime_stages_guest_alsa_plugin_for_every_abi(self) -> None:
        rootfs = self.rootfs
        plugin = "libexec/darky/libasound_module_pcm_darky.so"
        self.assertIn(plugin, rootfs.RUNTIME_CACHE_FILES)
        self.assertIn(plugin, rootfs.RUNTIME_ZIP_FILES)
        source = ROOT / "packaging/android-audio/darky_pcm.c"
        self.assertTrue(source.is_file(), "guest ALSA plugin source is missing")
        text = source.read_text(encoding="utf-8")
        self.assertIn("_snd_pcm_darky_open", text)
        self.assertIn("__snd_pcm_darky_open_dlsym_pcm_001", text)
        self.assertIn("SND_PCM_ACCESS_MMAP_INTERLEAVED", text)
        self.assertIn("O_NONBLOCK", text)
        self.assertIn("timerfd_create", text)
        self.assertIn("/run/darky/audio-latency", text)
        script = (ROOT / "scripts/build-android-runtime.sh").read_text(
            encoding="utf-8"
        )
        self.assertIn("packaging/android-audio/darky_pcm.c", script)
        self.assertIn("libasound_module_pcm_darky.so", script)
        self.assertIn("--target=\"${machine}-linux-gnu\"", script)
        # Standard ALSA plugins depend on libasound so dlopen(RTLD_LOCAL)
        # loaders (Python ctypes, etc.) can resolve the ioplug symbols.
        self.assertIn("libasound.so.2", script)
        self.assertIn("--no-as-needed", script)

    def test_runtime_tree_ready_invalidates_on_patch_digest_change(self) -> None:
        rootfs = self.rootfs
        directory = self.make_temp_dir()
        self.addCleanup(shutil.rmtree, directory, True)
        patch = directory / "packaging/android-runtime/patches/proot-android-seccomp.patch"
        patch.parent.mkdir(parents=True, exist_ok=True)
        patch.write_text("--- a/file\n+++ b/file\n", encoding="utf-8")
        tree = directory / "runtime"
        for relative in rootfs.RUNTIME_CACHE_FILES:
            path = tree / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("x", encoding="utf-8")
        manifest = tree / "share/doc/darky-android/artifacts.txt"
        digest = hashlib.sha256(patch.read_bytes()).hexdigest()
        manifest.write_text(
            f"Runtime revision: {rootfs.RUNTIME_REVISION}\n"
            f"  patch sha256: {digest}\n",
            encoding="utf-8",
        )

        with mock.patch.object(rootfs, "ROOT", directory), mock.patch.object(
            rootfs, "PROOT_PATCH", patch
        ):
            self.assertTrue(rootfs.runtime_tree_ready(tree))

            # Editing the patch invalidates the cached runtime.
            patch.write_text("--- a/file\n+++ b/file\n@@ -1 +1 @@\n", encoding="utf-8")
            self.assertFalse(rootfs.runtime_tree_ready(tree))

            # Updating the manifest restores readiness until a file disappears.
            new_digest = hashlib.sha256(patch.read_bytes()).hexdigest()
            manifest.write_text(
                f"Runtime revision: {rootfs.RUNTIME_REVISION}\n"
                f"  patch sha256: {new_digest}\n",
                encoding="utf-8",
            )
            self.assertTrue(rootfs.runtime_tree_ready(tree))
            (tree / "bin/proot").unlink()
            self.assertFalse(rootfs.runtime_tree_ready(tree))

            # A revision bump also invalidates; a missing patch is an error.
            (tree / "bin/proot").write_text("x", encoding="utf-8")
            with mock.patch.object(rootfs, "RUNTIME_REVISION", rootfs.RUNTIME_REVISION + 1):
                self.assertFalse(rootfs.runtime_tree_ready(tree))
            patch.unlink()
            with self.assertRaises(SystemExit):
                rootfs.runtime_tree_ready(tree)

    def test_apt_conf_matches_android_launcher_config(self) -> None:
        rootfs = self.rootfs
        self.assertIn('DPkg::Lock::Timeout "60";', rootfs.APT_CONF)
        rust_source = (ROOT / "crates" / "darky-app" / "src" / "android" / "mod.rs").read_text(
            encoding="utf-8"
        )
        match = re.search(
            r'const APT_CONF: &str = "((?:[^"\\]|\\.)*)";',
            rust_source,
            re.DOTALL,
        )
        self.assertIsNotNone(match, "APT_CONF constant not found in android/mod.rs")
        rust_conf = json.loads('"' + match.group(1) + '"')
        self.assertEqual(rootfs.APT_CONF, rust_conf)
        self.assertIn('DPkg::Lock::Timeout "60";', rust_conf)

    def test_proot_patch_applies_cleanly_with_zero_fuzz(self) -> None:
        rootfs = self.rootfs
        if shutil.which("patch") is None:
            self.skipTest("patch utility is not installed")
        cache = pathlib.Path(
            os.environ.get("DARKY_ANDROID_CACHE", str(pathlib.Path.home() / ".cache/darky/android"))
        )
        tar_path = cache / "sources" / f"proot-{rootfs.PROOT_VERSION}.tar.gz"
        if not tar_path.is_file():
            self.skipTest(f"pinned proot tarball is not cached at {tar_path}")
        patch_path = ROOT / "packaging/android-runtime/patches/proot-android-seccomp.patch"
        directory = self.make_temp_dir()
        self.addCleanup(shutil.rmtree, directory, True)
        with tarfile.open(tar_path, "r:gz") as archive:
            try:
                archive.extractall(directory, filter="data")
            except TypeError:  # pragma: no cover - older Python without filter
                archive.extractall(directory)
        source_dir = directory / f"proot-{rootfs.PROOT_VERSION}"
        self.assertTrue(source_dir.is_dir(), f"missing extracted source in {directory}")
        result = subprocess.run(
            ["patch", "-p1", "--batch", "--forward", "-F", "0", "--dry-run"],
            cwd=source_dir,
            input=patch_path.read_bytes(),
            capture_output=True,
        )
        output = (result.stdout + result.stderr).decode("utf-8", "replace")
        self.assertEqual(result.returncode, 0, output)
        self.assertNotIn("FAILED", output)
        self.assertNotIn("fuzz", output.lower())

    def test_proot_link2symlink_patch_tolerates_stale_l2s_links(self) -> None:
        patch = (
            ROOT
            / "packaging/android-runtime/patches/proot-android-seccomp.patch"
        ).read_text(encoding="utf-8")
        c_section = patch.split("+++ b/src/extension/link2symlink/link2symlink.c", 1)[1]
        # Stale/broken l2s links must not redirect lstat/unlink to a missing
        # final target, and failed bookkeeping operations must tolerate ENOENT.
        self.assertIn("parse_link_count", c_section)
        self.assertIn("if (lstat(path2, &statl) < 0)", c_section)
        self.assertIn("if (size < 0) {", c_section)
        self.assertIn("if (size == -ENOENT)", c_section)
        self.assertIn("AT_REMOVEDIR", c_section)

    def test_proot_link2symlink_patch_stages_symlinks_and_rolls_back(self) -> None:
        patch = (
            ROOT
            / "packaging/android-runtime/patches/proot-android-seccomp.patch"
        ).read_text(encoding="utf-8")
        c_section = patch.split("+++ b/src/extension/link2symlink/link2symlink.c", 1)[1]
        # Reconstruct the post-patch C text from context and added lines so
        # removed pre-patch calls cannot satisfy the ordering assertions.
        result_lines = []
        for line in c_section.splitlines():
            if line.startswith(("+++", "---", "@@")):
                continue
            if line.startswith("-"):
                continue
            if line.startswith(("+", " ")):
                result_lines.append(line[1:])
        c_section = "\n".join(result_lines)

        # First link(): create the intermediate symlink before moving the
        # original file, and undo both steps if a later step fails.
        stage = c_section.index("status = symlink(final, intermediate);")
        move = c_section.index("status = rename(original, final);")
        self.assertLess(stage, move, "symlink must be staged before rename(original)")
        move_failure = c_section.index(
            "unlink(intermediate);",
            move,
        )
        relink = c_section.index("status = symlink(intermediate, original);", move)
        self.assertLess(move_failure, relink)
        relink_failure = c_section.index("if (rename(final, original) == 0)", relink)
        self.assertIn("unlink(intermediate);", c_section[relink_failure:relink_failure + 160])
        self.assertIn("return -saved_errno;", c_section[move:relink])

        # decrement_link_count(): stage the replacement symlink before
        # renaming the data file, and restore/clean up on each failure.
        decrement_start = c_section.index("link_count--;")
        stage = c_section.index(
            "status = symlink(new_final, new_intermediate);", decrement_start
        )
        move = c_section.index("status = rename(final, new_final);", stage)
        replace = c_section.index(
            "status = rename(new_intermediate, intermediate);", move
        )
        self.assertLess(stage, move)
        self.assertLess(move, replace)
        move_block = c_section[move:replace]
        self.assertIn("unlink(new_intermediate);", move_block)
        self.assertIn("if (saved_errno == ENOENT)", move_block)
        self.assertIn("return 0;", move_block[move_block.index("if (saved_errno == ENOENT)"):])
        replace_block = c_section[replace:replace + 260]
        self.assertIn("unlink(new_intermediate);", replace_block)
        self.assertIn("rename(new_final, final);", replace_block)
        self.assertIn("return -saved_errno;", replace_block)


if __name__ == "__main__":
    unittest.main()
