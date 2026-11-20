#!/bin/sh
# Builds the browser side into site/pkg and the server binary. Needs the
# wasm32-unknown-unknown target, wasm-bindgen-cli matching Cargo.lock's
# wasm-bindgen, and wasm-opt (binaryen).
set -e
cd "$(dirname "$0")"
cargo build --lib --target wasm32-unknown-unknown --release --features hydrate
mkdir -p site/pkg
wasm-bindgen --target web --no-typescript --out-dir site/pkg --out-name app \
    target/wasm32-unknown-unknown/release/una_leptos_spike.wasm
wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int -o site/pkg/app_bg.wasm site/pkg/app_bg.wasm
cp ../solid/web/src/app.css site/pkg/app.css
VERSION=$(cat site/pkg/app.js site/pkg/app_bg.wasm | shasum | cut -c1-12)
{ printf 'const PRECACHE = ["/app-shell","/pkg/app.js","/pkg/app_bg.wasm","/pkg/app.css"];\nconst VERSION = "%s";\n' "$VERSION"
  sed 's#/assets/#/pkg/#' ../solid/web/src/sw.js; } > site/sw.js
cargo build --features ssr
