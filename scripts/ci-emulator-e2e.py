#!/usr/bin/env python3
"""Android emulator end-to-end checks for the installed Darky APK.

The script assumes an emulator is booted and connected through adb (the CI
workflow starts the emulator and either passes --apk or installs the debug APK
beforehand). It launches DarkyActivity, waits for the bundled Debian guest,
runs helper/security checks from inside the guest through the bundled proot
runtime, and finally scans logcat for crashes and Rust panics.

For a debuggable APK the app data directory is reached through `run-as`; if
that is unavailable the script falls back to an adb root shell.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import shlex
import shutil
import subprocess
import sys
import time
from typing import Sequence

ROOT = pathlib.Path(__file__).resolve().parents[1]
PACKAGE_DEFAULT = "dev.darky.darky"
ACTIVITY_DEFAULT = "dev.darky.darky/.DarkyActivity"
GUEST_HELPER_PACKAGE = "dev.darky.darky"
CRASH_PATTERNS = (
    "FATAL EXCEPTION",
    "SIGSEGV",
    "ANR in dev.darky.darky",
    "panicked at",
)


class E2eError(RuntimeError):
    """Raised when an emulator check fails."""


def log(message: str) -> None:
    print(f"[darky-e2e] {message}", flush=True)


def wait_for_boot_settle(adb: "Adb", timeout: float = 120.0) -> None:
    """Wait until the initial BOOT_COMPLETED broadcast queue has drained."""
    log("waiting for BOOT_COMPLETED broadcasts to finish")
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = adb.run(
            ["logcat", "-d", "-s", "ActivityManager:I"], timeout=30, check=False
        )
        if "Finished processing BOOT_COMPLETED for u0" in result.stdout:
            log("BOOT_COMPLETED broadcasts finished")
            return
        time.sleep(1.5)
    log(
        "warning: timed out waiting for BOOT_COMPLETED broadcasts; "
        "continuing with explicit foreground checks"
    )


def read_focus_state(adb: "Adb", package: str) -> tuple[bool, str]:
    """Return whether the app is focused and resumed, plus raw dump lines."""
    window = adb.shell(
        "dumpsys window | grep -E 'mCurrentFocus|mFocusedApp' | head -10\n",
        timeout=30,
        check=False,
    )
    activity = adb.shell(
        "dumpsys activity activities | "
        "grep -E 'topResumedActivity|ResumedActivity|mFocusedApp' | head -10\n",
        timeout=30,
        check=False,
    )
    state = (
        "window:\n"
        + window.stdout.strip()
        + "\nactivity:\n"
        + activity.stdout.strip()
    )
    current_focus = [
        line.strip()
        for line in window.stdout.splitlines()
        if line.strip().startswith("mCurrentFocus=")
    ]
    resumed = [
        line.strip()
        for line in activity.stdout.splitlines()
        if "ResumedActivity" in line
    ]
    focused = (
        any(package in line for line in current_focus)
        and any(package in line for line in resumed)
    )
    return focused, state


def wake_and_unlock(adb: "Adb") -> None:
    adb.shell("svc power stayon true\n", timeout=20, check=False)
    adb.shell(
        "settings put system screen_off_timeout 2147483647\n",
        timeout=20,
        check=False,
    )
    adb.shell("input keyevent KEYCODE_WAKEUP\n", timeout=20, check=False)
    adb.shell("wm dismiss-keyguard\n", timeout=20, check=False)
    adb.shell("cmd statusbar collapse\n", timeout=20, check=False)
    adb.shell("input keyevent 82\n", timeout=20, check=False)


def ensure_app_foreground(
    adb: "Adb",
    package: str,
    activity: str,
    *,
    reason: str,
    timeout: float = 45.0,
) -> None:
    """Verify the activity owns window focus and is top-resumed, restoring it."""
    focused, state = read_focus_state(adb, package)
    if focused:
        log(f"darky foreground verified ({reason})")
        return

    log(f"darky is not foreground ({reason}); attempting to restore\n{state}")
    wake_and_unlock(adb)
    deadline = time.monotonic() + timeout

    def poll(until: float) -> tuple[bool, str]:
        last_state = state
        while time.monotonic() < until:
            focused_now, current_state = read_focus_state(adb, package)
            last_state = current_state
            if focused_now:
                return True, current_state
            time.sleep(1.0)
        return False, last_state

    focused, state = poll(min(deadline, time.monotonic() + 5.0))
    if focused:
        log(f"darky foreground restored after wake/unlock ({reason})")
        return

    log(f"re-launching {activity} to restore foreground focus ({reason})")
    start = adb.run(
        ["shell", "am", "start", "-W", "-n", activity],
        timeout=60,
        check=False,
    )
    focused, state = poll(min(deadline, time.monotonic() + 20.0))
    if focused:
        log(f"darky foreground restored after relaunch ({reason})")
        return

    log(f"returning home and relaunching {activity} ({reason})")
    adb.shell("input keyevent KEYCODE_HOME\n", timeout=20, check=False)
    time.sleep(1.0)
    wake_and_unlock(adb)
    start = adb.run(
        ["shell", "am", "start", "-W", "-n", activity],
        timeout=60,
        check=False,
    )
    focused, state = poll(deadline)
    if not focused:
        raise E2eError(
            f"DarkyActivity is not focused/resumed ({reason}) after relaunch: "
            f"rc={start.returncode} stdout={start.stdout!r} stderr={start.stderr!r}\n"
            f"{state}"
        )
    log(f"darky foreground restored after home+relaunch ({reason})")


def find_adb(explicit: str | None) -> str:
    if explicit:
        if pathlib.Path(explicit).is_file():
            return explicit
        found = shutil.which(explicit)
        if found:
            return found
        raise E2eError(f"adb not found: {explicit}")
    found = shutil.which("adb")
    if found:
        return found
    for env_name in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        sdk = os.environ.get(env_name)
        if sdk:
            candidate = pathlib.Path(sdk) / "platform-tools" / "adb"
            if candidate.is_file():
                return str(candidate)
    home_sdk = pathlib.Path.home() / "Android" / "Sdk" / "platform-tools" / "adb"
    if home_sdk.is_file():
        return str(home_sdk)
    raise E2eError("adb not found (set --adb or ANDROID_HOME)")


class Adb:
    def __init__(self, adb: str, serial: str | None) -> None:
        self.adb = adb
        self.serial = serial

    def command(self, args: Sequence[str]) -> list[str]:
        prefix = [self.adb]
        if self.serial:
            prefix += ["-s", self.serial]
        return prefix + list(args)

    def run(
        self,
        args: Sequence[str],
        *,
        timeout: float = 60.0,
        check: bool = True,
        input_text: str | None = None,
    ) -> subprocess.CompletedProcess[str]:
        command = self.command(args)
        try:
            result = subprocess.run(
                command,
                input=input_text,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=timeout,
            )
        except subprocess.TimeoutExpired as err:
            raise E2eError(
                f"adb command timed out after {timeout}s: {' '.join(command)}"
            ) from err
        if check and result.returncode != 0:
            raise E2eError(
                f"adb command failed ({result.returncode}): {' '.join(command)}\n"
                f"stdout:\n{result.stdout}\nstderr:\n{result.stderr}"
            )
        return result

    def shell(
        self,
        script: str,
        *,
        timeout: float = 60.0,
        check: bool = True,
    ) -> subprocess.CompletedProcess[str]:
        """Run a shell script through `adb shell sh` with stdin forwarding."""
        return self.run(
            ["shell", "sh"],
            timeout=timeout,
            check=check,
            input_text=script if script.endswith("\n") else script + "\n",
        )


class AppShell:
    """Shell access to the app's private data directory."""

    def __init__(self, adb: Adb, package: str) -> None:
        self.adb = adb
        self.package = package
        self.mode = ""
        self.data_dir = ""

    def probe(self) -> None:
        result = self.adb.run(
            ["shell", "run-as", self.package, "sh"],
            timeout=30,
            check=False,
            input_text="id\n",
        )
        if result.returncode == 0 and "uid=" in result.stdout:
            self.mode = "run-as"
        else:
            root_result = self.adb.run(["root"], timeout=30, check=False)
            self.adb.run(["wait-for-device"], timeout=60)
            uid = self.adb.shell("id -u\n", timeout=30, check=False)
            if uid.returncode == 0 and uid.stdout.strip() == "0":
                self.mode = "root"
                log(
                    "run-as unavailable; using adb root shell "
                    f"({root_result.stdout.strip()})"
                )
            else:
                raise E2eError(
                    "cannot access app data: run-as failed "
                    f"({result.stderr.strip() or result.stdout.strip()}) and "
                    f"adb root failed ({root_result.stdout.strip() or root_result.stderr.strip()})"
                )
        log(f"app shell mode: {self.mode}")

    def shell(
        self,
        script: str,
        *,
        timeout: float = 60.0,
        check: bool = True,
    ) -> subprocess.CompletedProcess[str]:
        if not self.mode:
            raise E2eError("app shell is not initialized")
        if not script.endswith("\n"):
            script += "\n"
        if self.mode == "run-as":
            return self.adb.run(
                ["shell", "run-as", self.package, "sh"],
                timeout=timeout,
                check=check,
                input_text=script,
            )
        return self.adb.shell(script, timeout=timeout, check=check)

    def discover_data_dir(self, wait_timeout: float = 60.0) -> str:
        deadline = time.monotonic() + wait_timeout
        script = (
            f"for d in /data/user/0/{self.package} /data/data/{self.package}; do\n"
            '  if [ -d "$d/files" ]; then\n'
            '    printf "%s\\n" "$d"\n'
            "    exit 0\n"
            "  fi\n"
            "done\n"
            "exit 1\n"
        )
        last_error = ""
        while time.monotonic() < deadline:
            result = self.shell(script, timeout=30, check=False)
            candidate = result.stdout.strip().splitlines()
            if result.returncode == 0 and candidate:
                self.data_dir = candidate[0]
                return self.data_dir
            last_error = (result.stderr or result.stdout).strip()
            time.sleep(1.0)
        raise E2eError(
            f"app files directory not found under {self.package} "
            f"(last error: {last_error or 'unknown'})"
        )


