#!/bin/sh
# Builds the four variants the spike measures into web/spike/sync/pkg/<variant>/ (docs/stage5-spike.md, "Download"),
# with scripts/build-sync-core.sh, which the web app's build uses for lean alone and which says what each variant
# is and what the build needs. Then runs the store's checks in wasm under node with SQLite built as trim and as
# lean. Prints the raw, gzip -9 and brotli -q 11 sizes of each .wasm and its JS glue.
set -e
cd "$(dirname "$0")/../.."
PKG=web/spike/sync/pkg
for variant in sqlite trim lean core; do
    scripts/build-sync-core.sh --variant $variant --pkg $PKG/$variant
done
scripts/build-sync-core.sh --variant trim --pkg $PKG/trim --check
scripts/build-sync-core.sh --variant lean --pkg $PKG/lean --check
