//! What deleting a profile or an account does to what it wrote and holds,
//! across the modules (docs/web-member-settings.md, gaps 10 and 12): a
//! profile that owns groups stays, and `delete_content` erases its items,
//! comments and messages in the background, every job run twice.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_testkit::{Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::with_modules(pool, modules::all(), |_| {}).await
}

async fn created(app: &TestApp, uri: &str, who: &Member, body: Value) -> Value {
    let reply = app.post(uri, &who.auth, body).await;
    assert!(reply.status.is_success(), "{uri}: {}", reply.body);
    reply.body
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

async fn organization(app: &TestApp, member: &Member) -> Id {
    let org = created(
        app,
        "/api/v1/profiles",
        member,
        json!({ "kind": "organization", "display_name": "Ana's Boats", "handle": "boats" }),
    )
    .await;
    serde_json::from_value(org["id"].clone()).unwrap()
}

async fn act_as(app: &TestApp, member: &Member, profile: Id) {
    let reply = app
        .put(
            "/api/v1/me/active-profile",
            &member.auth,
            json!({ "profile_id": profile }),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

async fn comment(app: &TestApp, who: &Member, item: &str, parent: Option<&str>) -> String {
    id(&created(
        app,
        &format!("/api/v1/content/{item}/comments"),
        who,
        json!({ "body": "A comment", "parent_id": parent }),
    )
    .await)
}

async fn comments_count(pool: &PgPool, item: &str) -> i32 {
    sqlx::query_scalar("SELECT comments FROM content_stats WHERE content_id = $1")
        .bind(item.parse::<i64>().unwrap())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// A profile that owns a group isn't deleted until the group has another
/// owner or is gone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_that_owns_groups_stays(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let group = id(&created(
        &app,
        "/api/v1/groups",
        &ana,
        json!({ "display_name": "Sailing" }),
    )
    .await);
    act_as(&app, &ana, ana.profile_id).await;
    app.confirm(&ana).await;

    let refused = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
    assert_eq!(refused.code(), Some("owns_groups"));
    assert!(
        refused.body["detail"].as_str().unwrap().contains('1'),
        "{}",
        refused.body
    );

    // Once the group is deleted, the profile may go.
    act_as(&app, &ana, org).await;
    let gone = app
        .delete(&format!("/api/v1/groups/{group}"), &ana.auth)
        .await;
    assert!(gone.status.is_success(), "{}", gone.body);
    let deleted = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
}

/// With `delete_content`, what the profile wrote goes: its post with the
/// comments on it, a comment of its with no replies, its message (a
/// deleted message in the conversation); a comment of its that was
/// answered stays as a placeholder with no words or author. Counters
/// follow. What another profile of the account wrote stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_a_profile_with_its_content_erases_what_it_wrote(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let kept = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Ana's", "body_html": "<p>Stays</p>" }),
    )
    .await);
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let post = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Boats", "body_html": "<p>For sale</p>" }),
    )
    .await);
    comment(&app, &bob, &post, None).await;
    let bobs = id(&created(
        &app,
        "/api/v1/posts",
        &bob,
        json!({ "title": "Bob's", "body_html": "<p>Ask me</p>" }),
    )
    .await);
    let answered = comment(&app, &ana, &bobs, None).await;
    let reply = comment(&app, &bob, &bobs, Some(&answered)).await;
    let lone = comment(&app, &ana, &bobs, None).await;
    // Its own reply under its own comment goes first, so that one goes too.
    let own_thread = comment(&app, &ana, &bobs, None).await;
    comment(&app, &ana, &bobs, Some(&own_thread)).await;
    assert_eq!(comments_count(&pool, &bobs).await, 5);
    let conversation = created(
        &app,
        "/api/v1/conversations",
        &ana,
        json!({ "member_ids": [bob.profile_id], "text": "Hi Bob" }),
    )
    .await;
    let conversation = id(&conversation);
    created(
        &app,
        &format!("/api/v1/conversations/{conversation}/messages"),
        &bob,
        json!({ "text": "Hi" }),
    )
    .await;
    act_as(&app, &ana, ana.profile_id).await;
    app.confirm(&ana).await;

    let deleted = app
        .delete(
            &format!("/api/v1/profiles/{org}?delete_content=true"),
            &ana.auth,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;

    assert_eq!(
        app.get(&format!("/api/v1/posts/{post}"), &bob.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE author_id = $1")
        .bind(org.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 1, "the placeholder alone");
    let thread = app
        .get(&format!("/api/v1/content/{bobs}/comments"), &bob.auth)
        .await;
    assert_eq!(thread.status, StatusCode::OK, "{}", thread.body);
    let items = thread.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{}", thread.body);
    assert_eq!(items[0]["id"], json!(answered));
    assert_eq!(items[0]["deleted"], json!(true));
    assert_eq!(items[0]["body"], "");
    assert!(items[0]["author"].is_null());
    let replies = app
        .get(&format!("/api/v1/comments/{answered}/replies"), &bob.auth)
        .await;
    assert_eq!(replies.body["items"][0]["id"], json!(reply));
    assert!(replies.body["items"][0].get("deleted").is_none());
    // Bob's reply and the placeholder above it.
    assert_eq!(comments_count(&pool, &bobs).await, 2);
    let lone_there: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM content WHERE id = $1)")
            .bind(lone.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!lone_there);

    let messages = app
        .get(
            &format!("/api/v1/conversations/{conversation}/messages"),
            &bob.auth,
        )
        .await;
    assert_eq!(messages.status, StatusCode::OK, "{}", messages.body);
    let by_deleted: Vec<&Value> = messages.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["deleted"] == json!(true))
        .collect();
    assert_eq!(by_deleted.len(), 1, "{}", messages.body);
    assert_eq!(by_deleted[0]["body_html"], "");
    assert_eq!(
        messages.body["items"].as_array().unwrap().len(),
        2,
        "bob's stays"
    );

    // The account's person keeps what it wrote.
    assert_eq!(
        app.get(&format!("/api/v1/posts/{kept}"), &bob.auth)
            .await
            .status,
        StatusCode::OK
    );
}

