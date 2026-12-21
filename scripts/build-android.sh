#!/usr/bin/env bash
# Builds the Android APKs: Rust library for each CPU type, then Gradle.
# Needs: Android SDK + NDK (ANDROID_HOME, NDK_HOME or the newest NDK under the SDK),
#        Java 17, and `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`.
# Usage: scripts/build-android.sh [debug|release]   (default: release)
set -euo pipefail
cd "$(dirname "$0")/.."
mode=${1:-release}
: "${ANDROID_HOME:=${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
export ANDROID_HOME
if [[ -z "${NDK_HOME:-}" ]]; then NDK_HOME=$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1); fi
host=$(ls "$NDK_HOME/toolchains/llvm/prebuilt/" | head -1)
bin="$NDK_HOME/toolchains/llvm/prebuilt/$host/bin"
api=24

# Have wry write its Kotlin glue (WryActivity, RustWebView, ...) into the app.
gen=android/app/src/main/kotlin/com/rushrome/browser/generated
mkdir -p "$gen"
export WRY_ANDROID_PACKAGE=com.rushrome.browser
export WRY_ANDROID_LIBRARY=rushrome
export WRY_ANDROID_KOTLIN_FILES_OUT_DIR="$PWD/$gen"

flag=--release; dir=release
if [[ "$mode" == debug ]]; then flag=; dir=debug; fi

for pair in "aarch64-linux-android:arm64-v8a" "armv7-linux-androideabi:armeabi-v7a" "x86_64-linux-android:x86_64"; do
  target=${pair%%:*}; abi=${pair##*:}
  up=$(echo "$target" | tr 'a-z-' 'A-Z_')
  clang=${target/armv7-/armv7a-}   # the NDK names its 32-bit ARM compiler armv7a-...
  export "CARGO_TARGET_${up}_LINKER=$bin/${clang}${api}-clang"
  export "CC_${target//-/_}=$bin/${clang}${api}-clang"
  export "AR_${target//-/_}=$bin/llvm-ar"
  cargo rustc --lib $flag --target "$target" --crate-type cdylib
  mkdir -p "android/app/src/main/jniLibs/$abi"
  cp "target/$target/$dir/librushrome.so" "android/app/src/main/jniLibs/$abi/"
done

cd android
if [[ ! -x ./gradlew ]]; then
  echo "android/gradlew missing: run 'gradle wrapper' in android/ once" >&2; exit 1
fi
task=assembleRelease; [[ "$mode" == debug ]] && task=assembleDebug
./gradlew --quiet "$task"
echo "APKs:"; find app/build/outputs/apk -name '*.apk' -exec ls -lh {} \; | awk '{print $5, $9}'
