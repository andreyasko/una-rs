use serde_json::{Value, json};

use super::*;

fn stores() -> (tempfile::TempDir, Stores) {
    let dir = tempfile::tempdir().expect("tempdir");
    let stores = Stores::new(dir.path().join("sync"));
    (dir, stores)
}

fn call(s: &mut Stores, id: u64, name: &str, args: Value) -> Value {
    let args = args.as_array().cloned().unwrap_or_default();
    s.call(id, name, &args)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A string the store answered, parsed: the worker parses what wasm answers as text.
fn parsed(v: Value) -> Value {
    serde_json::from_str(v.as_str().expect("a JSON string")).expect("JSON")
}

#[test]
fn a_frame_kept_is_read_back_after_reopening() {
    let (_dir, mut s) = stores();
    let id = s.open("11", "21", Some(60), "main").expect("open");
    let frame = json!({"type": "sync", "protocol": 1, "data": {"cursor": "c9", "badges": {"notifications": 2},
        "lists": {"notifications": {"entries": [{"type": "notification", "id": "5", "version": "v", "data": {"id": "5"}}]}}}});
    let applied = call(
        &mut s,
        id,
        "applyFrameWith",
        json!([frame.to_string(), "{}", true]),
    );
    assert_eq!(parsed(applied)["badges"]["notifications"], 2);
    call(
        &mut s,
        id,
        "putDoc",
        json!(["me", r#"{"account":{"id":"11"}}"#]),
    );
    assert!(s.close(id));

    let id = s.open("11", "21", Some(60), "main").expect("again");
    assert_eq!(call(&mut s, id, "cursor", json!([])), "c9");
    assert_eq!(
        parsed(call(&mut s, id, "badges", json!([])))["notifications"],
        2
    );
    let list = parsed(call(&mut s, id, "list", json!(["notifications", 60])));
    assert_eq!(list[0]["id"], "5");
    assert_eq!(
        parsed(call(&mut s, id, "doc", json!(["me"])))["account"]["id"],
        "11"
    );
    assert_eq!(call(&mut s, id, "doc", json!(["navigation"])), Value::Null);
    let info = parsed(call(&mut s, id, "info", json!([])));
    assert_eq!(info["native"], true);
    assert_eq!(info["synchronous"], 2, "FULL, as the browser's");
    assert!(s.has("11"));
    assert_eq!(s.accounts(), ["11"]);
}

#[test]
fn another_profile_finds_the_store_wiped() {
    let (_dir, mut s) = stores();
    let id = s.open("11", "21", None, "main").expect("open");
    call(&mut s, id, "setCursor", json!(["c1"]));
    s.close(id);
    let id = s
        .open("11", "22", None, "main")
        .expect("as another profile");
    assert_eq!(call(&mut s, id, "cursor", json!([])), Value::Null);
}

#[test]
fn the_outbox_queues_sends_and_settles_through_calls() {
    let (_dir, mut s) = stores();
    let id = s.open("11", "21", Some(60), "main").expect("open");
    let write = json!({"method": "POST", "path": "/conversations/9/messages", "body": "{\"text\":\"hi\"}", "key": "k1"});
    // Offline: kept, nothing taken.
    let kept = parsed(call(
        &mut s,
        id,
        "enqueueThenNext",
        json!([write.to_string(), 1000, null]),
    ));
    assert_eq!(kept["kept"]["key"], "k1");
    assert_eq!(kept["next"], Value::Null);
    assert_eq!(
        call(&mut s, id, "nextDue", json!([])),
        1000,
        "may go as soon as it can"
    );
    let session = "keys:11/21";
    let out = parsed(call(&mut s, id, "nextWrite", json!([2000, session])));
    assert_eq!(out["key"], "k1");
    assert_eq!(
        call(&mut s, id, "nextWrite", json!([2000, session])),
        Value::Null,
        "one at a time"
    );
    let settled = parsed(call(
        &mut s,
        id,
        "settleThenNext",
        json!([out["seq"], r#"{"status":201}"#, 2100, session]),
    ));
    assert_eq!(settled["settled"]["state"], "sent");
    assert_eq!(parsed(call(&mut s, id, "writes", json!([]))), json!([]));
}

#[test]
fn a_tombstone_makes_a_write_about_it_void() {
    let (_dir, mut s) = stores();
    let id = s.open("11", "21", None, "main").expect("open");
    let write =
        json!({"method": "POST", "path": "/content/77/comments", "body": "{}", "key": "k2"});
    call(
        &mut s,
        id,
        "enqueueThenNext",
        json!([write.to_string(), 1000, null]),
    );
    let gone = json!({"type": "sync", "protocol": 1, "data": {"cursor": "c2", "changes": [{"type": "page", "id": "77", "gone": true}]}});
    let applied = parsed(call(
        &mut s,
        id,
        "applyFrameWith",
        json!([gone.to_string(), "{}", true]),
    ));
    assert_eq!(applied["void"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        parsed(call(&mut s, id, "writes", json!([])))[0]["state"],
        "void"
    );
}

#[test]
fn a_store_is_removed_only_once_closed() {
    let (_dir, mut s) = stores();
    let id = s.open("11", "21", None, "main").expect("open");
    assert!(
        !s.remove("11").expect("remove"),
        "open: the page tries again"
    );
    assert!(s.has("11"));
    s.call(id, "free", &[]).expect("free closes");
    assert!(s.remove("11").expect("remove"));
    assert!(!s.has("11"));
    assert!(s.remove("11").expect("again"), "gone already is removed");
    assert!(matches!(s.call(id, "cursor", &[]), Err(Error::Closed(_))));
}

#[test]
fn a_page_that_went_leaves_nothing_open() {
    let (_dir, mut s) = stores();
    let first = s.open("11", "21", None, "main").expect("open");
    s.open("12", "31", None, "other").expect("open");
    assert_eq!(s.close_tagged("main"), 1);
    assert!(matches!(
        s.call(first, "cursor", &[]),
        Err(Error::Closed(_))
    ));
    assert!(s.is_open("12"));
    assert_eq!(
        s.opened(),
        vec![(2, "other".to_owned())],
        "which page has which store open"
    );
    // The same account opened again (a reload whose page-load event came late): the old handle goes.
    let a = s.open("12", "31", None, "other").expect("open");
    let b = s.open("12", "31", None, "other").expect("again");
    assert!(matches!(s.call(a, "cursor", &[]), Err(Error::Closed(_))));
    assert!(s.call(b, "cursor", &[]).is_ok());
}

#[test]
fn names_outside_the_root_are_refused() {
    let (dir, mut s) = stores();
    for bad in ["", "..", "../x", "a/b", ".hidden", "a b", &"9".repeat(65)] {
        assert!(
            matches!(s.open(bad, "1", None, "main"), Err(Error::Account(_))),
            "{bad:?}"
        );
        assert!(matches!(s.remove(bad), Err(Error::Account(_))), "{bad:?}");
        assert!(!s.has(bad));
    }
    std::fs::create_dir_all(s.root().join("not an account")).expect("dir");
    assert!(
        s.accounts().is_empty(),
        "only account directories are listed"
    );
    assert!(dir.path().join("sync").exists());
}

#[test]
fn calls_check_their_arguments() {
    let (_dir, mut s) = stores();
    let id = s.open("11", "21", None, "main").expect("open");
    assert!(matches!(
        s.call(id, "doc", &[]),
        Err(Error::Argument { at: 0, .. })
    ));
    assert!(matches!(
        s.call(id, "list", &[json!("home"), json!(-1)]),
        Err(Error::Argument { at: 1, .. })
    ));
    assert!(matches!(
        s.call(id, "dismiss", &[json!(1.5)]),
        Err(Error::Argument { at: 0, .. })
    ));
    assert!(matches!(s.call(id, "drop", &[]), Err(Error::Call(_))));
    assert!(
        matches!(
            s.call(id, "putDoc", &[json!("secret"), json!("{}")]),
            Err(Error::Core(_))
        ),
        "only the core's documents"
    );
}

/// Every call the worker makes of its store is one this answers: the worker's `Store` and `OutboxStore` types
/// list them, and a call missing here would fail only in the desktop app.
#[test]
fn every_call_the_worker_makes_is_answered() {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/sync");
    let mut named = Vec::new();
    for (file, start) in [
        ("worker.ts", "type Store = OutboxStore & {"),
        ("pump.ts", "export type OutboxStore = {"),
    ] {
        let source = std::fs::read_to_string(web.join(file)).expect("read the worker");
        let at = source
            .find(start)
            .unwrap_or_else(|| panic!("{start} in {file}"))
            + start.len();
        let body = &source[at..at + source[at..].find("\n}").expect("the type's end")];
        for line in body.lines() {
            if let Some((name, _)) = line.trim().split_once('(') {
                named.push(name.to_owned());
            }
        }
    }
    assert!(named.len() > 20, "{named:?}");
    let mut missing: Vec<_> = named
        .iter()
        .filter(|n| !CALLS.contains(&n.as_str()))
        .collect();
    missing.sort();
    assert!(
        missing.is_empty(),
        "the worker calls these, which the host doesn't answer: {missing:?}"
    );
    let (_dir, mut s) = stores();
    let id = s.open("11", "21", None, "main").expect("open");
    for name in CALLS.iter().filter(|n| **n != "free") {
        if let Err(Error::Call(c)) = s.call(id, name, &[]) {
            panic!("{c} is listed but not answered");
        }
    }
}
