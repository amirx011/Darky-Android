#!/usr/bin/env python3
"""Protocol and memory-safety tests for packaging/android-helper/darky.c.

The helper is compiled on the host with AddressSanitizer and UndefinedBehaviorSanitizer
and driven against a real Unix-domain socket speaking the DKY1 frame protocol.
"""

from __future__ import annotations

import errno
import os
import pathlib
import shutil
import socket
import struct
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SOURCE = ROOT / "packaging" / "android-helper" / "darky.c"
MAX_RESPONSE_BYTES = 32 * 1024 * 1024


def frame(exit_code: int, stdout: bytes = b"", stderr: bytes = b"") -> bytes:
    return (
        b"DKY1"
        + struct.pack(">III", exit_code, len(stdout), len(stderr))
        + stdout
        + stderr
    )


def legacy_frame(exit_code: int, stdout: bytes = b"", stderr: bytes = b"") -> bytes:
    return str(exit_code).encode() + b"\0" + stdout + b"\0" + stderr


def quote_argument(value: str) -> bytes:
    out = bytearray(b'"')
    for byte in value.encode("utf-8"):
        if byte in b'\\"$`':
            out.append(ord("\\"))
        out.append(byte)
    out.append(ord('"'))
    return bytes(out)


def expected_command(args: list[str]) -> bytes:
    return b" ".join(quote_argument(arg) for arg in args)


class HelperHarness:
    def __init__(self, binary: pathlib.Path, temp_dir: pathlib.Path) -> None:
        self.binary = binary
        self.temp_dir = temp_dir
        self.socket_path = temp_dir / "am.sock"
        self.counter = 0

    def _env(self, socket_path: pathlib.Path | None) -> dict[str, str]:
        env = os.environ.copy()
        env["ASAN_OPTIONS"] = "detect_leaks=1:abort_on_error=1:strict_string_checks=1"
        env["UBSAN_OPTIONS"] = "halt_on_error=1:print_stacktrace=1"
        if socket_path is None:
            env.pop("DARKY_ANDROID_SOCKET", None)
        else:
            env["DARKY_ANDROID_SOCKET"] = str(socket_path)
        return env

    def run(
        self,
        args: list[str],
        response: bytes | None,
        *,
        argv0: str | None = None,
        timeout: float = 10.0,
    ) -> tuple[subprocess.CompletedProcess[bytes], bytes]:
        """Run the helper and return (completed process, received request payload)."""
        self.counter += 1
        sock_path = self.temp_dir / f"h{self.counter}.sock"
        if sock_path.exists():
            sock_path.unlink()
        listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        listener.bind(str(sock_path))
        listener.listen(1)
        listener.settimeout(timeout)
        executable = self.binary
        if argv0 is not None:
            executable = self.temp_dir / argv0
            if executable.exists() or executable.is_symlink():
                executable.unlink()
            executable.symlink_to(self.binary)
        process = subprocess.Popen(
            [str(executable), *args],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=self._env(sock_path),
        )
        request = b""
        try:
            connection, _ = listener.accept()
            with connection:
                connection.settimeout(timeout)
                header = self._recv_exact(connection, 8)
                if header is None:
                    raise AssertionError("helper closed before sending a request frame")
                if header[:4] != b"DKY1":
                    raise AssertionError(f"bad request magic: {header[:4]!r}")
                length = struct.unpack(">I", header[4:8])[0]
                body = self._recv_exact(connection, length)
                if body is None:
                    raise AssertionError("helper closed mid-request")
                request = body
                if response is not None:
                    try:
                        connection.sendall(response)
                    except (BrokenPipeError, ConnectionResetError):
                        pass
                # Closing the connection signals EOF to the helper.
        finally:
            listener.close()
            try:
                sock_path.unlink()
            except FileNotFoundError:
                pass
        stdout, stderr = process.communicate(timeout=timeout)
        return subprocess.CompletedProcess(process.args, process.returncode, stdout, stderr), request

    @staticmethod
    def _recv_exact(connection: socket.socket, size: int) -> bytes | None:
        chunks = bytearray()
        while len(chunks) < size:
            part = connection.recv(size - len(chunks))
            if not part:
                return bytes(chunks) if chunks else None
            chunks.extend(part)
        return bytes(chunks)


