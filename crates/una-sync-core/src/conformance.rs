//! What every store must do, as checks a store's own tests run:
//! `conformance::run("sqlite", || SqliteStore::open_in_memory().unwrap())`.
//! The core runs them on [`MemoryStore`](crate::MemoryStore); the SQLite
//! store, which is its own crate (`una-sync-sqlite`), runs them on itself.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use serde_json::json;

use crate::outbox::WEEK;
use crate::{
    Config, Error, KEY_KEPT, NewWrite, Outcome, Settled, Store, SyncCore, WriteState, is_unkeyed,
};

/// Runs every check on stores `make` makes, panicking at the first that fails.
pub fn run<S: Store>(store: &str, mut make: impl FnMut() -> S) {
    first_request(store, &mut make);
    an_answer_changes_drops_and_adds(store, &mut make);
    gap_and_reset(store, &mut make);
    bad_answer_changes_nothing(store, &mut make);
    frames(store, &mut make);
    another_owner(store, &mut make);
    documents(store, &mut make);
    lists_are_bounded_and_pruned(store, &mut make);
    a_list_told_above_its_head_starts_over(store, &mut make);
    catching_up_without_the_cursor(store, &mut make);
    the_inbox(store, &mut make);
    writes_in_order_with_one_key(store, &mut make);
    enqueue_takes_and_dedupes(store, &mut make);
    refusals_hold_nothing_up(store, &mut make);
    ended_session_waits(store, &mut make);
    slots(store, &mut make);
    restart_and_expiry(store, &mut make);
    unsure_writes_wait_for_the_person(store, &mut make);
    unkeyed(store, &mut make);
    views_are_kept_bounded(store, &mut make);
    a_tombstone_takes_what_is_kept_of_it_and_voids_its_writes(store, &mut make);
}

fn fresh<S: Store>(make: &mut impl FnMut() -> S) -> SyncCore<S> {
    SyncCore::open(make(), "7", Config::default()).expect("open")
}

pub fn activity(id: &str, version: &str) -> serde_json::Value {
    json!({"type": "activity", "id": id, "version": version, "data": {"id": id, "version": version, "object": {"id": format!("i{id}")}}})
}

/// A list's ids as the core answers it, newest first.
pub fn ids<S: Store>(core: &mut SyncCore<S>, list: &str) -> Vec<String> {
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(&core.list(list, 100).expect("list")).expect("json");
    rows.iter()
        .map(|r| r["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Keeps `items` (id, version) as the home feed's first page.
pub fn keep_home<S: Store>(core: &mut SyncCore<S>, items: &[(&str, &str)]) {
    let page: Vec<_> = items.iter().map(|(id, v)| activity(id, v)).collect();
    core.keep(Some("home"), &json!(page).to_string(), true)
        .expect("keep");
}

fn write(path: &str, slot: Option<&str>, key: &str) -> NewWrite {
    NewWrite {
        method: "POST".into(),
        path: path.into(),
        body: Some("{}".into()),
        slot: slot.map(Into::into),
        key: key.into(),
        meta: None,
    }
}

fn outcome(status: u16, retry_after: Option<u32>, code: Option<&str>) -> Outcome {
    Outcome {
        status,
        retry_after,
        code: code.map(Into::into),
    }
}

fn first_request<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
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
    assert_eq!(hello["type"], "hello", "{store}");
    assert_eq!(hello["protocol"], 1, "{store}");
    assert_eq!(hello["heads"]["home"], "30", "{store}");
    assert_eq!(hello["holds"].as_array().map(Vec::len), Some(3), "{store}");
}

fn an_answer_changes_drops_and_adds<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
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
    let changed: Vec<_> = applied.changed.iter().map(|k| k.id.as_str()).collect();
    assert_eq!(changed, ["20", "n1"], "{store}");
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
    let twenty = core.entity("activity", "20").expect("entity");
    assert!(twenty.unwrap_or_default().contains("b2"), "{store}");
    assert_eq!(ids(&mut core, "notifications"), ["n1"], "{store}");
    assert_eq!(
        core.cursor().expect("cursor").as_deref(),
        Some("c1"),
        "{store}"
    );
    assert_eq!(applied.badges["notifications"], 3, "{store}");
    let r = core.request().expect("request");
    assert_eq!(r.heads["home"], "50", "{store}");
    assert_eq!(r.holds.len(), 4, "{store}: notifications aren't held");
    // A repeat (same version) changes nothing.
    let again = core.apply(&answer.to_string()).expect("apply");
    assert!(!again.changed.iter().any(|k| k.id == "20"), "{store}");
}

fn gap_and_reset<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    keep_home(&mut core, &[("30", "a"), ("20", "b")]);
    let gap =
        json!({"cursor": "c1", "lists": {"home": {"entries": [activity("90", "x")], "gap": true}}});
    let applied = core.apply(&gap.to_string()).expect("apply");
    assert!(applied.lists["home"].gap, "{store}");
    assert_eq!(ids(&mut core, "home"), ["90"], "{store}");
    let reset = json!({"cursor": "c2", "reset": true});
    assert!(
        core.apply(&reset.to_string()).expect("apply").reset,
        "{store}"
    );
    assert!(ids(&mut core, "home").is_empty(), "{store}");
    // Lists start over; what is held is still checked.
    assert_eq!(core.request().expect("request").holds.len(), 3, "{store}");
}

