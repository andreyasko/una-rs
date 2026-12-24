//! How uploads go: with their stored files, never before them, and never
//! out from under an item one was attached to as it expired. And what an
//! upload does while the storage behind it is away.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::json;
use sqlx::PgPool;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_testkit::{Member, TestApp};

/// An app whose files are in a directory the test can reach.
async fn app(pool: &PgPool) -> (TestApp, tempfile::TempDir) {
    let files = tempfile::tempdir().unwrap();
    let path = files.path().to_string_lossy().into_owned();
    let app = TestApp::with_config(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_media::MediaModule),
        ],
        |config| {
            config
                .sections
                .insert("media".into(), json!({ "local_path": path }));
        },
    )
    .await;
    (app, files)
}

async fn upload(app: &TestApp, who: &Member) -> Id {
    let image = RgbImage::from_pixel(50, 50, Rgb([30, 60, 90]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
        .unwrap();
    let reply = app.upload(&who.auth, "a.jpg", &bytes).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    serde_json::from_value(reply.body["id"].clone()).unwrap()
}

/// Where the original of `media` is stored.
fn original(files: &tempfile::TempDir, media: Id) -> PathBuf {
    files.path().join(format!("m/{media}/original"))
}

/// An original storage can't delete until [`Stuck::free`]: a directory
/// stands where its file was, which fails for every user, root included.
struct Stuck {
    path: PathBuf,
    aside: PathBuf,
}

impl Stuck {
    fn new(path: PathBuf) -> Self {
        let aside = path.with_extension("aside");
        std::fs::rename(&path, &aside).unwrap();
        std::fs::create_dir(&path).unwrap();
        Self { path, aside }
    }

    fn free(self) {
        std::fs::remove_dir(&self.path).unwrap();
        std::fs::rename(&self.aside, &self.path).unwrap();
    }
}

async fn expire(pool: &PgPool, media: Id) {
    sqlx::query("UPDATE media SET expires_at = now() - interval '1 minute' WHERE id = $1")
        .bind(media.get())
        .execute(pool)
        .await
        .unwrap();
}

/// Queues the cleanup and runs it, twice as every job is in tests.
async fn prune(app: &TestApp) {
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES ($1, 'media.prune_uploads', 'null')")
        .bind(app.state().new_id().unwrap().get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
}

async fn rows(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM media")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// An item of `author`'s to attach to.
async fn note(app: &TestApp, author: &Member) -> Id {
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

async fn attached_to(pool: &PgPool, media: Id) -> Option<i64> {
    sqlx::query_scalar::<_, Option<i64>>("SELECT content_id FROM media WHERE id = $1")
        .bind(media.get())
        .fetch_optional(pool)
        .await
        .unwrap()
        .flatten()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_expired_upload_goes_only_with_its_files(pool: PgPool) {
    let (app, files) = app(&pool).await;
    let ana = app.member("ana").await;
    let (kept, other) = (upload(&app, &ana).await, upload(&app, &ana).await);
    app.kernel.run_pending().await.unwrap();
    expire(&pool, kept).await;
    expire(&pool, other).await;

    let stuck = Stuck::new(original(&files, kept));
    prune(&app).await;
    assert_eq!(rows(&pool).await, 1, "the one whose file couldn't go stays");
    assert!(!original(&files, other).exists(), "the other's file went");

    // Part of its files may be gone, so nothing may use it any more.
    let avatar = app
        .put(
            &format!("/api/v1/profiles/{}/avatar", ana.profile_id),
            &ana.auth,
            json!({ "media_id": kept }),
        )
        .await;
    avatar.assert_status(StatusCode::UNPROCESSABLE_ENTITY);

    stuck.free();
    prune(&app).await;
    assert_eq!(rows(&pool).await, 0, "the next run finishes it");
    assert!(!original(&files, kept).exists());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_expired_upload_whose_file_is_missing_goes(pool: PgPool) {
    let (app, files) = app(&pool).await;
    let ana = app.member("ana").await;
    let media = upload(&app, &ana).await;
    app.kernel.run_pending().await.unwrap();
    std::fs::remove_file(original(&files, media)).unwrap();
    expire(&pool, media).await;
    prune(&app).await;
    assert_eq!(rows(&pool).await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_upload_attached_as_it_expires_keeps_its_file(pool: PgPool) {
    let (app, files) = app(&pool).await;
    let ana = app.member("ana").await;
    let media = upload(&app, &ana).await;
    app.kernel.run_pending().await.unwrap();
    let item = note(&app, &ana).await;

    // Attached a moment before it expires, committed a moment after.
    sqlx::query("UPDATE media SET expires_at = now() + interval '3 seconds' WHERE id = $1")
        .bind(media.get())
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    una_media::attach(&mut tx, ana.account_id, item, &[media])
        .await
        .unwrap();
    while sqlx::query_scalar("SELECT expires_at >= clock_timestamp() FROM media WHERE id = $1")
        .bind(media.get())
        .fetch_one(&pool)
        .await
        .unwrap()
    {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::join!(prune(&app), async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        tx.commit().await.unwrap();
    });

    assert_eq!(attached_to(&pool, media).await, Some(item.get()));
    assert!(original(&files, media).exists(), "its file is still there");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_expired_upload_cant_be_attached(pool: PgPool) {
    let (app, _files) = app(&pool).await;
    let ana = app.member("ana").await;
    let media = upload(&app, &ana).await;
    let item = note(&app, &ana).await;
    expire(&pool, media).await;
    let mut conn = pool.acquire().await.unwrap();
    let refused = una_media::attach(&mut conn, ana.account_id, item, &[media]).await;
    assert!(refused.is_err(), "it may be going already");
    assert_eq!(attached_to(&pool, media).await, None);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_upload_goes_only_with_its_file(pool: PgPool) {
    let (app, files) = app(&pool).await;
    let ana = app.member("ana").await;
    let media = upload(&app, &ana).await;
    app.kernel.run_pending().await.unwrap();
    let uri = format!("/api/v1/media/{media}");

    let stuck = Stuck::new(original(&files, media));
    let failed = app.delete(&uri, &ana.auth).await;
    assert_eq!(rows(&pool).await, 1, "its file is still stored");
    failed.assert_status(StatusCode::INTERNAL_SERVER_ERROR);

    // Asked again, or left to the cleanup, it goes.
    stuck.free();
    prune(&app).await;
    assert_eq!(rows(&pool).await, 0);
    assert!(!original(&files, media).exists());
    app.delete(&uri, &ana.auth)
        .await
        .assert_status(StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_upload_attached_as_it_is_deleted_keeps_its_file(pool: PgPool) {
    let (app, files) = app(&pool).await;
    let ana = app.member("ana").await;
    let media = upload(&app, &ana).await;
    app.kernel.run_pending().await.unwrap();
    let item = note(&app, &ana).await;

    let mut tx = pool.begin().await.unwrap();
    una_media::attach(&mut tx, ana.account_id, item, &[media])
        .await
        .unwrap();
    let uri = format!("/api/v1/media/{media}");
    let (deleted, ()) = tokio::join!(app.delete(&uri, &ana.auth), async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        tx.commit().await.unwrap();
    });

    assert_eq!(attached_to(&pool, media).await, Some(item.get()));
    assert!(original(&files, media).exists(), "its file is still there");
    deleted.assert_status(StatusCode::NOT_FOUND);
}

/// A picture in use is attached to no content, and still isn't deleted
/// from under the profile that shows it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_upload_in_use_as_a_picture_isnt_deleted(pool: PgPool) {
    let (app, files) = app(&pool).await;
    let ana = app.member("ana").await;
    let media = upload(&app, &ana).await;
    app.kernel.run_pending().await.unwrap();
    app.put(
        &format!("/api/v1/profiles/{}/avatar", ana.profile_id),
        &ana.auth,
        json!({ "media_id": media }),
    )
    .await
    .assert_ok();
    let deleted = app
        .delete(&format!("/api/v1/media/{media}"), &ana.auth)
        .await;
    assert!(original(&files, media).exists(), "the profile shows it");
    deleted.assert_status(StatusCode::NOT_FOUND);
}

/// Lets a failed job's next attempt run now instead of after its backoff.
async fn hurry(pool: &PgPool) {
    sqlx::query("UPDATE jobs SET run_at = now() WHERE status = 'queued'")
        .execute(pool)
        .await
        .unwrap();
}

/// Uploads `bytes`, takes the file away for five attempts at processing it
/// and brings it back; answers the state the upload ends in.
async fn processed_after_an_outage(pool: &PgPool, name: &str, bytes: &[u8]) -> String {
    let (app, files) = app(pool).await;
    let ana = app.member("ana").await;
    let reply = app.upload(&ana.auth, name, bytes).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let media: Id = serde_json::from_value(reply.body["id"].clone()).unwrap();
    let path = original(&files, media);
    let aside = path.with_extension("aside");
    std::fs::rename(&path, &aside).unwrap();
    for _ in 0..5 {
        app.kernel.run_pending().await.unwrap();
        hurry(pool).await;
    }
    std::fs::rename(&aside, &path).unwrap();
    app.kernel.run_pending().await.unwrap();
    app.get(&format!("/api/v1/media/{media}"), &ana.auth)
        .await
        .body["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_image_is_processed_after_a_storage_outage(pool: PgPool) {
    let image = RgbImage::from_pixel(50, 50, Rgb([30, 60, 90]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
        .unwrap();
    assert_eq!(
        processed_after_an_outage(&pool, "a.jpg", &bytes).await,
        "ready"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_video_is_processed_after_a_storage_outage(pool: PgPool) {
    // Only an MP4's first bytes: enough to be taken for one, and without
    // ffmpeg served as it is. With it, there is nothing to transcode.
    let mut bytes = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
    bytes.resize(4_096, 0);
    let state = processed_after_an_outage(&pool, "a.mp4", &bytes).await;
    assert!(["ready", "failed"].contains(&state.as_str()), "{state}");
}
