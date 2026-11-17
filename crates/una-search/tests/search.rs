#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_search::SearchModule),
        ],
    )
    .await
}

async fn note(app: &TestApp, author: &Member, audience: Audience, text: &str) -> Id {
    let id = app.state().new_id().unwrap();
    let mut tx = app.state().db().rw().begin().await.unwrap();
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
    una_content::insert(&mut tx, id, &new).await.unwrap();
    una_social::index_text(&mut tx, app.state(), id, author.profile_id, text)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    id
}

fn ids(body: &serde_json::Value) -> Vec<String> {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn finds_only_visible_content(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let public = note(&app, &ana, Audience::Public, "Tokio runtimes explained").await;
    let members = note(&app, &ana, Audience::Members, "Async Rust with tokio tasks").await;
    let private = note(&app, &ana, Audience::Private, "My tokio diary").await;
    note(&app, &ana, Audience::Public, "Gardening in spring").await;

    let guest = app
        .get("/api/v1/search/content?q=tokio", &Auth::None)
        .await
        .body;
    assert_eq!(ids(&guest), [public.to_string()]);
    let member = app
        .get("/api/v1/search/content?q=TOKIO", &bob.auth)
        .await
        .body;
    assert_eq!(ids(&member), [members.to_string(), public.to_string()]);
    let owner = app
        .get("/api/v1/search/content?q=tokio%20-diary", &ana.auth)
        .await
        .body;
    assert_eq!(ids(&owner), [members.to_string(), public.to_string()]);
    let all = app
        .get("/api/v1/search/content?q=tokio&limit=1", &ana.auth)
        .await
        .body;
    assert_eq!(ids(&all), [private.to_string()]);
    assert!(all["next_cursor"].is_string());
    assert_eq!(
        app.get("/api/v1/search/content?q=x", &Auth::None)
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // No words find nothing.
    for path in ["/api/v1/search/content", "/api/v1/search/content?q=%20"] {
        let none = app.get(path, &Auth::None).await;
        assert_eq!(none.status, StatusCode::OK, "{}", none.body);
        assert!(ids(&none.body).is_empty());
    }
    let none = app.get("/api/v1/search/profiles", &Auth::None).await;
    assert_eq!(none.body, json!([]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn hits_hide_anonymous_authors(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = app.state().new_id().unwrap();
    let mut tx = app.state().db().rw().begin().await.unwrap();
    let new = NewContent {
        kind: "note",
        author_id: ana.profile_id,
        anonymous: true,
        context_id: None,
        audience: Audience::Public,
        state: ContentState::Published,
        moderation: Moderation::Approved,
        publish_at: None,
        comments_enabled: true,
    };
    una_content::insert(&mut tx, id, &new).await.unwrap();
    una_social::index_text(
        &mut tx,
        app.state(),
        id,
        ana.profile_id,
        "A secret about tokio",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    note(&app, &ana, Audience::Public, "Signed tokio note").await;

    let author = |auth: &Auth| {
        let auth = auth.clone();
        let app = &app;
        async move {
            let body = app.get("/api/v1/search/content?q=secret", &auth).await.body;
            assert_eq!(ids(&body), [id.to_string()]);
            body["items"][0]["author"].clone()
        }
    };
    assert!(author(&Auth::None).await.is_null());
    assert!(author(&bob.auth).await.is_null());
    assert_eq!(author(&ana.auth).await["handle"], "ana");
    let signed = app
        .get("/api/v1/search/content?q=signed", &Auth::None)
        .await
        .body;
    assert_eq!(signed["items"][0]["author"]["handle"], "ana");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn finds_profiles_by_name_and_handle(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, _maria, bob) = (
        app.member("anabel").await,
        app.member("maria").await,
        app.member("bob").await,
    );
    let found = |body: serde_json::Value| -> Vec<String> {
        body.as_array()
            .unwrap()
            .iter()
            .map(|p| p["handle"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        found(
            app.get("/api/v1/search/profiles?q=ana", &Auth::None)
                .await
                .body
        ),
        ["anabel"]
    );
    assert_eq!(
        found(
            app.get("/api/v1/search/profiles?q=mar", &Auth::None)
                .await
                .body
        ),
        ["maria"]
    );
    assert!(
        found(
            app.get("/api/v1/search/profiles?q=%25%25", &Auth::None)
                .await
                .body
        )
        .is_empty(),
        "wildcards are literal"
    );

    app.post(
        &format!("/api/v1/profiles/{}/block", ana.profile_id),
        &bob.auth,
        json!({}),
    )
    .await;
    assert!(
        found(
            app.get("/api/v1/search/profiles?q=ana", &bob.auth)
                .await
                .body
        )
        .is_empty()
    );
}

/// Profile search finds what the viewer may be shown, by name and picture:
/// a guest only public profiles; anyone signed in all but the private
/// ones, and their own; staff who may edit any profile, all of them. A
/// friend finds no more than anyone signed in: the page is where a
/// profile opens.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profiles_are_found_by_who_asks(pool: PgPool) {
    let app = app(&pool).await;
    let mut owners = Vec::new();
    for audience in ["public", "members", "followers", "friends", "private"] {
        let who = app.member(&format!("sam_{audience}")).await;
        let reply = app
            .patch(
                &format!("/api/v1/profiles/{}", who.profile_id),
                &who.auth,
                json!({ "about": "Sails.", "visible_to": audience }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        owners.push(who);
    }
    let staff = app.member("staff").await;
    app.grant(&staff, "moderator").await;
    let found = |body: serde_json::Value| -> Vec<String> {
        let mut handles: Vec<String> = body
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                let public = p["visible_to"] == "public";
                assert_eq!(p["restricted"], !public, "{p}");
                assert_eq!(p["about"], if public { "Sails." } else { "" }, "{p}");
                p["handle"].as_str().unwrap().to_owned()
            })
            .collect();
        handles.sort();
        handles
    };
    let uri = "/api/v1/search/profiles?q=sam_";
    assert_eq!(found(app.get(uri, &Auth::None).await.body), ["sam_public"]);
    let signed_in = ["sam_followers", "sam_friends", "sam_members", "sam_public"];
    assert_eq!(found(app.get(uri, &owners[0].auth).await.body), signed_in);
    let everyone = [
        "sam_followers",
        "sam_friends",
        "sam_members",
        "sam_private",
        "sam_public",
    ];
    assert_eq!(
        found(app.get(uri, &owners[4].auth).await.body),
        everyone,
        "one's own"
    );
    assert_eq!(found(app.get(uri, &staff.auth).await.body), everyone);
}