fn bad_answer_changes_nothing<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    core.apply(&json!({"cursor": "c1"}).to_string())
        .expect("apply");
    assert!(core.apply("{\"cursor\": 3}").is_err(), "{store}");
    assert_eq!(
        core.cursor().expect("cursor").as_deref(),
        Some("c1"),
        "{store}"
    );
}

fn frames<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    let hint = json!({"type": "notifications_read", "data": {"ids": ["1"]}});
    let read = core.apply_frame(&hint.to_string()).expect("frame");
    assert!(read.is_none(), "{store}");
    let sync = json!({"type": "sync", "protocol": 1, "data": {"cursor": "c9", "badges": {"notifications": 1}}});
    let read = core.apply_frame(&sync.to_string()).expect("frame");
    assert!(read.is_some(), "{store}");
    assert_eq!(
        core.cursor().expect("cursor").as_deref(),
        Some("c9"),
        "{store}"
    );
}

fn another_owner<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    keep_home(&mut core, &[("30", "a")]);
    core.apply(&json!({"cursor": "c1"}).to_string())
        .expect("apply");
    core.enqueue(write("/feed-posts", None, "k1"), 0)
        .expect("enqueue");
    let mut same = SyncCore::open(core.into_store(), "7", Config::default()).expect("open");
    assert_eq!(
        same.cursor().expect("cursor").as_deref(),
        Some("c1"),
        "{store}"
    );
    let mut other = SyncCore::open(same.into_store(), "8", Config::default()).expect("open");
    assert_eq!(other.cursor().expect("cursor"), None, "{store}");
    assert!(
        other.request().expect("request").holds.is_empty(),
        "{store}"
    );
    assert!(other.writes().expect("writes").is_empty(), "{store}");
}

