#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Clock;
use una_posts::PostsSettings;
use una_testkit::{Auth, Member, TestApp, blocked, meanwhile, racing};

async fn app(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_posts::PostsModule),
        ],
    )
    .await;
    // Category changes are admin changes; tests' admins have no second factor.
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app
}

async fn post(app: &TestApp, author: &Member, body: Value) -> Value {
    let reply = app.post("/api/v1/posts", &author.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body
}

fn simple(title: &str) -> Value {
    json!({ "title": title, "body_html": format!("<p>About {title}</p>") })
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
async fn publishing_sanitizes_and_derives_text(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let body = format!(
        "<h2>Intro</h2><p onclick=\"steal()\">{}</p><script>alert(1)</script><a href=\"javascript:x\">x</a>",
        "word ".repeat(400)
    );
    let created = post(
        &app,
        &ana,
        json!({ "title": "  Hello world  ", "body_html": body }),
    )
    .await;
    assert_eq!(
        (created["title"].as_str(), created["state"].as_str()),
        (Some("Hello world"), Some("published"))
    );
    let html = created["body_html"].as_str().unwrap();
    assert!(!html.contains("script") && !html.contains("onclick") && !html.contains("javascript"));
    assert_eq!(created["reading_minutes"], 2);
    assert!(
        created["summary"]
            .as_str()
            .unwrap()
            .starts_with("Intro\nword word")
    );
    assert_eq!(
        (
            created["author"]["handle"].as_str(),
            created["viewer"]["can_edit"].as_bool()
        ),
        (Some("ana"), Some(true))
    );
    assert_eq!(
        created["viewer"],
        json!({ "reaction": null, "vote": null, "favorited": false, "can_react": true, "can_comment": true, "can_edit": true, "can_delete": true })
    );

    let id = created["id"].as_str().unwrap();
    let as_guest = app
        .get(&format!("/api/v1/posts/{id}"), &Auth::None)
        .await
        .body;
    assert!(as_guest["viewer"].is_null());
    let listed = app.get("/api/v1/posts", &Auth::None).await.body;
    assert_eq!(titles(&listed), ["Hello world"]);
    assert!(
        listed["items"][0]["body_html"].is_null(),
        "lists carry summaries, not bodies"
    );

    let invalid = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "", "body_html": "<script>x</script>" }),
        )
        .await;
    let fields: Vec<&str> = invalid.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["title", "body_html"]);
    let hidden_and_blank = json!({ "title": " ", "body_html": "y", "status": "hidden" });
    let both = app
        .post("/api/v1/posts", &ana.auth, hidden_and_blank.clone())
        .await;
    assert_eq!(both.status, StatusCode::UNPROCESSABLE_ENTITY);
    let codes: Vec<&str> = both.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["invalid_length", "invalid_status"]);
    let guest = app
        .post("/api/v1/posts", &Auth::None, hidden_and_blank)
        .await;
    assert_eq!(
        guest.status,
        StatusCode::UNAUTHORIZED,
        "who asks comes first"
    );
    let grouped = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "x", "body_html": "y", "audience": "context" }),
        )
        .await;
    assert_eq!(grouped.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn drafts_schedules_and_publishing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let draft = post(
        &app,
        &ana,
        json!({ "title": "Draft", "body_html": "<p>wip</p>", "status": "draft" }),
    )
    .await;
    let draft_uri = format!("/api/v1/posts/{}", draft["id"].as_str().unwrap());
    assert_eq!(
        app.get(&draft_uri, &bob.auth).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        titles(&app.get("/api/v1/posts", &ana.auth).await.body),
        Vec::<String>::new()
    );
    assert_eq!(
        titles(&app.get("/api/v1/me/posts", &ana.auth).await.body),
        ["Draft"]
    );

    let published = app
        .patch(&draft_uri, &ana.auth, json!({ "status": "published" }))
        .await;
    assert_eq!(published.body["state"], "published");
    assert!(published.body["published_at"].is_string());
    let back = app
        .patch(&draft_uri, &ana.auth, json!({ "status": "draft" }))
        .await;
    assert_eq!(
        (back.status, back.code()),
        (StatusCode::CONFLICT, Some("already_published"))
    );

    let at = (app.clock.database_now() + chrono::Duration::hours(1)).to_rfc3339();
    let past = app.post("/api/v1/posts", &ana.auth, json!({ "title": "Late", "body_html": "<p>x</p>", "status": "scheduled", "publish_at": "2000-01-01T00:00:00Z" })).await;
    assert_eq!(
        (past.status, &past.body["errors"][0]["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("not_in_future"))
    );
    let scheduled = post(&app, &ana, json!({ "title": "Later", "body_html": "<p>soon</p>", "status": "scheduled", "publish_at": at })).await;
    assert_eq!(scheduled["state"], "scheduled");
    assert_eq!(
        titles(
            &app.get("/api/v1/me/posts?state=scheduled", &ana.auth)
                .await
                .body
        ),
        ["Later"]
    );
    // A new time alone moves it, checked as on creation.
    let scheduled_uri = format!("/api/v1/posts/{}", scheduled["id"].as_str().unwrap());
    let later = app.clock.database_now() + chrono::Duration::hours(5);
    let moved = app
        .patch(&scheduled_uri, &ana.auth, json!({ "publish_at": later }))
        .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.body);
    let time = |post: &Value| -> chrono::DateTime<chrono::Utc> {
        serde_json::from_value(post["publish_at"].clone()).unwrap()
    };
    assert_eq!(
        (time(&moved.body).timestamp(), &moved.body["state"]),
        (later.timestamp(), &json!("scheduled"))
    );
    let missed = app
        .patch(
            &scheduled_uri,
            &ana.auth,
            json!({ "publish_at": "2000-01-01T00:00:00Z" }),
        )
        .await;
    assert_eq!(
        (missed.status, &missed.body["errors"][0]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({ "field": "publish_at", "code": "not_in_future", "message": "Choose a time in the future." })
        )
    );
    let kept = app
        .patch(&scheduled_uri, &ana.auth, json!({ "title": "Later" }))
        .await;
    assert_eq!(time(&kept.body).timestamp(), later.timestamp());

    // The minute cron publishes what's due.
    app.travel(Duration::from_hours(5)).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        titles(&app.get("/api/v1/posts", &bob.auth).await.body),
        ["Later", "Draft"],
        "ordered by publish time"
    );
    assert_eq!(app.published::<una_content::ItemPublished>().await.len(), 2);
}

