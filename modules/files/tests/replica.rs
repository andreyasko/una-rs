//! Photos, videos and files answer their writes with what they wrote while
//! the replica `database.read_url` names is behind the primary.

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
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_timeline::TimelineModule),
            Arc::new(una_files::PhotosModule),
            Arc::new(una_files::VideosModule),
            Arc::new(una_files::FilesModule),
        ],
        // Videos are served as uploaded, so tests don't need ffmpeg.
        |config| {
            let media = config.sections.get_mut("media").unwrap();
            media["transcode_videos"] = json!(false);
        },
    )
    .await
}

fn jpeg() -> Vec<u8> {
    let image = image::RgbImage::from_pixel(64, 48, image::Rgb([200, 100, 50]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

/// Enough of an MP4 for the type sniffer.
fn mp4() -> Vec<u8> {
    let mut bytes = vec![0, 0, 0, 0x18];
    bytes.extend_from_slice(b"ftypisom\0\0\x02\0isomiso2");
    bytes.extend_from_slice(&[0; 64]);
    bytes
}

fn pdf() -> Vec<u8> {
    b"%PDF-1.4\n1 0 obj << /Type /Catalog >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n".to_vec()
}

async fn upload(app: &TestApp, who: &Member, name: &str, bytes: &[u8]) -> String {
    let reply = app.upload(&who.auth, name, bytes).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn new_items_are_answered_with_themselves_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let photo = upload(&app, &ana, "beach.jpg", &jpeg()).await;
    let clip = upload(&app, &ana, "clip.mp4", &mp4()).await;
    let document = upload(&app, &ana, "notes.pdf", &pdf()).await;

    replica.hold().await;
    let photos = app
        .post("/api/v1/photos", &ana.auth, json!({ "media_ids": [photo] }))
        .await;
    assert_eq!(photos.status, StatusCode::CREATED, "{}", photos.body);
    assert_eq!(photos.body.as_array().unwrap().len(), 1);
    assert_eq!(photos.body[0]["media"]["id"], photo.as_str());
    let video = app
        .post("/api/v1/videos", &ana.auth, json!({ "media_id": clip }))
        .await;
    assert_eq!(video.status, StatusCode::CREATED, "{}", video.body);
    assert_eq!(video.body["media"]["id"], clip.as_str());
    let files = app
        .post(
            "/api/v1/files",
            &ana.auth,
            json!({ "media_ids": [document] }),
        )
        .await;
    assert_eq!(files.status, StatusCode::CREATED, "{}", files.body);
    assert_eq!(files.body.as_array().unwrap().len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn edits_answer_with_the_items_as_edited_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let photo = upload(&app, &ana, "beach.jpg", &jpeg()).await;
    let clip = upload(&app, &ana, "clip.mp4", &mp4()).await;
    let document = upload(&app, &ana, "notes.pdf", &pdf()).await;
    let photos = app
        .post("/api/v1/photos", &ana.auth, json!({ "media_ids": [photo] }))
        .await;
    let video = app
        .post("/api/v1/videos", &ana.auth, json!({ "media_id": clip }))
        .await;
    let files = app
        .post(
            "/api/v1/files",
            &ana.auth,
            json!({ "media_ids": [document] }),
        )
        .await;
    let items = [
        ("photos", photos.body[0]["id"].as_str().unwrap().to_owned()),
        ("videos", video.body["id"].as_str().unwrap().to_owned()),
        ("files", files.body[0]["id"].as_str().unwrap().to_owned()),
    ];

    replica.hold().await;
    for (path, id) in &items {
        let uri = format!("/api/v1/{path}/{id}");
        let edited = app
            .patch(&uri, &ana.auth, json!({ "title": "Renamed" }))
            .await;
        assert_eq!(edited.status, StatusCode::OK, "{path}: {}", edited.body);
        assert_eq!(edited.body["title"], "Renamed", "{path}");
        assert_ne!(app.get(&uri, &ana.auth).await.body["title"], "Renamed");
    }
}
