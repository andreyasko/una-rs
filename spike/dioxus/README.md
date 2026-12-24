# Dioxus spike

The app of `spike/solid` and `spike/leptos` in Dioxus 0.7.10, compared in [docs/history/web-client-candidates.md](../../docs/history/web-client-candidates.md).

- Web: `./build.sh` (needs the wasm32 target, wasm-bindgen-cli matching `Cargo.lock`, and wasm-opt; build `spike/solid/web` first for its CSS and service worker),
  then run `spike/solid/server` with `DIST=../../dioxus/dist`. `FEATURES=web,floor ./build.sh` builds the framework's floor.
- Desktop: `cargo build --profile desktop-release --features desktop`, then `./target/desktop-release/una-dioxus-spike`
  (`UNA_API`, default `http://127.0.0.1:8130`). It prints when the feed is first on screen.