/// Documents are kept whole, by the names the host keeps, at most `MAX_DOC` bytes, and wiped with the rest for
/// another owner: one profile's viewer, navigation or page is never another's.
fn documents<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    assert_eq!(core.doc("me").expect("doc"), None, "{store}");
    core.put_doc("me", r#"{"account":{"id":"1"}}"#)
        .expect("put");
    core.put_doc("page:/", r#"{"uri":"/"}"#).expect("put");
    assert_eq!(
        core.doc("me").expect("doc").as_deref(),
        Some(r#"{"account":{"id":"1"}}"#),
        "{store}"
    );
    core.put_doc("me", r#"{"account":{"id":"2"}}"#)
        .expect("replace");
    assert!(
        core.doc("me").expect("doc").unwrap().contains("\"2\""),
        "{store}"
    );
    assert!(
        matches!(core.put_doc("secrets", "{}"), Err(Error::Doc(_))),
        "{store}: only the names the host keeps"
    );
    assert_eq!(core.doc("secrets").expect("doc"), None, "{store}");
    assert!(core.put_doc("me", "{not json").is_err(), "{store}");
    let big = format!("\"{}\"", "x".repeat(crate::MAX_DOC));
    assert!(
        matches!(core.put_doc("catalog", &big), Err(Error::Doc(_))),
        "{store}: at most MAX_DOC"
    );
    assert_eq!(core.badges().expect("badges"), "{}", "{store}");
    let mut other = SyncCore::open(core.into_store(), "8", Config::default()).expect("open");
    assert_eq!(other.doc("me").expect("doc"), None, "{store}: wiped");
    assert_eq!(other.doc("page:/").expect("doc"), None, "{store}: wiped");
    other.put_doc("me", "{}").expect("put");
    other.sign_out().expect("sign out");
    assert_eq!(other.doc("me").expect("doc"), None, "{store}: signed out");
}

/// A list keeps its `max_list` newest; `prune` trims every list and forgets what no list shows.
fn lists_are_bounded_and_pruned<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    // No bound by default: a host that says none keeps every entry.
    let mut all = fresh(make);
    let page: Vec<_> = (100..170).map(|i| activity(&i.to_string(), "v")).collect();
    all.keep(Some("home"), &json!(page).to_string(), true)
        .expect("keep");
    all.prune().expect("prune");
    assert_eq!(all.store().list_len("home").expect("len"), 70, "{store}");
    let config = Config {
        max_list: 3,
        ..Config::default()
    };
    let mut core = SyncCore::open(make(), "7", config).expect("open");
    keep_home(
        &mut core,
        &[
            ("50", "a"),
            ("40", "b"),
            ("30", "c"),
            ("20", "d"),
            ("10", "e"),
        ],
    );
    assert_eq!(ids(&mut core, "home"), ["50", "40", "30"], "{store}");
    let more = json!({"cursor": "c1", "lists": {"home": {"entries": [activity("60", "f")]}}});
    core.apply(&more.to_string()).expect("apply");
    assert_eq!(ids(&mut core, "home"), ["60", "50", "40"], "{store}");
    for n in 1..=5 {
        let arrival = json!({"cursor": "c2", "changes": [
            {"type": "notification", "id": format!("n{n}"), "version": "1", "data": {"id": format!("n{n}")}}
        ]});
        core.apply(&arrival.to_string()).expect("apply");
    }
    assert_eq!(
        ids(&mut core, "notifications"),
        ["n5", "n4", "n3"],
        "{store}"
    );
    // A page kept on no list, and what the lists dropped, go with prune.
    core.keep(None, &json!([activity("99", "z")]).to_string(), false)
        .expect("keep");
    assert_eq!(
        core.prune().expect("prune"),
        6,
        "{store}: 30, 20 and 10, n1 and n2, and 99"
    );
    assert_eq!(
        core.entity("activity", "99").expect("entity"),
        None,
        "{store}"
    );
    assert!(
        core.entity("activity", "60").expect("entity").is_some(),
        "{store}"
    );
    assert_eq!(core.request().expect("request").holds.len(), 3, "{store}");
}

/// The server answers a list's entries above the head it was told. Told one above the kept list's head (a tab
/// showing a newer page than was kept), the list starts over from what came, rather than keep a hole.
fn a_list_told_above_its_head_starts_over<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    keep_home(&mut core, &[("30", "a"), ("20", "b")]);
    let told: std::collections::BTreeMap<String, String> =
        [("home".to_owned(), "50".to_owned())].into();
    let above = json!({"cursor": "c1", "lists": {"home": {"entries": [activity("60", "f")]}}});
    let applied = core
        .apply_with(&above.to_string(), &told, true)
        .expect("apply");
    assert!(applied.lists["home"].gap, "{store}");
    assert_eq!(ids(&mut core, "home"), ["60"], "{store}");
    // Told the kept head itself, or an older one: what came is all that is above it.
    let told: std::collections::BTreeMap<String, String> =
        [("home".to_owned(), "60".to_owned())].into();
    let next = json!({"cursor": "c2", "lists": {"home": {"entries": [activity("70", "g")]}}});
    let applied = core
        .apply_with(&next.to_string(), &told, true)
        .expect("apply");
    assert!(!applied.lists["home"].gap, "{store}");
    assert_eq!(ids(&mut core, "home"), ["70", "60"], "{store}");
}

/// A host that catches up in rounds applies them without their cursor, and keeps one once all before it is in.
fn catching_up_without_the_cursor<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    core.apply(&json!({"cursor": "c1"}).to_string())
        .expect("apply");
    let r = core.request_from(Some("c0".into())).expect("request");
    assert_eq!(r.cursor.as_deref(), Some("c0"), "{store}");
    let round = json!({"cursor": "c2", "more": true, "changes": [
        {"type": "notification", "id": "n1", "version": "1", "data": {"id": "n1"}}
    ]});
    let applied = core
        .apply_with(&round.to_string(), &Default::default(), false)
        .expect("apply");
    assert_eq!(applied.cursor.as_deref(), Some("c2"), "{store}");
    assert!(applied.more, "{store}");
    assert_eq!(
        core.cursor().expect("cursor").as_deref(),
        Some("c1"),
        "{store}: not kept"
    );
    assert_eq!(ids(&mut core, "notifications"), ["n1"], "{store}");
    let frame = json!({"type": "sync", "data": {"cursor": "c3"}});
    core.apply_frame_with(&frame.to_string(), &Default::default(), false)
        .expect("frame");
    assert_eq!(
        core.cursor().expect("cursor").as_deref(),
        Some("c1"),
        "{store}"
    );
    core.set_cursor(Some("c3")).expect("cursor");
    assert_eq!(
        core.cursor().expect("cursor").as_deref(),
        Some("c3"),
        "{store}"
    );
}

