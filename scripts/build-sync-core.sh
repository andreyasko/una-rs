#!/bin/sh
# Builds the sync core for the web app's worker (docs/web-offline.md, "The build"): crates/una-sync-wasm to
# WebAssembly with SQLite on OPFS, its JS glue, and wasm-opt over the result.
#
#   scripts/build-sync-core.sh                 # lean, into web/dist when the app is built
#   scripts/build-sync-core.sh --check         # and run the store's checks in wasm under node, SQLite as built
#   scripts/build-sync-core.sh --variant trim --pkg web/spike/sync/pkg/trim
#   scripts/build-sync-core.sh --prebuilt DIR  # inject prebuilt sync.js + sync_bg.wasm into web/dist (no Rust/wasm tools)
#
# Variants (docs/stage5-spike.md, "Download"):
#
#   lean     the build the app ships (decided 26 November 2026): SQLite without the extensions sqlite-wasm-rs turns
#            on, and without SQLite's recommended omissions (LEAN below)
#   trim     only the extensions off: SQLite's own defaults (TRIM below)
#   sqlite   SQLite as sqlite-wasm-rs compiles it (FTS5, R*Tree, sessions, ...)
#   core     the core alone, keeping what it holds in memory
#
# Output. With `--pkg DIR`, `sync.js` and `sync_bg.wasm` go there under those names (the spike's harness loads
# them). Otherwise, when web/dist holds a build of the app (`npm run build` first: Vite empties dist), they go to
# web/dist/assets/ under content-hashed names, which una-web serves as immutable; the worker's script
# (web/src/sync/worker.ts, built by web/scripts/build-worker.mjs with those names in it) goes to
# web/dist/sync-worker.js, at one path for every build, which una-web answers `no-cache` and with a CSP of its own
# that allows WebAssembly; the service worker (web/src/sync/sw.ts, built by web/scripts/build-sw.mjs with the list of
# files it keeps) goes to web/dist/sw.js; and web/dist/.vite/sync-core.json names them (never served: una-web serves no name
# starting with a dot, and reads this one for the worker's name). The app starts the worker after first paint for a
# signed-in member (docs/web-offline.md, "The worker"); `npm run budget` reports the three against a budget of their
# own. Without a build of the app the core's files are left in target/sync-core/pkg/, and no worker is built.
#
# Prints the raw, gzip -9 and brotli -q 11 size of each file.
#
# Needs (docs/web-offline.md, "What CI needs"): the wasm32-unknown-unknown target; wasm-bindgen-cli at the
# crate's wasm-bindgen version (0.2.130; with --check, its wasm-bindgen-test-runner too); wasm-opt (binaryen);
# clang that targets wasm32 (sqlite-wasm-rs compiles SQLite with cc); and an archiver that writes a wasm symbol
# table, which Apple's ar doesn't (lld then finds none of SQLite's symbols): llvm-ar from rustup's llvm-tools, or
# the system's llvm-ar on Linux; brotli for the sizes, if installed; node for --check.
set -eu
cd "$(dirname "$0")/.."
ROOT=$(pwd)

variant=lean
pkg=
prebuilt=
check=
while [ $# -gt 0 ]; do
    case $1 in
        --variant) variant=$2; shift 2 ;;
        --pkg) pkg=$2; shift 2 ;;
        --prebuilt) prebuilt=$2; shift 2 ;;
        --check) check=1; shift ;;
        *) echo "usage: $0 [--variant lean|trim|sqlite|core] [--pkg DIR] [--prebuilt DIR] [--check]" >&2; exit 2 ;;
    esac
done

# What the core never uses of what sqlite-wasm-rs turns on: full-text search, R*Tree, sessions, the debugging
# virtual tables, math functions and the rest. Each is a -U of one of its own -D flags.
TRIM="-USQLITE_ENABLE_FTS5 -USQLITE_ENABLE_RTREE -USQLITE_ENABLE_SESSION -USQLITE_ENABLE_PREUPDATE_HOOK \
-USQLITE_ENABLE_DBSTAT_VTAB -USQLITE_ENABLE_BYTECODE_VTAB -USQLITE_ENABLE_DBPAGE_VTAB -USQLITE_ENABLE_STMTVTAB \
-USQLITE_ENABLE_COLUMN_METADATA -USQLITE_ENABLE_MATH_FUNCTIONS -USQLITE_ENABLE_OFFSET_SQL_FUNC \
-USQLITE_ENABLE_UNKNOWN_SQL_FUNCTION -USQLITE_ENABLE_UNLOCK_NOTIFY"
# And SQLite's recommended omissions that keep the amalgamation building: JSON functions, UTF-16, EXPLAIN, the
# introspection pragmas and the rest.
LEAN="$TRIM SQLITE_OMIT_JSON SQLITE_OMIT_DECLTYPE SQLITE_OMIT_PROGRESS_CALLBACK SQLITE_OMIT_UTF16 \
SQLITE_OMIT_TCL_VARIABLE SQLITE_OMIT_GET_TABLE SQLITE_OMIT_COMPLETE SQLITE_OMIT_AUTHORIZATION -DSQLITE_DQS=0 \
-DSQLITE_MAX_EXPR_DEPTH=0 SQLITE_LIKE_DOESNT_MATCH_BLOBS SQLITE_OMIT_EXPLAIN SQLITE_OMIT_INTROSPECTION_PRAGMAS"

