#!/usr/bin/env bash
# Install a locally built Darky APK over adb.
#
# Usage: scripts/install-android.sh [APK] [-- adb install args...]
#
# Without an APK argument the newest packaging/out/darky-android-*.apk is
# used. Installing over adb avoids Google Play Protect's sideload prompt for
# self-signed local builds (and is the supported path for unverified builds).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"

if [ -n "${ADB:-}" ]; then
    ADB_BIN="$ADB"
elif [ -x "$SDK/platform-tools/adb" ]; then
    ADB_BIN="$SDK/platform-tools/adb"
elif command -v adb >/dev/null 2>&1; then
    ADB_BIN="$(command -v adb)"
else
    echo "install-android: adb not found (set ANDROID_HOME or ADB)" >&2
    exit 1
fi

APK=""
EXTRA_ARGS=()
while [ $# -gt 0 ]; do
    case "$1" in
        -h|--help)
            sed -n '2,8p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        --)
            shift
            EXTRA_ARGS+=("$@")
            break
            ;;
        -*)
            echo "install-android: install args must follow --" >&2
            exit 2
            ;;
        *)
            if [ -n "$APK" ]; then
                echo "install-android: unexpected argument: $1" >&2
                exit 2
            fi
            APK="$1"
            ;;
    esac
    shift
done

if [ -z "$APK" ]; then
    for candidate in "$ROOT"/packaging/out/darky-android-*.apk; do
        [ -f "$candidate" ] || continue
        if [ -z "$APK" ] || [ "$candidate" -nt "$APK" ]; then
            APK="$candidate"
        fi
    done
    if [ -z "$APK" ]; then
        echo "install-android: no APK in packaging/out; build one first" >&2
        exit 1
    fi
fi
if [ ! -s "$APK" ]; then
    echo "install-android: APK not found or empty: $APK" >&2
    exit 1
fi

# Verify the signature and warn when a debug-signed test build is installed.
BUILD_TOOLS="${ANDROID_BUILD_TOOLS:-}"
if [ -z "$BUILD_TOOLS" ] && [ -d "$SDK/build-tools" ]; then
    BUILD_TOOLS="$(find "$SDK/build-tools" -mindepth 1 -maxdepth 1 -type d |
        sort -V | tail -n 1)"
fi
if [ -n "$BUILD_TOOLS" ] && [ -x "$BUILD_TOOLS/apksigner" ]; then
    certs="$("$BUILD_TOOLS/apksigner" verify --print-certs "$APK" 2>/dev/null || true)"
    if [ -z "$certs" ]; then
        echo "install-android: APK signature verification failed: $APK" >&2
        exit 1
    fi
    if grep -q 'CN=Android Debug' <<< "$certs"; then
        echo "install-android: warning: debug-signed APK (use scripts/build-android-release.sh for a release build)" >&2
    fi
fi

serial_args=()
if [ -n "${ANDROID_SERIAL:-}" ]; then
    serial_args=(-s "$ANDROID_SERIAL")
fi
devices="$("$ADB_BIN" devices | awk 'NR > 1 && $2 == "device" { print $1 }')"
count="$(printf '%s\n' "$devices" | sed '/^$/d' | wc -l | tr -d ' ')"
if [ -z "${ANDROID_SERIAL:-}" ]; then
    if [ "$count" -eq 0 ]; then
        echo "install-android: no device connected (enable USB debugging, or set ANDROID_SERIAL)" >&2
        "$ADB_BIN" devices >&2
        exit 1
    fi
    if [ "$count" -gt 1 ]; then
        echo "install-android: multiple devices connected; set ANDROID_SERIAL" >&2
        "$ADB_BIN" devices >&2
        exit 1
    fi
fi

echo "==> Installing $APK"
if ! output="$("$ADB_BIN" "${serial_args[@]}" install -r "${EXTRA_ARGS[@]}" "$APK" 2>&1)"; then
    printf '%s\n' "$output" >&2
    case "$output" in
        *UPDATE_INCOMPATIBLE*|*"signatures do not match"*|*"signature"*)
            cat >&2 <<'EOF'
install-android: the installed Darky was signed with a different key.
Back up anything inside the guest (~, /root), then uninstall the old app and
install again:
  adb uninstall dev.darky.darky
  scripts/install-android.sh
EOF
            ;;
        *)
            cat >&2 <<'EOF'
install-android: adb rejected the install. Check the phone screen or run
`adb logcat | grep -i -E "PackageManager|install|verif"` and inspect the exact
error; Play Protect or a device policy may be blocking sideloaded builds.
EOF
            ;;
    esac
    exit 1
fi
printf '%s\n' "$output"
