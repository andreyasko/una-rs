//! Every test runs on both stores.

use serde_json::json;

use super::*;

type MakeStore = Box<dyn FnMut() -> Box<dyn Store>>;

#[cfg_attr(not(feature = "sqlite"), allow(unused_mut))]
fn stores() -> Vec<(&'static str, MakeStore)> {
    let mut all: Vec<(&'static str, MakeStore)> =
        vec![("memory", Box::new(|| Box::new(MemoryStore::new())))];
    #[cfg(feature = "sqlite")]
    all.push((
        "sqlite",
        Box::new(|| Box::new(SqliteStore::open_in_memory().expect("sqlite"))),
    ));
    all
}

impl Store for Box<dyn Store> {
    fn begin(&mut self) -> Result<()> {
        (**self).begin()
    }
    fn commit(&mut self) -> Result<()> {
        (**self).commit()
    }
    fn rollback(&mut self) -> Result<()> {
        (**self).rollback()
    }
    fn get_meta(&mut self, key: &str) -> Result<Option<String>> {
        (**self).get_meta(key)
    }
    fn set_meta(&mut self, key: &str, value: Option<&str>) -> Result<()> {
        (**self).set_meta(key, value)
    }
    fn get_entity(&mut self, kind: &str, id: &str) -> Result<Option<Stored>> {
        (**self).get_entity(kind, id)
    }
    fn version_of(&mut self, kind: &str, id: &str) -> Result<Option<String>> {
        (**self).version_of(kind, id)
    }
    fn put_entity(&mut self, entity: &Stored) -> Result<()> {
        (**self).put_entity(entity)
    }
    fn delete_entity(&mut self, kind: &str, id: &str) -> Result<()> {
        (**self).delete_entity(kind, id)
    }
    fn holds(&mut self, kinds: &[String], limit: usize) -> Result<Vec<protocol::Held>> {
        (**self).holds(kinds, limit)
    }
    fn max_seen(&mut self) -> Result<i64> {
        (**self).max_seen()
    }
    fn list(&mut self, list: &str, limit: usize) -> Result<Vec<Stored>> {
        (**self).list(list, limit)
    }
    fn list_head(&mut self, list: &str) -> Result<Option<String>> {
        (**self).list_head(list)
    }
    fn list_push_top(&mut self, list: &str, kind: &str, id: &str) -> Result<()> {
        (**self).list_push_top(list, kind, id)
    }
    fn list_push_bottom(&mut self, list: &str, kind: &str, id: &str) -> Result<()> {
        (**self).list_push_bottom(list, kind, id)
    }
    fn list_clear(&mut self, list: &str) -> Result<()> {
        (**self).list_clear(list)
    }
    fn list_len(&mut self, list: &str) -> Result<usize> {
        (**self).list_len(list)
    }
    fn writes(&mut self) -> Result<Vec<Write>> {
        (**self).writes()
    }
    fn put_write(&mut self, write: &Write) -> Result<i64> {
        (**self).put_write(write)
    }
    fn delete_write(&mut self, seq: i64) -> Result<()> {
        (**self).delete_write(seq)
    }
    fn wipe(&mut self) -> Result<()> {
        (**self).wipe()
    }
}

fn each(mut test: impl FnMut(&str, SyncCore<Box<dyn Store>>)) {
    for (name, mut make) in stores() {
        let core = SyncCore::open(make(), "7", Config::default()).expect("open");
        test(name, core);
    }
}

fn activity(id: &str, version: &str) -> serde_json::Value {
    json!({"type": "activity", "id": id, "version": version, "data": {"id": id, "version": version, "object": {"id": format!("i{id}")}}})
}

fn ids(core: &mut SyncCore<Box<dyn Store>>, list: &str) -> Vec<String> {
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(&core.list(list, 100).expect("list")).expect("json");
    rows.iter()
        .map(|r| r["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn keep_home(core: &mut SyncCore<Box<dyn Store>>, items: &[(&str, &str)]) {
    let page: Vec<_> = items.iter().map(|(id, v)| activity(id, v)).collect();
    core.keep(Some("home"), &json!(page).to_string(), true)
        .expect("keep");
}

#[test]
fn the_first_request_has_no_cursor_and_says_what_is_held() {
    each(|store, mut core| {
        let r = core.request().expect("request");
        assert_eq!(r.cursor, None, "{store}");
        assert!(r.holds.is_empty() && r.heads.is_empty(), "{store}");
        keep_home(&mut core, &[("30", "a"), ("20", "b"), ("10", "c")]);
        let r = core.request().expect("request");
        assert_eq!(r.holds.len(), 3, "{store}");
        assert_eq!(
            r.heads.get("home").map(String::as_str),
            Some("30"),
            "{store}"
        );
        let hello: serde_json::Value =
            serde_json::from_str(&core.hello().expect("hello")).expect("json");
        assert_eq!(hello["type"], "hello");
        assert_eq!(hello["protocol"], 1);
        assert_eq!(hello["heads"]["home"], "30");
        assert_eq!(hello["holds"].as_array().map(Vec::len), Some(3));
    });
}

#[test]
fn an_answer_changes_drops_and_adds_in_one_go() {
    each(|store, mut core| {
        keep_home(&mut core, &[("30", "a"), ("20", "b"), ("10", "c")]);
        let answer = json!({
            "cursor": "c1",
            "changes": [
                activity("20", "b2"),
                {"type": "activity", "id": "10", "gone": true},
                // Released while the round ran: not kept again.
                activity("99", "z"),
                {"type": "notification", "id": "n1", "version": "1", "data": {"id": "n1"}},
            ],
            "lists": {"home": {"entries": [activity("50", "e"), activity("40", "d")], "gap": false}},
            "badges": {"notifications": 3},
            "more": false,
            "reset": false
        });
        let applied = core.apply(&answer.to_string()).expect("apply");
        assert_eq!(ids(&mut core, "home"), ["50", "40", "30", "20"], "{store}");
        assert_eq!(applied.lists["home"].added, ["50", "40"], "{store}");
        assert_eq!(applied.gone.len(), 1, "{store}");
        assert_eq!(
            applied
                .changed
                .iter()
                .map(|k| k.id.as_str())
                .collect::<Vec<_>>(),
            ["20", "n1"],
            "{store}"
        );
        assert_eq!(
            core.entity("activity", "10").expect("entity"),
            None,
            "{store}"
        );
        assert_eq!(
            core.entity("activity", "99").expect("entity"),
            None,
            "{store}"
        );
        assert!(
            core.entity("activity", "20")
                .expect("entity")
                .unwrap_or_default()
                .contains("b2")
        );
        assert_eq!(ids(&mut core, "notifications"), ["n1"], "{store}");
        assert_eq!(
            core.cursor().expect("cursor").as_deref(),
            Some("c1"),
            "{store}"
        );
        assert_eq!(applied.badges["notifications"], 3);
        let r = core.request().expect("request");
        assert_eq!(r.heads["home"], "50", "{store}");
        assert_eq!(r.holds.len(), 4, "{store}: notifications aren't held");
        // A repeat (same version) changes nothing.
        let again = core.apply(&answer.to_string()).expect("apply");
        assert!(!again.changed.iter().any(|k| k.id == "20"), "{store}");
    });
}

#[test]
fn a_gap_starts_the_list_over_and_a_reset_clears_lists_but_keeps_holds() {
    each(|store, mut core| {
        keep_home(&mut core, &[("30", "a"), ("20", "b")]);
        let gap = json!({"cursor": "c1", "lists": {"home": {"entries": [activity("90", "x")], "gap": true}}});
        let applied = core.apply(&gap.to_string()).expect("apply");
        assert!(applied.lists["home"].gap, "{store}");
        assert_eq!(ids(&mut core, "home"), ["90"], "{store}");
        let reset = json!({"cursor": "c2", "reset": true});
        assert!(core.apply(&reset.to_string()).expect("apply").reset);
        assert!(ids(&mut core, "home").is_empty(), "{store}");
        assert_eq!(core.request().expect("request").holds.len(), 3, "{store}");
    });
}

#[test]
fn an_answer_that_is_not_json_leaves_everything_as_it_was() {
    each(|store, mut core| {
        core.apply(&json!({"cursor": "c1"}).to_string())
            .expect("apply");
        assert!(core.apply("{\"cursor\": 3}").is_err(), "{store}");
        assert_eq!(
            core.cursor().expect("cursor").as_deref(),
            Some("c1"),
            "{store}"
        );
    });
}

#[test]
fn a_hint_frame_is_the_hosts_and_a_sync_frame_is_applied() {
    each(|store, mut core| {
        let hint = json!({"type": "notifications_read", "data": {"ids": ["1"]}});
        assert!(
            core.apply_frame(&hint.to_string())
                .expect("frame")
                .is_none(),
            "{store}"
        );
        let sync = json!({"type": "sync", "protocol": 1, "data": {"cursor": "c9", "badges": {"notifications": 1}}});
        assert!(
            core.apply_frame(&sync.to_string())
                .expect("frame")
                .is_some()
        );
        assert_eq!(
            core.cursor().expect("cursor").as_deref(),
            Some("c9"),
            "{store}"
        );
    });
}

#[test]
fn another_owner_finds_nothing_of_the_last_ones() {
    for (store, mut make) in stores() {
        let mut core = SyncCore::open(make(), "7", Config::default()).expect("open");
        keep_home(&mut core, &[("30", "a")]);
        core.apply(&json!({"cursor": "c1"}).to_string())
            .expect("apply");
        core.enqueue(write("/feed-posts", None, "k1"), 0)
            .expect("enqueue");
        let same = SyncCore::open(core.store, "7", Config::default());
        let mut same = same.expect("open");
        assert_eq!(
            same.cursor().expect("cursor").as_deref(),
            Some("c1"),
            "{store}"
        );
        let mut other = SyncCore::open(same.store, "8", Config::default()).expect("open");
        assert_eq!(other.cursor().expect("cursor"), None, "{store}");
        assert!(
            other.request().expect("request").holds.is_empty(),
            "{store}"
        );
        assert!(other.writes().expect("writes").is_empty(), "{store}");
    }
}

fn write(path: &str, slot: Option<&str>, key: &str) -> NewWrite {
    NewWrite {
        method: "POST".into(),
        path: path.into(),
        body: Some("{}".into()),
        slot: slot.map(Into::into),
        key: key.into(),
    }
}

fn outcome(status: u16, retry_after: Option<u32>, code: Option<&str>) -> Outcome {
    Outcome {
        status,
        retry_after,
        code: code.map(Into::into),
    }
}

#[test]
fn writes_go_in_order_and_retry_with_the_same_key() {
    each(|store, mut core| {
        let a = core
            .enqueue(write("/a", None, "ka"), 1_000)
            .expect("enqueue");
        core.enqueue(write("/b", None, "kb"), 1_000)
            .expect("enqueue");
        let first = core.next_write(1_000).expect("next").expect("a write");
        assert_eq!((first.seq, first.key.as_str()), (a.seq, "ka"), "{store}");
        // One in flight holds the rest.
        assert!(core.next_write(1_000).expect("next").is_none(), "{store}");
        // Nothing answered: again after a second, with the same key.
        let s = core
            .settle(a.seq, outcome(0, None, None), 1_000)
            .expect("settle");
        assert_eq!(s, Settled::Retry { at: 2_000 }, "{store}");
        assert!(core.next_write(1_500).expect("next").is_none(), "{store}");
        assert_eq!(core.next_due().expect("due"), Some(2_000), "{store}");
        let again = core.next_write(2_000).expect("next").expect("a write");
        assert_eq!((again.key.as_str(), again.attempts), ("ka", 2), "{store}");
        // The server is busy with the first try: it says when to come back.
        let s = core
            .settle(
                a.seq,
                outcome(409, Some(5), Some("idempotency_in_progress")),
                2_000,
            )
            .expect("settle");
        assert_eq!(s, Settled::Retry { at: 7_000 }, "{store}");
        // Online again: no waiting for the timer.
        core.online(3_000).expect("online");
        core.next_write(3_000).expect("next").expect("a write");
        assert_eq!(
            core.settle(a.seq, outcome(201, None, None), 3_000)
                .expect("settle"),
            Settled::Sent
        );
        let b = core.next_write(3_000).expect("next").expect("b");
        assert_eq!(b.key, "kb", "{store}");
    });
}

#[test]
fn a_refusal_is_kept_to_show_and_holds_nothing_up() {
    each(|store, mut core| {
        let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
        core.enqueue(write("/b", None, "kb"), 0).expect("enqueue");
        core.next_write(0).expect("next");
        let s = core
            .settle(a.seq, outcome(422, None, Some("invalid_body")), 0)
            .expect("settle");
        assert_eq!(
            s,
            Settled::Refused {
                status: 422,
                code: Some("invalid_body".into())
            },
            "{store}"
        );
        assert_eq!(
            core.next_write(0).expect("next").map(|w| w.key),
            Some("kb".into()),
            "{store}"
        );
        let shown = core.writes().expect("writes");
        assert_eq!(shown[0].state, WriteState::Refused, "{store}");
        core.dismiss(a.seq).expect("dismiss");
        assert_eq!(core.writes().expect("writes").len(), 1, "{store}");
    });
}

#[test]
fn a_write_under_an_ended_session_waits_for_sign_in() {
    each(|store, mut core| {
        let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
        core.enqueue(write("/b", None, "kb"), 0).expect("enqueue");
        core.next_write(0).expect("next");
        assert_eq!(
            core.settle(a.seq, outcome(401, None, None), 0)
                .expect("settle"),
            Settled::WaitingSignIn
        );
        assert!(
            core.next_write(10_000).expect("next").is_none(),
            "{store}: the next waits too"
        );
        core.signed_in(20_000).expect("signed in");
        assert_eq!(
            core.next_write(20_000).expect("next").map(|w| w.key),
            Some("ka".into()),
            "{store}"
        );
    });
}

#[test]
fn a_slot_keeps_the_last_unsent_write() {
    each(|store, mut core| {
        core.enqueue(write("/r", Some("react:1"), "k1"), 0)
            .expect("enqueue");
        core.enqueue(write("/r", Some("react:1"), "k2"), 0)
            .expect("enqueue");
        assert_eq!(core.writes().expect("writes").len(), 1, "{store}");
        // Once one was sent it may have landed: the next goes after it, with its own key.
        let sent = core.next_write(0).expect("next").expect("k2");
        core.settle(sent.seq, outcome(503, Some(1), None), 0)
            .expect("settle");
        core.enqueue(write("/r", Some("react:1"), "k3"), 0)
            .expect("enqueue");
        let keys: Vec<_> = core
            .writes()
            .expect("writes")
            .into_iter()
            .map(|w| w.key)
            .collect();
        assert_eq!(keys, ["k2", "k3"], "{store}");
    });
}

#[test]
fn a_write_left_in_flight_goes_again_after_a_restart_and_old_ones_are_dropped() {
    for (store, mut make) in stores() {
        let mut core = SyncCore::open(make(), "7", Config::default()).expect("open");
        core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
        core.next_write(0).expect("next");
        let mut core = SyncCore::open(core.store, "7", Config::default()).expect("reopen");
        let w = core.next_write(0).expect("next").expect("again");
        assert_eq!((w.key.as_str(), w.attempts), ("ka", 2), "{store}");
        core.settle(w.seq, outcome(0, None, None), 0)
            .expect("settle");
        assert!(
            core.next_write(outbox::WEEK + 1).expect("next").is_none(),
            "{store}"
        );
        assert!(core.writes().expect("writes").is_empty(), "{store}");
    }
}

#[test]
fn unkeyed_routes_are_never_queued() {
    for path in [
        "/auth/sign-in",
        "/me/confirm",
        "/me/2fa/totp",
        "/admin/agents/providers/x",
        "/admin/agents/a/webhook-key",
        "/groups/1/invite-links",
    ] {
        assert!(is_unkeyed(path), "{path}");
    }
    for path in [
        "/feed-posts",
        "/me/export",
        "/groups/1/members",
        "/admin/agents/a",
    ] {
        assert!(!is_unkeyed(path), "{path}");
    }
    each(|_, mut core| {
        assert!(matches!(
            core.enqueue(write("/me/password", None, "k"), 0),
            Err(Error::Unkeyed(_))
        ));
    });
}

/// The server's own types: what the core sends, una-rs reads (it refuses fields it doesn't know); what una-rs
/// answers, the core reads.
#[test]
fn the_wire_is_the_servers() {
    use una_core::Id;
    each(|store, mut core| {
        keep_home(&mut core, &[("30", "a")]);
        let body = core.request_json().expect("request");
        let read: una_realtime::SyncRequest = serde_json::from_str(&body).expect("una-rs reads it");
        assert_eq!(read.holds.len(), 1, "{store}");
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
        assert_eq!(applied.changed.len(), 1, "{store}");
        assert_eq!(ids(&mut core, "home"), ["40", "30"], "{store}");
    });
}