/// Conversations go on `inbox` as the stream brings them, held or not, and are held from then on; one gone
/// leaves it.
fn the_inbox<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    let conversation = |id: &str, v: &str| json!({"type": "conversation", "id": id, "version": v, "data": {"id": id, "v": v}});
    core.keep(
        Some("inbox"),
        &json!([conversation("8", "a"), conversation("5", "b")]).to_string(),
        true,
    )
    .expect("keep");
    let changes =
        json!({"cursor": "c1", "changes": [conversation("9", "c"), conversation("5", "d")]});
    let applied = core.apply(&changes.to_string()).expect("apply");
    assert_eq!(applied.lists["inbox"].added, ["9"], "{store}");
    assert_eq!(ids(&mut core, "inbox"), ["9", "8", "5"], "{store}");
    assert!(
        core.entity("conversation", "5")
            .expect("entity")
            .unwrap()
            .contains("\"d\""),
        "{store}"
    );
    let holds = core.request().expect("request").holds;
    assert_eq!(holds.len(), 3, "{store}: conversations are held");
    core.apply(
        &json!({"cursor": "c2", "changes": [{"type": "conversation", "id": "8", "gone": true}]})
            .to_string(),
    )
    .expect("apply");
    assert_eq!(ids(&mut core, "inbox"), ["9", "5"], "{store}");
}

/// Whose keys the host sends with (`session` in the calls): an account and a profile. A new sign-in of the same
/// is still `S1`; `S2` is another profile, or a host's name from before it named them so.
const S1: &str = "s1";
const S2: &str = "s2";

fn writes_in_order_with_one_key<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    let a = core
        .enqueue(write("/a", None, "ka"), 1_000)
        .expect("enqueue");
    core.enqueue(write("/b", None, "kb"), 1_000)
        .expect("enqueue");
    let first = core.next_write(1_000, S1).expect("next").expect("a write");
    assert_eq!((first.seq, first.key.as_str()), (a.seq, "ka"), "{store}");
    // One out holds the rest.
    assert!(
        core.next_write(1_000, S1).expect("next").is_none(),
        "{store}"
    );
    assert_eq!(core.in_flight(), Some(a.seq), "{store}");
    // Nothing answered: again after a second, with the same key.
    let s = core
        .settle(a.seq, outcome(0, None, None), 1_000)
        .expect("settle");
    assert_eq!(s, Settled::Retry { at: 2_000 }, "{store}");
    assert!(
        core.next_write(1_500, S1).expect("next").is_none(),
        "{store}"
    );
    assert_eq!(core.next_due().expect("due"), Some(2_000), "{store}");
    let again = core.next_write(2_000, S1).expect("next").expect("a write");
    assert_eq!((again.key.as_str(), again.attempts), ("ka", 2), "{store}");
    // The server is busy with the first try: it says when to come back.
    let busy = outcome(409, Some(5), Some("idempotency_in_progress"));
    let s = core.settle(a.seq, busy, 2_000).expect("settle");
    assert_eq!(s, Settled::Retry { at: 7_000 }, "{store}");
    // Online again: no waiting for the timer.
    core.online(3_000).expect("online");
    core.next_write(3_000, S1).expect("next").expect("a write");
    // Settled, and the next taken in the same transaction.
    let (s, b) = core
        .settle_then_next(a.seq, outcome(201, None, None), 3_000, S1)
        .expect("settle");
    assert_eq!(s, Settled::Sent, "{store}");
    assert_eq!(b.map(|b| b.key).as_deref(), Some("kb"), "{store}");
}

