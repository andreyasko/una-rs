//! Profile pictures and branding answer their writes with what they wrote
//! while the replica `database.read_url` names is behind the primary.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;

use axum::http::StatusCode;
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Auth, Member, Replica, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Replica) {
    let (app, replica) = TestApp::with_replica(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_media::MediaModule),
        ],
        |_| {},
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
    (app, replica)
}

async fn upload(app: &TestApp, who: &Member) -> String {
    let image = RgbImage::from_pixel(64, 64, Rgb([30, 60, 90]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .unwrap();
    let reply = app.upload(&who.auth, "picture.png", &bytes).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profile_pictures_answer_with_what_they_set_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let (avatar, cover) = (upload(&app, &ana).await, upload(&app, &ana).await);
    let profile = format!("/api/v1/profiles/{}", ana.profile_id);

    replica.hold().await;
    let set = app
        .put(
            &format!("{profile}/avatar"),
            &ana.auth,
            json!({ "media_id": avatar }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    assert_eq!(set.body["avatar"], format!("/api/v1/images/{avatar}"));
    let set = app
        .put(
            &format!("{profile}/cover"),
            &ana.auth,
            json!({ "media_id": cover }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    assert_eq!(set.body["avatar"], format!("/api/v1/images/{avatar}"));
    assert_eq!(set.body["cover"], format!("/api/v1/images/{cover}"));

    replica.catch_up().await;
    replica.hold().await;
    let cleared = app.delete(&format!("{profile}/avatar"), &ana.auth).await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.body);
    assert_eq!(cleared.body["avatar"], json!(null));
    assert_eq!(cleared.body["cover"], format!("/api/v1/images/{cover}"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn branding_answers_with_the_slot_set_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let logo = upload(&app, &boss).await;

    replica.hold().await;
    let branded = app
        .put(
            "/api/v1/admin/branding/logo",
            &boss.auth,
            json!({ "media_id": logo }),
        )
        .await;
    assert_eq!(branded.status, StatusCode::OK, "{}", branded.body);
    assert_eq!(
        branded.body["images"]["logo"],
        format!("/api/v1/images/{logo}")
    );
    // Reads still go to the replica.
    assert_eq!(
        app.get("/api/v1/branding", &Auth::None).await.body["images"],
        json!({})
    );
}
