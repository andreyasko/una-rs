# Leptos web spike

The same app as `spike/solid`, in Leptos 0.8: rendered by axum on every request, hydrated by WebAssembly.
Compared in [docs/history/web-client-candidates.md](../../docs/history/web-client-candidates.md).

`./build.sh` needs `rustup target add wasm32-unknown-unknown`, `cargo install wasm-bindgen-cli --version 0.2.130` (matching `Cargo.lock`)
and `wasm-opt` (`brew install binaryen`). Build the Solid app first (`spike/solid/web`): the CSS and service worker come from it.
Run `./target/debug/una-leptos-spike` from this directory (`BIND`, default `127.0.0.1:8150`; `UNA_API`, default `http://127.0.0.1:8130`);
bind it to the address una's `public_url` names, or sign-in is refused.

`--features hydrate,floor` builds only the framework's floor (router, one resource, one signal) for size comparison.
