//! Feed cards and authors answered from memory, and forgotten on every
//! server as soon as their rows change.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::with_config(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_discussions::DiscussionsModule),
            Arc::new(una_timeline::TimelineModule),
        ],
        |config| config.cache.items_seconds = 60,
    )
    .await
}

/// The first public item's text and author name.
async fn first(app: &TestApp) -> (String, String) {
    let page = app.get("/api/v1/feeds/public", &Auth::None).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let item: &Value = &page.body["items"][0]["object"];
    (
        item["card"]["text"].as_str().unwrap_or_default().to_owned(),
        item["author"]["display_name"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    )
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn cards_and_authors_come_from_memory_until_they_change(pool: PgPool) {
    let app = app(&pool).await;
    let live = app.listen().await;
    let ana = app.member("ana").await;
    let said = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Hello</p>" }),
        )
        .await;
    assert_eq!(said.status, StatusCode::CREATED, "{}", said.body);
    let post = said.body["object"]["id"].as_str().unwrap().to_owned();
    app.kernel.run_pending().await.unwrap();
    live.settle().await;
    assert_eq!(first(&app).await, ("Hello".into(), "ana".into()));

    // A change that neither announces itself nor bumps the item's version
    // isn't seen: the document is in memory.
    for statement in [
        "ALTER TABLE feed_posts DISABLE TRIGGER feed_posts_card_updated",
        "ALTER TABLE feed_posts DISABLE TRIGGER feed_posts_doc_updated",
        "UPDATE feed_posts SET body_text = 'Unannounced'",
        "ALTER TABLE feed_posts ENABLE TRIGGER feed_posts_card_updated",
        "ALTER TABLE feed_posts ENABLE TRIGGER feed_posts_doc_updated",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    assert_eq!(first(&app).await.0, "Hello");

    // Edits, renames and new media reach the feed without waiting.
    let edited = app
        .patch(
            &format!("/api/v1/feed-posts/{post}"),
            &ana.auth,
            json!({ "body_html": "<p>Hello again</p>" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert!(
        live.until(|| async { first(&app).await.0 == "Hello again" })
            .await
    );

    let renamed = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "display_name": "Ana Lima" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert!(
        live.until(|| async { first(&app).await.1 == "Ana Lima" })
            .await
    );

    // The item had no media, which was kept too; attaching one is seen.
    let media_count = || async {
        let page = app.get("/api/v1/feeds/public", &Auth::None).await;
        page.body["items"][0]["object"]["media"]
            .as_array()
            .map_or(0, Vec::len)
    };
    assert_eq!(media_count().await, 0);
    let mut png = Vec::new();
    image::RgbImage::from_pixel(8, 8, image::Rgb([10, 100, 200]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let upload = app.upload(&ana.auth, "dot.png", &png).await;
    assert_eq!(upload.status, StatusCode::CREATED, "{}", upload.body);
    sqlx::query(
        "UPDATE media SET content_id = $1, expires_at = NULL, state = 'ready' WHERE id = $2",
    )
    .bind(post.parse::<i64>().unwrap())
    .bind(upload.body["id"].as_str().unwrap().parse::<i64>().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    assert!(live.until(|| async { media_count().await == 1 }).await);
}
