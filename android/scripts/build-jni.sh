#!/usr/bin/env bash
# Builds crates/una-sync-ffi for Android arm64-v8a and writes libuna_sync_ffi.so
# plus Kotlin UniFFI bindings into android/app/src/main/{jniLibs,java/uniffi}.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

PROFILE=ffi
NDK="${ANDROID_NDK_HOME:-$(ls -d "$HOME"/Library/Android/sdk/ndk/* 2>/dev/null | sort -V | tail -1 || true)}"
if [ -z "$NDK" ] || [ ! -d "$NDK" ]; then
  echo "Android NDK not found (set ANDROID_NDK_HOME or install via Android Studio)." >&2
  exit 1
fi

BIN="$(ls -d "$NDK"/toolchains/llvm/prebuilt/*/bin | head -1)"
export CC_aarch64_linux_android="$BIN/aarch64-linux-android26-clang"
export AR_aarch64_linux_android="$BIN/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$BIN/aarch64-linux-android26-clang"

cargo build --locked -p una-sync-ffi --profile "$PROFILE"
cargo build --locked -p una-sync-ffi --profile "$PROFILE" --target aarch64-linux-android --lib

BINDINGS="$ROOT/target/sync-ffi-bindings/kotlin"
rm -rf "$BINDINGS"
mkdir -p "$BINDINGS"

HOST_LIB="$ROOT/target/$PROFILE/libuna_sync_ffi.dylib"
if [ ! -f "$HOST_LIB" ]; then
  HOST_LIB="$ROOT/target/$PROFILE/libuna_sync_ffi.so"
fi

"$ROOT/target/$PROFILE/uniffi-bindgen" generate \
  --no-format \
  --library "$HOST_LIB" \
  --language kotlin \
  --out-dir "$BINDINGS"

OUT="$ROOT/android/jni-out"
rm -rf "$OUT"
mkdir -p "$OUT/jniLibs/arm64-v8a"
cp "$ROOT/target/aarch64-linux-android/$PROFILE/libuna_sync_ffi.so" \
   "$OUT/jniLibs/arm64-v8a/libuna_sync_ffi.so"
cp -R "$BINDINGS/uniffi" "$OUT/"

echo "Built $OUT/jniLibs/arm64-v8a/libuna_sync_ffi.so and Kotlin UniFFI bindings"
