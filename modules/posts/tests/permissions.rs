//! What staff see and do comes from permissions they hold by default, not
//! from their role's name: an override takes each power away, from
//! moderators and from admins alike (docs/access-model.md, A2).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_acl::{Acl, Grant, RoleSet, StorageLimits};
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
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
    .await
}

async fn post(app: &TestApp, author: &Member, body: Value) -> String {
    let reply = app.post("/api/v1/posts", &author.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// Takes `permission` from `role` as an admin's override would.
async fn deny(app: &TestApp, role: &str, permission: &str) {
    app.state()
        .ext::<Acl>()
        .set_grant(
            app.state().db(),
            role,
            permission,
            Some(Grant {
                allowed: false,
                quota: None,
            }),
        )
        .await
        .unwrap();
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
async fn taking_view_any_hides_private_items_from_staff(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moderator, admin) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
        app.member("boss").await,
    );
    app.grant(&moderator, "moderator").await;
    app.grant(&admin, "admin").await;
    let id = post(
        &app,
        &ana,
        json!({ "title": "Diary", "body_html": "<p>mine</p>", "audience": "private" }),
    )
    .await;
    let uri = format!("/api/v1/posts/{id}");
    let list = format!("/api/v1/posts?author={}", ana.profile_id);

    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::NOT_FOUND);
    for staff in [&moderator, &admin] {
        assert_eq!(app.get(&uri, &staff.auth).await.status, StatusCode::OK);
        assert_eq!(titles(&app.get(&list, &staff.auth).await.body), ["Diary"]);
    }

    deny(&app, "moderator", una_content::permissions::VIEW_ANY).await;
    assert_eq!(
        app.get(&uri, &moderator.auth).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        titles(&app.get(&list, &moderator.auth).await.body),
        Vec::<String>::new()
    );
    assert_eq!(
        app.get(&uri, &admin.auth).await.status,
        StatusCode::OK,
        "admins keep what they hold by default"
    );

    // No bypass for admins either: an override counts for them too. The
    // admin API refuses one for now (`admin_holds_everything`), so it is
    // made here as a site's data could hold it.
    deny(&app, "admin", una_content::permissions::VIEW_ANY).await;
    assert_eq!(
        app.get(&uri, &admin.auth).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(app.get(&uri, &ana.auth).await.status, StatusCode::OK);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn taking_reveal_anonymous_hides_authors_from_staff(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moderator) = (app.member("ana").await, app.member("moe").await);
    app.grant(&moderator, "moderator").await;
    let id = post(
        &app,
        &ana,
        json!({ "title": "Secret", "body_html": "<p>shh</p>", "anonymous": true }),
    )
    .await;
    let uri = format!("/api/v1/posts/{id}");
    assert_eq!(
        app.get(&uri, &moderator.auth).await.body["author"]["handle"],
        "ana"
    );

    deny(
        &app,
        "moderator",
        una_content::permissions::REVEAL_ANONYMOUS,
    )
    .await;
    let seen = app.get(&uri, &moderator.auth).await.body;
    assert_eq!(
        (seen["author"].clone(), seen["anonymous"].as_bool()),
        (Value::Null, Some(true)),
        "{seen}"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn taking_view_inactive_hides_pending_profiles_from_staff(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moderator) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moderator, "moderator").await;
    sqlx::query("UPDATE profiles SET status = 'pending' WHERE id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let uri = format!("/api/v1/profiles/{}", ana.profile_id);
    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get(&uri, &moderator.auth).await.status, StatusCode::OK);

    deny(
        &app,
        "moderator",
        una_identity::permissions::PROFILES_VIEW_INACTIVE,
    )
    .await;
    assert_eq!(
        app.get(&uri, &moderator.auth).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn taking_block_exempt_lets_members_block_staff(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moderator) = (app.member("ana").await, app.member("moe").await);
    app.grant(&moderator, "moderator").await;
    let uri = format!("/api/v1/profiles/{}/block", moderator.profile_id);
    let refused = app.post(&uri, &ana.auth, json!({})).await;
    assert_eq!(
        (refused.status, refused.code()),
        (StatusCode::FORBIDDEN, Some("staff_profile"))
    );

    deny(&app, "moderator", una_graph::BLOCK_EXEMPT).await;
    let blocked = app.post(&uri, &ana.auth, json!({})).await;
    assert_eq!(blocked.status, StatusCode::NO_CONTENT, "{}", blocked.body);
    let guest = app.post(&uri, &Auth::None, json!({})).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_storage_limits_are_their_roles_data(pool: PgPool) {
    let app = app(&pool).await;
    let acl = app.state().ext::<Acl>();
    let admin = RoleSet::from_names(["admin".to_owned(), "member".to_owned()]);
    assert_eq!(acl.storage_limits(&admin), StorageLimits::default());

    // Limits on both of an admin's roles apply, the most generous winning.
    let limited = StorageLimits {
        bytes: Some(1_000),
        files: Some(10),
        max_file_bytes: Some(100),
    };
    sqlx::query(
        "UPDATE roles SET storage_bytes = $1, storage_files = $2, max_file_bytes = $3
         WHERE key IN ('admin', 'member')",
    )
    .bind(limited.bytes)
    .bind(limited.files)
    .bind(limited.max_file_bytes)
    .execute(&pool)
    .await
    .unwrap();
    acl.reload(app.state().db()).await.unwrap();
    assert_eq!(acl.storage_limits(&admin), limited);
}
