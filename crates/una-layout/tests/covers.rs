//! The covers of pages and of their sections: whoever may open the page may
//! load its cover at the address the page names, and nobody else.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_fields::FieldsModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_search::SearchModule),
            Arc::new(una_layout::LayoutModule),
        ],
    )
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app
}

/// An admin, of Studio too.
async fn admin(app: &TestApp) -> Member {
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    boss
}

/// An upload of `who`'s, with its copies made.
async fn upload(app: &TestApp, who: &Member) -> String {
    let media = just_uploaded(app, who).await;
    app.kernel.run_pending().await.unwrap();
    media
}

async fn just_uploaded(app: &TestApp, who: &Member) -> String {
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(48, 16, image::Rgb([30, 60, 90]))
        .write_to(&mut picture, image::ImageFormat::Png)
        .unwrap();
    let reply = app
        .upload(&who.auth, "cover.png", &picture.into_inner())
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// Makes a page, and answers where Studio changes it.
async fn page(app: &TestApp, boss: &Member, page: Value) -> String {
    let made = app
        .post("/api/v1/admin/layout/pages", &boss.auth, page)
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    format!(
        "/api/v1/admin/layout/pages/{}",
        made.body["id"].as_str().unwrap()
    )
}

async fn section(app: &TestApp, boss: &Member, name: &str, cover: Option<&str>) {
    let saved = app
        .put(
            &format!("/api/v1/admin/layout/sections/{name}"),
            &boss.auth,
            json!({ "title": "Harbour", "cover_media_id": cover }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
}

/// The cover the page at `path` names for `who`.
async fn cover_of(app: &TestApp, who: &Auth, path: &str) -> String {
    let shown = app
        .get(&format!("/api/v1/layout/resolve?path={path}"), who)
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    shown.body["header"]["cover_image"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The cookie of a browser `name` signs in with.
async fn web_session(app: &TestApp, name: &str) -> String {
    let (reply, headers) = app
        .call_with(
            Method::POST,
            "/api/v1/auth/login",
            &Auth::None,
            Some(
                json!({ "email": format!("{name}@example.com"), "password": "a long passphrase" }),
            ),
            &[],
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|c| c.to_str().ok()?.split(';').next())
        .find(|c| c.starts_with("una_session="))
        .unwrap()
        .to_owned()
}

/// What `who` is answered at the address of `media`, and how long a cache may
/// keep it. A refusal is the same for everyone, and never kept.
async fn load(app: &TestApp, who: &Auth, media: &str) -> (StatusCode, String) {
    let (status, headers, bytes) = app.raw_as(&format!("/api/v1/images/{media}"), who).await;
    let cache = headers["cache-control"].to_str().unwrap().to_owned();
    match status {
        StatusCode::OK => {
            assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 48);
            assert_eq!(headers.contains_key("vary"), cache.starts_with("private"));
        }
        StatusCode::NOT_FOUND => assert_eq!(cache, "no-store"),
        other => panic!("{other}"),
    }
    (status, cache)
}

async fn everyones(app: &TestApp, who: &Auth, media: &str) -> bool {
    let (status, cache) = load(app, who, media).await;
    status == StatusCode::OK && cache.starts_with("public")
}

async fn theirs_alone(app: &TestApp, who: &Auth, media: &str) -> bool {
    let (status, cache) = load(app, who, media).await;
    status == StatusCode::OK && cache.starts_with("private")
}

async fn refused(app: &TestApp, who: &Auth, media: &str) -> bool {
    load(app, who, media).await.0 == StatusCode::NOT_FOUND
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_pages_and_a_sections_cover_load_for_everyone_who_may_open_it(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let ana = app.member("ana").await;
    let (own, shared) = (upload(&app, &boss).await, upload(&app, &boss).await);
    section(&app, &boss, "harbour", Some(&shared)).await;
    let boats = json!({ "uri": "/boats", "layout": "single", "section": "harbour", "cover_media_id": own, "blocks": [] });
    page(&app, &boss, boats).await;
    let piers = json!({ "uri": "/piers", "layout": "single", "section": "harbour", "blocks": [] });
    page(&app, &boss, piers).await;

    for (path, media) in [("/boats", &own), ("/piers", &shared)] {
        for who in [&Auth::None, &ana.auth] {
            let cover = cover_of(&app, who, path).await;
            assert_eq!(cover, format!("/api/v1/images/{media}"));
            assert!(everyones(&app, who, media).await, "{path}");
        }
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_limited_pages_cover_loads_for_its_roles_alone(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let (ana, mod_) = (app.member("ana").await, app.member("mod").await);
    app.grant(&mod_, "moderator").await;
    let (members, staff, shared) = (
        upload(&app, &boss).await,
        upload(&app, &boss).await,
        upload(&app, &boss).await,
    );
    let limited = |uri: &str, role: &str, cover: Option<&str>| {
        json!({
            "uri": uri, "layout": "single", "visible_to": [role], "section": "harbour",
            "cover_media_id": cover, "blocks": [],
        })
    };
    section(&app, &boss, "harbour", Some(&shared)).await;
    page(&app, &boss, limited("/crew", "member", Some(&members))).await;
    page(&app, &boss, limited("/bridge", "moderator", Some(&staff))).await;
    let hold = page(&app, &boss, limited("/hold", "moderator", None)).await;

    assert!(refused(&app, &Auth::None, &members).await);
    for who in [&ana.auth, &mod_.auth] {
        assert!(theirs_alone(&app, who, &members).await);
    }
    // The page's own, and its section's through the one page that shows it.
    for (path, media) in [("/bridge", &staff), ("/hold", &shared)] {
        assert_eq!(
            cover_of(&app, &mod_.auth, path).await,
            format!("/api/v1/images/{media}")
        );
        assert!(refused(&app, &Auth::None, media).await, "{path}");
        assert!(refused(&app, &ana.auth, media).await, "{path}");
        assert!(theirs_alone(&app, &mod_.auth, media).await, "{path}");
    }

    // The web app's pictures ask with the session's cookie.
    for (name, loads) in [("ana", false), ("mod", true)] {
        let cookie = web_session(&app, name).await;
        let (reply, headers) = app
            .call_with(
                Method::GET,
                &format!("/api/v1/images/{staff}"),
                &Auth::None,
                None,
                &[("cookie", &cookie)],
            )
            .await;
        let (status, cache) = if loads {
            (StatusCode::OK, "private, max-age=3600")
        } else {
            (StatusCode::NOT_FOUND, "no-store")
        };
        assert_eq!(reply.status, status, "{name}");
        assert_eq!(headers["cache-control"], cache, "{name}");
    }

    // Nor while its copies are being made, when one is made for a request.
    let fresh = just_uploaded(&app, &boss).await;
    page(&app, &boss, limited("/brig", "moderator", Some(&fresh))).await;
    for who in [&Auth::None, &ana.auth] {
        assert!(refused(&app, who, &fresh).await);
    }

    // A change of who may open the page is a change of who may load it.
    let opened = app
        .put(&hold, &boss.auth, limited("/hold", "member", None))
        .await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    assert!(theirs_alone(&app, &ana.auth, &shared).await);
    assert!(refused(&app, &Auth::None, &shared).await);
}

/// Studio shows an admin the cover of a page that isn't for them, and of a
/// section that has no page yet; other staff and the uploader's own standing
/// without Studio don't.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_shows_every_cover_to_who_changes_pages(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let (ana, mod_) = (app.member("ana").await, app.member("mod").await);
    app.grant(&mod_, "moderator").await;
    let (spare, guests) = (upload(&app, &boss).await, upload(&app, &boss).await);
    section(&app, &boss, "harbour", Some(&spare)).await;
    let landing = json!({ "uri": "/ashore", "layout": "single", "visible_to": ["guest"], "cover_media_id": guests, "blocks": [] });
    page(&app, &boss, landing).await;

    for who in [&Auth::None, &ana.auth, &mod_.auth] {
        assert!(refused(&app, who, &spare).await);
        assert!(everyones(&app, who, &guests).await);
    }
    assert!(theirs_alone(&app, &boss.auth, &spare).await);

    // Studio asks for two-factor authentication here: so does its picture.
    app.state()
        .settings()
        .update(app.state().db(), StudioSettings::default())
        .await
        .unwrap();
    assert!(refused(&app, &boss.auth, &spare).await);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_upload_that_isnt_a_cover_never_loads(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let (cover, loose, face) = (
        upload(&app, &boss).await,
        upload(&app, &boss).await,
        upload(&app, &boss).await,
    );
    let harbour = |cover: Option<&str>, roles: Option<&str>| {
        json!({
            "uri": "/harbour", "layout": "single", "cover_media_id": cover,
            "visible_to": roles.map(|r| [r]), "blocks": [],
        })
    };
    let uri = page(&app, &boss, harbour(Some(&cover), None)).await;
    let save = async |body: Value| {
        let saved = app.put(&uri, &boss.auth, body).await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    };
    assert!(everyones(&app, &Auth::None, &cover).await);
    for who in [&Auth::None, &boss.auth] {
        assert!(refused(&app, who, &loose).await, "nothing shows it");
        assert!(refused(&app, who, "1").await, "there is none");
    }

    save(harbour(None, None)).await;
    for who in [&Auth::None, &boss.auth] {
        assert!(refused(&app, who, &cover).await, "it was taken off");
    }

    // A profile's picture stays everyone's, on a limited page too.
    let set = app
        .put(
            &format!("/api/v1/profiles/{}/avatar", boss.profile_id),
            &boss.auth,
            json!({ "media_id": face }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    save(harbour(Some(&face), Some("moderator"))).await;
    assert!(everyones(&app, &Auth::None, &face).await);
}
