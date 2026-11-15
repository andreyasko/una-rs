//! An album's writes answer with what they wrote while the replica
//! `database.read_url` names is behind the primary, and check and build on
//! what the primary has, not what the replica still shows.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Member, Replica, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Replica) {
    TestApp::with_replica(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_timeline::TimelineModule),
            Arc::new(una_files::PhotosModule),
            Arc::new(una_files::VideosModule),
            Arc::new(una_albums::AlbumsModule),
        ],
        |config| {
            let media = config.sections.get_mut("media").unwrap();
            media["transcode_videos"] = json!(false);
        },
    )
    .await
}

fn jpeg() -> Vec<u8> {
    let image = image::RgbImage::from_pixel(32, 32, image::Rgb([10, 100, 200]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

async fn upload(app: &TestApp, who: &Member, name: &str) -> String {
    let reply = app.upload(&who.auth, name, &jpeg()).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// An album of one photo, written before the replica is held.
async fn album(app: &TestApp, who: &Member) -> String {
    let one = upload(app, who, "one.jpg").await;
    let created = app
        .post(
            "/api/v1/albums",
            &who.auth,
            json!({ "title": "Trip", "media_ids": [one] }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    created.body["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_album_is_answered_with_itself_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let one = upload(&app, &ana, "one.jpg").await;

    replica.hold().await;
    let created = app
        .post(
            "/api/v1/albums",
            &ana.auth,
            json!({ "title": "Trip", "media_ids": [one] }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["title"], "Trip");
    assert_eq!(created.body["stats"]["items"], 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_answers_with_the_album_as_edited_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let album = album(&app, &ana).await;

    replica.hold().await;
    let edited = app
        .patch(
            &format!("/api/v1/albums/{album}"),
            &ana.auth,
            json!({ "title": "Summer trip" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(edited.body["title"], "Summer trip");
    let opened = app.get(&format!("/api/v1/albums/{album}"), &ana.auth).await;
    assert_eq!(opened.body["title"], "Trip");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn added_items_are_answered_with_themselves_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let album = album(&app, &ana).await;
    let two = upload(&app, &ana, "two.jpg").await;

    replica.hold().await;
    let added = app
        .post(
            &format!("/api/v1/albums/{album}/items"),
            &ana.auth,
            json!({ "media_ids": [two] }),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
    assert_eq!(added.body.as_array().unwrap().len(), 1);
    assert_eq!(added.body[0]["media"]["id"], two.as_str());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_edits_while_the_replica_is_behind_keep_both(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let album = album(&app, &ana).await;
    let uri = format!("/api/v1/albums/{album}");

    replica.hold().await;
    let first = app
        .patch(&uri, &ana.auth, json!({ "title": "Summer trip" }))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    // The fields this edit leaves out are the album as the first edit left
    // it, not as the replica still has it.
    let second = app
        .patch(&uri, &ana.auth, json!({ "text_html": "<p>Sunny</p>" }))
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(second.body["title"], "Summer trip");

    replica.catch_up().await;
    let opened = app.get(&uri, &ana.auth).await;
    assert_eq!(opened.body["title"], "Summer trip");
    assert!(
        opened.body["text_html"]
            .as_str()
            .is_some_and(|t| t.contains("Sunny")),
        "{}",
        opened.body
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_friendship_ended_on_the_primary_stops_comments_while_the_replica_is_behind(
    pool: PgPool,
) {
    let (app, replica) = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for (from, to) in [(&ana, &bob), (&bob, &ana)] {
        let asked = app
            .post(
                &format!("/api/v1/profiles/{}/friend", to.profile_id),
                &from.auth,
                json!({}),
            )
            .await;
        assert!(asked.status.is_success(), "{}", asked.body);
    }
    let one = upload(&app, &ana, "one.jpg").await;
    let created = app
        .post(
            "/api/v1/albums",
            &ana.auth,
            json!({ "title": "For friends", "media_ids": [one], "audience": "friends" }),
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
