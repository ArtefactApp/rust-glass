#!/usr/bin/env bash
# Builds the showcase APK for arm64 phones: the native library with
# cargo-ndk, then the app with Gradle. Usage:
#
#   examples/showcase-android/build.sh            # release
#   examples/showcase-android/build.sh install    # and install with adb
#
# Needs ANDROID_HOME (or the SDK at D:/Android/Sdk), an NDK, JDK 17+ and
# cargo-ndk. Builds with -j 4 to stay within memory on a 16 GB machine.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/../.."
export ANDROID_HOME="${ANDROID_HOME:-D:/Android/Sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}"
jobs="${JOBS:-4}"

cd "$root"
cargo ndk -t arm64-v8a -P 26 -o "$here/android/src/main/jniLibs" build --release -p showcase-android -j "$jobs"

cd "$here/android"
./gradlew --no-daemon -q assembleRelease
apk="$here/android/build/outputs/apk/release/rust-glass-showcase-release.apk"
echo "$apk"

if [ "${1:-}" = "install" ]; then
    adb="${ADB:-$ANDROID_HOME/platform-tools/adb}"
    serial="${ANDROID_SERIAL:-}"
    "$adb" ${serial:+-s "$serial"} install -r "$apk"
    # Ahead of time compile the Java side, so the first runs do not stutter.
    "$adb" ${serial:+-s "$serial"} shell cmd package compile -f -m speed-profile dev.rustglass.showcase
fi