features=
case $variant in
    lean) flags=$LEAN ;;
    trim) flags=$TRIM ;;
    sqlite) flags= ;;
    core) flags= features=--no-default-features ;;
    *) echo "no variant $variant: lean, trim, sqlite or core" >&2; exit 2 ;;
esac

if [ -n "$prebuilt" ]; then
    [ -f "$prebuilt/sync.js" ] && [ -f "$prebuilt/sync_bg.wasm" ] \
        || { echo "prebuilt dir '$prebuilt' must contain sync.js and sync_bg.wasm" >&2; exit 2; }
    out=$prebuilt
else
    for tool in wasm-bindgen wasm-opt; do
        command -v $tool >/dev/null || { echo "no $tool on PATH (docs/web-offline.md, \"What CI needs\")" >&2; exit 1; }
    done
    if [ -z "${AR_wasm32_unknown_unknown:-}" ]; then
        SYSROOT=$(rustc --print sysroot)
        HOST=$(rustc -vV | sed -n 's/^host: //p')
        AR_wasm32_unknown_unknown=$SYSROOT/lib/rustlib/$HOST/bin/llvm-ar
        [ -x "$AR_wasm32_unknown_unknown" ] || AR_wasm32_unknown_unknown=$(command -v llvm-ar || true)
    fi
    [ -x "$AR_wasm32_unknown_unknown" ] || { echo "no llvm-ar: rustup component add llvm-tools" >&2; exit 1; }
    export AR_wasm32_unknown_unknown

    # A target directory a variant, since the SQLite flags are an environment variable to sqlite-wasm-rs's build.
    target=$ROOT/target/sync-core/$variant
    SQLITE_WASM_RS_FLAGS="$flags" CARGO_TARGET_DIR="$target" \
        cargo build -q --locked --profile wasm --target wasm32-unknown-unknown -p una-sync-wasm $features
    out=$target/pkg
    rm -rf "$out" && mkdir -p "$out"
    wasm-bindgen --target web --out-dir "$out" --out-name sync "$target/wasm32-unknown-unknown/wasm/una_sync_wasm.wasm"
    wasm-opt -Oz --strip-debug --strip-producers --enable-bulk-memory --enable-nontrapping-float-to-int \
        --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue \
        -o "$out/sync_bg.wasm" "$out/sync_bg.wasm"
fi

size() { # file
    raw=$(wc -c < "$1" | tr -d ' ')
    gz=$(gzip -9 -c "$1" | wc -c | tr -d ' ')
    br=-
    command -v brotli >/dev/null && br=$(brotli -q 11 -c "$1" | wc -c | tr -d ' ')
    printf '%-7s %-34s raw %8s  gzip %8s  brotli %8s\n' "$variant" "$2" "$raw" "$gz" "$br"
}

if [ -n "$pkg" ]; then
    mkdir -p "$pkg"
    cp "$out/sync.js" "$out/sync_bg.wasm" "$pkg/"
    size "$pkg/sync_bg.wasm" "$pkg/sync_bg.wasm"
    size "$pkg/sync.js" "$pkg/sync.js"
elif [ -f web/dist/index.html ] && [ -d web/dist/.vite ]; then
    # sha256sum where it is (Linux, the release images), shasum on a Mac.
    if command -v sha256sum >/dev/null; then
        hash() { sha256sum "$1" | cut -c1-10; }
    else
        hash() { shasum -a 256 "$1" | cut -c1-10; }
    fi
    wasm=assets/sync-core-$(hash "$out/sync_bg.wasm").wasm
    js=assets/sync-core-$(hash "$out/sync.js").js
    rm -f web/dist/assets/sync-core-*
    cp "$out/sync_bg.wasm" "web/dist/$wasm"
    cp "$out/sync.js" "web/dist/$js"
    # The worker, naming the two by their paths; node and the app's node_modules are there, as the build is.
    worker=sync-worker.js
    (cd web && node scripts/build-worker.mjs "/$js" "/$wasm" "dist/$worker")
    printf '{\n  "variant": "%s",\n  "js": "%s",\n  "wasm": "%s",\n  "worker": "%s"\n}\n' "$variant" "$js" "$wasm" "$worker" > web/dist/.vite/sync-core.json
    # The service worker, which keeps the shell, these and the build's files for opening offline
    # (docs/web-offline.md, "The service worker"): at /sw.js, named in sync-core.json as `sw`.
    (cd web && node scripts/build-sw.mjs dist)
    size "web/dist/$wasm" "$wasm"
    size "web/dist/$js" "$js"
    size "web/dist/$worker" "$worker"
    size web/dist/sw.js sw.js
else
    echo "web/dist holds no build of the app (npm run build first); left in ${out#"$ROOT"/}" >&2
    size "$out/sync_bg.wasm" sync_bg.wasm
    size "$out/sync.js" sync.js
fi

# The store's checks (crates/una-sync-wasm/tests/conformance.rs) in wasm under node, with SQLite built as this
# variant's. The core variant has no SQLite to check.
if [ -n "$check" ] && [ "$variant" != core ]; then
    command -v wasm-bindgen-test-runner >/dev/null || { echo "no wasm-bindgen-test-runner on PATH" >&2; exit 1; }
    SQLITE_WASM_RS_FLAGS="$flags" CARGO_TARGET_DIR="$ROOT/target/sync-core/test-$variant" \
        CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
        cargo test --locked --target wasm32-unknown-unknown -p una-sync-wasm --test conformance
fi
