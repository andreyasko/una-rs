//! A discussion's writes answer with what they wrote while the replica
//! `database.read_url` names is behind the primary.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Replica, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Replica) {
    TestApp::with_replica(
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
        |_| {},
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_discussion_is_answered_with_its_poll_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;

    replica.hold().await;
    let created = app
        .post(
            "/api/v1/discussions",
            &ana.auth,
            json!({
                "title": "Tea or coffee?",
                "body_html": "<p>Vote</p>",
                "poll": { "question": "Which?", "options": ["Tea", "Coffee"] },
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["title"], "Tea or coffee?");
    assert_eq!(created.body["viewer"]["subscribed"], true);
    assert_eq!(created.body["poll"]["question"], "Which?");
}

/// A discussion's own rows and the viewer's place in it were read from the
/// primary before answers were (`view::rows`, the read positions), so
/// these held without it; they stay so.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn changes_answer_with_what_they_changed_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;

    let created = app
        .post(
            "/api/v1/discussions",
            &ana.auth,
            json!({ "title": "How?", "body_html": "<p>Asking</p>", "resolvable": true }),
        )
        .await;
    let id = created.body["id"].as_str().unwrap().to_owned();
    let uri = format!("/api/v1/discussions/{id}");
    let reply = app
        .post(
            &format!("/api/v1/content/{id}/comments"),
            &bob.auth,
            json!({ "body": "Like this" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let answer = reply.body["id"].as_str().unwrap().to_owned();
    app.kernel.run_pending().await.unwrap();

    replica.hold().await;
    let edited = app
        .patch(&uri, &ana.auth, json!({ "title": "How, exactly?" }))
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(edited.body["title"], "How, exactly?");
    let read = app.put(&format!("{uri}/read"), &ana.auth, json!({})).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert_eq!(read.body["unread_replies"], 0);
    let resolved = app
        .post(
            &format!("{uri}/resolution"),
            &ana.auth,
            json!({ "answer_id": answer }),
        )
        .await;
    assert_eq!(resolved.status, StatusCode::OK, "{}", resolved.body);
    assert_eq!(resolved.body["resolved"], true);
    assert_eq!(resolved.body["answer_id"], answer.as_str());
    let pinned = app.post(&format!("{uri}/pin"), &mod_.auth, json!({})).await;
    assert_eq!(pinned.status, StatusCode::OK, "{}", pinned.body);
    assert_eq!(pinned.body["pinned"], true);
    let locked = app
        .post(&format!("{uri}/lock"), &mod_.auth, json!({}))
        .await;
    assert_eq!(locked.status, StatusCode::OK, "{}", locked.body);
    assert_eq!(locked.body["locked"], true);

    replica.catch_up().await;
    replica.hold().await;
    let unlocked = app.delete(&format!("{uri}/lock"), &mod_.auth).await;
    assert_eq!(unlocked.body["locked"], false);
    let unpinned = app.delete(&format!("{uri}/pin"), &mod_.auth).await;
    assert_eq!(unpinned.body["pinned"], false);
    let unresolved = app.delete(&format!("{uri}/resolution"), &ana.auth).await;
    assert_eq!(unresolved.status, StatusCode::OK, "{}", unresolved.body);
    assert_eq!(unresolved.body["resolved"], false);
}
