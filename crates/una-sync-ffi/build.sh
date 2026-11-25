#!/bin/sh
# Builds the sync core as a native library and writes its UniFFI bindings (docs/stage5-spike.md): macOS (what a
# Tauri app links), the iOS simulator and Android arm64 when their SDKs are there, then Swift and Kotlin bindings
# from the macOS library, and a Swift program (smoke.swift) that calls the core through them. Prints each
# library's size. Needs the targets (rustup target add aarch64-apple-ios-sim aarch64-linux-android) and, for
# Android, an NDK (ANDROID_NDK_HOME, else the newest under ~/Library/Android/sdk/ndk).
set -e
cd "$(dirname "$0")/../.."
P=ffi
cargo build -q -p una-sync-ffi --profile $P
ls -l target/$P/libuna_sync_ffi.dylib target/$P/libuna_sync_ffi.a | awk '{print "macOS   ", $5, $9}'

if xcrun --sdk iphonesimulator --show-sdk-path >/dev/null 2>&1; then
    cargo build -q -p una-sync-ffi --profile $P --target aarch64-apple-ios-sim --lib
    ls -l target/aarch64-apple-ios-sim/$P/libuna_sync_ffi.a | awk '{print "iOS sim ", $5, $9}'
fi

NDK=${ANDROID_NDK_HOME:-$(ls -d "$HOME"/Library/Android/sdk/ndk/* 2>/dev/null | sort -V | tail -1)}
if [ -n "$NDK" ] && [ -d "$NDK" ]; then
    BIN=$(ls -d "$NDK"/toolchains/llvm/prebuilt/*/bin | head -1)
    export CC_aarch64_linux_android="$BIN/aarch64-linux-android24-clang"
    export AR_aarch64_linux_android="$BIN/llvm-ar"
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$BIN/aarch64-linux-android24-clang"
    cargo build -q -p una-sync-ffi --profile $P --target aarch64-linux-android --lib
    ls -l target/aarch64-linux-android/$P/libuna_sync_ffi.so | awk '{print "Android ", $5, $9}'
fi

rm -rf target/sync-ffi-bindings
for lang in swift kotlin; do
    target/$P/uniffi-bindgen generate --no-format --library target/$P/libuna_sync_ffi.dylib --language $lang --out-dir target/sync-ffi-bindings/$lang
done
wc -c target/sync-ffi-bindings/swift/* target/sync-ffi-bindings/kotlin/uniffi/una_sync_ffi/*

# Swift: the generated module and the smoke program, linked to the static library.
swiftc -O -parse-as-library -module-name smoke -import-objc-header target/sync-ffi-bindings/swift/una_sync_ffiFFI.h \
    target/sync-ffi-bindings/swift/una_sync_ffi.swift crates/una-sync-ffi/smoke.swift target/$P/libuna_sync_ffi.a -o target/$P/smoke
target/$P/smoke
