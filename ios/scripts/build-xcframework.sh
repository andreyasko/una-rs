#!/usr/bin/env bash
# Builds crates/una-sync-ffi for iOS Simulator (arm64) and packages
# ios/Frameworks/UnaSyncFFI.xcframework + Swift UniFFI bindings.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

PROFILE=ffi
OUT="$ROOT/ios/Frameworks"
BINDINGS="$ROOT/target/sync-ffi-bindings/swift"

cargo build --locked -p una-sync-ffi --profile "$PROFILE"
cargo build --locked -p una-sync-ffi --profile "$PROFILE" --target aarch64-apple-ios-sim --lib

rm -rf "$BINDINGS" "$OUT"
mkdir -p "$OUT/headers" "$BINDINGS"

"$ROOT/target/$PROFILE/uniffi-bindgen" generate \
  --no-format \
  --library "$ROOT/target/$PROFILE/libuna_sync_ffi.dylib" \
  --language swift \
  --out-dir "$BINDINGS"

cp "$BINDINGS/una_sync_ffiFFI.h" "$OUT/headers/"
cp "$BINDINGS/una_sync_ffiFFI.modulemap" "$OUT/headers/module.modulemap"
cp "$BINDINGS/una_sync_ffi.swift" "$OUT/una_sync_ffi.swift"

xcodebuild -create-xcframework \
  -library "$ROOT/target/aarch64-apple-ios-sim/$PROFILE/libuna_sync_ffi.a" \
  -headers "$OUT/headers" \
  -output "$OUT/UnaSyncFFI.xcframework"

echo "Built $OUT/UnaSyncFFI.xcframework and $OUT/una_sync_ffi.swift"
