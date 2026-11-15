//! A post's writes answer with what they wrote while the replica
//! `database.read_url` names is behind the primary.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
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
            Arc::new(una_posts::PostsModule),
        ],
        |_| {},
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_post_is_answered_with_itself_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let write = || async {
        app.call_with(
            Method::POST,
            "/api/v1/posts",
            &ana.auth,
            Some(json!({ "title": "A post", "body_html": "<p>long</p>" })),
            &[("idempotency-key", "first-post")],
        )
        .await
    };

    replica.hold().await;
    let (created, _) = write().await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["title"], "A post");
    assert_eq!(created.body["author"]["id"], ana.profile_id.to_string());
    assert_eq!(created.body["viewer"]["can_edit"], true);
    let id = created.body["id"].as_str().unwrap().to_owned();
    // A retry is answered with the post too, and writes no second one.
    let (again, headers) = write().await;
    assert_eq!(headers["idempotent-replayed"], "true");
    assert_eq!(again.status, StatusCode::CREATED);
    assert_eq!(again.body["id"], id.as_str());
    // Reading it is another matter: that goes to the replica.
    let opened = app.get(&format!("/api/v1/posts/{id}"), &ana.auth).await;
    assert_eq!(opened.status, StatusCode::NOT_FOUND, "{}", opened.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_answers_with_the_post_as_edited_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let created = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "A post", "body_html": "<p>long</p>" }),
        )
        .await;
    let id = created.body["id"].as_str().unwrap().to_owned();

    replica.hold().await;
    let edited = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "title": "A better post" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(edited.body["title"], "A better post");
    assert_eq!(edited.body["revision"], 2);
    let opened = app.get(&format!("/api/v1/posts/{id}"), &ana.auth).await;
    assert_eq!(opened.body["title"], "A post");

    replica.catch_up().await;
    let opened = app.get(&format!("/api/v1/posts/{id}"), &ana.auth).await;
    assert_eq!(opened.body["title"], "A better post");
}
