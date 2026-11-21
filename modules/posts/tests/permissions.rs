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

    // Admins too.
    let admin = app.member("boss").await;
    app.grant(&admin, "admin").await;
    assert_eq!(
        app.get(&uri, &admin.auth).await.body["author"]["handle"],
        "ana"
    );
    deny(&app, "admin", una_content::permissions::REVEAL_ANONYMOUS).await;
    assert_eq!(app.get(&uri, &admin.auth).await.body["author"], Value::Null);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn granting_reveal_anonymous_to_guests_shows_them_authors(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = post(
        &app,
        &ana,
        json!({ "title": "Secret", "body_html": "<p>shh</p>", "anonymous": true }),
    )
    .await;
    let uri = format!("/api/v1/posts/{id}");
    assert_eq!(app.get(&uri, &Auth::None).await.body["author"], Value::Null);
    app.state()
        .ext::<Acl>()
        .set_grant(
            app.state().db(),
            "guest",
            una_content::permissions::REVEAL_ANONYMOUS,
            Some(Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
    assert_eq!(
        app.get(&uri, &Auth::None).await.body["author"]["handle"],
        "ana"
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
async fn block_exempt_counts_roles_given_by_standing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let uri = format!("/api/v1/profiles/{}/block", bob.profile_id);
    app.state()
        .ext::<Acl>()
        .set_grant(
            app.state().db(),
            "member",
            una_graph::BLOCK_EXEMPT,
            Some(Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
    let refused = app.post(&uri, &ana.auth, json!({})).await;
    assert_eq!(
        (refused.status, refused.code()),
        (StatusCode::FORBIDDEN, Some("staff_profile"))
    );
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

/// A moderator and an admin, as `(moderator, admin)`.
async fn staff(app: &TestApp) -> (Member, Member) {
    let (moderator, admin) = (app.member("moe").await, app.member("boss").await);
    app.grant(&moderator, "moderator").await;
    app.grant(&admin, "admin").await;
    (moderator, admin)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn taking_view_picks_hides_whom_items_are_for(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (moderator, admin) = staff(&app).await;
    let id = post(
        &app,
        &ana,
        json!({ "title": "For a few", "body_html": "<p>some</p>", "audience": "selected",
                "selected_profiles": [], "selected_roles": ["premium"] }),
    )
    .await;
    let uri = format!("/api/v1/posts/{id}");
    for who in [&moderator, &admin] {
        let seen = app.get(&uri, &who.auth).await.body;
        assert_eq!(seen["selected"]["roles"], json!(["premium"]), "{seen}");
    }

    for role in ["moderator", "admin"] {
        deny(&app, role, una_content::permissions::VIEW_PICKS).await;
    }
    for who in [&moderator, &admin] {
        let seen = app.get(&uri, &who.auth).await;
        assert_eq!(seen.status, StatusCode::OK, "they still see the item");
        assert_eq!(seen.body["selected"], Value::Null, "{}", seen.body);
    }
    assert_eq!(
        app.get(&uri, &ana.auth).await.body["selected"]["roles"],
        json!(["premium"])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn taking_view_hidden_results_hides_poll_counts(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let (moderator, admin) = staff(&app).await;
    let id = post(
        &app,
        &ana,
        json!({ "title": "Vote", "body_html": "<p>?</p>" }),
    )
    .await;
    let poll = app
        .post(
            &format!("/api/v1/content/{id}/poll"),
            &ana.auth,
            json!({ "question": "Tea or coffee?", "options": ["Tea", "Coffee"], "hidden_results": true }),
        )
        .await;
    assert_eq!(poll.status, StatusCode::CREATED, "{}", poll.body);
    let uri = format!("/api/v1/polls/{}", poll.body["id"].as_str().unwrap());
    assert_eq!(
        app.get(&uri, &bob.auth).await.body["results_visible"],
        false
    );
    for who in [&moderator, &admin] {
        let seen = app.get(&uri, &who.auth).await.body;
        assert_eq!(
            (
                seen["results_visible"].clone(),
                seen["options"][0]["votes"].clone()
            ),
            (json!(true), json!(0)),
            "{seen}"
        );
    }

    for role in ["moderator", "admin"] {
        deny(&app, role, una_social::permissions::VIEW_HIDDEN_RESULTS).await;
    }
    for who in [&moderator, &admin] {
        let seen = app.get(&uri, &who.auth).await.body;
        assert_eq!(seen["results_visible"], false, "{seen}");
        assert!(seen["options"][0]["votes"].is_null(), "{seen}");
    }
    assert_eq!(app.get(&uri, &ana.auth).await.body["results_visible"], true);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn taking_skip_spam_check_checks_staff_posts(pool: PgPool) {
    let app = app(&pool).await;
    let (moderator, admin) = staff(&app).await;
    let settings = una_social::SpamSettings {
        action: una_social::spam::Action::Refuse,
        blocked_words: vec!["cheap pills".into()],
        ..una_social::SpamSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    let spam = json!({ "title": "Offer", "body_html": "<p>Buy cheap pills</p>" });
    for who in [&moderator, &admin] {
        post(&app, who, spam.clone()).await;
    }

    for role in ["moderator", "admin"] {
        deny(&app, role, una_social::permissions::SKIP_SPAM_CHECK).await;
    }
    for who in [&moderator, &admin] {
        let refused = app.post("/api/v1/posts", &who.auth, spam.clone()).await;
        assert_eq!(
            (refused.status, refused.code()),
            (StatusCode::FORBIDDEN, Some("spam")),
            "{}",
            refused.body
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn taking_moderate_stops_deleting_others_polls(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (moderator, admin) = staff(&app).await;
    let mut polls = Vec::new();
    for title in ["One", "Two"] {
        let id = post(
            &app,
            &ana,
            json!({ "title": title, "body_html": "<p>?</p>" }),
        )
        .await;
        let poll = app
            .post(
                &format!("/api/v1/content/{id}/poll"),
                &ana.auth,
                json!({ "question": "Yes?", "options": ["Yes", "No"] }),
            )
            .await;
        assert_eq!(poll.status, StatusCode::CREATED, "{}", poll.body);
        polls.push(format!(
            "/api/v1/polls/{}",
            poll.body["id"].as_str().unwrap()
        ));
    }

    deny(&app, "moderator", una_social::permissions::MODERATE).await;
    assert_eq!(
        app.delete(&polls[0], &moderator.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.delete(&polls[0], &admin.auth).await.status,
        StatusCode::NO_CONTENT
    );
    deny(&app, "admin", una_social::permissions::MODERATE).await;
    assert_eq!(
        app.delete(&polls[1], &admin.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.delete(&polls[1], &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
}
