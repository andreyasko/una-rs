//! Imports a real UNA database when `UNA_IMPORT_SOURCE` names one, for
//! example the UNA docker stack's `mysql://una:una@localhost:3306/una`.
//! Without it these tests pass without doing anything.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use sqlx::PgPool;
use una_importer::{Options, Report};
use una_testkit::{Auth, TestApp};

fn source() -> Option<String> {
    std::env::var("UNA_IMPORT_SOURCE")
        .ok()
        .filter(|s| !s.is_empty())
}

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_search::SearchModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_discussions::DiscussionsModule),
            Arc::new(una_timeline::TimelineModule),
            Arc::new(una_files::PhotosModule),
            Arc::new(una_files::VideosModule),
            Arc::new(una_files::FilesModule),
            Arc::new(una_albums::AlbumsModule),
        ],
    )
    .await
}

async fn import(app: &TestApp, source: &str, full: bool) -> Report {
    let options = Options {
        source: source.to_owned(),
        full,
        files: std::env::var_os("UNA_IMPORT_FILES").map(Into::into),
    };
    una_importer::run(app.state(), &options).await.unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_row_is_imported_or_explained(pool: PgPool) {
    let Some(source) = source() else {
        eprintln!("UNA_IMPORT_SOURCE not set; skipping");
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &source, false).await;
    eprintln!("{report}");
    if std::env::var("UNA_IMPORT_FIXTURE").as_deref() == Ok("1") {
        // tests/fixture has rows for everything but these: it has no
        // invitations module.
        let mut empty = vec!["invite", "invite_request"];
        if std::env::var_os("UNA_IMPORT_FILES").is_none() {
            // Without storage/ the uploaded files, and so their items, are
            // skipped. The video is an embed and needs no file.
            empty.extend([
                "photo",
                "file",
                "album_media",
                "photo_activity",
                "file_activity",
                "photo_comment",
                "file_comment",
                "album_media_comment",
            ]);
        }
        for (name, counts) in &report.entities {
            if empty.contains(name) {
                assert_eq!(counts.imported, 0, "{name} should be empty: {counts:?}");
            } else {
                assert!(counts.imported > 0, "{name} imported nothing: {counts:?}");
            }
        }
        assert!(!report.skipped_events.is_empty(), "{report}");
    }
    for (name, counts) in &report.entities {
        if counts.source_total == 0 {
            continue;
        }
        let skipped: u64 = counts.skipped.values().sum();
        assert_eq!(
            counts.imported_total + skipped as i64,
            counts.source_total,
            "{name}: {counts:?}"
        );
    }
    // No notification or email goes out for imported content.
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notes, 0);
    assert!(app.emails().await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn running_again_changes_nothing(pool: PgPool) {
    let Some(source) = source() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let snapshot = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT (SELECT count(*) FROM accounts) || '/' || (SELECT count(*) FROM profiles) || '/' ||
                    (SELECT count(*) FROM content) || '/' || (SELECT count(*) FROM activities) || '/' ||
                    (SELECT count(*) FROM follows) || '/' || (SELECT count(*) FROM reactions) || '/' ||
                    (SELECT coalesce(sum(comments), 0) FROM content_stats)",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let first = snapshot().await;
    import(&app, &source, false).await;
    assert_eq!(snapshot().await, first);
    let full = import(&app, &source, true).await;
    assert_eq!(snapshot().await, first);
    assert!(full.entities.values().all(|c| c.removed == 0), "{full:?}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn guests_see_what_unas_guests_saw(pool: PgPool) {
    let Some(source) = source() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let mysql = sqlx::MySqlPool::connect(&source).await.unwrap();
    let public: Vec<String> = sqlx::query_scalar(
        "SELECT p.title FROM bx_posts_posts p JOIN sys_profiles a ON a.id = ABS(p.author)
         WHERE p.status = 'active' AND p.status_admin = 'active' AND p.allow_view_to = '3'
         ORDER BY p.title",
    )
    .fetch_all(&mysql)
    .await
    .unwrap();
    let reply = app.get("/api/v1/posts?limit=100", &Auth::None).await;
    assert_eq!(reply.status, StatusCode::OK);
    let mut seen: Vec<String> = reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["title"].as_str().unwrap().to_owned())
        .collect();
    seen.sort();
    assert_eq!(seen, public);
}

/// With `UNA_IMPORT_FILES` set too: every imported photo, video, file and
/// album media item serves its file, and album media are in their album.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn media_items_bring_their_files(pool: PgPool) {
    let (Some(source), Some(_)) = (source(), std::env::var_os("UNA_IMPORT_FILES")) else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &source, false).await;
    let rows: Vec<(i64, String, Option<i64>)> = sqlx::query_as(
        "SELECT f.id, c.kind, f.album_id FROM file_items f JOIN content c ON c.id = f.id
         WHERE f.media_id IS NOT NULL ORDER BY f.id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let imported: i64 = ["photo", "video", "file", "album_media"]
        .iter()
        .filter_map(|e| report.entities.get(e))
        .map(|c| c.imported as i64)
        .sum();
    assert!(imported > 0, "nothing imported: {report}");
    for (id, kind, album) in &rows {
        let item: (String,) = sqlx::query_as("SELECT storage_key FROM media WHERE content_id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(item.0, format!("m/{id}/original"));
        if album.is_some() {
            assert!(matches!(kind.as_str(), "photo" | "video"), "{kind}");
        }
    }
    // Processing the files makes their copies.
    app.kernel.run_pending().await.unwrap();
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM media m JOIN file_items f ON f.media_id = m.id WHERE m.kind = 'image' AND m.state <> 'ready'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending, 0);
}