/// Time a test lets pass is the time its lists sort and page by, and costs
/// them nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_list_reads_what_was_posted_after_travel(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    post(&app, &ana, simple("Before")).await;
    let list = || app.get("/api/v1/posts?limit=1", &ana.auth);
    list().await.assert_page_len(1);
    post(&app, &ana, simple("Between")).await;
    list().await.assert_page_len(1);
    let (_, before) = app.count_queries(list).await;

    app.travel(Duration::from_hours(24 * 10)).await;
    let created = post(&app, &ana, simple("After")).await;
    let published: chrono::DateTime<chrono::Utc> =
        serde_json::from_value(created["published_at"].clone()).unwrap();
    let since = app.clock.database_now() - published;
    assert!(since < chrono::Duration::minutes(1), "{since}");

    // Seen once, the session is marked and the caches are full again.
    list().await.assert_page_len(1);
    let (first, after) = app.count_queries(list).await;
    assert_eq!(titles(&first.body), ["After"]);
    assert_eq!(after, before);
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let rest = app
        .get(&format!("/api/v1/posts?cursor={cursor}"), &ana.auth)
        .await;
    assert_eq!(titles(&rest.body), ["Between", "Before"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn anonymous_authors_stay_hidden(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&boss, "moderator").await;
    let created = post(
        &app,
        &ana,
        json!({ "title": "Secret", "body_html": "<p>shh</p>", "anonymous": true }),
    )
    .await;
    let uri = format!("/api/v1/posts/{}", created["id"].as_str().unwrap());

    assert_eq!(
        created["author"]["handle"], "ana",
        "the author sees themselves"
    );
    for viewer in [&bob.auth, &Auth::None] {
        let seen = app.get(&uri, viewer).await.body;
        assert_eq!(
            (seen["author"].clone(), seen["anonymous"].as_bool()),
            (Value::Null, Some(true))
        );
    }
    assert_eq!(
        app.get(&uri, &boss.auth).await.body["author"]["handle"],
        "ana"
    );
    let by_ana = app
        .get(
            &format!("/api/v1/posts?author={}", ana.profile_id),
            &bob.auth,
        )
        .await
        .body;
    assert_eq!(
        titles(&by_ana),
        Vec::<String>::new(),
        "listing by author can't unmask it"
    );

    let settings = PostsSettings {
        allow_anonymous: false,
        ..PostsSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    let refused = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "x", "body_html": "y", "anonymous": true }),
        )
        .await;
    assert_eq!(refused.code(), Some("anonymous_disabled"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn moderation_edits_and_revisions(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&boss, "moderator").await;
    let settings = PostsSettings {
        moderate_new_posts: true,
        ..PostsSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();

    let created = post(&app, &ana, simple("Pending")).await;
    assert_eq!(created["moderation"], "pending");
    let uri = format!("/api/v1/posts/{}", created["id"].as_str().unwrap());
    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::NOT_FOUND);
    // Held posts are decided in the queue every kind shares.
    let decide = format!(
        "/api/v1/moderation/content/{}",
        created["id"].as_str().unwrap()
    );
    assert_eq!(
        app.post(&decide, &ana.auth, json!({ "decision": "approve" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let approved = app
        .post(&decide, &boss.auth, json!({ "decision": "approve" }))
        .await;
    assert_eq!(approved.status, StatusCode::NO_CONTENT, "{}", approved.body);
    assert_eq!(
        app.get(&uri, &boss.auth).await.body["moderation"],
        "approved"
    );
    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::OK);

    assert_eq!(
        app.patch(&uri, &bob.auth, json!({ "title": "Mine" }))
            .await
            .code(),
        Some("permission_denied")
    );
    let edited = app
        .patch(
            &uri,
            &ana.auth,
            json!({ "title": "Approved", "comments_enabled": false }),
        )
        .await
        .body;
    assert_eq!(
        (
            edited["title"].as_str(),
            edited["revision"].as_i64(),
            edited["comments_enabled"].as_bool()
        ),
        (Some("Approved"), Some(2), Some(false))
    );
    let staff_edit = app
        .patch(
            &uri,
            &boss.auth,
            json!({ "body_html": "<p>Fixed a typo</p>" }),
        )
        .await
        .body;
    assert_eq!(
        (
            staff_edit["revision"].as_i64(),
            staff_edit["summary"].as_str()
        ),
        (Some(3), Some("Fixed a typo"))
    );
    let revisions = app.get(&format!("{uri}/revisions"), &ana.auth).await.body;
    let history: Vec<(i64, &str)> = revisions
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["revision"].as_i64().unwrap(),
                r["title"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(history, [(3, "Approved"), (2, "Approved"), (1, "Pending")]);
    assert_eq!(
        app.get(&format!("{uri}/revisions"), &bob.auth).await.status,
        StatusCode::NOT_FOUND
    );

    let comment = app
        .post(
            &format!(
                "/api/v1/content/{}/comments",
                created["id"].as_str().unwrap()
            ),
            &bob.auth,
            json!({ "body": "hi" }),
        )
        .await;
    assert_eq!(comment.code(), Some("comments_closed"));
    assert_eq!(
        app.delete(&uri, &bob.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.delete(&uri, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(app.get(&uri, &ana.auth).await.status, StatusCode::NOT_FOUND);
}

fn jpeg() -> Vec<u8> {
    let image = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 100, 50]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn covers_attachments_categories_and_sorts(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    // An admin's session changes categories only after confirming it's them.
    assert_eq!(
        app.post(
            "/api/v1/admin/posts/categories",
            &boss.auth,
            json!({ "slug": "news", "name": "News" })
        )
        .await
        .code(),
        Some("confirmation_required")
    );
    app.confirm(&boss).await;

    let category = app
        .post(
            "/api/v1/admin/posts/categories",
            &boss.auth,
            json!({ "slug": "news", "name": "News" }),
        )
        .await;
    assert_eq!(category.status, StatusCode::CREATED);
    assert_eq!(
        app.post(
            "/api/v1/admin/posts/categories",
            &ana.auth,
            json!({ "slug": "x", "name": "X" })
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    let duplicate = app
        .post(
            "/api/v1/admin/posts/categories",
            &boss.auth,
            json!({ "slug": "news", "name": "Again" }),
        )
        .await;
    assert_eq!(duplicate.code(), Some("slug_taken"));
    let news = category.body["id"].clone();

    let cover = app.upload(&ana.auth, "cover.jpg", &jpeg()).await.body["id"].clone();
    let photo = app.upload(&ana.auth, "photo.jpg", &jpeg()).await.body["id"].clone();
    let stolen = app.upload(&bob.auth, "bob.jpg", &jpeg()).await.body["id"].clone();
    let rejected = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "x", "body_html": "y", "media_ids": [stolen] }),
        )
        .await;
    assert_eq!(
        rejected.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "can't attach someone else's upload"
    );

    let first = post(&app, &ana, json!({ "title": "First", "body_html": "<p>a</p>", "cover_media_id": cover, "media_ids": [photo], "category_id": news })).await;
    assert_eq!(
        (
            first["cover"]["id"].clone(),
            first["media"].as_array().unwrap().len()
        ),
        (cover.clone(), 1)
    );
    assert_eq!(first["category"]["slug"], "news");
    for title in ["Second", "Third", "Fourth"] {
        post(&app, &ana, simple(title)).await;
    }
    let all = app.get("/api/v1/posts?limit=3", &Auth::None).await.body;
    assert_eq!(titles(&all), ["Fourth", "Third", "Second"]);
    let rest = app
        .get(
            &format!(
                "/api/v1/posts?limit=3&cursor={}",
                all["next_cursor"].as_str().unwrap()
            ),
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(titles(&rest), ["First"]);
    assert_eq!(
        titles(
            &app.get(
                &format!("/api/v1/posts?category={}", news.as_str().unwrap()),
                &Auth::None
            )
            .await
            .body
        ),
        ["First"]
    );

    let second = app.get("/api/v1/posts?limit=3", &Auth::None).await.body["items"][2]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    app.put(
        &format!("/api/v1/content/{second}/reaction"),
        &bob.auth,
        json!({ "kind": "like" }),
    )
    .await;
    app.put(
        &format!("/api/v1/content/{second}/featured"),
        &boss.auth,
        json!({}),
    )
    .await;
    assert_eq!(
        titles(
            &app.get("/api/v1/posts?sort=top&limit=1", &Auth::None)
                .await
                .body
        ),
        ["Second"]
    );
    assert_eq!(
        titles(
            &app.get("/api/v1/posts?sort=featured", &Auth::None)
                .await
                .body
        ),
        ["Second"]
    );

    let edited = app
        .patch(
            &format!("/api/v1/posts/{}", first["id"].as_str().unwrap()),
            &ana.auth,
            json!({ "media_ids": [], "cover_media_id": null }),
        )
        .await
        .body;
    assert_eq!(
        (
            edited["cover"].clone(),
            edited["media"].as_array().unwrap().len()
        ),
        (Value::Null, 0)
    );
}

/// An edit answers with what it saved, also before the change listener has
/// told the caches: here it is never told.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edits_answer_doesnt_wait_for_the_caches(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let created = app
        .post_by(&ana)
        .text("<p>Read https://example.org/tides</p>")
        .with_cover()
        .with_pictures(2)
        .create()
        .await;
    app.kernel.run_pending().await.unwrap();
    sqlx::query("UPDATE link_previews SET state = 'ready', title = 'Tides'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let uri = format!("/api/v1/posts/{created}");
    let shown = |post: &Value| {
        (
            post["cover"].is_object(),
            post["media"].as_array().unwrap().len(),
            post["links"].as_array().unwrap().len(),
        )
    };
    let before = app.get(&uri, &ana.auth).await;
    assert_eq!(shown(&before.body), (true, 2, 1), "{}", before.body);

    sqlx::raw_sql(
        "ALTER TABLE media DISABLE TRIGGER USER;
         ALTER TABLE content_links DISABLE TRIGGER USER;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let edited = app
        .patch(
            &uri,
            &ana.auth,
            json!({ "media_ids": [], "cover_media_id": null, "body_html": "<p>None</p>" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(shown(&edited.body), (false, 0, 0), "{}", edited.body);
}

/// The cover an edit replaces or takes off leaves the post, but for one the
/// same edit names as an attachment. A cover is an image.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_replaced_cover_leaves_the_post(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let upload = async |name: &str, bytes: &[u8]| {
        app.upload(&ana.auth, name, bytes).await.body["id"].clone()
    };
    let (one, two) = (
        upload("one.jpg", &jpeg()).await,
        upload("two.jpg", &jpeg()).await,
    );
    let photo = upload("photo.jpg", &jpeg()).await;
    let pdf = upload("doc.pdf", b"%PDF-1.4\n%%EOF\n").await;

    let not_image = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "x", "body_html": "y", "cover_media_id": pdf }),
        )
        .await;
    let refused = (json!("cover_media_id"), json!("not_an_image"));
    let error = |reply: &una_testkit::Reply| {
        let e = &reply.body["errors"][0];
        (e["field"].clone(), e["code"].clone())
    };
    assert_eq!(not_image.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error(&not_image), refused);

    let created = post(
        &app,
        &ana,
        json!({ "title": "x", "body_html": "y", "cover_media_id": one, "media_ids": [photo, pdf] }),
    )
    .await;
    let uri = format!("/api/v1/posts/{}", created["id"].as_str().unwrap());
    let edit = async |changes: Value| {
        let edited = app.patch(&uri, &ana.auth, changes).await;
        assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
        let media: Vec<Value> = edited.body["media"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].clone())
            .collect();
        (edited.body["cover"]["id"].clone(), media)
    };
    let files = vec![photo.clone(), pdf.clone()];
    assert_eq!(
        edit(json!({ "cover_media_id": two })).await,
        (two.clone(), files.clone())
    );
    for media in [json!(null), json!([photo])] {
        let as_cover = app
            .patch(
                &uri,
                &ana.auth,
                json!({ "cover_media_id": pdf, "media_ids": media }),
            )
            .await;
        assert_eq!(error(&as_cover), refused, "{}", as_cover.body);
    }
    // Kept as an attachment by the edit that takes it off as the cover.
    assert_eq!(
        edit(json!({ "cover_media_id": null, "media_ids": [two, photo] })).await,
        (Value::Null, vec![two.clone(), photo.clone()])
    );
    assert_eq!(
        edit(json!({ "cover_media_id": two })).await,
        (two, vec![photo.clone()])
    );
    assert_eq!(
        edit(json!({ "cover_media_id": null })).await,
        (Value::Null, vec![photo])
    );
}

/// A summary its author wrote stays when only the text changes; one that
/// was the start of the old text follows the new one, and so does one
/// emptied.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edited_text_keeps_the_authors_summary(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let own = post(
        &app,
        &ana,
        json!({ "title": "x", "body_html": "<p>Old</p>", "summary": "Mine" }),
    )
    .await;
    let made = post(
        &app,
        &ana,
        json!({ "title": "x", "body_html": "<p>Tom &amp; Jerry &lt;3</p><p>Old</p>" }),
    )
    .await;
    let edit = async |id: &Value, changes: Value| {
        let uri = format!("/api/v1/posts/{}", id.as_str().unwrap());
        app.patch(&uri, &ana.auth, changes).await.body["summary"].clone()
    };
    let new_text = json!({ "body_html": "<p>New</p>" });
    assert_eq!(edit(&own["id"], new_text.clone()).await, "Mine");
    assert_eq!(edit(&made["id"], new_text).await, "New");
    assert_eq!(edit(&own["id"], json!({ "summary": "" })).await, "New");
    assert_eq!(
        edit(&own["id"], json!({ "body_html": "<p>Newer</p>" })).await,
        "Newer"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_cover_counts_as_an_attachment(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_posts::PostsSettings {
                max_attachments: 1,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let cover = app.upload(&ana.auth, "cover.jpg", &jpeg()).await.body["id"].clone();
    let photo = app.upload(&ana.auth, "photo.jpg", &jpeg()).await.body["id"].clone();

    let both = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "x", "body_html": "y", "cover_media_id": cover, "media_ids": [photo] }),
        )
        .await;
    assert_eq!(both.status, StatusCode::UNPROCESSABLE_ENTITY);

    let created = post(
        &app,
        &ana,
        json!({ "title": "One", "body_html": "<p>a</p>", "media_ids": [photo] }),
    )
    .await;
    let path = format!("/api/v1/posts/{}", created["id"].as_str().unwrap());
    // A cover that isn't attached yet would be a second attachment.
    let over = app
        .patch(&path, &ana.auth, json!({ "cover_media_id": cover }))
        .await;
    assert_eq!(over.status, StatusCode::UNPROCESSABLE_ENTITY);
    let unchanged = app.get(&path, &ana.auth).await.body;
    assert_eq!(
        (
            unchanged["cover"].clone(),
            unchanged["media"].as_array().unwrap().len()
        ),
        (Value::Null, 1)
    );
    // The attachment it has can become its cover.
    let covered = app
        .patch(&path, &ana.auth, json!({ "cover_media_id": photo }))
        .await
        .body;
    assert_eq!(
        (
            covered["cover"]["id"].clone(),
            covered["media"].as_array().unwrap().len()
        ),
        (photo, 0)
    );
}

/// A post whose write names no audience gets its author's default
/// (`/me/content-defaults`), `public` until the profile chooses; one that
/// names an audience gets it. The default is each profile's, takes only
/// audiences that need neither a group nor picks, and is a signed-in
/// profile's alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn new_posts_start_from_the_profiles_default_audience(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let defaults = "/api/v1/me/content-defaults";

    let start = app.get(defaults, &ana.auth).await;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    assert_eq!(start.body, json!({ "audience": "public" }));
    assert_eq!(
        post(&app, &ana, simple("First")).await["audience"],
        "public"
    );

    let set = app
        .put(defaults, &ana.auth, json!({ "audience": "friends" }))
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    assert_eq!(set.body, json!({ "audience": "friends" }));
    assert_eq!(
        app.get(defaults, &ana.auth).await.body["audience"],
        "friends"
    );
    assert_eq!(
        post(&app, &ana, simple("Second")).await["audience"],
        "friends"
    );
    let named = post(
        &app,
        &ana,
        json!({ "title": "Third", "body_html": "<p>Open</p>", "audience": "members" }),
    )
    .await;
    assert_eq!(named["audience"], "members");
    // `null` is asking for nothing.
    let null = post(
        &app,
        &ana,
        json!({ "title": "Fourth", "body_html": "<p>Default</p>", "audience": null }),
    )
    .await;
    assert_eq!(null["audience"], "friends");

    for refused in ["context", "selected"] {
        let reply = app
            .put(defaults, &ana.auth, json!({ "audience": refused }))
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        assert_eq!(reply.body["errors"][0]["code"], "audience_not_allowed");
        assert_eq!(reply.body["errors"][0]["field"], "audience");
    }
    let unknown = app
        .put(defaults, &ana.auth, json!({ "audience": "everyone" }))
        .await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        app.get(defaults, &ana.auth).await.body["audience"],
        "friends"
    );

    // Another profile of the account has its own.
    let org = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Boats" }),
        )
        .await;
    assert_eq!(org.status, StatusCode::CREATED, "{}", org.body);
    let switch = app
        .put(
            "/api/v1/me/active-profile",
            &ana.auth,
            json!({ "profile_id": org.body["id"] }),
        )
        .await;
    assert!(switch.status.is_success(), "{}", switch.body);
    assert_eq!(
        app.get(defaults, &ana.auth).await.body["audience"],
        "public"
    );
    assert_eq!(
        post(&app, &ana, simple("Theirs")).await["audience"],
        "public"
    );

    // And no one else's is changed.
    let bob = app.member("bob").await;
    assert_eq!(
        app.get(defaults, &bob.auth).await.body["audience"],
        "public"
    );
    assert_eq!(
        app.get(defaults, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.put(defaults, &Auth::None, json!({ "audience": "friends" }))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn lists_are_searched_by_words(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    post(&app, &ana, simple("Harbour walk")).await;
    post(&app, &ana, simple("Hill walk")).await;
    let hidden =
        json!({ "title": "Harbour diary", "body_html": "<p>x</p>", "audience": "private" });
    post(&app, &ana, hidden).await;
    let found = async |who: &Auth, query: &str| {
        let page = app.get(&format!("/api/v1/posts?{query}"), who).await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        titles(&page.body)
    };
    assert_eq!(found(&bob.auth, "q=harb").await, ["Harbour walk"]);
    assert_eq!(
        found(&ana.auth, "q=harb").await,
        ["Harbour diary", "Harbour walk"]
    );
    assert!(found(&bob.auth, "q=walk&featured=true").await.is_empty());
    let short = app.get("/api/v1/posts?q=h", &bob.auth).await;
    assert_eq!(short.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn categories_count_the_posts_the_viewer_may_see(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    sqlx::query(
        "INSERT INTO post_categories (id, slug, name, position)
         VALUES (1, 'news', 'News', 1), (2, 'guides', 'Guides', 2)",
    )
    .execute(&pool)
    .await
    .unwrap();
    for (audience, status) in [
        ("public", "published"),
        ("members", "published"),
        ("private", "published"),
        ("public", "draft"),
    ] {
        post(
            &app,
            &ana,
            json!({ "title": "x", "body_html": "<p>x</p>", "category_id": "1", "audience": audience, "status": status }),
        )
        .await;
    }
    let bob = app.member("bob").await;
    for (who, news) in [(&ana.auth, 3), (&bob.auth, 2), (&Auth::None, 1)] {
        let all = app.get("/api/v1/posts/categories", who).await.body;
        assert_eq!(
            all,
            json!([
                { "id": "1", "slug": "news", "name": "News", "count": news, "count_more": false },
                { "id": "2", "slug": "guides", "name": "Guides", "count": 0, "count_more": false },
            ])
        );
        let listed = app.get("/api/v1/posts?category=1", who).await.body;
        assert_eq!(listed["items"].as_array().unwrap().len(), news);
    }
}

/// What the row of the post `id` says of its state, and its title.
async fn stored(pool: &PgPool, id: &str) -> (String, String) {
    sqlx::query_as(
        "SELECT c.state::text, p.title FROM content c JOIN posts p USING (id) WHERE c.id = $1",
    )
    .bind(id.parse::<i64>().unwrap())
    .fetch_one(pool)
    .await
    .unwrap()
}

/// An edit decides on the post as it is when it is written: one that read
/// it before it was deleted or hidden doesn't bring it back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_brings_back_no_post_deleted_or_hidden_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let draft = json!({ "title": "Plan", "body_html": "<p>Plan</p>", "status": "draft" });
    let deleted = "UPDATE content SET state = 'deleted' WHERE id = $1";
    let hidden = "UPDATE content SET state = 'hidden' WHERE id = $1";
    for (written, edit) in [
        (draft.clone(), json!({ "status": "published" })),
        (
            simple("Plan"),
            json!({ "title": "Again", "status": "hidden" }),
        ),
        (simple("Plan"), json!({ "title": "Again" })),
    ] {
        let id = post(&app, &ana, written).await["id"].clone();
        let id = id.as_str().unwrap();
        let path = format!("/api/v1/posts/{id}");
        let edited = meanwhile(&pool, deleted, id, app.patch(&path, &ana.auth, edit)).await;
        edited.assert_status(StatusCode::NOT_FOUND);
        assert_eq!(
            stored(&pool, id).await,
            ("deleted".into(), "Plan".to_owned())
        );
    }

    // A moderator's hide stays, whatever state the edit asked for, and the
    // rest of the edit is kept. Its author may show it again once they see
    // that it is hidden, as before.
    let id = post(&app, &ana, draft).await["id"].clone();
    let id = id.as_str().unwrap();
    let path = format!("/api/v1/posts/{id}");
    let edit = json!({ "title": "Again", "status": "published" });
    let edited = meanwhile(&pool, hidden, id, app.patch(&path, &ana.auth, edit.clone())).await;
    assert_eq!(edited.assert_ok()["state"], "hidden");
    assert_eq!(
        stored(&pool, id).await,
        ("hidden".into(), "Again".to_owned())
    );
    app.kernel.run_pending().await.unwrap();
    assert_eq!(app.published::<una_content::ItemPublished>().await.len(), 2);
    let shown = app.patch(&path, &ana.auth, edit).await;
    assert_eq!(shown.assert_ok()["state"], "published");
}

/// A scheduled post whose time came while it was edited stays published: a
/// new time or a return to the drafts comes too late.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_takes_back_no_post_published_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let at = |days| (app.clock.now() + chrono::Duration::days(days)).to_rfc3339();
    let published =
        "UPDATE content SET state = 'published', published_at = now(), publish_at = NULL
                     WHERE id = $1";
    let refused = StatusCode::CONFLICT;
    for (edit, answer) in [
        (json!({ "status": "draft" }), refused),
        (
            json!({ "status": "scheduled", "publish_at": at(3) }),
            refused,
        ),
        (json!({ "publish_at": at(3) }), StatusCode::OK),
    ] {
        let mut body = simple("Soon");
        body["status"] = json!("scheduled");
        body["publish_at"] = json!(at(1));
        let id = post(&app, &ana, body).await["id"].clone();
        let id = id.as_str().unwrap();
        let path = format!("/api/v1/posts/{id}");
        let edited = meanwhile(&pool, published, id, app.patch(&path, &ana.auth, edit)).await;
        edited.assert_status(answer);
        let after = app.get(&path, &ana.auth).await;
        assert_eq!(after.assert_ok()["state"], "published");
        assert_eq!(after.body["publish_at"], Value::Null);
    }
}

/// An edit writes the audience and whether there are comments only where it
/// asks for them: what someone else changed meanwhile stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_of_the_text_keeps_an_audience_narrowed_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = post(&app, &ana, simple("Plan")).await["id"].clone();
    let id = id.as_str().unwrap();
    let path = format!("/api/v1/posts/{id}");
    let narrowed =
        "UPDATE content SET audience = 'private', comments_enabled = false WHERE id = $1";
    let edit = app.patch(&path, &ana.auth, json!({ "title": "Again" }));
    let edited = meanwhile(&pool, narrowed, id, edit).await;
    assert_eq!(edited.assert_ok()["title"], "Again");
    assert_eq!(edited.body["audience"], "private");
    assert_eq!(edited.body["comments_enabled"], false);
}

/// An edit writes the category only where it names another than the one it
/// read: a move made meanwhile stays, and so does a category's delete.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_keeps_a_post_where_it_was_moved_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    sqlx::query(
        "INSERT INTO post_categories (id, slug, name) VALUES (1, 'news', 'News'), (2, 'notes', 'Notes')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut plan = simple("Plan");
    plan["category_id"] = json!("1");
    let moved = "WITH held AS (UPDATE content SET updated_at = now() WHERE id = $1 RETURNING id)
                 UPDATE posts SET category_id = 2 WHERE id = (SELECT id FROM held)";
    for edit in [
        json!({ "title": "Again" }),
        json!({ "title": "Again", "category_id": "1" }),
    ] {
        let id = post(&app, &ana, plan.clone()).await["id"].clone();
        let id = id.as_str().unwrap();
        let path = format!("/api/v1/posts/{id}");
        let edited = meanwhile(&pool, moved, id, app.patch(&path, &ana.auth, edit)).await;
        assert_eq!(edited.assert_ok()["title"], "Again");
        assert_eq!(edited.body["category"]["slug"], "notes");
    }
    // Asked for, it is moved; to one that isn't there, it is refused.
    let id = post(&app, &ana, plan).await["id"].clone();
    let path = format!("/api/v1/posts/{}", id.as_str().unwrap());
    for (asked, slug) in [(json!("2"), json!("notes")), (Value::Null, Value::Null)] {
        let edit = json!({ "category_id": asked });
        let edited = app.patch(&path, &ana.auth, edit).await;
        assert_eq!(edited.assert_ok()["category"]["slug"], slug);
    }
    let edit = json!({ "category_id": "3" });
    let refused = app.patch(&path, &ana.auth, edit).await;
    refused.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
}

/// A post that goes into a category deleted at the same moment is refused,
/// as one that asks for it a moment later is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_category_deleted_meanwhile_is_unknown(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    sqlx::query(
        "INSERT INTO post_categories (id, slug, name) VALUES (1, 'news', 'News'), (2, 'notes', 'Notes')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let deleted = "DELETE FROM post_categories WHERE id = $1";
    let id = post(&app, &ana, simple("Plan")).await["id"].clone();
    let path = format!("/api/v1/posts/{}", id.as_str().unwrap());
    let edit = app.patch(&path, &ana.auth, json!({ "category_id": "1" }));
    let edited = meanwhile(&pool, deleted, "1", edit).await;
    edited.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(edited.body["errors"][0]["code"], "unknown_category");
    let mut plan = simple("Another");
    plan["category_id"] = json!("2");
    let create = app.post("/api/v1/posts", &ana.auth, plan);
    let created = meanwhile(&pool, deleted, "2", create).await;
    created.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(created.body["errors"][0]["code"], "unknown_category");
}

/// A category deleted while a post is moved into it waits for the move, and
/// leaves the post in none.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_category_is_deleted_after_the_post_that_goes_into_it(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    sqlx::query("INSERT INTO post_categories (id, slug, name) VALUES (1, 'news', 'News')")
        .execute(&pool)
        .await
        .unwrap();
    let id = post(&app, &ana, simple("Plan")).await["id"].clone();
    let id = id.as_str().unwrap();
    let mut gate = pool.begin().await.unwrap();
    una_content::hold_all(&mut gate, &[id.parse().unwrap()])
        .await
        .unwrap();
    let path = format!("/api/v1/posts/{id}");
    let edit = app.patch(&path, &ana.auth, json!({ "category_id": "1" }));
    let delete = async {
        blocked(&mut gate, 1).await;
        let delete = sqlx::query("DELETE FROM post_categories WHERE id = 1").execute(&pool);
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(delete, release).0.unwrap();
    };
    let (edited, ()) = futures::join!(edit, delete);
    edited.assert_ok();
    let after = app.get(&path, &ana.auth).await;
    assert!(after.assert_ok()["category"].is_null(), "{}", after.body);
}

