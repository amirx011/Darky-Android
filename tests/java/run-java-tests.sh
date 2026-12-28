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
mkdir -p "$BUILD_DIR/gen/dev/darky/darky"
cat >"$BUILD_DIR/gen/dev/darky/darky/R.java" <<'JAVA'
package dev.darky.darky;

public final class R {
    public static final class string {
        public static final int app_name = 0x7f010001;
        public static final int widget_open = 0x7f010002;
        public static final int dialog_ok = 0x7f010003;
        public static final int importing_file = 0x7f010004;
        public static final int share = 0x7f010005;
        public static final int import_too_large = 0x7f010006;
        public static final int import_no_space = 0x7f010007;
        public static final int import_failed = 0x7f010008;
    }
    public static final class style {
        public static final int DarkyDialogDark = 0x7f020001;
        public static final int DarkyDialogLight = 0x7f020002;
    }
}
JAVA
javac -source 8 -target 8 -Xlint:-options \
    -bootclasspath "$ANDROID_JAR_PATH" \
    -classpath "$ANDROID_JAR_PATH" \
    -d "$BUILD_DIR/prod" \
    "${sources[@]}" "$BUILD_DIR/gen/dev/darky/darky/R.java"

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