/// Without `delete_content`, what the profile wrote stays, under a
/// profile no one can open; deleting the account with it erases what its
/// profiles wrote.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn content_goes_only_when_asked(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let theirs = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Boats", "body_html": "<p>For sale</p>" }),
    )
    .await);
    act_as(&app, &ana, ana.profile_id).await;
    let mine = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Mine", "body_html": "<p>Hello</p>" }),
    )
    .await);
    app.confirm(&ana).await;
    let deleted = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    assert_eq!(
        app.get(&format!("/api/v1/posts/{theirs}"), &bob.auth)
            .await
            .status,
        StatusCode::OK
    );

    let gone = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "current_password": "a long passphrase", "delete_content": true }),
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    for post in [&theirs, &mine] {
        assert_eq!(
            app.get(&format!("/api/v1/posts/{post}"), &bob.auth)
                .await
                .status,
            StatusCode::NOT_FOUND
        );
    }
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE author_id = ANY($1)")
        .bind(vec![org.get(), ana.profile_id.get()])
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// An erased event with a talk waits for its talk, which goes a batch at
/// a time, then goes too; until then it is deleted for everyone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_erased_events_talk_goes_first(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let event = id(&created(
        &app,
        "/api/v1/events",
        &ana,
        json!({
            "title": "Regatta",
            "starts_at": "2099-01-01T18:00:00Z",
            "timezone": "Europe/Berlin",
            "location": "The bay",
        }),
    )
    .await);
    let talk = app
        .put(
            &format!("/api/v1/events/{event}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(talk.status.is_success(), "{}", talk.body);
    let talk = id(&talk.body);
    act_as(&app, &ana, ana.profile_id).await;
    app.confirm(&ana).await;
    let deleted = app
        .delete(
            &format!("/api/v1/profiles/{org}?delete_content=true"),
            &ana.auth,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;

    let event_id = event.parse::<i64>().unwrap();
    let state: Option<String> = sqlx::query_scalar("SELECT state::text FROM content WHERE id = $1")
        .bind(event_id)
        .fetch_optional(&pool)
        .await
        .unwrap();
    let talk_there: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM conversations WHERE id = $1)")
            .bind(talk.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    // The talk's deletion ran in the same round; the event waits for the
    // next look, a minute on, and is deleted for everyone meanwhile.
    assert!(!talk_there);
    assert_eq!(state.as_deref(), Some("deleted"));
    assert_eq!(
        app.get(&format!("/api/v1/events/{event}"), &ana.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'social.erase_profile'")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let left: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM content WHERE id = $1)")
        .bind(event_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!left);
}
