#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use sqlx::{PgConnection, PgPool};
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_media::MediaSettings;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_media::MediaModule),
        ],
    )
    .await
}

fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let image = RgbImage::from_fn(width, height, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, 128])
    });
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
        .unwrap();
    bytes
}

/// The image as a phone held upright stores it: on its side, with an EXIF
/// orientation of 6.
fn sideways_jpeg(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = jpeg(width, height);
    let exif =
        b"\xff\xe1\0\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    bytes.splice(2..2, exif.iter().copied());
    bytes
}

fn png_with_alpha() -> Vec<u8> {
    let image = RgbaImage::from_pixel(400, 300, Rgba([10, 20, 30, 100]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .unwrap();
    bytes
}

/// A published item with nothing attached.
async fn note(app: &TestApp, author: &Member, audience: Audience) -> Id {
    let id = app.state().new_id().unwrap();
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    let new = NewContent {
        kind: "note",
        author_id: author.profile_id,
        anonymous: false,
        context_id: None,
        audience,
        state: ContentState::Published,
        moderation: Moderation::Approved,
        publish_at: None,
        comments_enabled: true,
    };
    una_content::insert(&mut conn, id, &new).await.unwrap();
    id
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn images_get_variants_behind_signed_urls(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;

    let uploaded = app
        .upload(&ana.auth, "../../evil.jpg", &jpeg(1_600, 900))
        .await;
    assert_eq!(uploaded.status, StatusCode::CREATED, "{}", uploaded.body);
    assert_eq!(
        (
            uploaded.body["kind"].as_str(),
            uploaded.body["mime"].as_str()
        ),
        (Some("image"), Some("image/jpeg"))
    );
    assert_eq!(
        (
            uploaded.body["state"].as_str(),
            uploaded.body["original_name"].as_str()
        ),
        (Some("processing"), Some("evil.jpg"))
    );
    let id = uploaded.body["id"].as_str().unwrap().to_owned();

    app.kernel.run_pending().await.unwrap();
    let media = app
        .get(&format!("/api/v1/media/{id}"), &ana.auth)
        .await
        .body;
    assert_eq!(
        (media["state"].as_str(), media["width"].as_i64()),
        (Some("ready"), Some(1_600))
    );
    assert_eq!(media["variants"]["thumb"]["width"], 320);
    assert_eq!(media["variants"]["medium"]["width"], 1_280);
    // The first size the image fits in is the image itself, re-encoded.
    assert_eq!(media["variants"]["large"]["width"], 1_600, "no upscaling");

    let thumb = media["variants"]["thumb"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, headers, bytes) = app.raw(&thumb).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    assert_eq!(headers["content-disposition"], "inline");
    assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 320);

    let tampered = thumb.replace("thumb.jpg", "original");
    assert_eq!(app.raw(&tampered).await.0, StatusCode::NOT_FOUND);
    let retyped = thumb.replace("image%2Fjpeg", "text%2Fhtml");
    assert_eq!(app.raw(&retyped).await.0, StatusCode::NOT_FOUND);

    let alpha = app.upload(&ana.auth, "a.png", &png_with_alpha()).await.body;
    app.kernel.run_pending().await.unwrap();
    let alpha = app
        .get(
            &format!("/api/v1/media/{}", alpha["id"].as_str().unwrap()),
            &ana.auth,
        )
        .await
        .body;
    assert!(
        alpha["variants"]["thumb"]["url"]
            .as_str()
            .unwrap()
            .contains("image%2Fpng")
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_phones_portrait_photo_is_kept_upright(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let photo = sideways_jpeg(800, 400);
    let upload = app.upload(&ana.auth, "a.jpg", &photo).await.body;
    app.kernel.run_pending().await.unwrap();
    let media = app
        .get(
            &format!("/api/v1/media/{}", upload["id"].as_str().unwrap()),
            &ana.auth,
        )
        .await
        .body;
    let size = |of: &serde_json::Value| (of["width"].as_i64(), of["height"].as_i64());
    assert_eq!(size(&media), (Some(400), Some(800)));
    assert_eq!(size(&media["variants"]["thumb"]), (Some(160), Some(320)));
    assert_eq!(size(&media["variants"]["medium"]), (Some(400), Some(800)));

    // A copy is upright and says nothing of turning; the original is the
    // file as it was, orientation included, for whoever shows it to apply.
    let (_, _, copy) = app
        .raw(media["variants"]["medium"]["url"].as_str().unwrap())
        .await;
    assert!(!copy.windows(4).any(|w| w == b"Exif"));
    let (_, _, original) = app.raw(media["url"].as_str().unwrap()).await;
    assert_eq!(original[..], photo[..]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn uploads_are_sniffed_and_capped(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;

    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
    for (name, bytes) in [
        ("x.svg", &svg[..]),
        ("notes.txt", b"just some text"),
        ("page.html", b"<html><body>hi</body></html>"),
    ] {
        let reply = app.upload(&ana.auth, name, bytes).await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::UNSUPPORTED_MEDIA_TYPE, Some("unsupported_type")),
            "{name}"
        );
    }
    // A JPEG named like a PDF is still a JPEG.
    let disguised = app.upload(&ana.auth, "report.pdf", &jpeg(10, 10)).await;
    assert_eq!(disguised.body["mime"], "image/jpeg");

    let pdf = b"%PDF-1.7\n1 0 obj << >> endobj\ntrailer << >>\n%%EOF";
    let file = app.upload(&ana.auth, "doc.pdf", pdf).await;
    assert_eq!(
        (file.body["kind"].as_str(), file.body["state"].as_str()),
        (Some("file"), Some("ready"))
    );
    let (_, headers, _) = app.raw(file.body["url"].as_str().unwrap()).await;
    assert_eq!(
        headers["content-disposition"],
        "attachment; filename=\"doc.pdf\"; filename*=UTF-8''doc.pdf",
        "downloads keep the uploaded name"
    );

    let settings = MediaSettings {
        max_image_mb: 1,
        ..MediaSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    let noise = RgbImage::from_fn(1_500, 1_500, |x, y| {
        Rgb([(x * 7 + y * 13) as u8, (x * y) as u8, (x ^ y) as u8])
    });
    let mut big = Vec::new();
    noise
        .write_to(&mut Cursor::new(&mut big), ImageFormat::Png)
        .unwrap();
    assert!(big.len() > 1024 * 1024);
    let reply = app.upload(&ana.auth, "big.png", &big).await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::PAYLOAD_TOO_LARGE, Some("too_large"))
    );
    assert_eq!(
        app.upload(&Auth::None, "a.jpg", &jpeg(10, 10)).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn attached_media_follows_content_visibility(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let upload = app.upload(&ana.auth, "a.jpg", &jpeg(50, 50)).await.body;
    let media_id: Id = serde_json::from_value(upload["id"].clone()).unwrap();
    let uri = format!("/api/v1/media/{media_id}");

    assert_eq!(
        app.get(&uri, &bob.auth).await.status,
        StatusCode::NOT_FOUND,
        "unattached: uploader only"
    );
    assert_eq!(
        app.delete(&uri, &bob.auth).await.status,
        StatusCode::NOT_FOUND
    );

    let content = note(&app, &ana, Audience::Private).await;
    let mut tx = app.state().db().rw().begin().await.unwrap();
    assert!(
        una_media::attach(&mut tx, bob.account_id, content, &[media_id])
            .await
            .is_err(),
        "not bob's upload"
    );
    una_media::attach(&mut tx, ana.account_id, content, &[media_id])
        .await
        .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get(&uri, &ana.auth).await.status, StatusCode::OK);
    sqlx::query("UPDATE content SET audience = 'public'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(app.get(&uri, &Auth::None).await.status, StatusCode::OK);
    let attached = una_media::for_content(app.state(), &[content])
        .await
        .unwrap();
    assert_eq!(attached[&content][0].id, media_id);
    assert_eq!(
        app.delete(&uri, &ana.auth).await.status,
        StatusCode::NOT_FOUND,
        "attached media can't be deleted"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unattached_uploads_expire(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let upload = app.upload(&ana.auth, "a.jpg", &jpeg(50, 50)).await.body;
    app.kernel.run_pending().await.unwrap();
    let url = app
        .get(
            &format!("/api/v1/media/{}", upload["id"].as_str().unwrap()),
            &ana.auth,
        )
        .await
        .body["url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(app.raw(&url).await.0, StatusCode::OK);

    app.travel(Duration::from_hours(24)).await;
    app.kernel.run_pending().await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM media")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(
        app.raw(&url).await.0,
        StatusCode::NOT_FOUND,
        "the stored object is gone too"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profiles_claim_uploads_as_public_avatars(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let avatar_url = format!("/api/v1/profiles/{}/avatar", ana.profile_id);

    let upload = |auth: Auth, bytes: Vec<u8>, name: &'static str| {
        let app = &app;
        async move {
            app.upload(&auth, name, &bytes).await.body["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let picture = upload(ana.auth.clone(), jpeg(800, 800), "me.jpg").await;
    app.kernel.run_pending().await.unwrap();

    // Someone else's profile, someone else's upload, and nothing at all are refused.
    let theirs = app
        .put(
            &format!("/api/v1/profiles/{}/avatar", bob.profile_id),
            &ana.auth,
            serde_json::json!({ "media_id": picture }),
        )
        .await;
    assert_eq!(theirs.status, StatusCode::FORBIDDEN);
    let bobs = upload(bob.auth.clone(), jpeg(10, 10), "b.jpg").await;
    let foreign = app
        .put(
            &avatar_url,
            &ana.auth,
            serde_json::json!({ "media_id": bobs }),
        )
        .await;
    assert_eq!(foreign.body["errors"][0]["code"], "unknown_media");
    let guest = app
        .put(
            &avatar_url,
            &Auth::None,
            serde_json::json!({ "media_id": picture }),
        )
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);

    let set = app
        .put(
            &avatar_url,
            &ana.auth,
            serde_json::json!({ "media_id": picture }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let path = set.body["avatar"].as_str().unwrap().to_owned();
    assert_eq!(path, format!("/api/v1/images/{picture}"));

    // Public, resized, cacheable, and no longer an expiring upload.
    let (status, headers, bytes) = app.raw(&format!("{path}?size=thumb")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    assert!(
        headers["cache-control"]
            .to_str()
            .unwrap()
            .starts_with("public")
    );
    assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 320);
    // Sizes larger than the picture are the picture at its own size.
    let (status, _, bytes) = app.raw(&format!("{path}?size=large")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 800);
    let expires: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT expires_at FROM media WHERE id = $1")
            .bind(picture.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(expires.is_none());

    // Another upload that isn't a picture of a profile isn't served here.
    let loose = upload(ana.auth.clone(), jpeg(10, 10), "x.jpg").await;
    assert_eq!(
        app.raw(&format!("/api/v1/images/{loose}")).await.0,
        StatusCode::NOT_FOUND
    );

    // Replacing the avatar lets the old picture expire; clearing removes it.
    let cleared = app.delete(&avatar_url, &ana.auth).await;
    assert!(cleared.body["avatar"].is_null());
    assert_eq!(app.raw(&path).await.0, StatusCode::NOT_FOUND);
    let expires: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT expires_at FROM media WHERE id = $1")
            .bind(picture.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(expires.is_some());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn roles_limit_storage(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let small = jpeg(10, 10);
    // Members may keep two files, each at most 4 KB, 6 KB in all.
    sqlx::query(
        "UPDATE roles SET storage_files = 2, max_file_bytes = 4096, storage_bytes = 6144 WHERE key = 'member'",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.state()
        .ext::<una_acl::Acl>()
        .reload(app.state().db())
        .await
        .unwrap();

    let large = jpeg(400, 400);
    assert!(large.len() > 4096);
    let reply = app.upload(&ana.auth, "large.jpg", &large).await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::PAYLOAD_TOO_LARGE, Some("too_large"))
    );
    let first = app.upload(&ana.auth, "a.jpg", &small).await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    assert_eq!(
        app.upload(&ana.auth, "b.jpg", &small).await.status,
        StatusCode::CREATED
    );
    let third = app.upload(&ana.auth, "c.jpg", &small).await;
    assert_eq!(
        (third.status, third.code()),
        (StatusCode::FORBIDDEN, Some("storage_full"))
    );

    // Deleting one frees its place.
    let id = first.body["id"].as_str().unwrap();
    assert_eq!(
        app.delete(&format!("/api/v1/media/{id}"), &ana.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.upload(&ana.auth, "c.jpg", &small).await.status,
        StatusCode::CREATED
    );
}

/// The importer's files are written a batch at a time: an image and a video
/// wait for processing and have a job each, a file is ready and has none;
/// a second call with the same files writes and queues nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn imported_files_are_recorded_a_batch_at_a_time(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let state = app.state();
    let mp4 = {
        let mut bytes = vec![0, 0, 0, 0x18];
        bytes.extend(b"ftypisom");
        bytes.extend([0, 0, 2, 0]);
        bytes.extend(b"isomiso2mp41");
        bytes.extend([0; 64]);
        bytes
    };
    let pdf = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n1 0 obj << >> endobj\ntrailer << >>\n%%EOF\n".to_vec();
    let files = [
        ("harbour.jpg", jpeg(40, 30)),
        ("tide.mp4", mp4),
        ("chart.pdf", pdf),
    ];
    let mut objects = Vec::new();
    for (name, bytes) in files.iter() {
        let id = state.new_id().unwrap();
        let object = una_media::store_imported(state, id, bytes.clone())
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("{name} is an upload"));
        objects.push((id, *name, object));
    }
    let record = async || {
        let batch: Vec<(una_media::ImportedFile<'_>, &una_media::ImportedObject)> = objects
            .iter()
            .map(|(id, name, object)| {
                let file = una_media::ImportedFile {
                    id: *id,
                    account_id: ana.account_id,
                    owner_id: ana.profile_id,
                    original_name: name,
                    content_id: None,
                    position: 0,
                    created_at: None,
                };
                (file, object)
            })
            .collect();
        let mut tx = pool.begin().await.unwrap();
        una_media::record_imported_all(&mut tx, state, &batch)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    };
    record().await;
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT original_name, kind::text, state::text FROM media ORDER BY original_name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            ("chart.pdf".into(), "file".into(), "ready".into()),
            ("harbour.jpg".into(), "image".into(), "processing".into()),
            ("tide.mp4".into(), "video".into(), "processing".into()),
        ]
    );
    let jobs = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT kind FROM jobs WHERE kind LIKE 'media.process_%' ORDER BY kind",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    assert_eq!(jobs().await, ["media.process_image", "media.process_video"]);
    let versions: Vec<String> = sqlx::query_scalar("SELECT xmin::text FROM media ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    record().await;
    assert_eq!(jobs().await, ["media.process_image", "media.process_video"]);
    let again: Vec<String> = sqlx::query_scalar("SELECT xmin::text FROM media ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(again, versions);
}

/// What may show an upload besides an item (`media_held`), and how each lets
/// it go. The message is [`a_message`]'s.
const HOLDERS: [(&str, &str); 6] = [
    (
        "UPDATE profiles SET avatar_media_id = $1",
        "UPDATE profiles SET avatar_media_id = NULL",
    ),
    (
        "UPDATE profiles SET cover_media_id = $1",
        "UPDATE profiles SET cover_media_id = NULL",
    ),
    (
        "INSERT INTO site_images (slot, media_id) VALUES ('cover', $1)",
        "DELETE FROM site_images",
    ),
    (
        "UPDATE pages SET cover_media_id = $1 WHERE uri = '/groups'",
        "UPDATE pages SET cover_media_id = NULL",
    ),
    (
        "UPDATE page_sections SET cover_media_id = $1",
        "UPDATE page_sections SET cover_media_id = NULL",
    ),
    (
        "INSERT INTO message_media (message_id, media_id, position) VALUES (2, $1, 0)",
        // Its own trigger lets the upload go: the helper has nothing to do.
        "DELETE FROM message_media",
    ),
];

/// A message, number 2, for a file to belong to.
async fn a_message(pool: &PgPool) {
    for sql in [
        "INSERT INTO conversations (id, kind) VALUES (1, 'group')",
        "INSERT INTO messages (id, conversation_id) VALUES (2, 1)",
    ] {
        sqlx::query(sql).execute(pool).await.unwrap();
    }
}

/// An upload is let go of only once nothing keeps it: whatever else may hold
/// one that isn't an item's keeps it from expiring, and so when an item it is
/// also attached to lets it go, by an edit or with its deletion.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_picture_something_still_holds_does_not_expire(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    a_message(&pool).await;
    for (holds, lets_go) in HOLDERS {
        let upload = app.upload(&ana.auth, "a.jpg", &jpeg(10, 10)).await;
        let id: Id = serde_json::from_value(upload.body["id"].clone()).unwrap();
        sqlx::query("UPDATE media SET expires_at = NULL WHERE id = $1")
            .bind(id.get())
            .execute(&pool)
            .await
            .unwrap();
        let expires = async || -> bool {
            let mut conn = pool.acquire().await.unwrap();
            una_media::release_pictures(&mut conn, &[id]).await.unwrap();
            sqlx::query_scalar("SELECT expires_at IS NOT NULL FROM media WHERE id = $1")
                .bind(id.get())
                .fetch_one(&pool)
                .await
                .unwrap()
        };
        let held = sqlx::query(holds)
            .bind(id.get())
            .execute(&pool)
            .await
            .unwrap();
        assert!(held.rows_affected() > 0, "{holds}");
        assert!(!expires().await, "{holds}");
        for detach in [
            "UPDATE media SET content_id = NULL, expires_at = now() + interval '1 hour'
             WHERE content_id = $1",
            "DELETE FROM content WHERE id = $1",
        ] {
            let item = note(&app, &ana, Audience::Public).await;
            let mut conn = pool.acquire().await.unwrap();
            una_media::attach(&mut conn, ana.account_id, item, &[id])
                .await
                .unwrap();
            sqlx::query(detach)
                .bind(item.get())
                .execute(&pool)
                .await
                .unwrap();
            let kept: bool = sqlx::query_scalar(
                "SELECT content_id IS NULL AND expires_at IS NULL FROM media WHERE id = $1",
            )
            .bind(id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
            assert!(kept, "{holds}, then {detach}");
        }
        sqlx::query(lets_go).execute(&pool).await.unwrap();
        assert!(expires().await, "{lets_go}");
    }
}

/// The migration keeps an upload that was let go of while something still
/// showed it and isn't deleted yet, and no other. Run again, as a rolling
/// upgrade may need, it does the same.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn held_uploads_let_go_before_are_kept(pool: PgPool) {
    const MIGRATION: &str =
        include_str!("../../../migrations/20261228000158_media_held_uploads_stay.sql");
    let last = &MIGRATION[MIGRATION.rfind("UPDATE media").unwrap()..];
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for name in ["face.jpg", "unused.jpg"] {
        app.upload(&ana.auth, name, &jpeg(10, 10)).await;
    }
    sqlx::query("UPDATE profiles SET avatar_media_id = (SELECT min(id) FROM media)")
        .execute(&pool)
        .await
        .unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(last).execute(&pool).await.unwrap();
        let expiring: Vec<bool> =
            sqlx::query_scalar("SELECT expires_at IS NOT NULL FROM media ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(expiring, [false, true]);
    }
}

/// Every column that names an upload is one `media_held` asks about, or its
/// uploads are also attached to the item naming them (`media.content_id`).
/// One left out would lose its upload when something else lets it go.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_column_naming_an_upload_holds_it(pool: PgPool) {
    const ATTACHED: [&str; 3] = [
        "events.cover_media_id",
        "file_items.media_id",
        "posts.cover_media_id",
    ];
    let columns: Vec<(String, bool)> = sqlx::query_as(
        "SELECT c.conrelid::regclass || '.' || a.attname,
                pg_get_functiondef('media_held'::regproc)
                    LIKE '%FROM ' || c.conrelid::regclass || ' WHERE ' || a.attname || ' = $1%'
         FROM pg_constraint c
         JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
         WHERE c.contype = 'f' AND c.confrelid = 'media'::regclass",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(columns.len() > ATTACHED.len());
    for (column, asked) in columns {
        assert_ne!(asked, ATTACHED.contains(&column.as_str()), "{column}");
    }
}

/// The migration lets go of the pictures of profiles deleted before
/// `media.forget_profile` was there, alone or with their account, and of
/// nothing a living profile, a suspended one or a group shows.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pictures_of_profiles_deleted_before_go(pool: PgPool) {
    const MIGRATION: &str =
        include_str!("../../../migrations/20261228000157_media_deleted_profiles_pictures.sql");
    let app = app(&pool).await;
    let who = [
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
        app.member("eve").await,
    ];
    let mut own = Vec::new();
    for member in &who {
        let up = app.upload(&member.auth, "face.jpg", &jpeg(40, 40)).await;
        assert_eq!(up.status, StatusCode::CREATED, "{}", up.body);
        own.push(up.body["id"].as_str().unwrap().parse::<i64>().unwrap());
    }
    sqlx::query("UPDATE media SET expires_at = NULL")
        .execute(&pool)
        .await
        .unwrap();
    // Each shows their own picture; Ana's and Bob's cover is Cyd's.
    for (i, member) in who.iter().enumerate() {
        sqlx::query("UPDATE profiles SET avatar_media_id = $2, cover_media_id = $3 WHERE id = $1")
            .bind(member.profile_id.get())
            .bind(own[i])
            .bind((i < 2).then_some(own[2]))
            .execute(&pool)
            .await
            .unwrap();
    }
    // Ana deleted her profile, Bob his account; Dee is suspended; Eve's is
    // a group whose maker's account is gone.
    for (sql, member) in [
        ("UPDATE profiles SET status = 'deleted' WHERE id = $1", 0),
        ("UPDATE profiles SET status = 'suspended' WHERE id = $1", 1),
        ("UPDATE profiles SET status = 'suspended' WHERE id = $1", 3),
        ("UPDATE profiles SET kind = 'group' WHERE id = $1", 4),
    ] {
        sqlx::query(sql)
            .bind(who[member].profile_id.get())
            .execute(&pool)
            .await
            .unwrap();
    }
    for member in [1, 4] {
        sqlx::query("UPDATE accounts SET status = 'deleted' WHERE id = $1")
            .bind(who[member].account_id.get())
            .execute(&pool)
            .await
            .unwrap();
    }
    // Run again, it finds nothing more.
    for _ in 0..2 {
        sqlx::raw_sql(MIGRATION).execute(&pool).await.unwrap();
        let expiring: Vec<bool> =
            sqlx::query_scalar("SELECT expires_at IS NOT NULL FROM media ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(expiring, [true, true, false, false, false]);
        let shown: Vec<(Option<i64>, Option<i64>)> =
            sqlx::query_as("SELECT avatar_media_id, cover_media_id FROM profiles ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            shown,
            [
                (None, None),
                (None, None),
                (Some(own[2]), None),
                (Some(own[3]), None),
                (Some(own[4]), None),
            ]
        );
    }
}

/// Returns once `later` waits for a lock another transaction holds, or is done.
async fn until_waiting(pool: &PgPool, later: &tokio::task::JoinHandle<()>) {
    loop {
        let waiting: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                            WHERE datname = current_database() AND wait_event_type = 'Lock')",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting || later.is_finished() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// Two profiles that share a picture and let it go at the same moment: the
/// one that comes second sees the first did, and the picture goes.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_picture_let_go_twice_at_once_goes(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let up = app.upload(&ana.auth, "face.jpg", &jpeg(40, 40)).await;
    let media: Id = serde_json::from_value(up.body["id"].clone()).unwrap();
    sqlx::query("UPDATE media SET expires_at = NULL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE profiles SET avatar_media_id = $1")
        .bind(media.get())
        .execute(&pool)
        .await
        .unwrap();
    let clear = "UPDATE profiles SET avatar_media_id = NULL WHERE id = $1";
    let (mut first, mut second) = (pool.begin().await.unwrap(), pool.begin().await.unwrap());
    for (tx, who) in [(&mut first, &ana), (&mut second, &bob)] {
        sqlx::query(clear)
            .bind(who.profile_id.get())
            .execute(&mut **tx)
            .await
            .unwrap();
    }
    una_media::release_pictures(&mut first, &[media])
        .await
        .unwrap();
    let later = tokio::spawn(async move {
        una_media::release_pictures(&mut second, &[media])
            .await
            .unwrap();
        second.commit().await.unwrap();
    });
    until_waiting(&pool, &later).await;
    first.commit().await.unwrap();
    later.await.unwrap();
    let expires: bool = sqlx::query_scalar("SELECT expires_at IS NOT NULL FROM media")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(expires);
}

/// Lets go of an upload by `sql`, or as a profile whose avatar it is.
async fn let_go(conn: &mut PgConnection, media: Id, sql: Option<&'static str>) {
    let Some(sql) = sql else {
        sqlx::query("UPDATE profiles SET avatar_media_id = NULL")
            .execute(&mut *conn)
            .await
            .unwrap();
        una_media::release_pictures(conn, &[media]).await.unwrap();
        return;
    };
    sqlx::query(sql)
        .bind(media.get())
        .execute(conn)
        .await
        .unwrap();
}

/// A profile and a message, or a profile and an item, that share an upload and
/// let it go at the same moment: the one that comes second sees the first did,
/// whichever it is, and the upload goes.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_shared_upload_let_go_twice_at_once_goes(pool: PgPool) {
    const HOLD: &str =
        "INSERT INTO message_media (message_id, media_id, position) VALUES (2, $1, 0)";
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    a_message(&pool).await;
    for (hold, sql) in [
        (HOLD, "DELETE FROM message_media WHERE media_id = $1"),
        (
            "UPDATE media SET content_id = (SELECT id FROM content) WHERE id = $1",
            "DELETE FROM content WHERE id = (SELECT content_id FROM media WHERE id = $1)",
        ),
    ] {
        for profile_first in [true, false] {
            note(&app, &ana, Audience::Public).await;
            let up = app.upload(&ana.auth, "face.jpg", &jpeg(40, 40)).await;
            let media: Id = serde_json::from_value(up.body["id"].clone()).unwrap();
            for setup in [
                "UPDATE media SET expires_at = NULL WHERE id = $1",
                "UPDATE profiles SET avatar_media_id = $1",
                hold,
            ] {
                sqlx::query(setup)
                    .bind(media.get())
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            let (mut first, mut second) =
                (pool.begin().await.unwrap(), pool.begin().await.unwrap());
            let (one, other) = if profile_first {
                (None, Some(sql))
            } else {
                (Some(sql), None)
            };
            let_go(&mut first, media, one).await;
            let later = tokio::spawn(async move {
                let_go(&mut second, media, other).await;
                second.commit().await.unwrap();
            });
            until_waiting(&pool, &later).await;
            first.commit().await.unwrap();
            later.await.unwrap();
            let expires: bool =
                sqlx::query_scalar("SELECT expires_at IS NOT NULL FROM media WHERE id = $1")
                    .bind(media.get())
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert!(expires, "{sql}, profile first: {profile_first}");
            sqlx::query("DELETE FROM content")
                .execute(&pool)
                .await
                .unwrap();
        }
    }
}

/// Staff who may edit anyone's profile can't put a picture on a deleted
/// one: nothing would let it go again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_profile_takes_no_picture(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let up = app.upload(&ana.auth, "face.jpg", &jpeg(40, 40)).await;
    let media = up.body["id"].clone();
    let set = async |who: &una_testkit::Member| {
        app.put(
            &format!("/api/v1/profiles/{}/avatar", who.profile_id),
            &mod_.auth,
            serde_json::json!({ "media_id": media }),
        )
        .await
    };
    assert_eq!(set(&ana).await.status, StatusCode::OK);
    sqlx::query("UPDATE profiles SET status = 'deleted' WHERE id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE accounts SET status = 'deleted' WHERE id = $1")
        .bind(bob.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    for who in [&ana, &bob] {
        set(who)
            .await
            .assert_problem(StatusCode::NOT_FOUND, "not_found");
    }
}

/// `deleteMedia` refuses an upload something still shows, and leaves its file
/// alone; once that lets it go, its uploader may delete it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_upload_in_use_is_not_deleted(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    a_message(&pool).await;
    // The last is kept by something this server doesn't know, as a module
    // outside this repository keeps what it claimed: it just doesn't expire.
    let claimed = (
        "UPDATE media SET expires_at = NULL WHERE id = $1",
        "UPDATE media SET expires_at = now() + interval '1 hour'",
    );
    for (holds, lets_go) in HOLDERS.into_iter().chain([claimed]) {
        let up = app.upload(&ana.auth, "a.jpg", &jpeg(10, 10)).await;
        let id = up.body["id"].as_str().unwrap().to_owned();
        let file = up.body["url"].as_str().unwrap().to_owned();
        let uri = format!("/api/v1/media/{id}");
        let held = sqlx::query(holds)
            .bind(id.parse::<i64>().unwrap())
            .execute(&pool)
            .await
            .unwrap();
        assert!(held.rows_affected() > 0, "{holds}");
        app.sync().await;
        let refused = app.delete(&uri, &ana.auth).await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND, "{holds}");
        assert_eq!(app.get(&uri, &ana.auth).await.status, StatusCode::OK);
        assert_eq!(app.raw(&file).await.0, StatusCode::OK, "{holds}");

        sqlx::query(lets_go).execute(&pool).await.unwrap();
        app.sync().await;
        let deleted = app.delete(&uri, &ana.auth).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{lets_go}");
        assert_eq!(app.get(&uri, &ana.auth).await.status, StatusCode::NOT_FOUND);
        assert_eq!(app.raw(&file).await.0, StatusCode::NOT_FOUND, "{lets_go}");
    }
}

/// An upload deleted at the moment something takes it up: the deletion waits,
/// sees it is in use now, and leaves it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_upload_taken_up_while_it_is_deleted_stays(pool: PgPool) {
    let app = Arc::new(app(&pool).await);
    let ana = app.member("ana").await;
    let up = app.upload(&ana.auth, "face.jpg", &jpeg(40, 40)).await;
    let id = up.body["id"].as_str().unwrap().to_owned();
    let mut taking = pool.begin().await.unwrap();
    for sql in [
        "SELECT 1 FROM media WHERE id = $1 FOR UPDATE",
        "UPDATE profiles SET avatar_media_id = $1",
    ] {
        sqlx::query(sql)
            .bind(id.parse::<i64>().unwrap())
            .execute(&mut *taking)
            .await
            .unwrap();
    }
    let deleting = tokio::spawn({
        let (app, auth, uri) = (app.clone(), ana.auth.clone(), format!("/api/v1/media/{id}"));
        async move {
            let refused = app.delete(&uri, &auth).await;
            assert_eq!(refused.status, StatusCode::NOT_FOUND);
        }
    });
    until_waiting(&pool, &deleting).await;
    taking.commit().await.unwrap();
    deleting.await.unwrap();
    let shown: Option<i64> =
        sqlx::query_scalar("SELECT avatar_media_id FROM profiles WHERE id = $1")
            .bind(ana.profile_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(shown, id.parse().ok());
    let file = up.body["url"].as_str().unwrap();
    assert_eq!(app.raw(file).await.0, StatusCode::OK);
}