/// A write queued while nothing is ahead of it is taken in the same transaction; one queued twice by its key is
/// kept once; one too large, or with a key the server would refuse, isn't taken.
fn enqueue_takes_and_dedupes<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    let (a, out) = core
        .enqueue_then_next(write("/a", None, "ka"), 0, Some(S1))
        .expect("enqueue");
    assert_eq!(out.map(|w| w.seq), Some(a.seq), "{store}: sent at once");
    let (b, out) = core
        .enqueue_then_next(write("/b", None, "kb"), 0, Some(S1))
        .expect("enqueue");
    assert!(out.is_none(), "{store}: one is out");
    let (again, _) = core
        .enqueue_then_next(write("/b", None, "kb"), 0, Some(S1))
        .expect("enqueue");
    assert_eq!(again.seq, b.seq, "{store}: the same key, the same write");
    assert_eq!(core.writes().expect("writes").len(), 2, "{store}");
    // Offline (no session to send in): queued, not taken.
    let (_, out) = core
        .enqueue_then_next(write("/c", None, "kc"), 0, None)
        .expect("enqueue");
    assert!(out.is_none(), "{store}");
    let mut big = write("/d", None, "kd");
    big.meta = Some("x".repeat(crate::MAX_WRITE + 1));
    assert!(
        matches!(core.enqueue(big, 0), Err(Error::Write(_))),
        "{store}"
    );
    assert!(
        matches!(
            core.enqueue(write("/d", None, "a key"), 0),
            Err(Error::Write(_))
        ),
        "{store}"
    );
    // What the host keeps to draw a write comes back as it gave it.
    let mut drawn = write("/e", None, "ke");
    drawn.meta = Some(r#"{"text":"hi"}"#.into());
    core.enqueue(drawn, 0).expect("enqueue");
    let kept = core.writes().expect("writes");
    assert_eq!(
        kept.last().and_then(|w| w.meta.as_deref()),
        Some(r#"{"text":"hi"}"#),
        "{store}"
    );
}

fn refusals_hold_nothing_up<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
    core.enqueue(write("/b", None, "kb"), 0).expect("enqueue");
    core.next_write(0, S1).expect("next");
    let (s, next) = core
        .settle_then_next(a.seq, outcome(422, None, Some("invalid_body")), 0, S1)
        .expect("settle");
    let refused = Settled::Refused {
        status: 422,
        code: Some("invalid_body".into()),
    };
    assert_eq!(s, refused, "{store}");
    assert_eq!(next.map(|w| w.key).as_deref(), Some("kb"), "{store}");
    let shown = core.writes().expect("writes");
    assert_eq!(shown[0].state, WriteState::Refused, "{store}");
    assert!(core.dismiss(a.seq).expect("dismiss"), "{store}");
    assert_eq!(core.writes().expect("writes").len(), 1, "{store}");
    // The write out can't be taken back: it may land.
    let b = core.writes().expect("writes")[0].seq;
    assert!(!core.dismiss(b).expect("dismiss"), "{store}");
    // A refused write isn't sent again: the server would answer its key with the same refusal.
    assert!(!core.resend(a.seq, 0).unwrap_or(false), "{store}");
}

fn ended_session_waits<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    for (status, code) in [(401, None), (403, Some("csrf_failed"))] {
        let mut core = fresh(make);
        let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
        core.enqueue(write("/b", None, "kb"), 0).expect("enqueue");
        core.next_write(0, S1).expect("next");
        let s = core
            .settle(a.seq, outcome(status, None, code), 0)
            .expect("settle");
        assert_eq!(s, Settled::WaitingSignIn, "{store} {status}");
        let next = core.next_write(10_000, S1).expect("next");
        assert!(next.is_none(), "{store}: the next waits too");
        core.signed_in(20_000).expect("signed in");
        // Signed in again as another profile: it didn't run, so it goes, from its first try as that one.
        let next = core.next_write(20_000, S2).expect("next").expect("ka");
        assert_eq!(
            (next.key.as_str(), next.session.as_deref(), next.tried_at),
            ("ka", Some(S2), Some(20_000)),
            "{store}"
        );
    }
    // Any other 403 is a refusal.
    let mut core = fresh(make);
    let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
    core.next_write(0, S1).expect("next");
    let s = core
        .settle(a.seq, outcome(403, None, Some("forbidden")), 0)
        .expect("settle");
    assert!(matches!(s, Settled::Refused { status: 403, .. }), "{store}");
}

fn slots<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    core.enqueue(write("/r", Some("react:1"), "k1"), 0)
        .expect("enqueue");
    core.enqueue(write("/r", Some("react:1"), "k2"), 0)
        .expect("enqueue");
    assert_eq!(core.writes().expect("writes").len(), 1, "{store}");
    // Once one was tried it may have landed: the next goes after it, with its own key; the one out stays too.
    let sent = core.next_write(0, S1).expect("next").expect("k2");
    core.enqueue(write("/r", Some("react:1"), "k3"), 0)
        .expect("enqueue");
    core.settle(sent.seq, outcome(503, Some(1), None), 0)
        .expect("settle");
    core.enqueue(write("/r", Some("react:1"), "k4"), 0)
        .expect("enqueue");
    let keys: Vec<_> = core
        .writes()
        .expect("writes")
        .into_iter()
        .map(|w| w.key)
        .collect();
    assert_eq!(keys, ["k2", "k4"], "{store}");
}

