#!/bin/sh
# Builds the sync core for a browser worker into web/spike/sync/pkg/<variant>/ (docs/stage5-spike.md):
#
#   sqlite   the core with SQLite on OPFS, SQLite as sqlite-wasm-rs compiles it (FTS5, R*Tree, sessions, ...)
#   lean     the same with SQLite built without what the core never uses (SQLITE_WASM_RS_FLAGS below)
#   core     the core alone, keeping what it holds in memory: the size of the sync logic without SQLite
#
# Each: cargo (opt-level z, fat LTO, one codegen unit, panic=abort, stripped), wasm-bindgen --target web, then
# wasm-opt -Oz. Prints raw, gzip -9 and brotli -q 11 sizes of the .wasm and the JS glue.
#
# Needs the wasm32-unknown-unknown target, wasm-bindgen-cli 0.2.130 (the crate's version), wasm-opt (binaryen),
# brotli, and an archiver that writes wasm symbol tables: Apple's ar doesn't, so lld finds none of SQLite's
# symbols; rustup's llvm-tools component has llvm-ar.
set -e
cd "$(dirname "$0")"
HOSTS=$(cd .. && pwd)
OUT=${OUT:-$(cd ../../../../web/spike/sync && pwd)/pkg}
SYSROOT=$(rustc --print sysroot)
HOST=$(rustc -vV | sed -n 's/^host: //p')
export AR_wasm32_unknown_unknown="${AR_wasm32_unknown_unknown:-$SYSROOT/lib/rustlib/$HOST/bin/llvm-ar}"
[ -x "$AR_wasm32_unknown_unknown" ] || { echo "no llvm-ar: rustup component add llvm-tools" >&2; exit 1; }

# What the core never uses: full-text search, R*Tree, sessions, the virtual tables for debugging, JSON functions,
# UTF-16, and the rest of SQLite's recommended omissions that keep the amalgamation building.
LEAN="-USQLITE_ENABLE_FTS5 -USQLITE_ENABLE_RTREE -USQLITE_ENABLE_SESSION -USQLITE_ENABLE_PREUPDATE_HOOK \
-USQLITE_ENABLE_DBSTAT_VTAB -USQLITE_ENABLE_BYTECODE_VTAB -USQLITE_ENABLE_DBPAGE_VTAB -USQLITE_ENABLE_STMTVTAB \
-USQLITE_ENABLE_COLUMN_METADATA -USQLITE_ENABLE_MATH_FUNCTIONS -USQLITE_ENABLE_OFFSET_SQL_FUNC \
-USQLITE_ENABLE_UNKNOWN_SQL_FUNCTION -USQLITE_ENABLE_UNLOCK_NOTIFY \
SQLITE_OMIT_JSON SQLITE_OMIT_DECLTYPE SQLITE_OMIT_PROGRESS_CALLBACK SQLITE_OMIT_UTF16 SQLITE_OMIT_TCL_VARIABLE \
SQLITE_OMIT_GET_TABLE SQLITE_OMIT_COMPLETE SQLITE_OMIT_AUTHORIZATION -DSQLITE_DQS=0 -DSQLITE_MAX_EXPR_DEPTH=0 \
SQLITE_LIKE_DOESNT_MATCH_BLOBS SQLITE_OMIT_EXPLAIN SQLITE_OMIT_INTROSPECTION_PRAGMAS"

size() { # name file
    raw=$(wc -c < "$2" | tr -d ' ')
    gz=$(gzip -9 -c "$2" | wc -c | tr -d ' ')
    br=$(brotli -q 11 -c "$2" | wc -c | tr -d ' ')
    printf '%-8s %-22s raw %8s  gzip %8s  brotli %8s\n' "$1" "$(basename "$2")" "$raw" "$gz" "$br"
}

build() { # variant cargo-flags sqlite-flags
    variant=$1
    rm -rf "$OUT/$variant" && mkdir -p "$OUT/$variant"
    target="$HOSTS/target/wasm-$variant"
    SQLITE_WASM_RS_FLAGS="$3" CARGO_TARGET_DIR="$target" \
        cargo build -q --release --target wasm32-unknown-unknown -p una-sync-wasm $2
    wasm-bindgen --target web --out-dir "$OUT/$variant" --out-name sync \
        "$target/wasm32-unknown-unknown/release/una_sync_wasm.wasm"
    wasm-opt -Oz --strip-debug --strip-producers --enable-bulk-memory --enable-nontrapping-float-to-int \
        --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue \
        -o "$OUT/$variant/sync_bg.wasm" "$OUT/$variant/sync_bg.wasm"
    size "$variant" "$OUT/$variant/sync_bg.wasm"
    size "$variant" "$OUT/$variant/sync.js"
}

build sqlite "" ""
build lean "" "$LEAN"
build core "--no-default-features" ""