def shell_quote(value: str) -> str:
    return shlex.quote(value)


def build_guest_script(
    *,
    data_dir: str,
    native_dir: str,
    guest_argv: Sequence[str],
    cwd: str = "/root",
    version: str = "1.0.0",
) -> str:
    """Build the shell script that runs a command inside the proot guest.

    Mirrors darky_core::pty::android_guest_launch_parts_env so guest processes
    see the same host environment, proot binds, and guest environment as
    terminal tabs spawned by the app.
    """
    data_dir = data_dir.rstrip("/")
    base = f"{data_dir}/files"
    cache = f"{data_dir}/cache"
    apps = f"{base}/apps"
    home = f"{base}/home"
    tmp = f"{base}/tmp"
    proot = f"{native_dir}/libdarky_proot.so"
    loader = f"{native_dir}/libdarky_proot_loader.so"
    wrapper = f"{base}/.darky-android-launch"

    host_env = [
        ("SHELL", "/system/bin/sh"),
        ("PATH", "/system/bin:/system/xbin:/product/bin:/apex/com.android.runtime/bin"),
        ("HOME", home),
        ("TMPDIR", tmp),
        ("LD_LIBRARY_PATH", f"{native_dir}:{base}/runtime/lib"),
        ("PROOT_LOADER", loader),
        ("PROOT_TMP_DIR", tmp),
    ]

    argv: list[str] = [
        "/system/bin/sh",
        wrapper,
        proot,
        "--kill-on-exit",
        "--link2symlink",
        "--root-id",
        f"--rootfs={base}/rootfs",
        f"--cwd={cwd}",
    ]
    binds: list[tuple[str, str]] = [
        (home, "/root"),
        (apps, "/run/darky"),
        (tmp, "/tmp"),
        (cache, "/var/cache/darky"),
        (f"{data_dir}/files", f"/data/data/{GUEST_HELPER_PACKAGE}/files"),
        (f"{data_dir}/files", f"/data/user/0/{GUEST_HELPER_PACKAGE}/files"),
        (cache, f"/data/data/{GUEST_HELPER_PACKAGE}/cache"),
        (cache, f"/data/user/0/{GUEST_HELPER_PACKAGE}/cache"),
    ]
    for path in (
        "/dev",
        "/proc",
        "/sys",
        "/system",
        "/apex",
        "/vendor",
        "/product",
        "/system_ext",
        "/odm",
        "/storage",
        "/sdcard",
        "/mnt",
    ):
        binds.append((path, path))
    # Host side creates tmp/shm during prepare_environment; guard anyway so a
    # partially initialized app directory produces a clear proot error.
    binds.append((f"{tmp}/shm", "/dev/shm"))
    for source, target in binds:
        argv.append(f"--bind={source}:{target}")

    argv.extend(
        [
            "/usr/bin/env",
            "-i",
            "HOME=/root",
            "PREFIX=/usr",
            "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            "TMPDIR=/tmp",
            "USER=root",
            "LOGNAME=root",
            "SHELL=/bin/bash",
            "LANG=C.UTF-8",
            "TERM=darky-256color",
            "COLORTERM=truecolor",
            "TERM_PROGRAM=darky",
            f"TERM_PROGRAM_VERSION={version}",
            "COLORFGBG=15;0",
            "ANDROID_ROOT=/system",
            "ANDROID_DATA=/data",
            "EXTERNAL_STORAGE=/sdcard",
            "DARKY_ANDROID=1",
            "DARKY_ANDROID_GUEST=debian",
            "DARKY_ANDROID_SOCKET=/run/darky/am.sock",
        ]
    )
    argv.extend(guest_argv)

    lines = ["set -e"]
    for key, value in host_env:
        lines.append(f"export {key}={shell_quote(value)}")
    if not home == "/":
        lines.append(f"cd {shell_quote(home)} 2>/dev/null || cd /")
    lines.append(" ".join(shell_quote(arg) for arg in ["exec"] + argv))
    return "\n".join(lines) + "\n"


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--adb",
        default=os.environ.get("ADB"),
        help="path to adb (default: ADB env, PATH, or Android SDK)",
    )
    parser.add_argument("--serial", default=os.environ.get("ANDROID_SERIAL"))
    parser.add_argument("--package", default=PACKAGE_DEFAULT)
    parser.add_argument("--activity", default=ACTIVITY_DEFAULT)
    parser.add_argument(
        "--apk",
        help="install this APK before running the checks (optional)",
    )
    parser.add_argument(
        "--ready-timeout",
        type=float,
        default=480.0,
        help="seconds to wait for guest marker and GPU initialization",
    )
    parser.add_argument(
        "--command-timeout",
        type=float,
        default=90.0,
        help="timeout for each guest command",
    )
    parser.add_argument("--logcat-out", help="write the captured logcat here")
    parser.add_argument("--screenshot", help="capture a screenshot here")
    args = parser.parse_args(argv)

    app_mode = False
    logcat_written = False
    adb: Adb | None = None

    def dump_diagnostics() -> None:
        nonlocal logcat_written
        if adb is None:
            return
        try:
            devices = adb.run(["devices"], timeout=15, check=False).stdout
            print("----- adb devices -----", file=sys.stderr)
            print(devices, file=sys.stderr)
        except Exception as err:  # noqa: BLE001 - best effort diagnostics
            print(f"could not list devices: {err}", file=sys.stderr)

        def dump_shell(title: str, script: str) -> None:
            try:
                result = adb.shell(script, timeout=45, check=False)
                print(f"----- {title} -----", file=sys.stderr)
                print(result.stdout.rstrip(), file=sys.stderr)
                if result.stderr.strip():
                    print(result.stderr.rstrip(), file=sys.stderr)
            except Exception as err:  # noqa: BLE001 - best effort diagnostics
                print(f"could not capture {title}: {err}", file=sys.stderr)

        dump_shell("dumpsys window", "dumpsys window\n")
        dump_shell("dumpsys window windows", "dumpsys window windows\n")
        dump_shell("dumpsys activity activities", "dumpsys activity activities\n")
        dump_shell("dumpsys power", "dumpsys power\n")

        try:
            logcat = adb.run(["logcat", "-d"], timeout=60, check=False).stdout
            if args.logcat_out and not logcat_written:
                pathlib.Path(args.logcat_out).write_text(logcat, encoding="utf-8")
                logcat_written = True
            darky_lines = [
                line
                for line in logcat.splitlines()
                if "DarkyActivity" in line
                or " darky " in line
                or "darky_app" in line
                or "ClipboardService" in line
            ]
            print("----- Darky/clipboard logcat (tail) -----", file=sys.stderr)
            print("\n".join(darky_lines[-200:]), file=sys.stderr)
            tail = "\n".join(logcat.splitlines()[-150:])
            print("----- logcat (tail) -----", file=sys.stderr)
            print(tail, file=sys.stderr)
        except Exception as err:  # noqa: BLE001
            print(f"could not capture logcat: {err}", file=sys.stderr)

    try:
        version = (ROOT / "VERSION").read_text(encoding="utf-8").strip()
        if not version:
            version = "1.0.0"

        adb_path = find_adb(args.adb)
        adb = Adb(adb_path, args.serial)
        app = AppShell(adb, args.package)
        adb.run(["wait-for-device"], timeout=120)
        boot = adb.shell("getprop sys.boot_completed\n", timeout=30).stdout.strip()
        if boot != "1":
            raise E2eError(f"emulator is not booted (sys.boot_completed={boot!r})")
        wait_for_boot_settle(adb)

        if args.apk:
            log(f"installing {args.apk}")
            adb.run(
                ["install", "-r", "-g", args.apk],
                timeout=300,
            )
        package_line = adb.shell(
            f"pm path {shlex.quote(args.package)}\n", timeout=30, check=False
        ).stdout.strip()
        if not package_line.startswith("package:"):
            raise E2eError(
                f"{args.package} is not installed (pm path output: {package_line!r})"
            )
        apk_on_device = package_line.split(":", 1)[1]
        app.probe()
        app_mode = True

        # `install -g` grants runtime permissions but not the special
        # MANAGE_EXTERNAL_STORAGE appop. Without it Android 11+ shows the
        # blocking startup storage prompt and defers the initial shell, so
        # remote commands that need a tab never get one. Grant shared storage
        # before launch to exercise the normal terminal flow.
        adb.shell(
            f"appops set {shlex.quote(args.package)} "
            "MANAGE_EXTERNAL_STORAGE allow\n",
            timeout=30,
        )
        log("shared storage access granted for E2E")

        # Keep the headless emulator display awake so Android does not revoke
        # window focus while guest setup runs, and unlock/dismiss keyguard
        # before launching the activity.
        wake_and_unlock(adb)
        adb.shell(f"am force-stop {shlex.quote(args.package)}\n", timeout=30, check=False)
        adb.run(["logcat", "-c"], timeout=30)
        log(f"starting {args.activity}")
        start = adb.run(
            ["shell", "am", "start", "-W", "-n", args.activity],
            timeout=120,
            check=False,
        )
        if start.returncode != 0 or "Status: ok" not in start.stdout:
            raise E2eError(
                f"could not start {args.activity}\n"
                f"stdout:\n{start.stdout}\nstderr:\n{start.stderr}"
            )
        ensure_app_foreground(
            adb,
            args.package,
            args.activity,
            reason="after initial launch",
            timeout=45.0,
        )

        data_dir = app.discover_data_dir(wait_timeout=60)
        base = f"{data_dir}/files"
        ready_marker = f"{base}/.android-guest-ready"
        fail_marker = f"{base}/.android-guest-fail"
        log(f"app data directory: {data_dir}")

        native_candidates = [
            f"{os.path.dirname(apk_on_device)}/lib/x86_64",
            f"{os.path.dirname(apk_on_device)}/lib/arm64",
            f"{os.path.dirname(apk_on_device)}/lib/arm64-v8a",
        ]
        native_dir = ""
        for candidate in native_candidates:
            probe = app.shell(
                f"test -f {shlex.quote(candidate + '/libdarky_proot.so')}\n",
                timeout=20,
                check=False,
            )
            if probe.returncode == 0:
                native_dir = candidate
                break
        if not native_dir:
            raise E2eError(
                "could not locate lib/x86_64 native runtime next to "
                f"{apk_on_device} (tried: {', '.join(native_candidates)})"
            )
        log(f"native runtime directory: {native_dir}")

        # Wait for the guest extraction marker and the GPU initialization log.
        deadline = time.monotonic() + args.ready_timeout
        ready = False
        gpu_ready = False
        while time.monotonic() < deadline:
            marker = app.shell(
                f'if [ -f {shlex.quote(ready_marker)} ]; then echo READY\n'
                f'elif [ -f {shlex.quote(fail_marker)} ]; then echo FAIL\n'
                f"else echo WAIT; fi\n",
                timeout=20,
                check=False,
            )
            state = marker.stdout.strip()
            if state == "FAIL":
                fail_text = app.shell(
                    f"cat {shlex.quote(fail_marker)}\n", timeout=20, check=False
                ).stdout
                raise E2eError(f"Android guest setup failed:\n{fail_text}")
            if state == "READY":
                ready = True
            logs = adb.run(["logcat", "-d", "-s", "darky:V"], timeout=30, check=False).stdout
            if "GPU backend initialized" in logs:
                gpu_ready = True
            if ready and gpu_ready:
                break
            time.sleep(1.5)
        if not ready:
            raise E2eError(
                f"timed out after {args.ready_timeout:.0f}s waiting for {ready_marker}"
            )
        if not gpu_ready:
            raise E2eError(
                f"timed out after {args.ready_timeout:.0f}s waiting for GPU backend initialization"
            )
        log("guest setup ready and GPU backend initialized")

        pid_result = adb.shell(
            f"pidof {shlex.quote(args.package)}\n", timeout=20, check=False
        )
        pid = pid_result.stdout.strip().split()[0] if pid_result.stdout.strip() else ""
        if not pid:
            raise E2eError("Darky process is not alive after startup")
        log(f"Darky pid: {pid}")

        def guest(
            guest_argv: Sequence[str],
            *,
            timeout: float | None = None,
            check: bool = True,
        ) -> subprocess.CompletedProcess[str]:
            script = build_guest_script(
                data_dir=data_dir,
                native_dir=native_dir,
                guest_argv=guest_argv,
                version=version,
            )
            result = app.shell(
                script,
                timeout=timeout or args.command_timeout,
                check=False,
            )
            if check and result.returncode != 0:
                raise E2eError(
                    f"guest command failed ({result.returncode}): "
                    f"{' '.join(guest_argv)}\n"
                    f"stdout:\n{result.stdout}\nstderr:\n{result.stderr}"
                )
            return result

        def expect_ok(
            guest_argv: Sequence[str],
            *,
            timeout: float | None = None,
        ) -> subprocess.CompletedProcess[str]:
            result = guest(guest_argv, timeout=timeout)
            if result.stderr.strip():
                log(f"guest stderr for {' '.join(guest_argv)}: {result.stderr.strip()}")
            return result

        # 1. Version.
        result = expect_ok(["darky", "version"])
        got_version = result.stdout.strip()
        if got_version != version:
            raise E2eError(
                f"darky version mismatch: expected {version!r}, got {got_version!r}"
            )
        log(f"darky version: {got_version}")

        # 2. Clipboard helper: default policy denies reads; enabling the
        # explicit OSC 52 read policy in the foreground allows the shell chain.
        ensure_app_foreground(
            adb,
            args.package,
            args.activity,
            reason="before clipboard checks",
            timeout=45.0,
        )
        result = guest(["darky", "clipboard-get"], check=False)
        if result.returncode == 0:
            raise E2eError(
                "clipboard-get succeeded under the default osc52ReadPolicy=off"
            )
        if "requires osc52ReadPolicy=on" not in result.stderr:
            raise E2eError(
                "clipboard-get failed for the wrong reason under default policy: "
                f"{result.stderr!r}"
            )
        log("clipboard-get denied under default osc52ReadPolicy=off")

        config_dir = f"{base}/config/darky"
        config_path = f"{config_dir}/config.json"
        app.shell(
            f"mkdir -p {shlex.quote(config_dir)}\n"
            f"printf '%s\\n' '{{\"osc52ReadPolicy\":\"on\"}}' > "
            f"{shlex.quote(config_path)}\n",
            timeout=20,
        )
        expect_ok(["darky", "reload-settings"])
        clipboard_deadline = time.monotonic() + 20.0
        last_focus_check = 0.0
        while True:
            result = guest(
                [
                    "/bin/sh",
                    "-c",
                    'darky clipboard-set "ci-ok" && darky clipboard-get',
                ],
                check=False,
            )
            clipboard = result.stdout.rstrip("\r\n")
            if result.returncode == 0 and clipboard == "ci-ok":
                break
            now = time.monotonic()
            if now - last_focus_check >= 1.0:
                last_focus_check = now
                focused_now, _ = read_focus_state(adb, args.package)
                if not focused_now:
                    ensure_app_foreground(
                        adb,
                        args.package,
                        args.activity,
                        reason="during clipboard round-trip",
                        timeout=30.0,
                    )
            if now >= clipboard_deadline:
                focused_now, focus_state = read_focus_state(adb, args.package)
                raise E2eError(
                    "clipboard round-trip failed after enabling osc52ReadPolicy=on: "
                    f"rc={result.returncode} stdout={result.stdout!r} "
                    f"stderr={result.stderr!r}\n"
                    f"foreground={focused_now}\n{focus_state}"
                )
            time.sleep(0.25)
        app.shell(
            f"printf '%s\\n' '{{\"osc52ReadPolicy\":\"off\"}}' > "
            f"{shlex.quote(config_path)}\n",
            timeout=20,
        )
        expect_ok(["darky", "reload-settings"])
        log("clipboard round-trip through shell chain: ci-ok")

        # 3. Battery status and network info JSON.
        result = expect_ok(["darky", "battery-status"])
        try:
            battery = json.loads(result.stdout)
        except json.JSONDecodeError as err:
            raise E2eError(f"battery-status returned invalid JSON: {result.stdout!r}") from err
        for key in ("percentage", "status", "plugged", "health"):
            if key not in battery:
                raise E2eError(f"battery-status JSON missing {key!r}: {battery}")
        log(f"battery-status: {battery['percentage']}% {battery['status']}")

        result = expect_ok(["darky", "network-info"])
        try:
            network = json.loads(result.stdout)
        except json.JSONDecodeError as err:
            raise E2eError(f"network-info returned invalid JSON: {result.stdout!r}") from err
        for key in ("connected", "validated", "metered", "transport", "vpn"):
            if key not in network:
                raise E2eError(f"network-info JSON missing {key!r}: {network}")
        log(
            f"network-info: connected={network['connected']} "
            f"transport={network['transport']}"
        )

        # 4. Enable the RUN_COMMAND bridge (also writes shared_prefs/darky.xml).
        ensure_app_foreground(
            adb,
            args.package,
            args.activity,
            reason="before enabling RUN_COMMAND bridge",
            timeout=45.0,
        )
        result = expect_ok(["darky", "rc-intent-enable"])
        rc_token = result.stdout.strip()
        if not re.fullmatch(r"[0-9a-f]{32}", rc_token):
            raise E2eError(f"unexpected rc intent token: {rc_token!r}")
        log("rc intent bridge enabled")

        prefs = shlex.quote(f"{data_dir}/shared_prefs/darky.xml")
        prefs_ready = False
        for _ in range(50):
            probe = app.shell(
                f"test -f {prefs} && echo YES || echo NO\n", timeout=20, check=False
            )
            if "YES" in probe.stdout:
                prefs_ready = True
                break
            time.sleep(0.2)
        if not prefs_ready:
            raise E2eError("shared_prefs/darky.xml was not written after rc-intent-enable")

        # 5. Share tests: symlink escaping into shared_prefs/darky.xml is
        # rejected by the canonical containment check before opening any UI.
        # The real file share succeeds and opens the Android share sheet, which
        # pauses DarkyActivity; restore foreground before later gated commands.
        app.shell(
            f"printf 'ci share payload\\n' > {shlex.quote(base + '/tmp/ci-test.txt')}\n"
            f"ln -sfn {shlex.quote(data_dir + '/shared_prefs/darky.xml')} "
            f"{shlex.quote(base + '/tmp/ci-share-escape')}\n",
            timeout=20,
        )
        ensure_app_foreground(
            adb,
            args.package,
            args.activity,
            reason="before share checks",
            timeout=45.0,
        )
        result = guest(["darky", "share", "/tmp/ci-share-escape"], check=False)
        if result.returncode == 0:
            raise E2eError("darky share accepted a symlink escaping into shared_prefs")
        if "outside shared storage" not in result.stderr:
            raise E2eError(
                "darky share rejected the escaping symlink for the wrong reason: "
                f"{result.stderr!r}"
            )
        ensure_app_foreground(
            adb,
            args.package,
            args.activity,
            reason="before sharing real file",
            timeout=45.0,
        )
        expect_ok(["darky", "share", "/tmp/ci-test.txt"])
        share_deadline = time.monotonic() + 10.0
        while time.monotonic() < share_deadline:
            focused_now, _ = read_focus_state(adb, args.package)
            if not focused_now:
                break
            time.sleep(0.25)
        log("share rejected shared_prefs symlink and opened the share sheet")
        ensure_app_foreground(
            adb,
            args.package,
            args.activity,
            reason="after Android share sheet",
            timeout=45.0,
        )

        # 6. RUN_COMMAND validation: invalid token is rejected, valid token runs.
        marker_valid = f"{base}/tmp/rc-valid-marker"
        marker_invalid = f"{base}/tmp/rc-invalid-marker"
        app.shell(
            f"rm -f {shlex.quote(marker_valid)} {shlex.quote(marker_invalid)}\n",
            timeout=20,
        )
        receiver = f"{args.package}/.DarkyCommandReceiver"
        invalid_command = 'launch -- /bin/sh -c "printf bad > /tmp/rc-invalid-marker"'
        valid_command = 'launch -- /bin/sh -c "printf ok > /tmp/rc-valid-marker"'

        def broadcast(command: str, token: str) -> str:
            script = (
                "am broadcast -a dev.darky.darky.action.RUN_COMMAND "
                f"-n {shlex.quote(receiver)} "
                f"--es command {shlex.quote(command)} "
                f"--es token {shlex.quote(token)}\n"
            )
            result = adb.shell(script, timeout=30, check=False)
            if result.returncode != 0:
                raise E2eError(
                    f"am broadcast failed ({result.returncode}):\n"
                    f"{result.stdout}\n{result.stderr}"
                )
            return result.stdout.strip()

        broadcast(invalid_command, "0" * 32)
        time.sleep(2.0)
        invalid_check = app.shell(
            f"test -e {shlex.quote(marker_invalid)} && echo PRESENT || echo ABSENT\n",
            timeout=20,
        ).stdout
        if "ABSENT" not in invalid_check:
            raise E2eError("RUN_COMMAND with an invalid token executed its command")
        log("RUN_COMMAND rejected invalid token")

        broadcast(valid_command, rc_token)
        valid_deadline = time.monotonic() + 30.0
        valid_marker_seen = False
        while time.monotonic() < valid_deadline:
            probe = app.shell(
                f"test -f {shlex.quote(marker_valid)} && echo PRESENT || echo ABSENT\n",
                timeout=20,
                check=False,
            )
            if "PRESENT" in probe.stdout:
                valid_marker_seen = True
                break
            time.sleep(0.5)
        if not valid_marker_seen:
            raise E2eError("RUN_COMMAND with the valid token did not execute its command")
        log("RUN_COMMAND accepted the valid token")

        # 7. Spoofed EXIT intent without INTERNAL_NONCE must not kill the app.
        exit_start = adb.shell(
            f"am start -n {shlex.quote(args.activity)} "
            "-a dev.darky.darky.action.EXIT\n",
            timeout=30,
            check=False,
        )
        if exit_start.returncode != 0:
            raise E2eError(
                f"could not send spoofed EXIT intent:\n{exit_start.stdout}\n{exit_start.stderr}"
            )
        time.sleep(2.0)
        pid_after = adb.shell(
            f"pidof {shlex.quote(args.package)}\n", timeout=20, check=False
        ).stdout.strip()
        if not pid_after:
            raise E2eError("spoofed ACTION_EXIT without nonce killed the app")
        if pid_after.split()[0] != pid:
            raise E2eError(
                f"spoofed ACTION_EXIT restarted the app (pid {pid} -> {pid_after})"
            )
        log(f"spoofed ACTION_EXIT ignored (pid {pid} still alive)")

        # Clean up RC bridge state and temporary markers.
        ensure_app_foreground(
            adb,
            args.package,
            args.activity,
            reason="before cleaning up RUN_COMMAND bridge",
            timeout=45.0,
        )
        guest(["darky", "rc-intent-disable"], check=False)
        app.shell(
            f"rm -f {shlex.quote(marker_valid)} {shlex.quote(marker_invalid)} "
            f"{shlex.quote(base + '/tmp/ci-test.txt')} "
            f"{shlex.quote(base + '/tmp/ci-share-escape')}\n",
            timeout=20,
            check=False,
        )

        # 8. Process must still be alive before scanning logs.
        final_pid = adb.shell(
            f"pidof {shlex.quote(args.package)}\n", timeout=20, check=False
        ).stdout.strip()
        if not final_pid:
            raise E2eError("Darky process exited during the E2E checks")

        logcat = adb.run(["logcat", "-d"], timeout=60).stdout
        if args.logcat_out:
            pathlib.Path(args.logcat_out).write_text(logcat, encoding="utf-8")
            logcat_written = True
        problems = []
        for pattern in CRASH_PATTERNS:
            for line in logcat.splitlines():
                if pattern in line:
                    problems.append(line)
                    break
        if problems:
            raise E2eError(
                "logcat contains crash/panic markers:\n" + "\n".join(problems)
            )
        log("logcat clean: no fatal exception, SIGSEGV, ANR, or Rust panic")

        if args.screenshot:
            capture = subprocess.run(
                adb.command(["exec-out", "screencap", "-p"]),
                capture_output=True,
                timeout=60,
            )
            if capture.returncode == 0 and capture.stdout:
                pathlib.Path(args.screenshot).write_bytes(capture.stdout)
                log(f"screenshot saved to {args.screenshot}")

        log("all emulator E2E checks passed")
        return 0
    except E2eError as err:
        print(f"[darky-e2e] FAIL: {err}", file=sys.stderr)
        if app_mode:
            dump_diagnostics()
        elif adb is not None:
            try:
                logcat = adb.run(["logcat", "-d"], timeout=30, check=False).stdout
                if args.logcat_out and logcat and not logcat_written:
                    pathlib.Path(args.logcat_out).write_text(logcat, encoding="utf-8")
                    logcat_written = True
            except Exception:  # noqa: BLE001 - diagnostics must not mask failure
                pass
        return 1
    except subprocess.SubprocessError as err:
        print(f"[darky-e2e] FAIL: adb error: {err}", file=sys.stderr)
        dump_diagnostics()
        return 1


if __name__ == "__main__":
    sys.exit(main())