/// A write out when the host stopped goes again with its key, as whom it was tried as; past a week unsent,
/// it is kept as expired, not dropped, and goes again only when asked.
fn restart_and_expiry<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
    core.next_write(0, S1).expect("next");
    let mut core = SyncCore::open(core.into_store(), "7", Config::default()).expect("reopen");
    assert_eq!(core.in_flight(), None, "{store}");
    let w = core.next_write(10, S1).expect("next").expect("again");
    assert_eq!((w.key.as_str(), w.attempts), ("ka", 2), "{store}");
    core.settle(w.seq, outcome(0, None, None), 10)
        .expect("settle");
    // Expiry comes before doubt: past a week it is not sent, whatever its key.
    assert!(
        core.next_write(WEEK + 1, S1).expect("next").is_none(),
        "{store}"
    );
    let kept = core.writes().expect("writes");
    assert_eq!(kept.len(), 1, "{store}: kept to show");
    assert_eq!(kept[0].state, WriteState::Expired, "{store}");
    assert!(
        core.next_write(WEEK + 2, S1).expect("next").is_none(),
        "{store}"
    );
    assert!(core.resend(w.seq, WEEK + 3).expect("resend"), "{store}");
    let again = core
        .next_write(WEEK + 3, S2)
        .expect("next")
        .expect("asked for");
    assert_eq!((again.key.as_str(), again.attempts), ("ka", 1), "{store}");
}

/// A write that may have run goes again by itself only where its key protects it: as the account and profile it was
/// tried as, within just under a week of that try, after a new sign-in too. Anywhere else it is kept as unsure, for
/// the person to send again or not.
fn unsure_writes_wait_for_the_person<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    // Nothing answered; the session ended, and days later the same account and profile signed in again: it goes by
    // itself, with its key, and its first try's time stays.
    let mut core = fresh(make);
    let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
    core.next_write(0, S1).expect("next");
    core.settle(a.seq, outcome(0, None, None), 0)
        .expect("settle");
    let w = core.next_write(1_000, S1).expect("next").expect("again");
    core.settle(w.seq, outcome(401, None, None), 1_000)
        .expect("settle");
    let later = 6 * 24 * 3600 * 1_000;
    core.signed_in(later).expect("signed in");
    let w = core.next_write(later, S1).expect("next").expect("resent");
    assert_eq!(
        (w.key.as_str(), w.attempts, w.tried_at),
        ("ka", 3, Some(0)),
        "{store}"
    );
    // The key was first sent as another profile, the server says: it may have run as that one.
    let s = core
        .settle(
            w.seq,
            outcome(422, None, Some("idempotency_key_other_profile")),
            later,
        )
        .expect("settle");
    assert_eq!(s, Settled::Unsure, "{store}");
    assert_eq!(
        core.writes().expect("writes")[0].state,
        WriteState::Unsure,
        "{store}"
    );
    assert!(
        core.next_write(later, S1).expect("next").is_none(),
        "{store}"
    );
    // Just under the week the server keeps a key, still by itself; past it, unsure.
    let mut core = fresh(make);
    let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
    core.next_write(0, S1).expect("next");
    core.settle(a.seq, outcome(0, None, None), 0)
        .expect("settle");
    let w = core
        .next_write(KEY_KEPT, S1)
        .expect("next")
        .expect("within the key's week");
    core.settle(w.seq, outcome(0, None, None), KEY_KEPT)
        .expect("settle");
    assert!(
        core.next_write(KEY_KEPT + 3_000, S1)
            .expect("next")
            .is_none(),
        "{store}"
    );
    assert_eq!(
        core.writes().expect("writes")[0].state,
        WriteState::Unsure,
        "{store}"
    );
    unsure_as_another_profile(store, make);
    past_the_keys_week_or_not_run(store, make);
}

