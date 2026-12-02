use serde_json::json;

use super::*;
use crate::conformance::{ids, keep_home};

#[test]
fn the_memory_store_conforms() {
    conformance::run("memory", MemoryStore::new);
}

fn core() -> SyncCore<MemoryStore> {
    SyncCore::open(MemoryStore::new(), "7", Config::default()).expect("open")
}

/// The server's own types: what the core sends, una-rs reads (it refuses fields it doesn't know); what una-rs
/// answers, the core reads.
#[test]
fn the_wire_is_the_servers() {
    use una_core::Id;
    let mut core = core();
    keep_home(&mut core, &[("30", "a")]);
    let body = core.request_json().expect("request");
    let read: una_realtime::SyncRequest = serde_json::from_str(&body).expect("una-rs reads it");
    assert_eq!(read.holds.len(), 1);
    assert_eq!(read.heads["home"], Id::from_raw(30));
    let mut answer = una_realtime::SyncResponse {
        cursor: "c1".into(),
        ..Default::default()
    };
    answer.changes.push(una_realtime::Change::changed(
        "activity",
        Id::from_raw(30),
        "a2".into(),
        json!({"id": "30"}),
    ));
    answer
        .changes
        .push(una_realtime::Change::gone("activity", Id::from_raw(31)));
    answer.lists.insert(
        "home".into(),
        una_realtime::ListUpdate {
            entries: vec![una_realtime::Change::changed(
                "activity",
                Id::from_raw(40),
                "d".into(),
                json!({"id": "40"}),
            )],
            gap: false,
        },
    );
    answer.badges.insert("notifications".into(), 2);
    let applied = core
        .apply(&serde_json::to_string(&answer).expect("json"))
        .expect("apply");
    assert_eq!(applied.changed.len(), 1);
    assert_eq!(ids(&mut core, "home"), ["40", "30"]);
    assert_eq!(core.cursor().expect("cursor").as_deref(), Some("c1"));
}

/// Two thousand holds at most, the most recently kept first: what the server takes from one client.
#[test]
fn holds_stop_at_the_servers_limit() {
    let mut core = core();
    let page: Vec<_> = (0..2_100)
        .map(|i| conformance::activity(&i.to_string(), "v"))
        .collect();
    core.keep(None, &json!(page).to_string(), false)
        .expect("keep");
    let r = core.request().expect("request");
    assert_eq!(r.holds.len(), protocol::MAX_HOLDS);
    assert_eq!(r.holds[0].id, "2099");
}

/// The types the core holds are the server's: every one its OpenAPI document declares for the change stream but
/// `notification`, which only the viewer's own list carries.
#[test]
fn held_are_the_servers_sync_types() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../openapi.json");
    let document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("openapi.json")).expect("json");
    let mut declared: Vec<String> = document["x-una-sync-types"]
        .as_object()
        .expect("x-una-sync-types")
        .keys()
        .filter(|k| *k != "notification")
        .cloned()
        .collect();
    declared.sort();
    let mut held: Vec<String> = HELD.iter().map(|t| (*t).to_owned()).collect();
    held.sort();
    assert_eq!(
        held, declared,
        "una_sync_core::HELD is the server's sync types"
    );
    for (kind, _) in VIEWS {
        assert!(HELD.contains(kind), "a view is a held type: {kind}");
    }
}

#[test]
fn what_a_write_is_about() {
    assert_eq!(about("/content/12/comments").as_deref(), Some("12"));
    assert_eq!(about("/content/12/reaction").as_deref(), Some("12"));
    assert_eq!(about("/conversations/7/messages").as_deref(), Some("7"));
    assert_eq!(about("/profiles/9/follow").as_deref(), Some("9"));
    assert_eq!(about("/feed-posts"), None);
    assert_eq!(about("/notifications/read"), None);
    assert_eq!(about("/content/x/comments"), None);
    assert_eq!(about("/content/12"), None);
}
