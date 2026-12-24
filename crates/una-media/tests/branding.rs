//! Branding: logos, marks, the app icon and the default cover that admins
//! put in slots, served to everyone from the stable image route.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::json;
use sqlx::PgPool;
use una_core::Id;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_media::MediaModule),
        ],
    )
    .await;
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

fn png() -> Vec<u8> {
    let image = RgbImage::from_pixel(64, 64, Rgb([30, 60, 90]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .unwrap();
    bytes
}

async fn upload(app: &TestApp, who: &Member) -> Id {
    let reply = app.upload(&who.auth, "logo.png", &png()).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    serde_json::from_value(reply.body["id"].clone()).unwrap()
}

/// Whether an upload is in use, and so doesn't expire.
async fn kept(pool: &PgPool, media: Id) -> bool {
    sqlx::query_scalar("SELECT expires_at IS NULL FROM media WHERE id = $1")
        .bind(media.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_brand_the_site(pool: PgPool) {
    let app = app(&pool).await;
    let (boss, ana) = (app.member("boss").await, app.member("ana").await);
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;

    let empty = app.get("/api/v1/branding", &Auth::None).await.body;
    assert_eq!(empty["images"], json!({}));
    assert_eq!(
        empty["app_name"], empty["name"],
        "the site's name by default"
    );

    let upload = |who: &una_testkit::Member| {
        let auth = who.auth.clone();
        let app = &app;
        async move {
            let reply = app.upload(&auth, "logo.png", &png()).await;
            assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
            reply.body["id"].as_str().unwrap().to_owned()
        }
    };
    let logo = upload(&boss).await;
    let set = app
        .put(
            "/api/v1/admin/branding/logo",
            &boss.auth,
            json!({ "media_id": logo }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let path = format!("/api/v1/images/{logo}");
    assert_eq!(set.body["images"]["logo"], path);
    assert_eq!(app.raw(&path).await.0, StatusCode::OK, "served to everyone");
    let kept: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT expires_at FROM media WHERE id = $1")
            .bind(logo.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(kept.is_none(), "a claimed upload no longer expires");

    // A new logo lets the old one go.
    let next = upload(&boss).await;
    app.put(
        "/api/v1/admin/branding/logo",
        &boss.auth,
        json!({ "media_id": next }),
    )
    .await;
    let released: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT expires_at FROM media WHERE id = $1")
            .bind(logo.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(released.is_some());
    assert_eq!(app.raw(&path).await.0, StatusCode::NOT_FOUND);

    // Only admins, and only their own uploads.
    let theirs = upload(&ana).await;
    let denied = app
        .put(
            "/api/v1/admin/branding/mark",
            &ana.auth,
            json!({ "media_id": theirs }),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let foreign = app
        .put(
            "/api/v1/admin/branding/mark",
            &boss.auth,
            json!({ "media_id": theirs }),
        )
        .await;
    assert_eq!(foreign.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        foreign.body.to_string().contains("unknown_media"),
        "{}",
        foreign.body
    );
    let nowhere = app
        .put(
            "/api/v1/admin/branding/nowhere",
            &boss.auth,
            json!({ "media_id": next }),
        )
        .await;
    assert!(nowhere.status.is_client_error(), "{}", nowhere.status);

    let cleared = app.delete("/api/v1/admin/branding/logo", &boss.auth).await;
    assert_eq!(cleared.status, StatusCode::NO_CONTENT);
    let after = app.get("/api/v1/branding", &Auth::None).await.body;
    assert_eq!(after["images"], json!({}));

    // Colours are checked.
    let bad = app
        .put(
            "/api/v1/admin/settings/branding",
            &boss.auth,
            json!({ "theme_color": "red" }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let good = app
        .put(
            "/api/v1/admin/settings/branding",
            &boss.auth,
            json!({ "theme_color": "#112233", "app_name": "Club" }),
        )
        .await;
    assert!(good.status.is_success(), "{}", good.body);
    app.sync().await;
    let branding = app.get("/api/v1/branding", &Auth::None).await.body;
    assert_eq!(branding["theme_color"], "#112233");
    assert_eq!(branding["app_short_name"], "Club");
}

/// One upload in two places: each is let go only when the other is too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_image_used_twice_outlives_one_of_its_places(pool: PgPool) {
    let app = app(&pool).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let (first, second) = (upload(&app, &boss).await, upload(&app, &boss).await);
    let set = async |slot: &str, media: Id| {
        app.put(
            &format!("/api/v1/admin/branding/{slot}"),
            &boss.auth,
            json!({ "media_id": media }),
        )
        .await
        .assert_ok();
    };
    let clear = async |slot: &str| {
        app.delete(&format!("/api/v1/admin/branding/{slot}"), &boss.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    };
    let kept = async |media: Id| kept(&pool, media).await;

    // In two slots: replaced in one, then cleared from the other.
    set("logo", first).await;
    set("logo_dark", first).await;
    set("logo", second).await;
    assert!(kept(first).await, "still the dark logo");
    set("logo", first).await;
    clear("logo").await;
    assert!(kept(first).await, "still the dark logo");
    // Set again where it is, it stays.
    set("logo_dark", first).await;
    assert!(kept(first).await);

    // A page's cover, and a section's, keep it as a slot does.
    sqlx::query("INSERT INTO pages (id, uri, cover_media_id) VALUES (999999, '/covered', $1)")
        .bind(first.get())
        .execute(&pool)
        .await
        .unwrap();
    clear("logo_dark").await;
    assert!(kept(first).await, "still a page's cover");
    set("mark", first).await;
    sqlx::query("DELETE FROM pages WHERE id = 999999")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO page_sections (name, cover_media_id) VALUES ('covered', $1)")
        .bind(first.get())
        .execute(&pool)
        .await
        .unwrap();
    set("mark", second).await;
    assert!(kept(first).await, "still a section's cover");

    // Used nowhere, it's let go.
    set("icon", first).await;
    sqlx::query("DELETE FROM page_sections WHERE name = 'covered'")
        .execute(&pool)
        .await
        .unwrap();
    clear("icon").await;
    assert!(!kept(first).await);
}

/// An upload that is someone's picture too: neither place lets it go while
/// the other shows it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_image_that_is_a_profiles_picture_too_stays(pool: PgPool) {
    let app = app(&pool).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let (first, second) = (upload(&app, &boss).await, upload(&app, &boss).await);
    let avatar = format!("/api/v1/profiles/{}/avatar", boss.profile_id);
    let show = async |uri: &str, media: Id| {
        app.put(uri, &boss.auth, json!({ "media_id": media }))
            .await
            .assert_ok();
    };
    show(&avatar, first).await;
    show("/api/v1/admin/branding/logo", first).await;
    app.delete("/api/v1/admin/branding/logo", &boss.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert!(kept(&pool, first).await, "still the profile's picture");

    show("/api/v1/admin/branding/logo", first).await;
    show(&avatar, second).await;
    assert!(kept(&pool, first).await, "still the logo");
    app.delete("/api/v1/admin/branding/logo", &boss.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert!(!kept(&pool, first).await);
}

/// One admin clears the slot an image is in while another puts it in a
/// second one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_image_put_elsewhere_as_its_slot_is_cleared_stays(pool: PgPool) {
    let app = app(&pool).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let media = upload(&app, &boss).await;
    app.put(
        "/api/v1/admin/branding/logo",
        &boss.auth,
        json!({ "media_id": media }),
    )
    .await
    .assert_ok();

    let mut other = pool.begin().await.unwrap();
    sqlx::query("UPDATE media SET expires_at = NULL WHERE id = $1")
        .bind(media.get())
        .execute(&mut *other)
        .await
        .unwrap();
    sqlx::query("INSERT INTO site_images (slot, media_id) VALUES ('logo_dark', $1)")
        .bind(media.get())
        .execute(&mut *other)
        .await
        .unwrap();
    let (cleared, ()) = tokio::join!(
        app.delete("/api/v1/admin/branding/logo", &boss.auth),
        async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            other.commit().await.unwrap();
        }
    );
    cleared.assert_status(StatusCode::NO_CONTENT);
    assert!(kept(&pool, media).await, "it's the dark logo now");
}