fn unsure_as_another_profile<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    // Nothing answered, then as another profile.
    let mut core = fresh(make);
    let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
    core.enqueue(write("/b", None, "kb"), 0).expect("enqueue");
    core.next_write(0, S1).expect("next");
    core.settle(a.seq, outcome(0, None, None), 0)
        .expect("settle");
    let next = core.next_write(5_000, S2).expect("next").expect("kb");
    assert_eq!(next.key, "kb", "{store}: the unsure one holds nothing up");
    let kept = core.writes().expect("writes");
    assert_eq!(kept[0].state, WriteState::Unsure, "{store}");
    // Out when the host stopped, then as another profile.
    let mut core = fresh(make);
    core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
    core.next_write(0, S1).expect("next");
    let mut core = SyncCore::open(core.into_store(), "7", Config::default()).expect("reopen");
    assert!(core.next_write(0, S2).expect("next").is_none(), "{store}");
    assert_eq!(
        core.writes().expect("writes")[0].state,
        WriteState::Unsure,
        "{store}"
    );
}

fn past_the_keys_week_or_not_run<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    // The same account and profile, past the week the server keeps a key.
    let mut core = fresh(make);
    let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
    core.next_write(0, S1).expect("next");
    core.settle(a.seq, outcome(504, None, None), 0)
        .expect("settle");
    assert!(
        core.next_write(KEY_KEPT + 1, S1).expect("next").is_none(),
        "{store}"
    );
    assert_eq!(
        core.writes().expect("writes")[0].state,
        WriteState::Unsure,
        "{store}"
    );
    // Sent again as asked: from a first try.
    assert!(core.resend(a.seq, KEY_KEPT + 2).expect("resend"), "{store}");
    let w = core
        .next_write(KEY_KEPT + 2, S2)
        .expect("next")
        .expect("asked for");
    assert_eq!((w.attempts, w.session.as_deref()), (1, Some(S2)), "{store}");
    // An answer that said it didn't run (503, 429): another profile sends it by itself.
    let mut core = fresh(make);
    let a = core.enqueue(write("/a", None, "ka"), 0).expect("enqueue");
    core.next_write(0, S1).expect("next");
    core.settle(a.seq, outcome(503, None, None), 0)
        .expect("settle");
    assert!(
        core.next_write(5_000, S2).expect("next").is_some(),
        "{store}"
    );
}

fn unkeyed<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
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
    let mut core = fresh(make);
    let queued = core.enqueue(write("/me/password", None, "k"), 0);
    assert!(matches!(queued, Err(Error::Unkeyed(_))), "{store}");
}

fn views_are_kept_bounded<S: Store>(store: &str, make: &mut impl FnMut() -> S) {
    let mut core = fresh(make);
    let bound = Config::default()
        .views
        .iter()
        .find(|(t, _)| t == "page")
        .map(|(_, n)| *n)
        .expect("pages are views");
    for n in 0..bound + 2 {
        core.keep_view(
            "page",
            &format!("{}", 100 + n),
            "v1",
            &json!({"n": n}).to_string(),
        )
        .expect("keep");
    }
    // The newest first; the two oldest let go, and forgotten.
    let kept = ids(&mut core, &crate::view_list("page"));
    assert_eq!(kept.len(), bound, "{store}: a view's list is bounded");
    assert_eq!(kept[0], format!("{}", 100 + bound + 1), "{store}");
    assert!(
        core.view("page", "100").expect("view").is_none(),
        "{store}: past the bound, forgotten"
    );
    let view: serde_json::Value = serde_json::from_str(
        &core
            .view("page", "102")
            .expect("view")
            .unwrap_or_else(|| "null".into()),
    )
    .expect("json");
    assert_eq!(view["version"], "v1", "{store}");
    // Kept again: to the top.
    core.keep_view("page", "102", "v2", "{\"n\":2}")
        .expect("keep");
    assert_eq!(
        ids(&mut core, &crate::view_list("page"))[0],
        "102",
        "{store}"
    );
    // Another type keeps a list of its own; one that isn't a view, none.
    core.keep_view("messages", "102", "", "{\"items\":[]}")
        .expect("keep");
    assert_eq!(
        ids(&mut core, &crate::view_list("messages")),
        vec!["102"],
        "{store}"
    );
    assert!(
        matches!(
            core.keep_view("notification", "1", "", "{}"),
            Err(Error::Doc(_))
        ),
        "{store}"
    );
    let big = format!("{{\"x\":\"{}\"}}", "a".repeat(crate::MAX_VIEW));
    assert!(
        matches!(core.keep_view("page", "1", "", &big), Err(Error::Doc(_))),
        "{store}: too large"
    );
    // Held: their versions go with the request, and prune keeps them.
    let request = core.request().expect("request");
    assert!(
        request
            .holds
            .iter()
            .any(|h| h.kind == "page" && h.id == "102" && h.version == "v2"),
        "{store}"
    );
    assert!(
        request
            .holds
            .iter()
            .any(|h| h.kind == "messages" && h.id == "102" && h.version.is_empty()),
        "{store}"
    );
    assert_eq!(
        core.prune().expect("prune"),
        0,
        "{store}: kept views are listed"
    );
    assert!(core.view("page", "102").expect("view").is_some(), "{store}");
    // The stream's change to a kept view replaces it where it is.
    core.apply(&json!({"cursor": "c", "changes": [{"type": "page", "id": "102", "version": "v3", "data": {"n": 3}}]}).to_string())
        .expect("apply");
    let view: serde_json::Value =
        serde_json::from_str(&core.view("page", "102").expect("view").expect("kept"))
            .expect("json");
    assert_eq!(view["version"], "v3", "{store}");
    assert_eq!(view["data"]["n"], 3, "{store}");
}

