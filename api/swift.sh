#!/usr/bin/env bash
# Generates a Swift client from openapi.json with Apple's
# swift-openapi-generator and compiles it. Needs Swift 5.10 or later.
# The result goes to api/.build/swift, which is ignored.
set -euo pipefail
cd "$(dirname "$0")"

# How many schemas the generator may skip. It compiles a client without
# them, so a build that passes says nothing about a skipped schema. Reading
# openapi.json as it is, it skips 397: every nullable property (docs/
# api-clients.md, finding S1); prepare.mjs rewrites those for it first.
# The run fails if the count differs.
SKIPPED=0

out=.build/swift
node prepare.mjs
# Keep SwiftPM's own .build between runs (the generator is built from source
# the first time, which takes minutes), but have the plugin generate again
# so its warnings are printed and counted.
mkdir -p "$out"
rm -rf "$out/Sources" "$out/Package.swift" "$out/Package.resolved" "$out/.build/plugins/outputs"
cp -R swift/. "$out/"
cp .build/openapi.swift.json "$out/Sources/UnaAPI/openapi.json"
cd "$out"
swift build "$@" 2>&1 | tee build.log | grep -v 'is not supported, reason'
# The generated sources, for reading: api/.build/swift/generated
rm -rf generated
find .build/plugins/outputs -type d -name GeneratedSources -exec cp -R {} generated \; -quit

skipped=$(grep -c 'is not supported, reason' build.log || true)
echo "swift-openapi-generator skipped $skipped schemas (expected $SKIPPED)"
if [ "$skipped" -ne "$SKIPPED" ]; then
  grep 'is not supported, reason' build.log | grep -v 'Schema "null"' | head -20 || true
  echo "Set SKIPPED in api/swift.sh to $skipped if that is fewer; if it is more, the document got worse for Swift." >&2
  exit 1
fi
