#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp, meanwhile};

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

fn titles(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["title"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn photos_one_per_upload_with_their_permissions(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let beach = upload(&app, &ana, "beach.jpg", &jpeg()).await;
    let hills = upload(&app, &ana, "hills at dawn.jpg", &jpeg()).await;

    let guest = app
        .post(
            "/api/v1/photos",
            &Auth::None,
            json!({ "media_ids": [beach] }),
        )
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    let stolen = app
        .post("/api/v1/photos", &bob.auth, json!({ "media_ids": [beach] }))
        .await;
    assert_eq!(
        (stolen.status, stolen.body["errors"][0]["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("unknown_media")),
        "someone else's upload"
    );
    let document = upload(&app, &ana, "notes.pdf", &pdf()).await;
    let wrong = app
        .post(
            "/api/v1/photos",
            &ana.auth,
            json!({ "media_ids": [document] }),
        )
        .await;
    assert_eq!(wrong.body["errors"][0]["code"], "wrong_kind");

    let created = app
        .post(
            "/api/v1/photos",
            &ana.auth,
            json!({ "media_ids": [beach, hills], "text_html": "<p>Summer <script>x</script>#holiday</p>" }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let items = created.body.as_array().unwrap();
    assert_eq!(items.len(), 2, "one photo per upload");
    assert_eq!(
        (items[0]["title"].as_str(), items[1]["title"].as_str()),
        (Some("beach"), Some("hills at dawn"))
    );
    assert_eq!(items[0]["kind"], "photo");
    assert_eq!(items[0]["state"], "published");
    assert!(!items[0]["text_html"].as_str().unwrap().contains("script"));
    assert_eq!(items[0]["media"]["id"].as_str(), Some(beach.as_str()));
    assert_eq!(items[0]["viewer"]["can_edit"], true);
    let first = items[0]["id"].as_str().unwrap().to_owned();
    let second = items[1]["id"].as_str().unwrap().to_owned();
    let again = app
        .post("/api/v1/photos", &ana.auth, json!({ "media_ids": [beach] }))
        .await;
    assert_eq!(
        again.body["errors"][0]["code"], "unknown_media",
        "an upload is used once"
    );

    let listed = app.get("/api/v1/photos", &Auth::None).await.body;
    assert_eq!(titles(&listed), ["hills at dawn", "beach"]);
    assert!(listed["items"][0]["text_html"].is_null());
    assert_eq!(listed["items"][0]["excerpt"], "Summer #holiday");
    let as_bob = app.get(&format!("/api/v1/photos/{first}"), &bob.auth).await;
    assert_eq!(as_bob.body["viewer"]["can_edit"], false);
    // A photo isn't a video.
    let other_kind = app
        .get(&format!("/api/v1/videos/{first}"), &Auth::None)
        .await;
    assert_eq!(other_kind.status, StatusCode::NOT_FOUND);

    // Only the author edits and deletes.
    let edit = app
        .patch(
            &format!("/api/v1/photos/{first}"),
            &bob.auth,
            json!({ "title": "Mine now" }),
        )
        .await;
    assert_eq!(edit.status, StatusCode::FORBIDDEN);
    let delete = app
        .delete(&format!("/api/v1/photos/{first}"), &bob.auth)
        .await;
    assert_eq!(delete.status, StatusCode::FORBIDDEN);
    let edited = app
        .patch(
            &format!("/api/v1/photos/{first}"),
            &ana.auth,
            json!({ "title": "The beach", "audience": "private" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(edited.body["title"], "The beach");
    // An emptied title is refused, not passed over; an emptied text goes.
    let untitled = app
        .patch(
            &format!("/api/v1/photos/{first}"),
            &ana.auth,
            json!({ "title": " " }),
        )
        .await;
    assert_eq!(
        (untitled.status, &untitled.body["errors"][0]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({ "field": "title", "code": "invalid_length", "message": "Use 1 to 200 characters." })
        )
    );
    let cleared = app
        .patch(
            &format!("/api/v1/photos/{first}"),
            &ana.auth,
            json!({ "text_html": "" }),
        )
        .await;
    assert_eq!(
        (&cleared.body["title"], &cleared.body["text_html"]),
        (&json!("The beach"), &json!(""))
    );
    for who in [&Auth::None, &bob.auth] {
        let hidden = app.get(&format!("/api/v1/photos/{first}"), who).await;
        assert_eq!(
            hidden.status,
            StatusCode::NOT_FOUND,
            "private to its author"
        );
    }
    assert_eq!(
        titles(&app.get("/api/v1/photos", &bob.auth).await.body),
        ["hills at dawn"]
    );
    let deleted = app
        .delete(&format!("/api/v1/photos/{second}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert!(titles(&app.get("/api/v1/photos", &Auth::None).await.body).is_empty());

    // Photos are posted to the author's timeline; tags are indexed.
    app.kernel.run_pending().await.unwrap();
    let timeline = app
        .get(
            &format!("/api/v1/profiles/{}/timeline", ana.profile_id),
            &ana.auth,
        )
        .await
        .body;
    let kinds: Vec<&str> = timeline["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["object"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["photo"],
        "the private one stays on the author's own view, the deleted one is gone"
    );
    assert_eq!(timeline["items"][0]["object"]["media"][0]["kind"], "image");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn uploads_per_request_are_limited(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mut ids = Vec::new();
    for i in 0..21 {
        ids.push(upload(&app, &ana, &format!("{i}.jpg"), &jpeg()).await);
    }
    let reply = app
        .post("/api/v1/photos", &ana.auth, json!({ "media_ids": ids }))
        .await;
    assert_eq!(reply.body["errors"][0]["code"], "too_many");
    let empty = app
        .post("/api/v1/photos", &ana.auth, json!({ "media_ids": [] }))
        .await;
    assert_eq!(empty.body["errors"][0]["code"], "empty");
}

/// The quota counts items: a batch with more than are left adds none of
/// them and costs nothing, so a smaller one still goes through.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_batch_past_the_quota_costs_no_use_of_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "member",
            "photos.create",
            Some(una_acl::Grant {
                allowed: true,
                quota: Some(una_kernel::Quota {
                    count: 3,
                    period_secs: 0,
                }),
            }),
        )
        .await
        .unwrap();
    let mut ids = Vec::new();
    for i in 0..5 {
        ids.push(upload(&app, &ana, &format!("{i}.jpg"), &jpeg()).await);
    }
    let create = async |ids: &[String]| {
        app.post("/api/v1/photos", &ana.auth, json!({ "media_ids": ids }))
            .await
    };
    create(&ids)
        .await
        .assert_problem(StatusCode::FORBIDDEN, "quota_used_up");
    create(&ids[..3]).await.assert_status(StatusCode::CREATED);
    create(&ids[3..4])
        .await
        .assert_problem(StatusCode::FORBIDDEN, "quota_used_up");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn videos_wait_for_processing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let clip = upload(&app, &ana, "trip.mp4", &mp4()).await;
    let photo = upload(&app, &ana, "still.jpg", &jpeg()).await;
    let wrong = app
        .post("/api/v1/videos", &ana.auth, json!({ "media_id": photo }))
        .await;
    assert_eq!(wrong.body["errors"][0]["code"], "wrong_kind");
    let both = app
        .post(
            "/api/v1/videos",
            &ana.auth,
            json!({ "media_id": clip, "embed_url": "https://video.example.com/v/1" }),
        )
        .await;
    assert_eq!(both.body["errors"][0]["code"], "upload_or_link");

    let created = app
        .post("/api/v1/videos", &ana.auth, json!({ "media_id": clip }))
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(
        (
            created.body["state"].as_str(),
            created.body["title"].as_str()
        ),
        (Some("processing"), Some("trip"))
    );
    let id = created.body["id"].as_str().unwrap().to_owned();
    let early = app.get(&format!("/api/v1/videos/{id}"), &bob.auth).await;
    assert_eq!(
        early.status,
        StatusCode::NOT_FOUND,
        "only its author sees it while processing"
    );
    assert!(titles(&app.get("/api/v1/videos", &Auth::None).await.body).is_empty());

    app.kernel.run_pending().await.unwrap();
    let ready = app.get(&format!("/api/v1/videos/{id}"), &bob.auth).await;
    assert_eq!(ready.status, StatusCode::OK, "{}", ready.body);
    assert_eq!(ready.body["state"], "published");
    assert_eq!(
        titles(&app.get("/api/v1/videos", &Auth::None).await.body),
        ["trip"]
    );
    let timeline = app
        .get(
            &format!("/api/v1/profiles/{}/timeline", ana.profile_id),
            &bob.auth,
        )
        .await
        .body;
    assert_eq!(
        timeline["items"][0]["object"]["id"].as_str(),
        Some(id.as_str())
    );

    // A link to a video elsewhere is published at once.
    let invalid = app
        .post(
            "/api/v1/videos",
            &ana.auth,
            json!({ "embed_url": "javascript:alert(1)" }),
        )
        .await;
    assert_eq!(invalid.body["errors"][0]["code"], "invalid_url");
    let linked = app
        .post(
            "/api/v1/videos",
            &ana.auth,
            json!({ "embed_url": "https://video.example.com/watch?v=42", "title": "Talk" }),
        )
        .await;
    assert_eq!(linked.status, StatusCode::CREATED, "{}", linked.body);
    assert_eq!(
        (
            linked.body["state"].as_str(),
            linked.body["media"].is_null()
        ),
        (Some("published"), true)
    );
    assert_eq!(
        linked.body["embed_url"],
        "https://video.example.com/watch?v=42"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn files_download_under_their_names(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let report = upload(&app, &ana, "Annual report 2026.pdf", &pdf()).await;
    let created = app
        .post(
            "/api/v1/files",
            &ana.auth,
            json!({ "media_ids": [report], "title": "Report" }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let file = &created.body[0];
    assert_eq!(
        (file["kind"].as_str(), file["title"].as_str()),
        (Some("file"), Some("Report"))
    );
    let url = file["media"]["download_url"].as_str().unwrap();
    let (status, headers, bytes) = app.raw(url).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, pdf());
    let disposition = headers["content-disposition"].to_str().unwrap();
    assert!(
        disposition.starts_with("attachment; filename=\"Annual report 2026.pdf\""),
        "{disposition}"
    );
    // The name is part of the signature.
    let renamed = url.replace("name=Annual", "name=Other");
    assert_eq!(app.raw(&renamed).await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn posting_into_a_group_needs_membership(pool: PgPool) {
    let app = app(&pool).await;
    let (owner, ana) = (app.member("owner").await, app.member("ana").await);
    let group = app
        .post(
            "/api/v1/groups",
            &owner.auth,
            json!({ "display_name": "Closed", "visibility": "closed" }),
        )
        .await;
    assert_eq!(group.status, StatusCode::CREATED, "{}", group.body);
    let group = group.body["id"].as_str().unwrap().to_owned();
    let photo = upload(&app, &ana, "a.jpg", &jpeg()).await;
    let refused = app
        .post(
            "/api/v1/photos",
            &ana.auth,
            json!({ "media_ids": [photo], "context_id": group }),
        )
        .await;
    assert!(
        matches!(
            refused.status,
            StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
        ),
        "a non-member can't post into a closed group: {}",
        refused.body
    );
    let mine = upload(&app, &owner, "b.jpg", &jpeg()).await;
    let posted = app
        .post(
            "/api/v1/photos",
            &owner.auth,
            json!({ "media_ids": [mine], "context_id": group }),
        )
        .await;
    assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.body);
    assert_eq!(posted.body[0]["audience"], "context");
    let id = posted.body[0]["id"].as_str().unwrap();
    let outside = app.get(&format!("/api/v1/photos/{id}"), &ana.auth).await;
    assert_eq!(outside.status, StatusCode::NOT_FOUND);
    let in_group = app
        .get(&format!("/api/v1/photos?context={group}"), &owner.auth)
        .await;
    assert_eq!(in_group.body["items"].as_array().unwrap().len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn lists_are_searched_by_words(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let add = async |path: &str, name: &str, bytes: &[u8], audience: &str| {
        let media = upload(&app, &ana, name, bytes).await;
        let made = app
            .post(
                path,
                &ana.auth,
                json!({ "media_ids": [media], "audience": audience }),
            )
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    };
    add("/api/v1/photos", "beach.jpg", &jpeg(), "public").await;
    add("/api/v1/photos", "hills.jpg", &jpeg(), "public").await;
    add("/api/v1/photos", "beach at home.jpg", &jpeg(), "private").await;
    add("/api/v1/files", "beach rules.pdf", &pdf(), "public").await;
    let found = async |who: &Auth, path: &str| {
        let page = app.get(&format!("/api/v1/{path}"), who).await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        titles(&page.body)
    };
    assert_eq!(found(&bob.auth, "photos?q=bea").await, ["beach"]);
    assert_eq!(
        found(&ana.auth, "photos?q=bea").await,
        ["beach at home", "beach"]
    );
    assert_eq!(found(&bob.auth, "files?q=beach").await.len(), 1);
    assert!(found(&bob.auth, "files?q=hills").await.is_empty());
    assert!(found(&bob.auth, "videos?q=beach").await.is_empty());
}

/// An edit that read a photo before it was deleted writes nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_writes_nothing_in_a_photo_deleted_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let media = upload(&app, &ana, "plan.jpg", &jpeg()).await;
    let posted = app
        .post("/api/v1/photos", &ana.auth, json!({ "media_ids": [media] }))
        .await;
    posted.assert_status(StatusCode::CREATED);
    let id = posted.body[0]["id"].as_str().unwrap();
    let title = || async {
        sqlx::query_scalar::<_, String>("SELECT title FROM file_items WHERE id = $1")
            .bind(id.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let before = title().await;
    let path = format!("/api/v1/photos/{id}");
    let edit = app.patch(&path, &ana.auth, json!({ "title": "Again" }));
    let deleted = "UPDATE content SET state = 'deleted' WHERE id = $1";
    let edited = meanwhile(&pool, deleted, id, edit).await;
    edited.assert_status(StatusCode::NOT_FOUND);
    assert_eq!(title().await, before);
}
