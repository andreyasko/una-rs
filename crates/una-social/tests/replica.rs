//! Polls answer their writes with what they wrote while the replica
//! `database.read_url` names is behind the primary.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_testkit::{Member, Replica, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Replica) {
    TestApp::with_replica(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
        ],
        |_| {},
    )
    .await
}

async fn item(app: &TestApp, author: &Member) -> Id {
    let id = app.state().new_id().unwrap();
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    let new = NewContent {
        kind: "note",
        author_id: author.profile_id,
        anonymous: false,
        context_id: None,
        audience: Audience::Public,
        state: ContentState::Published,
        moderation: Moderation::Approved,
        publish_at: None,
        comments_enabled: true,
    };
    una_content::insert(&mut conn, id, &new).await.unwrap();
    id
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_poll_is_answered_with_itself_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let note = item(&app, &ana).await;
    app.sync().await;
    let poll = json!({ "question": "Tea or coffee?", "options": ["Tea", "Coffee"] });

    replica.hold().await;
    let created = app
        .post(&format!("/api/v1/content/{note}/poll"), &ana.auth, poll)
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["question"], "Tea or coffee?");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_vote_answers_with_the_poll_counted_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let note = item(&app, &ana).await;
    app.sync().await;
    let created = app
        .post(
            &format!("/api/v1/content/{note}/poll"),
            &ana.auth,
            json!({ "question": "Tea or coffee?", "options": ["Tea", "Coffee"] }),
        )
        .await;
    let uri = format!("/api/v1/polls/{}", created.body["id"].as_str().unwrap());
    let tea = created.body["options"][0]["id"].clone();

    replica.hold().await;
    let voted = app
        .put(
            &format!("{uri}/vote"),
            &bob.auth,
            json!({ "option_id": tea }),
        )
        .await;
    assert_eq!(voted.status, StatusCode::OK, "{}", voted.body);
    assert_eq!(voted.body["options"][0]["votes"], 1);
    assert_eq!(voted.body["viewer"]["voted"], tea);
    let read = app.get(&uri, &bob.auth).await;
    assert_eq!(read.body["viewer"]["voted"], json!(null));
}