@unittest.skipUnless(shutil.which("cc"), "C compiler (cc) is required")
class DarkyHelperTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        temp_root = "/tmp/opencode" if pathlib.Path("/tmp/opencode").is_dir() else None
        cls.temp_dir = pathlib.Path(
            tempfile.mkdtemp(prefix="darky-helper-", dir=temp_root)
        )
        cls.binary = cls.temp_dir / "darky"
        errors = []
        for compiler in ("cc", "clang", "gcc"):
            if not shutil.which(compiler):
                continue
            command = [
                compiler,
                "-O1",
                "-g",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-fsanitize=address,undefined",
                str(SOURCE),
                "-o",
                str(cls.binary),
            ]
            result = subprocess.run(command, capture_output=True, text=True)
            if result.returncode == 0:
                break
            errors.append(f"{compiler}: {result.stderr.strip()}")
        else:
            raise unittest.SkipTest(
                "host C compiler cannot build ASan/UBSan helper: " + "\n".join(errors)
            )
        cls.harness = HelperHarness(cls.binary, cls.temp_dir)

    @classmethod
    def tearDownClass(cls) -> None:
        shutil.rmtree(cls.temp_dir, ignore_errors=True)

    def assertCleanSanitizers(self, result: subprocess.CompletedProcess[bytes]) -> None:
        stderr = result.stderr.decode("utf-8", "replace")
        for marker in (
            "AddressSanitizer",
            "LeakSanitizer",
            "UndefinedBehaviorSanitizer",
            "runtime error:",
            "ERROR:",
        ):
            self.assertNotIn(marker, stderr, f"sanitizer reported {marker}:\n{stderr}")

    def assertHelperSuccess(
        self,
        args: list[str],
        *,
        stdout: bytes = b"",
        stderr: bytes = b"",
        argv0: str | None = None,
    ) -> bytes:
        response = frame(0, stdout, stderr)
        result, request = self.harness.run(args, response, argv0=argv0)
        self.assertCleanSanitizers(result)
        self.assertEqual(result.returncode, 0, result.stderr.decode("utf-8", "replace"))
        self.assertEqual(result.stdout, stdout)
        self.assertEqual(result.stderr, stderr)
        return request

    def test_version_and_help_requests(self) -> None:
        self.assertEqual(
            self.assertHelperSuccess(["version"], stdout=b"1.0.0\n"),
            expected_command(["version"]),
        )
        help_text = b"Usage: darky <command> [args...]\n"
        self.assertEqual(
            self.assertHelperSuccess(["help"], stdout=help_text),
            expected_command(["help"]),
        )

    def test_xdg_style_invocation_name(self) -> None:
        request = self.assertHelperSuccess(
            [],
            stdout=b"clipboard text",
            argv0="darky-clipboard-get",
        )
        self.assertEqual(request, expected_command(["clipboard-get"]))
        request = self.assertHelperSuccess(
            ["https://accounts.example.com/oauth/authorize?client_id=cli"],
            argv0="xdg-open",
        )
        self.assertEqual(
            request,
            expected_command(
                ["open-url", "https://accounts.example.com/oauth/authorize?client_id=cli"]
            ),
        )
        # A bare "darky-" name and an unrelated name are rejected locally.
        for name in ("darky-", "notdarky"):
            executable = self.temp_dir / name
            if executable.exists() or executable.is_symlink():
                executable.unlink()
            executable.symlink_to(self.binary)
            result = subprocess.run(
                [str(executable)],
                capture_output=True,
                env=self.harness._env(None),
            )
            self.assertEqual(result.returncode, 2, name)
            self.assertIn(b"unsupported invocation name", result.stderr)
            self.assertCleanSanitizers(result)

    def test_missing_command_and_missing_socket(self) -> None:
        result = subprocess.run(
            [str(self.binary)],
            capture_output=True,
            env=self.harness._env(None),
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"missing command", result.stderr)
        self.assertCleanSanitizers(result)

        missing = self.temp_dir / "does-not-exist.sock"
        result = subprocess.run(
            [str(self.binary), "version"],
            capture_output=True,
            env=self.harness._env(missing),
        )
        self.assertEqual(result.returncode, 1)
        self.assertIn(b"cannot connect to", result.stderr)
        self.assertCleanSanitizers(result)

        overlong = pathlib.Path("/" + "x" * 200)
        result = subprocess.run(
            [str(self.binary), "version"],
            capture_output=True,
            env=self.harness._env(overlong),
        )
        self.assertEqual(result.returncode, 1)
        self.assertIn(b"cannot connect to", result.stderr)
        self.assertIn(os.strerror(errno.ENAMETOOLONG).encode(), result.stderr)
        self.assertCleanSanitizers(result)

    def test_clipboard_roundtrip_and_share(self) -> None:
        payload = self.assertHelperSuccess(["clipboard-set", "ci-ok"])
        self.assertEqual(payload, expected_command(["clipboard-set", "ci-ok"]))
        payload = self.assertHelperSuccess(["clipboard-get"], stdout=b"ci-ok")
        self.assertEqual(payload, expected_command(["clipboard-get"]))
        payload = self.assertHelperSuccess(["share", "/tmp/ci-test.txt"])
        self.assertEqual(payload, expected_command(["share", "/tmp/ci-test.txt"]))
        payload = self.assertHelperSuccess(["share", "--text", "hello world"])
        self.assertEqual(payload, expected_command(["share", "--text", "hello world"]))

    def test_rc_intent_enable_and_disable(self) -> None:
        payload = self.assertHelperSuccess(["rc-intent-enable"])
        self.assertEqual(payload, expected_command(["rc-intent-enable"]))
        # Extra arguments are forwarded verbatim rather than rejected locally.
        payload = self.assertHelperSuccess(
            ["rc-intent-enable", "--extra", "value with spaces"]
        )
        self.assertEqual(
            payload,
            expected_command(["rc-intent-enable", "--extra", "value with spaces"]),
        )
        payload = self.assertHelperSuccess(["rc-intent-disable"])
        self.assertEqual(payload, expected_command(["rc-intent-disable"]))

    def test_rc_send_text_quotes_special_characters(self) -> None:
        text = 'say "hi" $HOME `id` \\path\nnext\tline'
        payload = self.assertHelperSuccess(["rc", "send-text", text], stdout=b'{"ok":true}\n')
        expected = (
            b'"rc" "send-text" '
            b'"say \\"hi\\" \\$HOME \\`id\\` \\\\path\nnext\tline"'
        )
        self.assertEqual(payload, expected)

    def test_large_stdout_is_streamed_in_chunks(self) -> None:
        large = (b"0123456789abcdef" * 1400) + b"tail\n"  # > 8 KiB read buffer
        self.assertHelperSuccess(["clipboard-get"], stdout=large)

    def test_nonzero_exit_and_legacy_response_frames(self) -> None:
        for code in (1, 42, 255):
            result, _ = self.harness.run(
                ["version"],
                frame(code, b"out\n", b"err\n"),
            )
            self.assertCleanSanitizers(result)
            self.assertEqual(result.returncode, code)
            self.assertEqual(result.stdout, b"out\n")
            self.assertEqual(result.stderr, b"err\n")

        result, _ = self.harness.run(["version"], legacy_frame(0, b"legacy-out", b"legacy-err"))
        self.assertCleanSanitizers(result)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"legacy-out")
        self.assertEqual(result.stderr, b"legacy-err")

        result, _ = self.harness.run(["version"], legacy_frame(7, b"x", b""))
        self.assertCleanSanitizers(result)
        self.assertEqual(result.returncode, 7)
        self.assertEqual(result.stdout, b"x")

    def test_malformed_responses_are_rejected_without_crashing(self) -> None:
        cases = {
            "truncated_header": b"DKY1\x00\x00\x00",
            "invalid_magic_no_nuls": b"BADMAGIC",
            "invalid_magic_one_nul": b"BAD\0MAGIC",
            "oversized_stdout_length": b"DKY1"
            + struct.pack(">III", 0, 0xFFFFFFFF, 0),
            "oversized_stderr_length": b"DKY1"
            + struct.pack(">III", 0, 2, 0xFFFFFFFE)
            + b"ok",
            "exit_code_out_of_range": frame(256, b"x"),
            "immediate_eof": b"",
            "legacy_bad_code": b"not-a-code\0out\0err",
            "legacy_negative_code": b"-1\0out\0err",
            "legacy_code_too_large": b"999\0out\0err",
        }
        for name, response in cases.items():
            with self.subTest(name=name):
                result, _ = self.harness.run(["version"], response)
                self.assertCleanSanitizers(result)
                self.assertEqual(result.returncode, 1, name)
                self.assertEqual(result.stdout, b"", name)
                self.assertIn(b"malformed or invalid response", result.stderr, name)

    def test_response_size_cap_is_enforced(self) -> None:
        # Send a single frame just over the 32 MiB cap. Keep the test bounded by
        # using the server's socket timeout and checking the helper's error.
        oversized = b"x" * (MAX_RESPONSE_BYTES + 1)
        result, _ = self.harness.run(["version"], oversized)
        self.assertCleanSanitizers(result)
        self.assertEqual(result.returncode, 1)
        self.assertIn(b"cannot read response", result.stderr)


if __name__ == "__main__":
    unittest.main()
