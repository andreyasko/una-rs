#!/bin/sh
# Builds the web app into dist/ (served by spike/solid/server with DIST=../../dioxus/dist).
# Needs wasm-bindgen-cli matching Cargo.lock and wasm-opt. FEATURES=web,floor builds the floor.
set -e
cd "$(dirname "$0")"
FEATURES=${FEATURES:-web}
cargo build --target wasm32-unknown-unknown --release --features "$FEATURES"
rm -rf dist && mkdir -p dist/assets
wasm-bindgen --target web --no-typescript --out-dir dist/assets --out-name app \
    target/wasm32-unknown-unknown/release/una-dioxus-spike.wasm
wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int -o dist/assets/app_bg.wasm dist/assets/app_bg.wasm
cp ../solid/web/src/app.css dist/assets/app.css
cp index.html dist/index.html
cat > dist/assets/boot.js <<'J'
import init from '/assets/app.js';
init({ module_or_path: '/assets/app_bg.wasm' });
J
VERSION=$(cat dist/assets/app.js dist/assets/app_bg.wasm | shasum | cut -c1-12)
{ printf 'const PRECACHE = ["/app-shell","/assets/app.js","/assets/app_bg.wasm","/assets/app.css","/assets/boot.js"];\nconst VERSION = "%s";\n' "$VERSION"
  cat ../solid/web/src/sw.js; } > dist/sw.js
