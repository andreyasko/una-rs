//! Branding: logos, marks, the app icon and the default cover that admins
//! put in slots, served to everyone from the stable image route.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;

use axum::http::StatusCode;
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Auth, TestApp};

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

/// An image in two slots, or that is also a profile's picture, is let go
/// only once nothing shows it, whether its slot is given another or
/// emptied.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_image_something_else_shows_stays(pool: PgPool) {
    let app = app(&pool).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let upload = async || {
        let reply = app.upload(&boss.auth, "logo.png", &png()).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        reply.body["id"].as_str().unwrap().to_owned()
    };
    let put = async |path: &str, media: &str| {
        let set = app
            .put(path, &boss.auth, json!({ "media_id": media }))
            .await;
        assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    };
    let expires = async |media: &str| -> bool {
        sqlx::query_scalar("SELECT expires_at IS NOT NULL FROM media WHERE id = $1")
            .bind(media.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let slot = |name: &str| format!("/api/v1/admin/branding/{name}");
    let avatar = format!("/api/v1/profiles/{}/avatar", boss.profile_id);
    let (both, face, next) = (upload().await, upload().await, upload().await);
    put(&slot("logo"), &both).await;
    put(&slot("logo_dark"), &both).await;
    put(&slot("mark"), &face).await;
    put(&slot("icon"), &face).await;
    put(&avatar, &face).await;

    // Another image takes a slot.
    put(&slot("logo"), &next).await;
    assert!(!expires(&both).await, "the dark logo shows it");
    put(&slot("mark"), &next).await;
    assert!(!expires(&face).await, "the icon and a profile show it");
    // The same image again changes nothing.
    put(&slot("logo"), &next).await;
    assert!(!expires(&next).await);

    // A slot is emptied.
    let clear = async |name: &str| {
        let cleared = app.delete(&slot(name), &boss.auth).await;
        assert_eq!(cleared.status, StatusCode::NO_CONTENT, "{}", cleared.body);
    };
    clear("icon").await;
    assert!(!expires(&face).await, "a profile shows it");
    clear("logo").await;
    assert!(!expires(&next).await, "the mark shows it");
    clear("mark").await;
    clear("logo_dark").await;
    assert!(expires(&next).await && expires(&both).await);
    assert_eq!(
        app.raw(&format!("/api/v1/images/{face}")).await.0,
        StatusCode::OK
    );
}
