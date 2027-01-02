#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_discussions::DiscussionsSettings;
use una_testkit::{Auth, Member, TestApp, blocked, meanwhile, racing};

async fn app(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_search::SearchModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_discussions::DiscussionsModule),
        ],
    )
    .await;
    // Category changes are admin changes; tests' admins have no second factor.
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app
}

async fn start(app: &TestApp, who: &Member, body: Value) -> String {
    let reply = app.post("/api/v1/discussions", &who.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

fn simple(title: &str) -> Value {
    json!({ "title": title, "body_html": format!("<p>About {title}</p>") })
}

async fn reply(app: &TestApp, who: &Member, discussion: &str, body: &str) -> una_testkit::Reply {
    app.post(
        &format!("/api/v1/content/{discussion}/comments"),
        &who.auth,
        json!({ "body": body }),
    )
    .await
}

async fn replied(app: &TestApp, who: &Member, discussion: &str, body: &str) -> String {
    let r = reply(app, who, discussion, body).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    r.body["id"].as_str().unwrap().to_owned()
}

async fn get(app: &TestApp, who: &Auth, discussion: &str) -> una_testkit::Reply {
    app.get(&format!("/api/v1/discussions/{discussion}"), who)
        .await
}

fn titles(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["title"].as_str().unwrap().to_owned())
        .collect()
}

async fn list(app: &TestApp, who: &Auth, query: &str) -> Vec<String> {
    let reply = app.get(&format!("/api/v1/discussions?{query}"), who).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    titles(&reply.body)
}

/// Kind and actor count of each notification, newest first.
async fn notes(app: &TestApp, who: &Member) -> Vec<(String, i64)> {
    app.kernel.run_pending().await.unwrap();
    let list = app.get("/api/v1/notifications", &who.auth).await.body;
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            (
                n["kind"].as_str().unwrap().to_owned(),
                n["actors"].as_i64().unwrap(),
            )
        })
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn starting_and_editing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let id = start(
        &app,
        &ana,
        json!({ "title": "  Tokio or async-std?  ", "body_html": "<p onclick=\"x()\">Which runtime?</p><script>1</script>" }),
    )
    .await;
    let seen = get(&app, &ana.auth, &id).await.body;
    assert_eq!(seen["title"], "Tokio or async-std?");
    assert_eq!(seen["body_html"], "<p>Which runtime?</p>");
    assert_eq!(seen["excerpt"], "Which runtime?");
    assert_eq!(seen["author"]["handle"], "ana");
    assert_eq!(
        seen["viewer"],
        json!({
            "reaction": null, "vote": null, "favorited": false, "can_react": true, "can_comment": true, "can_edit": true, "can_delete": true,
            "subscribed": true, "seen": true, "unread_replies": 0, "can_moderate": false,
        })
    );
    assert!(get(&app, &Auth::None, &id).await.body["viewer"].is_null());

    let path = format!("/api/v1/discussions/{id}");
    let by_bob = app
        .patch(&path, &bob.auth, json!({ "title": "Mine" }))
        .await;
    assert_eq!(by_bob.code(), Some("permission_denied"));
    let by_ana = app
        .patch(&path, &ana.auth, json!({ "title": "Tokio" }))
        .await;
    assert_eq!(by_ana.body["title"], "Tokio");
    let by_mod = app
        .patch(&path, &mod_.auth, json!({ "body_html": "<p>Edited</p>" }))
        .await;
    assert_eq!(
        (
            by_mod.body["title"].as_str(),
            by_mod.body["body_html"].as_str()
        ),
        (Some("Tokio"), Some("<p>Edited</p>"))
    );

    assert_eq!(
        app.delete(&path, &bob.auth).await.code(),
        Some("permission_denied")
    );
    assert_eq!(
        app.delete(&path, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get(&app, &bob.auth, &id).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn replies_move_the_last_reply(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let first = start(&app, &ana, simple("First")).await;
    app.clock.advance(chrono::Duration::seconds(5));
    let second = start(&app, &ana, simple("Second")).await;
    assert_eq!(list(&app, &Auth::None, "").await, ["Second", "First"]);
    assert_eq!(
        list(&app, &Auth::None, "filter=unreplied").await,
        ["Second", "First"]
    );

    let one = replied(&app, &bob, &first, "one").await;
    let two = replied(&app, &cyd, &first, "two").await;
    // Activity order: the replied discussion comes first.
    assert_eq!(list(&app, &Auth::None, "").await, ["First", "Second"]);
    assert_eq!(
        list(&app, &Auth::None, "sort=recent").await,
        ["Second", "First"]
    );
    assert_eq!(
        list(&app, &Auth::None, "filter=unreplied").await,
        ["Second"]
    );
    let seen = get(&app, &Auth::None, &first).await.body;
    assert_eq!(seen["stats"]["replies"], 2);
    assert_eq!(seen["last_reply"]["id"], two.as_str());
    assert_eq!(seen["last_reply"]["author"]["handle"], "cyd");

    // Deleting the last reply falls back to the one before it.
    let deleted = app
        .delete(&format!("/api/v1/comments/{two}"), &cyd.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let seen = get(&app, &Auth::None, &first).await.body;
    assert_eq!(
        (
            seen["last_reply"]["id"].as_str(),
            seen["stats"]["replies"].as_i64()
        ),
        (Some(one.as_str()), Some(1))
    );
    app.delete(&format!("/api/v1/comments/{one}"), &bob.auth)
        .await;
    let seen = get(&app, &Auth::None, &first).await.body;
    assert!(seen["last_reply"].is_null());
    assert_eq!(seen["last_activity_at"], seen["created_at"]);
    assert_eq!(
        list(&app, &Auth::None, "filter=unreplied").await,
        ["Second", "First"]
    );

    let participants = app
        .get(
            &format!("/api/v1/discussions/{second}/participants"),
            &Auth::None,
        )
        .await;
    assert_eq!(participants.body, json!([]));
    replied(&app, &bob, &second, "a").await;
    replied(&app, &bob, &second, "b").await;
    replied(&app, &cyd, &second, "c").await;
    let participants = app
        .get(
            &format!("/api/v1/discussions/{second}/participants"),
            &Auth::None,
        )
        .await
        .body;
    let counts: Vec<(&str, i64)> = participants
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["profile"]["handle"].as_str().unwrap(),
                p["replies"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(counts, [("bob", 2), ("cyd", 1)]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn locking_closes_replies_and_edits(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let id = start(&app, &ana, simple("Heated")).await;
    let lock = format!("/api/v1/discussions/{id}/lock");
    assert_eq!(
        app.post(&lock, &ana.auth, json!({})).await.code(),
        Some("permission_denied")
    );
    let locked = app.post(&lock, &mod_.auth, json!({})).await;
    assert_eq!(locked.body["locked"], true);
    assert_eq!(
        app.post(&lock, &mod_.auth, json!({})).await.status,
        StatusCode::OK
    );

    assert_eq!(
        reply(&app, &bob, &id, "no").await.code(),
        Some("discussion_locked")
    );
    let edit = app
        .patch(
            &format!("/api/v1/discussions/{id}"),
            &ana.auth,
            json!({ "title": "Calm" }),
        )
        .await;
    assert_eq!(edit.code(), Some("discussion_locked"));

    let unlocked = app.delete(&lock, &mod_.auth).await;
    assert_eq!(unlocked.body["locked"], false);
    assert_eq!(
        reply(&app, &bob, &id, "yes").await.status,
        StatusCode::CREATED
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pinned_discussions_lead_the_first_page(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, mod_) = (app.member("ana").await, app.member("mod").await);
    app.grant(&mod_, "moderator").await;
    let mut ids = Vec::new();
    for title in ["A", "B", "C", "D"] {
        ids.push(start(&app, &ana, simple(title)).await);
        app.clock.advance(chrono::Duration::seconds(1));
    }
    let pin = format!("/api/v1/discussions/{}/pin", ids[0]);
    assert_eq!(
        app.post(&pin, &ana.auth, json!({})).await.code(),
        Some("permission_denied")
    );
    assert_eq!(
        app.post(&pin, &mod_.auth, json!({})).await.body["pinned"],
        true
    );

    let first = app
        .get("/api/v1/discussions?limit=2", &Auth::None)
        .await
        .body;
    assert_eq!(titles(&first), ["A", "D", "C"]);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = app
        .get(
            &format!("/api/v1/discussions?limit=2&cursor={cursor}"),
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(titles(&second), ["B"]);
    // Other orders and filters keep the pinned one in its place.
    assert_eq!(
        list(&app, &Auth::None, "filter=unreplied").await,
        ["D", "C", "B", "A"]
    );

    // One pinned past the most a site puts first keeps its place too.
    app.clock.advance(chrono::Duration::seconds(1));
    let another = format!("/api/v1/discussions/{}/pin", ids[2]);
    app.post(&another, &mod_.auth, json!({})).await;
    assert_eq!(list(&app, &Auth::None, "").await, ["C", "A", "D", "B"]);
    let settings = DiscussionsSettings {
        max_pinned: 1,
        ..Default::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    let first = app
        .get("/api/v1/discussions?limit=2", &Auth::None)
        .await
        .body;
    assert_eq!(titles(&first), ["C", "D", "B"]);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = format!("limit=2&cursor={cursor}");
    assert_eq!(list(&app, &Auth::None, &second).await, ["A"]);

    app.delete(&pin, &mod_.auth).await;
    app.delete(&another, &mod_.auth).await;
    assert_eq!(list(&app, &Auth::None, "").await, ["D", "C", "B", "A"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn questions_get_resolved(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let chat = start(&app, &ana, simple("Chat")).await;
    let question = start(
        &app,
        &ana,
        json!({ "title": "How?", "body_html": "<p>How do I?</p>", "resolvable": true }),
    )
    .await;
    let other = start(
        &app,
        &ana,
        json!({ "title": "Other", "body_html": "<p>x</p>", "resolvable": true }),
    )
    .await;
    let answer = replied(&app, &bob, &question, "Like this").await;
    let elsewhere = replied(&app, &bob, &other, "Unrelated").await;

    let resolve = |id: &str| format!("/api/v1/discussions/{id}/resolution");
    assert_eq!(
        app.post(&resolve(&chat), &ana.auth, json!({})).await.code(),
        Some("not_resolvable")
    );
    assert_eq!(
        app.post(&resolve(&question), &bob.auth, json!({}))
            .await
            .code(),
        Some("permission_denied")
    );
    let wrong = app
        .post(
            &resolve(&question),
            &ana.auth,
            json!({ "answer_id": elsewhere }),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    let done = app
        .post(
            &resolve(&question),
            &ana.auth,
            json!({ "answer_id": answer }),
        )
        .await;
    assert_eq!(
        (
            done.body["resolved"].as_bool(),
            done.body["answer_id"].as_str()
        ),
        (Some(true), Some(answer.as_str()))
    );
    assert_eq!(list(&app, &Auth::None, "filter=resolved").await, ["How?"]);
    assert_eq!(
        list(&app, &Auth::None, "filter=unresolved").await,
        ["Other"]
    );

    // Deleting the answer keeps the question resolved, without an answer.
    app.delete(&format!("/api/v1/comments/{answer}"), &bob.auth)
        .await;
    let seen = get(&app, &Auth::None, &question).await.body;
    assert_eq!(
        (seen["resolved"].as_bool(), seen["answer_id"].is_null()),
        (Some(true), true)
    );

    let undone = app.delete(&resolve(&question), &ana.auth).await;
    assert_eq!(undone.body["resolved"], false);
    app.post(&resolve(&question), &ana.auth, json!({})).await;
    let plain = app
        .patch(
            &format!("/api/v1/discussions/{question}"),
            &ana.auth,
            json!({ "resolvable": false }),
        )
        .await;
    assert_eq!(
        (
            plain.body["resolvable"].as_bool(),
            plain.body["resolved"].as_bool()
        ),
        (Some(false), Some(false))
    );
}

/// A moderator who deletes the answer through a report takes it off the
/// question, as deleting it any other way does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_answer_deleted_through_a_report_is_no_longer_the_answer(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let question = start(
        &app,
        &ana,
        json!({ "title": "How?", "body_html": "<p>How do I?</p>", "resolvable": true }),
    )
    .await;
    let first = replied(&app, &ana, &question, "Anyone?").await;
    let answer = replied(&app, &bob, &question, "Like this").await;
    app.post(
        &format!("/api/v1/discussions/{question}/resolution"),
        &ana.auth,
        json!({ "answer_id": answer }),
    )
    .await
    .assert_ok();
    app.post(
        &format!("/api/v1/content/{answer}/report"),
        &ana.auth,
        json!({ "reason": "spam" }),
    )
    .await
    .assert_status(StatusCode::ACCEPTED);
    let open = app.get("/api/v1/moderation/reports", &mod_.auth).await;
    let report = open.assert_page_len(1)[0]["id"].as_str().unwrap();
    app.post(
        &format!("/api/v1/moderation/reports/{report}/resolve"),
        &mod_.auth,
        json!({ "action": "delete" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);

    let seen = get(&app, &Auth::None, &question).await.body;
    assert_eq!(
        (&seen["resolved"], &seen["answer_id"]),
        (&json!(true), &Value::Null)
    );
    let last: Option<i64> =
        sqlx::query_scalar("SELECT last_reply_id FROM discussions WHERE id = $1")
            .bind(question.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(last, first.parse().ok());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn subscribers_hear_about_replies(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let id = start(&app, &ana, simple("Rust 2027")).await;
    let subscription = format!("/api/v1/discussions/{id}/subscription");
    assert_eq!(
        app.put(&subscription, &cyd.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );

    replied(&app, &bob, &id, "first").await;
    // The author hears through the usual comment note, once.
    assert_eq!(notes(&app, &ana).await, [("social.comment".to_owned(), 1)]);
    assert_eq!(
        notes(&app, &cyd).await,
        [("discussions.reply".to_owned(), 1)]
    );
    assert_eq!(notes(&app, &bob).await, []);

    // Replying subscribed bob; replies coalesce per discussion.
    replied(&app, &dan, &id, "second").await;
    assert_eq!(
        notes(&app, &cyd).await,
        [("discussions.reply".to_owned(), 2)]
    );
    assert_eq!(
        notes(&app, &bob).await,
        [("discussions.reply".to_owned(), 1)]
    );

    assert_eq!(
        app.delete(&subscription, &cyd.auth).await.status,
        StatusCode::NO_CONTENT
    );
    replied(&app, &bob, &id, "third").await;
    assert_eq!(
        notes(&app, &cyd).await,
        [("discussions.reply".to_owned(), 2)]
    );
    assert_eq!(
        notes(&app, &dan).await,
        [("discussions.reply".to_owned(), 1)]
    );

    let mine = list(&app, &cyd.auth, "filter=subscribed").await;
    assert!(mine.is_empty());
    assert_eq!(
        list(&app, &dan.auth, "filter=partaken").await,
        ["Rust 2027"]
    );
    assert_eq!(
        list(&app, &cyd.auth, "filter=partaken").await,
        Vec::<String>::new()
    );
    let guest = app
        .get("/api/v1/discussions?filter=subscribed", &Auth::None)
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
}

/// A deleted reply kept only for the replies to it is nobody's words any
/// more: not taking part, not unread, and no answer.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_placeholder_is_nobodys_reply(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = start(
        &app,
        &ana,
        json!({ "title": "How?", "body_html": "<p>How do I?</p>", "resolvable": true }),
    )
    .await;
    let first = replied(&app, &bob, &id, "Like this").await;
    let under = app
        .post(
            &format!("/api/v1/content/{id}/comments"),
            &cyd.auth,
            json!({ "body": "Thanks", "parent_id": first }),
        )
        .await;
    assert_eq!(under.status, StatusCode::CREATED, "{}", under.body);
    let who = async || -> Vec<String> {
        app.get(
            &format!("/api/v1/discussions/{id}/participants"),
            &Auth::None,
        )
        .await
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["profile"]["handle"].as_str().unwrap().to_owned())
        .collect()
    };
    let mut before = who().await;
    before.sort();
    assert_eq!(before, ["bob", "cyd"]);
    assert_eq!(list(&app, &bob.auth, "filter=partaken").await, ["How?"]);
    let unread = async || get(&app, &ana.auth, &id).await.body["viewer"]["unread_replies"].clone();
    assert_eq!(unread().await, 2);

    app.delete(&format!("/api/v1/comments/{first}"), &bob.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(who().await, ["cyd"]);
    assert!(list(&app, &bob.auth, "filter=partaken").await.is_empty());
    assert_eq!(unread().await, 1);
    let answer = app
        .post(
            &format!("/api/v1/discussions/{id}/resolution"),
            &ana.auth,
            json!({ "answer_id": first }),
        )
        .await;
    assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(answer.body["errors"][0]["code"], "unknown_answer");
}

/// Deleting the newest reply points the discussion at the one before it,
/// which may be going too: neither delete waits for the other in a circle.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_two_replies_can_go_at_once(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = start(&app, &ana, simple("Rust")).await;
    let older = replied(&app, &bob, &id, "One").await;
    let newer = replied(&app, &bob, &id, "Two").await;
    let delete = async |comment: &str| {
        app.delete(&format!("/api/v1/comments/{comment}"), &bob.auth)
            .await
            .status
    };

    // Both hold their own comment and wait for the discussion's counters.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM content_stats WHERE content_id = $1 FOR UPDATE")
        .bind(id.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    let rest = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(delete(&older), release).0
    };
    let both = futures::join!(delete(&newer), rest);
    assert_eq!(both, (StatusCode::NO_CONTENT, StatusCode::NO_CONTENT));
    let left: (Option<i64>, i32) = sqlx::query_as(
        "SELECT d.last_reply_id, s.comments FROM discussions d
         JOIN content_stats s ON s.content_id = d.id WHERE d.id = $1",
    )
    .bind(id.parse::<i64>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (None, 0));
}

/// Marking a reply as the answer while it is being deleted: both go
/// through, and the discussion is left with no answer that isn't there.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reply_deleted_as_it_is_made_the_answer_is_none(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = start(
        &app,
        &ana,
        json!({ "title": "How?", "body_html": "<p>How do I?</p>", "resolvable": true }),
    )
    .await;
    let only = replied(&app, &bob, &id, "Like this").await;

    // The delete holds the reply and waits for the discussion's counters.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM content_stats WHERE content_id = $1 FOR UPDATE")
        .bind(id.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    let path = format!("/api/v1/comments/{only}");
    let delete = async { app.delete(&path, &bob.auth).await.status };
    let answer = async {
        blocked(&mut gate, 1).await;
        let path = format!("/api/v1/discussions/{id}/resolution");
        let mut resolve = std::pin::pin!(app.post(&path, &ana.auth, json!({ "answer_id": only })));
        // It needn't wait for the delete; where it does, let both go on.
        let soon = tokio::time::timeout(std::time::Duration::from_secs(2), &mut resolve).await;
        gate.commit().await.unwrap();
        match soon {
            Ok(reply) => reply.status,
            Err(_) => resolve.await.status,
        }
    };
    let both = futures::join!(delete, answer);
    assert_eq!(both, (StatusCode::NO_CONTENT, StatusCode::OK));
    let left: Option<i64> = sqlx::query_scalar("SELECT answer_id FROM discussions WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, None);
}

/// A reply goes for good, with the deleted comment above it, as it is made
/// the answer: refused, as one that is gone already.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reply_gone_as_it_is_made_the_answer_is_refused(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = start(
        &app,
        &ana,
        json!({ "title": "How?", "body_html": "<p>How do I?</p>", "resolvable": true }),
    )
    .await;
    let top = replied(&app, &bob, &id, "Ask").await;
    let under = app
        .post(
            &format!("/api/v1/content/{id}/comments"),
            &bob.auth,
            json!({ "body": "Like this", "parent_id": top }),
        )
        .await;
    let last = under.body["id"].as_str().unwrap();
    app.delete(&format!("/api/v1/comments/{top}"), &bob.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);

    // The delete has taken the reply's rows and waits for its counters.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM content_stats WHERE content_id = $1 FOR UPDATE")
        .bind(last.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    let answer = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        let path = format!("/api/v1/discussions/{id}/resolution");
        let resolve = app.post(&path, &ana.auth, json!({ "answer_id": last }));
        futures::join!(resolve, release).0
    };
    let path = format!("/api/v1/comments/{last}");
    let (deleted, answered) = futures::join!(app.delete(&path, &bob.auth), answer);
    deleted.assert_status(StatusCode::NO_CONTENT);
    answered.assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
    assert_eq!(answered.body["errors"][0]["code"], "unknown_answer");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unread_replies_are_tracked(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = start(&app, &ana, simple("Unread")).await;
    start(&app, &ana, simple("Quiet")).await;
    let count = |who: &Member| {
        let auth = who.auth.clone();
        let app = &app;
        async move {
            app.get("/api/v1/me/discussions/unread-count", &auth)
                .await
                .body["discussions"]
                .as_i64()
                .unwrap()
        }
    };
    assert_eq!(count(&ana).await, 0);

    let first = replied(&app, &bob, &id, "one").await;
    replied(&app, &bob, &id, "two").await;
    let state = get(&app, &ana.auth, &id).await.body["viewer"].clone();
    assert_eq!(
        (state["seen"].as_bool(), state["unread_replies"].as_i64()),
        (Some(true), Some(2))
    );
    assert_eq!(count(&ana).await, 1);
    assert_eq!(list(&app, &ana.auth, "filter=unread").await, ["Unread"]);
    // Bob's own replies are read; cyd never opened it.
    assert_eq!(count(&bob).await, 0);
    let fresh = get(&app, &cyd.auth, &id).await.body["viewer"].clone();
    assert_eq!(
        (fresh["seen"].as_bool(), fresh["unread_replies"].as_i64()),
        (Some(false), Some(0))
    );
    assert_eq!(count(&cyd).await, 0);

    let read = format!("/api/v1/discussions/{id}/read");
    let partly = app
        .put(&read, &ana.auth, json!({ "reply_id": first }))
        .await;
    assert_eq!(partly.body["unread_replies"], 1);
    let all = app.put(&read, &ana.auth, json!({})).await;
    assert_eq!(all.body["unread_replies"], 0);
    // An older position doesn't undo the newer one.
    let back = app
        .put(&read, &ana.auth, json!({ "reply_id": first }))
        .await;
    assert_eq!(back.body["unread_replies"], 0);
    assert_eq!(count(&ana).await, 0);
    assert!(list(&app, &ana.auth, "filter=unread").await.is_empty());

    // Cyd reads it now and hears of the next reply.
    app.put(&read, &cyd.auth, json!({})).await;
    replied(&app, &bob, &id, "three").await;
    assert_eq!(count(&cyd).await, 1);
    assert_eq!(count(&ana).await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn limited_categories_hide_their_discussions(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    app.grant(&ana, "premium").await;
    let category = |body: Value| {
        let app = &app;
        let auth = boss.auth.clone();
        async move {
            let reply = app
                .post("/api/v1/admin/discussions/categories", &auth, body)
                .await;
            assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
            reply.body["id"].as_str().unwrap().to_owned()
        }
    };
    let general = category(json!({ "slug": "general", "name": "General" })).await;
    let lounge =
        category(json!({ "slug": "lounge", "name": "Lounge", "visible_to": ["premium"] })).await;
    let corner = category(json!({ "slug": "corner", "name": "Corner", "parent_id": lounge })).await;
    let denied = app
        .post(
            "/api/v1/admin/discussions/categories",
            &ana.auth,
            json!({ "slug": "x", "name": "X" }),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);

    let slugs = |who: Auth| {
        let app = &app;
        async move {
            app.get("/api/v1/discussions/categories", &who)
                .await
                .body
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["slug"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        slugs(ana.auth.clone()).await,
        ["corner", "general", "lounge"]
    );
    assert_eq!(slugs(bob.auth.clone()).await, ["general"]);
    assert_eq!(slugs(Auth::None).await, ["general"]);

    let refused = app
        .post(
            "/api/v1/discussions",
            &bob.auth,
            json!({ "title": "Sneak", "body_html": "<p>x</p>", "category_id": corner }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let secret = start(
        &app,
        &ana,
        json!({ "title": "Members lounge", "body_html": "<p>tokio secrets</p>", "category_id": corner }),
    )
    .await;
    start(
        &app,
        &bob,
        json!({ "title": "Open", "body_html": "<p>tokio basics</p>", "category_id": general }),
    )
    .await;
    replied(&app, &ana, &secret, "premium talk").await;

    // Hidden from bob everywhere: the discussion, its replies, lists and search.
    assert_eq!(
        get(&app, &bob.auth, &secret).await.status,
        StatusCode::NOT_FOUND
    );
    let comments = app
        .get(&format!("/api/v1/content/{secret}/comments"), &bob.auth)
        .await;
    assert_eq!(comments.status, StatusCode::NOT_FOUND);
    assert_eq!(list(&app, &bob.auth, "").await, ["Open"]);
    assert_eq!(
        list(&app, &bob.auth, &format!("category={lounge}")).await,
        Vec::<String>::new()
    );
    assert_eq!(
        list(&app, &ana.auth, &format!("category={lounge}")).await,
        ["Members lounge"]
    );
    let found = app
        .get("/api/v1/search/content?q=tokio", &bob.auth)
        .await
        .body;
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
    let found = app
        .get("/api/v1/search/content?q=tokio", &ana.auth)
        .await
        .body;
    assert_eq!(found["items"].as_array().unwrap().len(), 2);

    // Opening the parent opens the subcategory's discussions too.
    let open = app
        .put(
            &format!("/api/v1/admin/discussions/categories/{lounge}"),
            &boss.auth,
            json!({ "slug": "lounge", "name": "Lounge" }),
        )
        .await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.body);
    assert_eq!(get(&app, &bob.auth, &secret).await.status, StatusCode::OK);

    // And limiting the subcategory hides them again.
    app.put(
        &format!("/api/v1/admin/discussions/categories/{corner}"),
        &boss.auth,
        json!({ "slug": "corner", "name": "Corner", "parent_id": lounge, "visible_to": ["premium"] }),
    )
    .await;
    assert_eq!(
        get(&app, &bob.auth, &secret).await.status,
        StatusCode::NOT_FOUND
    );

    // Moving it out of the limited category shows it.
    let moved = app
        .patch(
            &format!("/api/v1/discussions/{secret}"),
            &ana.auth,
            json!({ "category_id": general }),
        )
        .await;
    assert_eq!(moved.body["category"]["slug"], "general");
    assert_eq!(get(&app, &bob.auth, &secret).await.status, StatusCode::OK);

    let delete =
        |id: &str, query: &str| format!("/api/v1/admin/discussions/categories/{id}{query}");
    assert_eq!(
        app.delete(&delete(&lounge, ""), &boss.auth).await.code(),
        Some("has_subcategories")
    );
    assert_eq!(
        app.delete(&delete(&general, ""), &boss.auth).await.code(),
        Some("category_not_empty")
    );
    let gone = app
        .delete(&delete(&general, &format!("?move_to={corner}")), &boss.auth)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    // Its discussions took the new category's limit; bob still sees his own.
    assert_eq!(list(&app, &Auth::None, "").await, Vec::<String>::new());
    assert_eq!(list(&app, &bob.auth, "").await, ["Open"]);
    assert_eq!(list(&app, &ana.auth, "").await.len(), 2);

    let cycle = app
        .put(
            &format!("/api/v1/admin/discussions/categories/{lounge}"),
            &boss.auth,
            json!({ "slug": "lounge", "name": "Lounge", "parent_id": corner }),
        )
        .await;
    assert_eq!(cycle.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discussions_in_groups(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let group = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Rustaceans", "handle": "rustaceans", "visibility": "closed" }),
        )
        .await;
    assert_eq!(group.status, StatusCode::CREATED, "{}", group.body);
    let group = group.body["id"].as_str().unwrap().to_owned();
    let outside = app
        .post(
            "/api/v1/discussions",
            &bob.auth,
            json!({ "title": "Hi", "body_html": "<p>x</p>", "context_id": group }),
        )
        .await;
    assert_eq!(outside.code(), Some("not_a_member"));
    for who in [&bob, &cyd] {
        let joined = app
            .post(
                &format!("/api/v1/groups/{group}/membership"),
                &who.auth,
                json!({}),
            )
            .await;
        assert!(joined.status.is_success(), "{}", joined.body);
    }
    let id = start(
        &app,
        &bob,
        json!({ "title": "Inside", "body_html": "<p>x</p>", "context_id": group }),
    )
    .await;
    let seen = get(&app, &bob.auth, &id).await.body;
    assert_eq!(seen["audience"], "context");
    let stranger = app.member("dan").await;
    assert_eq!(
        get(&app, &stranger.auth, &id).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        list(&app, &cyd.auth, &format!("context={group}")).await,
        ["Inside"]
    );

    // The group's owner moderates it: lock and pin, but not elsewhere.
    let elsewhere = start(&app, &bob, simple("Elsewhere")).await;
    assert_eq!(
        get(&app, &ana.auth, &id).await.body["viewer"]["can_moderate"],
        true
    );
    let lock = app
        .post(
            &format!("/api/v1/discussions/{id}/lock"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(lock.body["locked"], true);
    let other = app
        .post(
            &format!("/api/v1/discussions/{elsewhere}/lock"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(other.code(), Some("permission_denied"));
    assert_eq!(
        app.post(
            &format!("/api/v1/discussions/{id}/lock"),
            &cyd.auth,
            json!({})
        )
        .await
        .code(),
        Some("permission_denied")
    );
    let deleted = app
        .delete(&format!("/api/v1/discussions/{id}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
}

/// Subscribes profiles 1 to `readers` to the newest discussion.
async fn subscribe(pool: &PgPool, readers: i64) {
    for sql in [
        "INSERT INTO accounts (id, email) SELECT i, i || '@example.com' FROM generate_series(1, $1) i",
        "INSERT INTO profiles (id, account_id, kind, display_name)
         SELECT i, i, 'person', 'Reader' FROM generate_series(1, $1) i",
        "INSERT INTO discussion_subscriptions (discussion_id, profile_id)
         SELECT (SELECT max(id) FROM discussions), i FROM generate_series(1, $1) i",
    ] {
        sqlx::query(sql).bind(readers).execute(pool).await.unwrap();
    }
}

/// Queuing the pages fails after the first and runs again when somebody on
/// it has left: whoever moved up to it is told as well.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn nobody_is_left_between_the_pages_of_a_retry(pool: PgPool) {
    const TELL: &str = "discussions.tell_subscribers";
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = start(&app, &ana, simple("Rust 2027")).await;
    app.kernel.run_pending().await.unwrap();
    subscribe(&pool, 1000).await;
    for sql in [
        "CREATE FUNCTION no_second() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
             RAISE EXCEPTION 'no second page'; END $$",
        "CREATE TRIGGER no_second BEFORE INSERT ON jobs FOR EACH ROW
         WHEN (NEW.kind = 'discussions.tell_subscribers' AND NEW.payload->'subscribers'->>0 <> '1')
         EXECUTE FUNCTION no_second()",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO paused_job_kinds (kind) VALUES ($1)")
        .bind(TELL)
        .execute(&pool)
        .await
        .unwrap();
    replied(&app, &bob, &id, "first").await;
    app.kernel.run_pending().await.unwrap();
    for sql in [
        "DROP TRIGGER no_second ON jobs",
        "DELETE FROM discussion_subscriptions WHERE profile_id = 5",
        "DELETE FROM paused_job_kinds",
        "UPDATE jobs SET run_at = now() WHERE status = 'queued'",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    app.kernel.run_pending().await.unwrap();
    let missed: Vec<i64> = sqlx::query_scalar(
        "SELECT i::bigint FROM generate_series(1, 1000) i
         WHERE NOT EXISTS (SELECT 1 FROM notifications n
                           WHERE n.recipient_id = i AND n.kind = 'discussions.reply')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(missed, [5]);
}

/// More subscribers than one job tells: each page is a job, and each
/// subscriber hears once, but for one who left while the jobs waited.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn many_subscribers_are_told_by_several_jobs(pool: PgPool) {
    const TELL: &str = "discussions.tell_subscribers";
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = start(&app, &ana, simple("Rust 2027")).await;
    app.kernel.run_pending().await.unwrap();
    subscribe(&pool, 501).await;
    sqlx::query("INSERT INTO paused_job_kinds (kind) VALUES ($1)")
        .bind(TELL)
        .execute(&pool)
        .await
        .unwrap();
    replied(&app, &bob, &id, "first").await;
    app.kernel.run_pending().await.unwrap();
    let pages: Vec<i32> = sqlx::query_scalar(
        "SELECT jsonb_array_length(payload->'subscribers') FROM jobs WHERE kind = $1 ORDER BY id",
    )
    .bind(TELL)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(pages, [500, 1]);

    sqlx::query("DELETE FROM discussion_subscriptions WHERE profile_id = 7")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM paused_job_kinds")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let (told, most, left): (i64, i32, bool) = sqlx::query_as(
        "SELECT count(DISTINCT recipient_id), max(actors), bool_or(recipient_id = 7)
         FROM notifications WHERE kind = 'discussions.reply'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((told, most, left), (500, 1, false));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn subscribers_who_lose_access_hear_nothing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("boss").await,
    );
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    for who in [&ana, &bob, &cyd] {
        app.grant(who, "premium").await;
    }
    let lounge = app
        .post(
            "/api/v1/admin/discussions/categories",
            &boss.auth,
            json!({ "slug": "lounge", "name": "Lounge", "visible_to": ["premium"] }),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = start(
        &app,
        &ana,
        json!({ "title": "Premium", "body_html": "<p>x</p>", "category_id": lounge }),
    )
    .await;
    let subscription = format!("/api/v1/discussions/{id}/subscription");
    app.put(&subscription, &cyd.auth, json!({})).await;
    replied(&app, &bob, &id, "one").await;
    assert_eq!(
        notes(&app, &cyd).await,
        [("discussions.reply".to_owned(), 1)]
    );

    una_acl::revoke_role(app.state().db(), cyd.account_id, "premium")
        .await
        .unwrap();
    app.post("/api/v1/notifications/read", &cyd.auth, json!({}))
        .await;
    replied(&app, &bob, &id, "two").await;
    app.kernel.run_pending().await.unwrap();
    let unread = app
        .get("/api/v1/notifications?unread_only=true", &cyd.auth)
        .await
        .body;
    assert_eq!(unread["items"], json!([]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn viewers_see_what_they_did_and_may_do(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let id = start(&app, &ana, simple("Shapes")).await;
    replied(&app, &bob, &id, "Circles").await;

    // Bob reacts and saves; he may reply but not edit or delete Ana's discussion.
    let react = app
        .put(
            &format!("/api/v1/content/{id}/reaction"),
            &bob.auth,
            json!({ "kind": "like" }),
        )
        .await;
    assert_eq!(react.status, StatusCode::NO_CONTENT, "{}", react.body);
    app.put(
        &format!("/api/v1/content/{id}/favorite"),
        &bob.auth,
        json!({}),
    )
    .await;
    let as_bob = get(&app, &bob.auth, &id).await.body["viewer"].clone();
    assert_eq!(
        (
            &as_bob["reaction"],
            &as_bob["favorited"],
            &as_bob["can_comment"],
            &as_bob["can_edit"],
            &as_bob["can_delete"]
        ),
        (
            &json!("like"),
            &json!(true),
            &json!(true),
            &json!(false),
            &json!(false)
        )
    );

    // A reply: its author edits and deletes it; the discussion's author may
    // delete it; someone else may do neither.
    let replies = |who: Auth| {
        let app = &app;
        let id = id.clone();
        async move {
            app.get(&format!("/api/v1/content/{id}/comments"), &who)
                .await
                .body["items"][0]["viewer"]
                .clone()
        }
    };
    let by_bob = replies(bob.auth.clone()).await;
    assert_eq!(
        (&by_bob["can_edit"], &by_bob["can_delete"]),
        (&json!(true), &json!(true))
    );
    let by_ana = replies(ana.auth.clone()).await;
    assert_eq!(
        (&by_ana["can_edit"], &by_ana["can_delete"]),
        (&json!(false), &json!(true))
    );
    let carl = app.member("carl").await;
    let by_carl = replies(carl.auth.clone()).await;
    assert_eq!(
        (
            &by_carl["can_edit"],
            &by_carl["can_delete"],
            &by_carl["can_comment"]
        ),
        (&json!(false), &json!(false), &json!(true))
    );
    assert!(replies(Auth::None).await.is_null());

    // Locked: nobody may reply, to the discussion or to its replies.
    app.post(
        &format!("/api/v1/discussions/{id}/lock"),
        &mod_.auth,
        json!({}),
    )
    .await;
    assert_eq!(
        get(&app, &bob.auth, &id).await.body["viewer"]["can_comment"],
        false
    );
    assert_eq!(replies(carl.auth.clone()).await["can_comment"], false);
}

/// What staff do to someone else's discussion is recorded with it, in the
/// change's transaction (A6): an edit, a lock and a pin and their undoing,
/// a resolution and a delete. The author's own changes record nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_changes_to_others_discussions_are_audited_with_them(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moe) = (app.member("ana").await, app.member("moe").await);
    app.grant(&moe, "moderator").await;
    let hers = start(
        &app,
        &ana,
        json!({ "title": "Hers", "body_html": "<p>x</p>", "resolvable": true }),
    )
    .await;
    let own = start(&app, &ana, simple("Own")).await;
    let own_edit = app
        .patch(
            &format!("/api/v1/discussions/{own}"),
            &ana.auth,
            json!({ "title": "Own, edited" }),
        )
        .await;
    assert_eq!(own_edit.status, StatusCode::OK, "{}", own_edit.body);

    let base = format!("/api/v1/discussions/{hers}");
    let edited = app
        .patch(&base, &moe.auth, json!({ "title": "Hers, tidied" }))
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    for path in ["lock", "pin"] {
        let on = app
            .post(&format!("{base}/{path}"), &moe.auth, json!({}))
            .await;
        assert_eq!(on.status, StatusCode::OK, "{path}: {}", on.body);
        let off = app.delete(&format!("{base}/{path}"), &moe.auth).await;
        assert_eq!(off.status, StatusCode::OK, "{path}: {}", off.body);
    }
    let resolved = app
        .post(&format!("{base}/resolution"), &moe.auth, json!({}))
        .await;
    assert_eq!(resolved.status, StatusCode::OK, "{}", resolved.body);
    let unresolved = app.delete(&format!("{base}/resolution"), &moe.auth).await;
    assert_eq!(unresolved.status, StatusCode::OK, "{}", unresolved.body);
    let deleted = app.delete(&base, &moe.auth).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);

    let rows: Vec<AuditRow> = sqlx::query_as(
        "SELECT action, account_id, subject_account_id, subject_item_id FROM admin_audit
         WHERE starts_with(action, 'moderation.') ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let item: i64 = hers.parse().unwrap();
    let expected: Vec<AuditRow> = [
        "moderation.edit",
        "moderation.lock",
        "moderation.unlock",
        "moderation.pin",
        "moderation.unpin",
        "moderation.resolve",
        "moderation.unresolve",
        "moderation.delete",
    ]
    .iter()
    .map(|a| {
        (
            (*a).to_owned(),
            Some(moe.account_id.get()),
            Some(ana.account_id.get()),
            Some(item),
        )
    })
    .collect();
    assert_eq!(rows, expected, "nothing for Ana's own edit");
}

/// `(action, actor, subject, subject item)` of an audit row.
type AuditRow = (String, Option<i64>, Option<i64>, Option<i64>);

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn lists_keep_to_a_recent_period(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let old = start(&app, &ana, simple("Old")).await;
    sqlx::query("UPDATE content SET published_at = now() - interval '40 days' WHERE id = $1")
        .bind(old.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    start(&app, &ana, simple("New")).await;
    assert_eq!(list(&app, &Auth::None, "sort=recent").await, ["New", "Old"]);
    assert_eq!(
        list(&app, &Auth::None, "sort=top&period=month").await,
        ["New"]
    );
    assert_eq!(
        list(&app, &Auth::None, "sort=recent&period=year").await,
        ["New", "Old"]
    );
    let odd = app
        .get("/api/v1/discussions?period=decade", &Auth::None)
        .await;
    assert_eq!(odd.status, StatusCode::BAD_REQUEST, "{}", odd.body);
}

/// `q` narrows the list to the discussions with those words, together with
/// its category, filter and order, and never to one the viewer may not see.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn lists_are_searched_by_words(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    app.grant(&ana, "premium").await;
    sqlx::query(
        "INSERT INTO discussion_categories (id, slug, name, visible_to)
         VALUES (42, 'gear', 'Gear', NULL), (43, 'lounge', 'Lounge', '{premium}')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let with = |title: &str, body: &str, category: Option<&str>| json!({ "title": title, "body_html": format!("<p>{body}</p>"), "category_id": category });
    let mut ids = Vec::new();
    for body in [
        with("Kayak rental", "Where to rent one", None),
        with("Best paddles", "For a kayaking trip", Some("42")),
        with("It's raining", "No boats today", Some("42")),
        with("Kayak club", "Members only", Some("43")),
    ] {
        ids.push(start(&app, &ana, body).await);
        app.clock.advance(chrono::Duration::seconds(1));
    }
    let hidden = json!({ "title": "Kayak diary", "body_html": "<p>x</p>", "audience": "private" });
    start(&app, &ana, hidden).await;
    let pinned = app
        .post(
            &format!("/api/v1/discussions/{}/pin", ids[0]),
            &mod_.auth,
            json!({}),
        )
        .await;
    assert_eq!(pinned.status, StatusCode::OK, "{}", pinned.body);

    // The title and the text, from the start of the last word, whatever its
    // case; the pinned one keeps its place among what was found.
    assert_eq!(
        list(&app, &bob.auth, "q=KAY").await,
        ["Best paddles", "Kayak rental"]
    );
    assert_eq!(
        list(&app, &Auth::None, "q=kayak").await,
        ["Best paddles", "Kayak rental"]
    );
    // Only the last word may be a part of one.
    assert_eq!(list(&app, &bob.auth, "q=rent+kay").await, ["Kayak rental"]);
    assert!(list(&app, &bob.auth, "q=kay+rental").await.is_empty());
    // As the search page reads words: a phrase, a word left out, either of two.
    assert_eq!(
        list(&app, &bob.auth, "q=%22kayak+rental%22").await,
        ["Kayak rental"]
    );
    assert_eq!(
        list(&app, &bob.auth, "q=kayaking+-rental").await,
        ["Best paddles"]
    );
    // A word left out is a whole one: this hides no trip.
    assert_eq!(
        list(&app, &bob.auth, "q=kayaking+-tri").await,
        ["Best paddles"]
    );
    // A NUL is refused, as the database would.
    let nul = app.get("/api/v1/discussions?q=ab%00", &Auth::None).await;
    assert_eq!(nul.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", nul.body);
    assert_eq!(
        list(&app, &bob.auth, "q=boats+or+rent").await,
        ["It's raining", "Kayak rental"]
    );
    // A search with nothing to look for finds nothing, and odd input is only words.
    for odd in [
        "%21%21",
        "it%27s+%26+%28",
        "%27%27%3A%2A",
        "-%22a+b%22+-",
        "%5C%5C%27",
    ] {
        list(&app, &bob.auth, &format!("q={odd}")).await;
    }
    assert!(list(&app, &bob.auth, "q=%21%21").await.is_empty());
    assert_eq!(list(&app, &bob.auth, "q=it%27s").await, ["It's raining"]);

    // With the category, the filter, the order and the author.
    assert_eq!(
        list(&app, &bob.auth, "q=kayak&category=42&sort=top").await,
        ["Best paddles"]
    );
    replied(&app, &bob, &ids[0], "At the lake").await;
    assert_eq!(
        list(&app, &bob.auth, "q=kayak&filter=unreplied").await,
        ["Best paddles"]
    );
    let theirs = format!("q=kayak&author={}", bob.profile_id);
    assert!(list(&app, &bob.auth, &theirs).await.is_empty());

    // The private one and the lounge's only for who may see them.
    assert_eq!(
        list(&app, &ana.auth, "q=kayak&sort=recent").await,
        ["Kayak diary", "Kayak club", "Best paddles", "Kayak rental"]
    );

    // Its next page is of the same search.
    let first = app
        .get("/api/v1/discussions?q=kayak&sort=recent&limit=1", &bob.auth)
        .await
        .body;
    assert_eq!(titles(&first), ["Best paddles"]);
    let next = format!(
        "q=kayak&sort=recent&limit=1&cursor={}",
        first["next_cursor"].as_str().unwrap()
    );
    assert_eq!(list(&app, &bob.auth, &next).await, ["Kayak rental"]);

    // No words are the whole list; too few or too many are refused.
    assert_eq!(list(&app, &bob.auth, "q=+").await.len(), 3);
    for q in ["k".to_owned(), "k".repeat(201)] {
        let refused = app
            .get(&format!("/api/v1/discussions?q={q}"), &bob.auth)
            .await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.body["errors"][0]["field"], "q", "{}", refused.body);
    }

    // A compound is found at every letter of it.
    start(&app, &ana, with("A wi-fi router", "Кто-нибудь", None)).await;
    for q in ["wi", "wi-", "wi-f", "router+wi-f", "wi-fi", "кто-ни"] {
        let found = list(&app, &bob.auth, &format!("q={q}")).await;
        assert_eq!(found, ["A wi-fi router"], "{q}");
    }
}

/// Each category the viewer is given: its slug, and its count as shown.
async fn counts(app: &TestApp, who: &Auth) -> Vec<String> {
    let reply = app.get("/api/v1/discussions/categories", who).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let shown = |c: &Value| {
        let more = if c["count_more"].as_bool().unwrap() {
            "+"
        } else {
            ""
        };
        format!("{} {}{more}", c["slug"].as_str().unwrap(), c["count"])
    };
    reply.body.as_array().unwrap().iter().map(shown).collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn categories_count_what_the_viewer_would_find_in_them(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    app.grant(&ana, "premium").await;
    sqlx::query(
        "INSERT INTO discussion_categories (id, parent_id, slug, name, visible_to, position)
         VALUES (1, NULL, 'gear', 'Gear', NULL, 1), (2, 1, 'boats', 'Boats', NULL, 2),
                (3, 1, 'lounge', 'Lounge', '{premium}', 3), (4, NULL, 'empty', 'Empty', NULL, 4)",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let within = |category: &str, audience: &str| json!({ "title": format!("In {category} for {audience}"), "body_html": "<p>x</p>", "category_id": category, "audience": audience });
    let mut ids = Vec::new();
    for (who, body) in [
        (&ana, within("1", "public")),
        (&ana, within("1", "members")),
        (&ana, within("1", "private")),
        (&bob, within("2", "public")),
        (&ana, within("3", "public")),
        (&bob, within("2", "public")),
        (&bob, within("2", "public")),
        (&ana, simple("In none")),
    ] {
        ids.push(start(&app, who, body).await);
    }
    for (id, change) in [
        (
            &ids[5],
            "UPDATE content SET state = 'deleted' WHERE id = $1",
        ),
        (
            &ids[6],
            "UPDATE content SET moderation = 'pending' WHERE id = $1",
        ),
    ] {
        sqlx::query(change)
            .bind(id.parse::<i64>().unwrap())
            .execute(&pool)
            .await
            .unwrap();
    }
    // Cyd has blocked Bob.
    sqlx::query("INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2)")
        .bind(cyd.profile_id.get())
        .bind(bob.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;

    // A category holds its subcategories' too, those the viewer may see. Its
    // author has the private one and the one waiting for review.
    let ana_sees = ["gear 5", "boats 1", "lounge 1", "empty 0"];
    assert_eq!(counts(&app, &ana.auth).await, ana_sees);
    assert_eq!(
        counts(&app, &bob.auth).await,
        ["gear 4", "boats 2", "empty 0"]
    );
    assert_eq!(
        counts(&app, &cyd.auth).await,
        ["gear 2", "boats 0", "empty 0"]
    );
    assert_eq!(
        counts(&app, &Auth::None).await,
        ["gear 2", "boats 1", "empty 0"]
    );
    // Which is what the list has.
    for who in [&ana.auth, &bob.auth, &cyd.auth, &Auth::None] {
        for (row, id) in counts(&app, who).await.iter().zip([1, 2]) {
            let listed = list(&app, who, &format!("category={id}&limit=50")).await;
            assert!(
                row.ends_with(&format!(" {}", listed.len())),
                "{row}: {listed:?}"
            );
        }
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_categorys_count_is_bounded(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    sqlx::query(
        "INSERT INTO discussion_categories (id, parent_id, slug, name, visible_to, position)
         SELECT n, NULL, 'c' || n, 'C', NULL::text[], n FROM generate_series(1, 4) n
         UNION ALL SELECT 5, 1, 'c5', 'C', '{premium}', 5",
    )
    .execute(&pool)
    .await
    .unwrap();
    // 99 in the first; a hundred in the second; and in the third 600 for
    // members, with one for everyone among the latest and one long before. The
    // fourth has only the one long before, and a part of the first that isn't
    // shown to either has 600.
    let fill = async |first: i64, many: i64, category: i64, audience: &str| {
        sqlx::query(
            "WITH made AS (
                 INSERT INTO content (id, kind, author_id, audience, state, published_at)
                 SELECT $1 + n, 'discussion', $4, $5::audience, 'published', now()
                 FROM generate_series(1, $2) n RETURNING id
             ), threads AS (
                 INSERT INTO discussions (id, title, body_html, body_text, category_id, last_activity_at)
                 SELECT id, 'T', '', '', $3, to_timestamp(id) FROM made
             )
             INSERT INTO content_stats (content_id) SELECT id FROM made ON CONFLICT DO NOTHING",
        )
        .bind(first)
        .bind(many)
        .bind(category)
        .bind(ana.profile_id.get())
        .bind(audience)
        .execute(&pool)
        .await
        .unwrap();
    };
    fill(1_000, 99, 1, "public").await;
    fill(2_000, 100, 2, "public").await;
    fill(3_000, 1, 3, "public").await;
    fill(4_000, 600, 3, "members").await;
    fill(5_000, 1, 3, "public").await;
    fill(6_000, 1, 4, "public").await;
    fill(7_000, 600, 4, "members").await;
    fill(8_000, 600, 5, "members").await;
    app.sync().await;
    assert_eq!(
        counts(&app, &Auth::None).await,
        ["c1 99", "c2 99+", "c3 1+", "c4 0+"]
    );
    let ana_sees = ["c1 99+", "c2 99+", "c3 99+", "c4 99+"];
    assert_eq!(counts(&app, &ana.auth).await, ana_sees);

    // As many queries for many categories as for few.
    let read = || app.get("/api/v1/discussions/categories", &ana.auth);
    read().await;
    let (_, few) = app.count_queries(read).await;
    sqlx::query(
        "INSERT INTO discussion_categories (id, slug, name, position)
         SELECT n, 'c' || n, 'C', n FROM generate_series(6, 40) n",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let (reply, many) = app.count_queries(read).await;
    assert_eq!(reply.body.as_array().unwrap().len(), 39);
    assert_eq!(few, many);
}

/// An edit that read a discussion before it was deleted writes nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_writes_nothing_in_a_discussion_deleted_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = start(&app, &ana, simple("Plan")).await;
    let path = format!("/api/v1/discussions/{id}");
    let edit = app.patch(&path, &ana.auth, json!({ "title": "Again" }));
    let deleted = "UPDATE content SET state = 'deleted' WHERE id = $1";
    let edited = meanwhile(&pool, deleted, &id, edit).await;
    edited.assert_status(StatusCode::NOT_FOUND);
    let title: String = sqlx::query_scalar("SELECT title FROM discussions WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(title, "Plan");
    let updated = app.published::<una_discussions::events::DiscussionUpdated>();
    assert_eq!(updated.await.len(), 0);
}

/// A new category by `boss`, limited as `extra` says.
async fn category(app: &TestApp, boss: &Member, slug: &str, extra: Value) -> String {
    let mut body = json!({ "slug": slug, "name": slug });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let made = app
        .post("/api/v1/admin/discussions/categories", &boss.auth, body)
        .await;
    made.assert_status(StatusCode::CREATED);
    made.body["id"].as_str().unwrap().to_owned()
}

/// An owner of the site, who has just confirmed it's them.
async fn owner(app: &TestApp) -> Member {
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    boss
}

/// A discussion's title, its category's slug and the roles it is limited to.
async fn placed(pool: &PgPool, id: &str) -> (String, Option<String>, Option<Vec<String>>) {
    sqlx::query_as(
        "SELECT d.title, k.slug::text, c.allowed_roles FROM discussions d
         JOIN content c USING (id) LEFT JOIN discussion_categories k ON k.id = d.category_id
         WHERE d.id = $1",
    )
    .bind(id.parse::<i64>().unwrap())
    .fetch_one(pool)
    .await
    .unwrap()
}

/// An edit writes the category only where it names another than the one it
/// read: a moderator's move made meanwhile stays, with its limit.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_keeps_a_discussion_where_it_was_moved_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let boss = owner(&app).await;
    let open = category(&app, &boss, "open", json!({})).await;
    category(&app, &boss, "staff", json!({ "visible_to": ["admin"] })).await;
    let moved = "WITH limited AS (
                     UPDATE content SET allowed_roles = '{admin}' WHERE id = $1 RETURNING id
                 )
                 UPDATE discussions SET category_id = k.id
                 FROM discussion_categories k WHERE k.slug = 'staff'
                   AND discussions.id = (SELECT id FROM limited)";
    let mut plan = simple("Plan");
    plan["category_id"] = json!(open);
    for edit in [
        json!({ "title": "Again" }),
        json!({ "title": "Again", "category_id": open }),
    ] {
        let id = start(&app, &ana, plan.clone()).await;
        let path = format!("/api/v1/discussions/{id}");
        let edited = meanwhile(&pool, moved, &id, app.patch(&path, &ana.auth, edit)).await;
        assert_eq!(edited.assert_ok()["title"], "Again");
        let after = (
            "Again".into(),
            Some("staff".into()),
            Some(vec!["admin".into()]),
        );
        assert_eq!(placed(&pool, &id).await, after);
    }
}

/// A category deleted while one of its discussions is edited: each takes the
/// discussion's shared row before its own, so both go through.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_and_the_delete_of_its_category_both_go_through(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let boss = owner(&app).await;
    let old = category(&app, &boss, "old", json!({})).await;
    let limited = category(&app, &boss, "limited", json!({ "visible_to": ["admin"] })).await;
    let mut plan = simple("Plan");
    plan["category_id"] = json!(old);
    let id = start(&app, &ana, plan).await;

    // Held for a moment, as a reply holds it: whatever either takes before
    // the discussion's own row, it has taken when that is let go.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM discussions WHERE id = $1 FOR UPDATE")
        .bind(id.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    let delete = format!("/api/v1/admin/discussions/categories/{old}?move_to={limited}");
    let path = format!("/api/v1/discussions/{id}");
    let edit = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        let edit = app.patch(&path, &ana.auth, json!({ "title": "Again" }));
        futures::join!(edit, release).0
    };
    let (deleted, edited) = futures::join!(app.delete(&delete, &boss.auth), edit);
    deleted.assert_status(StatusCode::NO_CONTENT);
    edited.assert_ok();
    let after = (
        "Again".into(),
        Some("limited".into()),
        Some(vec!["admin".into()]),
    );
    assert_eq!(placed(&pool, &id).await, after);
}

/// A category limited while something else changes many of its discussions,
/// which takes them in the order of their ids: it takes them in that order
/// too, those of its subcategories among them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn limiting_a_category_takes_its_discussions_in_order(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let boss = owner(&app).await;
    let top = category(&app, &boss, "top", json!({})).await;
    let under = category(&app, &boss, "under", json!({ "parent_id": top })).await;
    let mut ids = Vec::new();
    for place in [&under, &top] {
        let mut plan = simple("Plan");
        plan["category_id"] = json!(place);
        ids.push(start(&app, &ana, plan).await);
    }
    let rows: Vec<i64> = ids.iter().map(|id| id.parse().unwrap()).collect();

    let mut gate = pool.begin().await.unwrap();
    una_content::hold_all(&mut gate, &rows[..1]).await.unwrap();
    let other = async {
        let mut tx = pool.begin().await.unwrap();
        let held = una_content::hold_all(&mut tx, &rows).await;
        tx.commit().await.unwrap();
        held
    };
    let path = format!("/api/v1/admin/discussions/categories/{top}");
    let limit = json!({ "slug": "top", "name": "top", "visible_to": ["admin"] });
    let limited = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(app.put(&path, &boss.auth, limit), release).0
    };
    let (other, limited) = futures::join!(other, limited);
    limited.assert_ok();
    other.unwrap();
    for id in &ids {
        assert_eq!(placed(&pool, id).await.2, Some(vec!["admin".into()]));
    }
}

/// A discussion taken out of its category while that is being limited is in
/// none after both, and limited to nobody.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_discussion_leaving_a_category_is_not_limited_with_it(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let boss = owner(&app).await;
    let old = category(&app, &boss, "old", json!({})).await;
    let mut plan = simple("Plan");
    plan["category_id"] = json!(old);
    let id = start(&app, &ana, plan).await;

    // The edit has the discussion's shared row and waits for its own.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM discussions WHERE id = $1 FOR UPDATE")
        .bind(id.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    let discussion = format!("/api/v1/discussions/{id}");
    let path = format!("/api/v1/admin/discussions/categories/{old}");
    let limit = json!({ "slug": "old", "name": "old", "visible_to": ["admin"] });
    let limited = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(app.put(&path, &boss.auth, limit), release).0
    };
    let leave = app.patch(&discussion, &ana.auth, json!({ "category_id": null }));
    let (left, limited) = futures::join!(leave, limited);
    left.assert_ok();
    limited.assert_ok();
    assert_eq!(placed(&pool, &id).await, ("Plan".into(), None, None));
}

/// Whoever may change the categories sees every one, also those limited to
/// roles they don't have, which the list members read leaves out: otherwise
/// a category could be limited out of its own editor's reach.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn those_who_manage_categories_see_every_one(pool: PgPool) {
    const PATH: &str = "/api/v1/admin/discussions/categories";
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let boss = owner(&app).await;
    category(&app, &boss, "open", json!({ "position": 1 })).await;
    let lounge = json!({ "position": 2, "visible_to": ["premium"], "icon": "coffee" });
    category(&app, &boss, "lounge", lounge).await;
    category(
        &app,
        &boss,
        "closed",
        json!({ "position": 3, "visible_to": [] }),
    )
    .await;
    assert_eq!(counts(&app, &boss.auth).await, ["open 0"]);

    assert_eq!(
        app.get(PATH, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.get(PATH, &ana.auth).await.code(),
        Some("permission_denied")
    );
    let listed = app.get(PATH, &boss.auth).await;
    let slugs: Vec<_> = listed
        .assert_ok()
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["slug"].as_str().unwrap(), c["visible_to"].clone()))
        .collect();
    assert_eq!(
        slugs,
        [
            ("open", Value::Null),
            ("lounge", json!(["premium"])),
            ("closed", json!([])),
        ]
    );
}
