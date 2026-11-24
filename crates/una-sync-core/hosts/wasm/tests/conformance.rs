//! The store's checks in WebAssembly, with SQLite as build.sh builds it (docs/stage5-spike.md): `SqliteStore` on
//! sqlite-wasm-rs's memory VFS, under node.
//!
//!   SQLITE_WASM_RS_FLAGS="$LEAN" CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
//!     cargo test --target wasm32-unknown-unknown -p una-sync-wasm
#![cfg(target_arch = "wasm32")]
#![allow(clippy::expect_used)]

use wasm_bindgen_test::wasm_bindgen_test;

#[wasm_bindgen_test]
fn the_sqlite_store_conforms_in_wasm() {
    una_sync_core::conformance::run("sqlite in wasm", || {
        una_sync_sqlite::SqliteStore::open_in_memory().expect("open")
    });
}
