#!/usr/bin/env bash
# Compile the Android Java layer and run pure-Java host tests.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

find_android_jar() {
    if [ -n "${ANDROID_JAR:-}" ] && [ -f "$ANDROID_JAR" ]; then
        printf '%s\n' "$ANDROID_JAR"
        return 0
    fi
    local sdk
    for sdk in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$HOME/Android/Sdk"; do
        [ -n "$sdk" ] && [ -d "$sdk/platforms" ] || continue
        local platform
        platform="$(find "$sdk/platforms" -mindepth 1 -maxdepth 1 -type d -name 'android-*' | sort -V | tail -n 1 || true)"
        if [ -n "$platform" ] && [ -f "$platform/android.jar" ]; then
            printf '%s\n' "$platform/android.jar"
            return 0
        fi
    done
    return 1
}

if ! ANDROID_JAR_PATH="$(find_android_jar)"; then
    echo "run-java-tests: android.jar not found (set ANDROID_JAR or ANDROID_HOME)" >&2
    exit 1
fi

BUILD_DIR="$(mktemp -d "${TMPDIR:-/tmp}/darky-java-tests.XXXXXX")"
trap 'rm -rf "$BUILD_DIR"' EXIT
mkdir -p "$BUILD_DIR/prod" "$BUILD_DIR/stub" "$BUILD_DIR/test"

mapfile -t sources < <(find "$ROOT/packaging/android/src" -type f -name '*.java' | sort)
javac -source 8 -target 8 -Xlint:-options \
    -bootclasspath "$ANDROID_JAR_PATH" \
    -classpath "$ANDROID_JAR_PATH" \
    -d "$BUILD_DIR/prod" \
    "${sources[@]}"

javac -source 8 -target 8 -Xlint:-options \
    -d "$BUILD_DIR/stub" \
    "$ROOT/tests/java/stubs/android/content/Intent.java"

# The test source uses lambdas and reflective JDK access, so compile it
# against the host JDK platform classes plus the Android API jar.
javac -source 8 -target 8 -Xlint:-options \
    -classpath "$ANDROID_JAR_PATH:$BUILD_DIR/prod" \
    -d "$BUILD_DIR/test" \
    "$ROOT/tests/java/AndroidLayerTests.java"

java -ea -Ddarky.hostTest=1 \
    -cp "$BUILD_DIR/stub:$BUILD_DIR/prod:$BUILD_DIR/test:$ANDROID_JAR_PATH" \
    dev.darky.darky.AndroidLayerTests