fn a_tombstone_takes_what_is_kept_of_it_and_voids_its_writes<S: Store>(
    store: &str,
    make: &mut impl FnMut() -> S,
) {
    let mut core = fresh(make);
    core.keep_view("page", "500", "v", "{}").expect("keep");
    core.keep_view("connections", "500", "v", "{}")
        .expect("keep");
    core.keep_view("messages", "600", "v", "{}").expect("keep");
    core.keep_view("page", "700", "v", "{}").expect("keep");
    // A reaction about 500 goes out (in flight); a comment and a follow about 500 and a message about 600 wait.
    let out = core
        .enqueue_then_next(
            write("/content/500/reaction", Some("reaction:500"), "k1"),
            1,
            Some("s"),
        )
        .expect("enqueue")
        .1
        .expect("out");
    assert_eq!(out.about.as_deref(), Some("500"), "{store}");
    let comment = core
        .enqueue(write("/content/500/comments", None, "k2"), 2)
        .expect("enqueue");
    let follow = core
        .enqueue(write("/profiles/500/follow", None, "k3"), 3)
        .expect("enqueue");
    let message = core
        .enqueue(write("/conversations/600/messages", None, "k4"), 4)
        .expect("enqueue");
    let post = core
        .enqueue(write("/feed-posts", None, "k5"), 5)
        .expect("enqueue");
    assert_eq!(post.about, None, "{store}");
    let applied = core
        .apply(
            &json!({"cursor": "c", "changes": [
                {"type": "page", "id": "500", "gone": true},
                {"type": "conversation", "id": "600", "gone": true},
            ]})
            .to_string(),
        )
        .expect("apply");
    assert!(core.view("page", "500").expect("view").is_none(), "{store}");
    assert!(
        core.view("connections", "500").expect("view").is_none(),
        "{store}: what else is kept of it goes too"
    );
    assert!(
        core.view("messages", "600").expect("view").is_none(),
        "{store}: a conversation's messages with it"
    );
    assert!(core.view("page", "700").expect("view").is_some(), "{store}");
    let mut void = applied.void.clone();
    void.sort_unstable();
    assert_eq!(void, vec![comment.seq, follow.seq, message.seq], "{store}");
    let gone: Vec<(String, String)> = applied
        .gone
        .iter()
        .map(|k| (k.kind.clone(), k.id.clone()))
        .collect();
    assert!(
        gone.contains(&("connections".into(), "500".into())),
        "{store}: {gone:?}"
    );
    assert!(
        gone.contains(&("messages".into(), "600".into())),
        "{store}: {gone:?}"
    );
    let states: Vec<(i64, WriteState)> = core
        .writes()
        .expect("writes")
        .iter()
        .map(|w| (w.seq, w.state))
        .collect();
    assert!(
        states.contains(&(out.seq, WriteState::Pending)),
        "{store}: the one out settles as answered: {states:?}"
    );
    assert!(
        states.contains(&(comment.seq, WriteState::Void)),
        "{store}: {states:?}"
    );
    assert!(
        states.contains(&(post.seq, WriteState::Pending)),
        "{store}: {states:?}"
    );
    // The one out is answered; then the post goes, never the void ones.
    core.settle(out.seq, outcome(204, None, None), 10)
        .expect("settle");
    let next = core.next_write(11, "s").expect("next").expect("the post");
    assert_eq!(
        next.seq, post.seq,
        "{store}: void writes hold nothing up and never go"
    );
    // Discarded by the person.
    assert!(core.dismiss(comment.seq).expect("dismiss"), "{store}");
}
