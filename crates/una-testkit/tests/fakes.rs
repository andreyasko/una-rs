//! `fake_http` answers what a test stubs, keeps what it was asked, and
//! fails a test that asked for something else. It is called here as modules
//! call out, through `una_kernel::outbound`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::Notify;
use una_kernel::outbound::{self, CallError, Url};
use una_testkit::{Answer, FakeHttp, fake_http};

const LIMIT: usize = 64 * 1024;

fn url(http: &FakeHttp, path: &str) -> Url {
    http.url(path).parse().unwrap()
}

async fn get(http: &FakeHttp, path: &str) -> Result<Value, CallError> {
    let answer = outbound::get_json(&url(http, path), true, LIMIT).await?;
    Ok(answer.value)
}

/// The message `f` panics with.
fn panic_of(f: impl FnOnce()) -> String {
    let payload = catch_unwind(AssertUnwindSafe(f)).expect_err("it should panic");
    *payload.downcast::<String>().expect("a formatted message")
}

#[tokio::test]
async fn a_stub_answers_its_method_and_path() {
    let http = fake_http().await;
    let page = Answer::body("text/html", "<p>Hi</p>").header("x-page", "1");
    http.stub(Method::GET, "/page", page);
    http.stub(
        Method::POST,
        "/page",
        Answer::json(json!({ "ok": false })).status(StatusCode::CONFLICT),
    );
    let page = url(&http, "/page");
    let client = outbound::pinned(&page, true).await.unwrap();

    let got = outbound::send(client.get(page.clone())).await.unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(got.headers()["content-type"], "text/html");
    assert_eq!(got.headers()["x-page"], "1");
    assert_eq!(got.text().await.unwrap(), "<p>Hi</p>");

    let posted = outbound::send(client.post(page)).await.unwrap();
    assert_eq!(posted.status(), 409);
    assert_eq!(posted.headers()["content-type"], "application/json");
    assert_eq!(posted.text().await.unwrap(), r#"{"ok":false}"#);
}

#[tokio::test]
async fn the_newest_stub_that_matches_answers() {
    let http = fake_http().await;
    http.stub(Method::GET, "/items/{id}", Answer::json(1));
    assert_eq!(get(&http, "/items/7").await.unwrap(), 1);
    http.stub(Method::GET, "/items/7", Answer::json(2));
    assert_eq!(get(&http, "/items/7").await.unwrap(), 2);
    assert_eq!(get(&http, "/items/8").await.unwrap(), 1);
    http.stub(Method::GET, "/{*rest}", Answer::json(3));
    assert_eq!(get(&http, "/items/7/parts").await.unwrap(), 3);
    assert_eq!(get(&http, "/items/7").await.unwrap(), 3);
}

#[tokio::test]
async fn answers_in_turn_run_out() {
    let http = fake_http().await;
    let down = Answer::empty(StatusCode::SERVICE_UNAVAILABLE);
    http.stub_each(Method::GET, "/status", [down, Answer::json("up")]);
    let first = get(&http, "/status").await;
    assert!(matches!(first, Err(CallError::Status(503))), "{first:?}");
    assert_eq!(get(&http, "/status").await.unwrap(), "up");
    let third = get(&http, "/status").await;
    assert!(matches!(third, Err(CallError::Status(501))), "{third:?}");
    let report = panic_of(|| drop(http));
    assert!(
        report.contains("no answer is left for GET /status"),
        "{report}"
    );
}

#[tokio::test]
async fn an_answer_can_be_made_from_the_request() {
    let http = fake_http().await;
    let kept: Arc<Mutex<Vec<String>>> = Arc::default();
    let items = kept.clone();
    http.stub_with(Method::POST, "/lists/{list}/items", move |asked| {
        let mut items = items.lock().unwrap();
        items.push(asked.form()["name"].clone());
        Answer::json(json!({ "list": asked.param("list"), "items": items.len() }))
    });
    let to = url(&http, "/lists/fruit/items");
    for (name, count) in [("fig & date", 1), ("plum", 2)] {
        let form = [("name", name)];
        let added = outbound::post_form::<Value>(&to, true, &form, HeaderMap::new(), LIMIT)
            .await
            .unwrap();
        assert_eq!(added.value, json!({ "list": "fruit", "items": count }));
    }
    assert_eq!(*kept.lock().unwrap(), ["fig & date", "plum"]);
}

#[tokio::test]
async fn what_was_asked_is_kept_whole() {
    let http = fake_http().await;
    http.stub(Method::GET, "/search", Answer::json(json!([])));
    http.stub(Method::POST, "/search", Answer::json(json!([])));
    let mut headers = HeaderMap::new();
    headers.insert("authorization", HeaderValue::from_static("Bearer key"));
    outbound::get_json_with::<Value>(&url(&http, "/search?q=a%20b&n=2"), true, headers, LIMIT)
        .await
        .unwrap();
    let asked = http.assert_called(Method::GET, "/search");
    assert_eq!(asked.path, "/search");
    assert_eq!(asked.query()["q"], "a b");
    assert_eq!(asked.query()["n"], "2");
    assert_eq!(asked.header("authorization"), Some("Bearer key"));
    assert_eq!(asked.header("x-other"), None);

    let search = url(&http, "/search");
    let client = outbound::pinned(&search, true).await.unwrap();
    let body = r#"{"q":"c"}"#;
    outbound::send(client.post(search).body(body))
        .await
        .unwrap();
    let asked = http.assert_called(Method::POST, "/search");
    assert_eq!(asked.json(), json!({ "q": "c" }));
    assert_eq!(asked.body, body);
    assert_eq!(http.count(Method::GET, "/search"), 1);
    assert_eq!(http.asked().len(), 2);
}

#[tokio::test]
async fn a_form_of_any_size_is_read() {
    let http = fake_http().await;
    http.stub(Method::POST, "/files", Answer::json(1));
    let file = "a&".repeat(1_500_000);
    let form = [("file", file.as_str()), ("name", "long")];
    outbound::post_form::<Value>(&url(&http, "/files"), true, &form, HeaderMap::new(), LIMIT)
        .await
        .unwrap();
    let asked = http.assert_called(Method::POST, "/files").form();
    assert!(asked["file"] == file);
    assert_eq!(asked["name"], "long");
}

/// It would never match, and so say that nothing was asked.
#[tokio::test]
async fn a_path_with_a_query_isnt_taken_for_one_nobody_asked_for() {
    let http = fake_http().await;
    http.stub(Method::GET, "/search", Answer::json(1));
    get(&http, "/search?q=1").await.unwrap();
    for path in ["/search?q=1", "search"] {
        let counted = panic_of(|| {
            http.count(Method::GET, path);
        });
        let never = panic_of(|| {
            http.assert_called_times(Method::GET, path, 0);
        });
        for said in [counted, never] {
            assert!(said.contains("has no query"), "{said}");
        }
    }
}

#[tokio::test]
async fn a_late_or_dropped_answer_fails_the_call() {
    let http = fake_http().await;
    let late = Answer::json("late").delay(Duration::from_mins(1));
    http.stub(Method::GET, "/late", late);
    http.stub(Method::GET, "/gone", Answer::dropped());

    let to = url(&http, "/late");
    let client = outbound::pinned_builder(&to, true).await.unwrap();
    let client = client.timeout(Duration::from_millis(200)).build().unwrap();
    let late = outbound::send(client.get(to)).await.unwrap_err();
    assert!(late.is_timeout(), "{late}");

    let gone = get(&http, "/gone").await;
    assert!(matches!(gone, Err(CallError::Network(_))), "{gone:?}");
    // Each was asked for, whatever came of it.
    http.assert_called_times(Method::GET, "/late", 1);
    http.assert_called_times(Method::GET, "/gone", 1);
}

#[tokio::test]
async fn an_answer_can_be_held_on_its_way() {
    let http = fake_http().await;
    let let_go = Arc::<Notify>::default();
    let slow = Answer::json("read").held(let_go.clone());
    http.stub(Method::GET, "/slow", slow);
    let mut call = std::pin::pin!(get(&http, "/slow"));
    let wait = Duration::from_millis(200);
    assert!(tokio::time::timeout(wait, &mut call).await.is_err());
    http.assert_called(Method::GET, "/slow");
    let_go.notify_one();
    assert_eq!(call.await.unwrap(), "read");
}

#[tokio::test]
async fn a_request_nobody_stubbed_fails_the_test() {
    let http = fake_http().await;
    http.stub(Method::POST, "/items", Answer::json(1));
    // The code under test may well make nothing of the failure.
    let unknown = get(&http, "/items?token=hidden").await;
    assert!(
        matches!(unknown, Err(CallError::Status(501))),
        "{unknown:?}"
    );
    let report = panic_of(|| drop(http));
    assert!(
        report.contains("nothing is stubbed for GET /items?token=…"),
        "{report}"
    );
    assert!(!report.contains("hidden"), "{report}");
}

/// Only prints: a second panic would abort every test of the process.
#[tokio::test]
async fn a_test_already_failing_fails_with_its_own_message() {
    let http = fake_http().await;
    get(&http, "/unknown").await.unwrap_err();
    let first = panic_of(move || {
        let _http = http;
        panic!("{}", "the test's own".to_owned());
    });
    assert_eq!(first, "the test's own");
}

#[tokio::test]
async fn a_failed_assertion_in_an_answer_fails_the_test() {
    let http = fake_http().await;
    http.stub_with(Method::GET, "/key", |asked| {
        assert!(asked.header("authorization").is_some());
        Answer::json("in")
    });
    get(&http, "/key").await.unwrap_err();
    let report = panic_of(|| drop(http));
    assert!(
        report.contains("making the answer to GET /key panicked"),
        "{report}"
    );
}

#[tokio::test]
async fn a_failed_assertion_lists_what_was_asked_without_its_secrets() {
    let http = fake_http().await;
    let nothing = panic_of(|| {
        http.assert_called(Method::GET, "/token");
    });
    assert!(nothing.contains("asked for nothing"), "{nothing}");

    http.stub(Method::POST, "/token", Answer::json(json!({})));
    let mut headers = HeaderMap::new();
    headers.insert("authorization", HeaderValue::from_static("Bearer hidden-1"));
    let form = [("client_secret", "hidden-2")];
    let to = url(&http, "/token?key=hidden-3");
    outbound::post_form::<Value>(&to, true, &form, headers, LIMIT)
        .await
        .unwrap();
    let never = panic_of(|| {
        http.assert_called(Method::GET, "/token");
    });
    let twice = panic_of(|| {
        http.assert_called_times(Method::POST, "/token", 2);
    });
    assert!(never.starts_with("GET /token wasn't asked for;"), "{never}");
    assert!(twice.contains("asked for 1 times, not 2"), "{twice}");
    let debug = format!("{:?}", http.asked());
    assert!(debug.contains("authorization"), "{debug}");
    for said in [never, twice, debug] {
        assert!(said.contains("POST /token?key=…"), "{said}");
        assert!(!said.contains("hidden"), "{said}");
    }
}

/// A fake is on this machine: the guard against calls into private
/// networks refuses it unless the caller's setting allows them.
#[tokio::test]
async fn the_guard_against_private_networks_holds_for_a_fake() {
    let http = fake_http().await;
    http.stub(Method::GET, "/page", Answer::json(1));
    let refused = outbound::get_json::<Value>(&url(&http, "/page"), false, LIMIT).await;
    assert!(matches!(refused, Err(CallError::Refused(_))), "{refused:?}");
    assert!(http.asked().is_empty());
}
