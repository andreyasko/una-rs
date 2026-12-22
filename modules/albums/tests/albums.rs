#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp};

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

fn mp4() -> Vec<u8> {
    let mut bytes = vec![0, 0, 0, 0x18];
    bytes.extend_from_slice(b"ftypisom\0\0\x02\0isomiso2");
    bytes.extend_from_slice(&[0; 64]);
    bytes
}

async fn upload(app: &TestApp, who: &Member, name: &str, bytes: &[u8]) -> String {
    let reply = app.upload(&who.auth, name, bytes).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

fn field(page: &Value, key: &str) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p[key].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn albums_hold_photos_and_videos_in_order(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let one = upload(&app, &ana, "one.jpg", &jpeg()).await;
    let two = upload(&app, &ana, "two.mp4", &mp4()).await;

    let guest = app
        .post("/api/v1/albums", &Auth::None, json!({ "title": "Trip" }))
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    let created = app
        .post(
            "/api/v1/albums",
            &ana.auth,
            json!({ "title": "Trip", "text_html": "<p>Where we went</p>", "media_ids": [one, two] }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let album = created.body["id"].as_str().unwrap().to_owned();
    assert_eq!(
        created.body["stats"]["items"], 1,
        "the video is still processing"
    );
    app.kernel.run_pending().await.unwrap();

    let items = app
        .get(&format!("/api/v1/albums/{album}/items"), &bob.auth)
        .await
        .body;
    assert_eq!(field(&items, "title"), ["one", "two"]);
    assert_eq!(field(&items, "kind"), ["photo", "video"]);
    assert_eq!(items["items"][0]["album_id"].as_str(), Some(album.as_str()));
    let shown = app
        .get(&format!("/api/v1/albums/{album}"), &bob.auth)
        .await
        .body;
    assert_eq!(shown["stats"]["items"], 2);
    assert_eq!(shown["preview"].as_array().unwrap().len(), 2);
    assert_eq!(shown["viewer"]["can_edit"], false);

    // Album media are listed in the album only, and only the album is posted.
    assert!(field(&app.get("/api/v1/photos", &Auth::None).await.body, "title").is_empty());
    assert!(field(&app.get("/api/v1/videos", &Auth::None).await.body, "title").is_empty());
    let timeline = app
        .get(
            &format!("/api/v1/profiles/{}/timeline", ana.profile_id),
            &bob.auth,
        )
        .await
        .body;
    let objects: Vec<&str> = timeline["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["object"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(objects, ["album"]);
    assert_eq!(
        timeline["items"][0]["object"]["media"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "the album's card shows its media"
    );
    // Each photo has its own page, comments and reactions.
    let photo = items["items"][0]["id"].as_str().unwrap();
    let comment = app
        .post(
            &format!("/api/v1/content/{photo}/comments"),
            &bob.auth,
            json!({ "body": "Nice" }),
        )
        .await;
    assert_eq!(comment.status, StatusCode::CREATED, "{}", comment.body);
    let audience = app
        .patch(
            &format!("/api/v1/photos/{photo}"),
            &ana.auth,
            json!({ "audience": "private" }),
        )
        .await;
    assert_eq!(audience.body["errors"][0]["code"], "follows_album");

    // Only the author adds, at the end.
    let three = upload(&app, &ana, "three.jpg", &jpeg()).await;
    let bobs = upload(&app, &bob, "bob.jpg", &jpeg()).await;
    let refused = app
        .post(
            &format!("/api/v1/albums/{album}/items"),
            &bob.auth,
            json!({ "media_ids": [bobs] }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let added = app
        .post(
            &format!("/api/v1/albums/{album}/items"),
            &ana.auth,
            json!({ "media_ids": [three] }),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
    let items = app
        .get(
            &format!("/api/v1/albums/{album}/items?limit=2"),
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(field(&items, "title"), ["one", "two"]);
    let cursor = items["next_cursor"].as_str().unwrap();
    let rest = app
        .get(
            &format!("/api/v1/albums/{album}/items?limit=2&cursor={cursor}"),
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(field(&rest, "title"), ["three"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_albums_audience_and_deletion_reach_its_media(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let one = upload(&app, &ana, "one.jpg", &jpeg()).await;
    let created = app
        .post(
            "/api/v1/albums",
            &ana.auth,
            json!({ "title": "Family", "media_ids": [one] }),
        )
        .await;
    let album = created.body["id"].as_str().unwrap().to_owned();
    let items = app
        .get(&format!("/api/v1/albums/{album}/items"), &ana.auth)
        .await
        .body;
    let photo = items["items"][0]["id"].as_str().unwrap().to_owned();

    let edit = app
        .patch(
            &format!("/api/v1/albums/{album}"),
            &bob.auth,
            json!({ "title": "Mine" }),
        )
        .await;
    assert_eq!(edit.status, StatusCode::FORBIDDEN);
    let delete = app
        .delete(&format!("/api/v1/albums/{album}"), &bob.auth)
        .await;
    assert_eq!(delete.status, StatusCode::FORBIDDEN);

    let private = app
        .patch(
            &format!("/api/v1/albums/{album}"),
            &ana.auth,
            json!({ "audience": "private" }),
        )
        .await;
    assert_eq!(private.status, StatusCode::OK, "{}", private.body);
    for path in [
        format!("/api/v1/albums/{album}"),
        format!("/api/v1/photos/{photo}"),
    ] {
        assert_eq!(
            app.get(&path, &bob.auth).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
        assert_eq!(
            app.get(&path, &ana.auth).await.status,
            StatusCode::OK,
            "{path}"
        );
    }
    assert_eq!(
        app.get(&format!("/api/v1/albums/{album}/items"), &bob.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert!(field(&app.get("/api/v1/albums", &bob.auth).await.body, "title").is_empty());
    // Nor is it found by its words, but by who may see it.
    for (who, words, found) in [(&bob, "fam", 0), (&ana, "fam", 1), (&ana, "work", 0)] {
        let page = app
            .get(&format!("/api/v1/albums?q={words}"), &who.auth)
            .await;
        assert_eq!(field(&page.body, "title").len(), found, "{}", page.body);
    }

    let deleted = app
        .delete(&format!("/api/v1/albums/{album}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get(&format!("/api/v1/photos/{photo}"), &ana.auth)
            .await
            .status,
        StatusCode::NOT_FOUND,
        "its media go with it"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn albums_refuse_other_kinds_and_bad_titles(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let pdf = upload(
        &app,
        &ana,
        "notes.pdf",
        b"%PDF-1.4\n1 0 obj << >> endobj\ntrailer << >>\n%%EOF\n",
    )
    .await;
    let reply = app
        .post(
            "/api/v1/albums",
            &ana.auth,
            json!({ "title": "Docs", "media_ids": [pdf] }),
        )
        .await;
    assert_eq!(reply.body["errors"][0]["code"], "wrong_kind");
    let untitled = app
        .post("/api/v1/albums", &ana.auth, json!({ "title": "  " }))
        .await;
    assert_eq!(untitled.body["errors"][0]["code"], "invalid_length");
    // Nothing was written by the refused requests.
    assert!(field(&app.get("/api/v1/albums", &ana.auth).await.body, "title").is_empty());
}

/// The album in the public feed, as a guest sees it: title and how many
/// photos its card shows.
async fn in_feed(app: &TestApp, album: &str) -> Option<(String, usize)> {
    let page = app.get("/api/v1/feeds/public", &Auth::None).await.body;
    page["items"].as_array().unwrap().iter().find_map(|a| {
        let item = &a["object"];
        (item["id"].as_str() == Some(album)).then(|| {
            (
                item["card"]["title"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                item["media"].as_array().map_or(0, Vec::len),
            )
        })
    })
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn album_cards_in_feeds_follow_their_photos(pool: PgPool) {
    // Album cards are kept in memory and in prebuilt documents; every
    // change below must reach the feed at once.
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let first = upload(&app, &ana, "one.jpg", &jpeg()).await;
    let created = app
        .post(
            "/api/v1/albums",
            &ana.auth,
            json!({ "title": "Trip", "media_ids": [first] }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let album = created.body["id"].as_str().unwrap().to_owned();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(in_feed(&app, &album).await, Some(("Trip".into(), 1)));
    let kept: (i64, Option<i64>) =
        sqlx::query_as("SELECT version, built FROM content_docs WHERE content_id = $1")
            .bind(album.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(kept.1, Some(kept.0), "the album's document is kept");

    let more = [
        upload(&app, &ana, "two.jpg", &jpeg()).await,
        upload(&app, &ana, "three.jpg", &jpeg()).await,
    ];
    let added = app
        .post(
            &format!("/api/v1/albums/{album}/items"),
            &ana.auth,
            json!({ "media_ids": more }),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
    assert_eq!(in_feed(&app, &album).await, Some(("Trip".into(), 3)));

    let renamed = app
        .patch(
            &format!("/api/v1/albums/{album}"),
            &ana.auth,
            json!({ "title": "Trip to the sea" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert_eq!(
        in_feed(&app, &album).await,
        Some(("Trip to the sea".into(), 3))
    );

    let photo = added.body[0]["id"].as_str().unwrap().to_owned();
    let deleted = app
        .delete(&format!("/api/v1/photos/{photo}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert_eq!(
        in_feed(&app, &album).await,
        Some(("Trip to the sea".into(), 2))
    );

    // A photo whose audience no longer matches the album's isn't lent.
    let kept_photo = added.body[1]["id"]
        .as_str()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    sqlx::query("UPDATE content SET audience = 'private' WHERE id = $1")
        .bind(kept_photo)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        in_feed(&app, &album).await,
        Some(("Trip to the sea".into(), 1))
    );
}
