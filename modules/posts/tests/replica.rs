//! A post's writes answer with what they wrote while the replica
//! `database.read_url` names is behind the primary, and check and build on
//! what the primary has, not what the replica still shows.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Member, Replica, TestApp};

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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_edits_while_the_replica_is_behind_keep_both(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let created = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "A post", "body_html": "<p>long</p>" }),
        )
        .await;
    let uri = format!("/api/v1/posts/{}", created.body["id"].as_str().unwrap());

    replica.hold().await;
    let first = app
        .patch(&uri, &ana.auth, json!({ "title": "A better post" }))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    // The fields this edit leaves out are the post as the first edit left
    // it, not as the replica still has it.
    let second = app
        .patch(&uri, &ana.auth, json!({ "body_html": "<p>longer</p>" }))
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(second.body["title"], "A better post");
    assert_eq!(second.body["revision"], 3);

    replica.catch_up().await;
    let opened = app.get(&uri, &ana.auth).await;
    assert_eq!(opened.body["title"], "A better post");
    assert!(
        opened.body["body_html"]
            .as_str()
            .unwrap()
            .contains("longer"),
        "{}",
        opened.body
    );
}

async fn befriend(app: &TestApp, one: &Member, other: &Member) {
    for (from, to) in [(one, other), (other, one)] {
        let asked = app
            .post(
                &format!("/api/v1/profiles/{}/friend", to.profile_id),
                &from.auth,
                json!({}),
            )
            .await;
        assert!(asked.status.is_success(), "{}", asked.body);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_friendship_ended_on_the_primary_stops_comments_while_the_replica_is_behind(
    pool: PgPool,
) {
    let (app, replica) = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    befriend(&app, &ana, &bob).await;
    let created = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "For friends", "body_html": "<p>long</p>", "audience": "friends" }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let comments = format!(
        "/api/v1/content/{}/comments",
        created.body["id"].as_str().unwrap()
    );
    let comment = || app.post(&comments, &bob.auth, json!({ "body": "Nice" }));
    assert_eq!(comment().await.status, StatusCode::CREATED);

    replica.hold().await;
    let ended = app
        .delete(
            &format!("/api/v1/profiles/{}/friend", bob.profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(ended.status, StatusCode::NO_CONTENT, "{}", ended.body);
    // The replica still has them as friends; the primary, which the write
    // checks, doesn't.
    let refused = comment().await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.body);
}
