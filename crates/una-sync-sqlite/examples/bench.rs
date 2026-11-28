//! The browser harness's flow natively, as Tauri, Swift and Kotlin would run it (docs/stage5-spike.md): a SQLite
//! file, the 1,000-activity page kept, the 1,000-change answer applied, the first 50 read, 100 writes through the
//! outbox, and the file opened again. Reads web/spike/data/ (`node web/spike/fixture.mjs`).
//!
//!   cargo run --profile ffi -p una-sync-sqlite --example bench -- web/spike/data
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::time::Instant;

use una_sync_core::{Config, NewWrite, Outcome, SyncCore};
use una_sync_sqlite::SqliteStore;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "web/spike/data".into());
    let page = std::fs::read_to_string(format!("{dir}/page.json")).expect("page.json");
    let answer = std::fs::read_to_string(format!("{dir}/answer.json")).expect("answer.json");
    let path = std::env::temp_dir().join(format!("una-sync-bench-{}.db", std::process::id()));
    let path = path.to_str().expect("path").to_owned();
    for suffix in ["", "-journal"] {
        let _ = std::fs::remove_file(format!("{path}{suffix}"));
    }

    let t = Instant::now();
    let mut core = SyncCore::open(
        SqliteStore::open(&path).expect("open"),
        "7",
        Config::default(),
    )
    .expect("core");
    println!("open                         {:7.2} ms", ms(t));
    let t = Instant::now();
    core.keep(Some("home"), &page, true).expect("keep");
    println!("keep 1,000 activities        {:7.2} ms", ms(t));
    let t = Instant::now();
    let request = core.request_json().expect("request");
    println!("sync request ({} bytes)  {:7.2} ms", request.len(), ms(t));
    let t = Instant::now();
    core.apply(&answer).expect("apply");
    println!("apply 1,000 changes          {:7.2} ms", ms(t));
    let t = Instant::now();
    let first = core.list("home", 50).expect("list");
    println!("first 50 ({} bytes)       {:7.2} ms", first.len(), ms(t));
    let t = Instant::now();
    for i in 0..100 {
        let write = NewWrite {
            method: "POST".into(),
            path: format!("/content/{i}/reactions"),
            body: Some(r#"{"reaction":"like"}"#.into()),
            slot: None,
            key: format!("key-{i}"),
            meta: None,
        };
        core.enqueue(write, 0).expect("enqueue");
    }
    // Each settle takes the next in its own transaction (docs/web-offline.md, "The outbox"): two commits a write.
    let mut out = core.next_write(0, "s").expect("next");
    while let Some(w) = out {
        let ok = Outcome {
            status: 201,
            ..Outcome::default()
        };
        out = core.settle_then_next(w.seq, ok, 0, "s").expect("settle").1;
    }
    println!("100 writes through the outbox{:7.2} ms", ms(t));
    drop(core);
    let t = Instant::now();
    let mut core = SyncCore::open(
        SqliteStore::open(&path).expect("open"),
        "7",
        Config::default(),
    )
    .expect("core");
    let first = core.list("home", 50).expect("list");
    println!(
        "reopen to the first 50       {:7.2} ms ({} bytes)",
        ms(t),
        first.len()
    );
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    println!("database file                {size} bytes");
    for suffix in ["", "-journal"] {
        let _ = std::fs::remove_file(format!("{path}{suffix}"));
    }
}
