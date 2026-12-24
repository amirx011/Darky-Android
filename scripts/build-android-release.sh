#!/usr/bin/env bash
# Build a stripped, optimized Android APK without debug info.
#
# Thin wrapper around scripts/build-android.sh that always builds the Cargo
# release profile (opt-level 3, thin LTO, strip = true), so the native library
# ships without the multi-hundred-MB DWARF debug sections of a debug build.
#
# Usage: scripts/build-android-release.sh [--allow-debug-sign]
#        [--target TRIPLE]... [--out FILE]
#
# Signing uses DARKY_ANDROID_KEYSTORE / DARKY_ANDROID_KEY_ALIAS /
# DARKY_ANDROID_KEYSTORE_PASS (and optional DARKY_ANDROID_KEY_PASS) when set.
# If no release keystore is provided, the APK is signed with the debug
# keystore (like build-android.sh --release --allow-debug-sign) after a
# warning; pass a keystore to sign a real release.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Local release signing defaults live outside the repository; explicit
# DARKY_ANDROID_KEYSTORE environment variables still take precedence.
LOCAL_SIGNING_ENV="${DARKY_ANDROID_SIGNING_ENV:-$HOME/.config/darky-android-release/env.sh}"
if [ -z "${DARKY_ANDROID_KEYSTORE:-}" ] && [ -f "$LOCAL_SIGNING_ENV" ]; then
    # shellcheck disable=SC1090
    . "$LOCAL_SIGNING_ENV"
fi

args=("$@")
allow_debug_sign=0
for arg in "${args[@]}"; do
    case "$arg" in
        -h|--help)
            sed -n '2,15p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        --allow-debug-sign)
            allow_debug_sign=1
            ;;
    esac
done

if [ -z "${DARKY_ANDROID_KEYSTORE:-}" ] && [ "$allow_debug_sign" -ne 1 ]; then
    echo "build-android-release: no release keystore configured; signing with debug keystore" >&2
    echo "build-android-release: set DARKY_ANDROID_KEYSTORE to sign a real release" >&2
    args+=(--allow-debug-sign)
fi

exec bash "$ROOT/scripts/build-android.sh" --release "${args[@]}"
