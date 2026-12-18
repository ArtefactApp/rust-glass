#!/usr/bin/env bash
# Builds the showcase APK for arm64 phones: the native library with
# cargo-ndk, then the app with Gradle. Usage:
#
#   examples/showcase-android/build.sh            # release
#   examples/showcase-android/build.sh install    # and install with adb
#   ABIS="arm64-v8a x86_64" examples/showcase-android/build.sh   # and for the emulator
#
# Needs ANDROID_HOME (or the SDK at D:/Android/Sdk), an NDK, JDK 17+ and
# cargo-ndk. Builds with -j 4 to stay within memory on a 16 GB machine.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/../.."
# The SDK: ANDROID_HOME if it holds one, else D:/Android/Sdk.
if [ -z "${ANDROID_HOME:-}" ] || [ ! -d "$ANDROID_HOME/ndk" ]; then
    export ANDROID_HOME="D:/Android/Sdk"
fi
# The newest NDK of the SDK, unless ANDROID_NDK_HOME names one that exists.
if [ -z "${ANDROID_NDK_HOME:-}" ] || [ ! -d "$ANDROID_NDK_HOME" ]; then
    export ANDROID_NDK_HOME="$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)"
fi
jobs="${JOBS:-4}"

cd "$root"
# ABIS="arm64-v8a x86_64" also builds for the x86_64 emulator.
targets=""
for abi in ${ABIS:-arm64-v8a}; do targets="$targets -t $abi"; done
cargo ndk $targets -P 26 -o "$here/android/src/main/jniLibs" build --release -p showcase-android -j "$jobs"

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