/// Postgres's text can't hold a NUL: the sender's fault, not the server's.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_nul_in_a_text_is_refused_as_invalid(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let kept = post(&app, &ana, simple("Kept")).await;
    let path = format!("/api/v1/posts/{}", kept["id"].as_str().unwrap());
    let title = json!({ "title": "a\0b" });
    let replies = [
        app.post("/api/v1/posts", &ana.auth, simple("a\0b")).await,
        app.patch(&path, &ana.auth, title).await,
    ];
    for reply in replies {
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(reply.body["errors"][0]["code"], "invalid_characters");
    }
}

/// Whoever may change the categories sees their order, which the list
/// members read leaves out; nobody else is told it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn those_who_manage_categories_see_their_order(pool: PgPool) {
    const PATH: &str = "/api/v1/admin/posts/categories";
    let app = app(&pool).await;
    let (ana, boss) = (app.member("ana").await, app.member("boss").await);
    app.grant_studio(&boss, "owner").await;
    sqlx::query(
        "INSERT INTO post_categories (id, slug, name, position)
         VALUES (1, 'news', 'News', 7), (2, 'guides', 'Guides', 3), (3, 'art', 'Art', 7)",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        app.get(PATH, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.get(PATH, &ana.auth).await.code(),
        Some("permission_denied")
    );
    // Reading asks for no confirmation, as a change does.
    let listed = app.get(PATH, &boss.auth).await;
    assert_eq!(
        *listed.assert_ok(),
        json!([
            { "id": "2", "slug": "guides", "name": "Guides", "position": 3 },
            { "id": "3", "slug": "art", "name": "Art", "position": 7 },
            { "id": "1", "slug": "news", "name": "News", "position": 7 },
        ])
    );
}
