//! Prebuilt item documents: built once, kept in the database and in memory,
//! and replaced as soon as their item changes, with no notification needed.
//! What's live (counts, votes, the viewer's state) never comes from them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, TestApp};

fn modules() -> Vec<Arc<dyn una_kernel::Module>> {
    vec![
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_notify::NotifyModule),
        Arc::new(una_groups::GroupsModule),
        Arc::new(una_posts::PostsModule),
        Arc::new(una_discussions::DiscussionsModule),
        Arc::new(una_timeline::TimelineModule),
    ]
}

async fn first(app: &TestApp, auth: &Auth) -> Value {
    let page = app.get("/api/v1/feeds/public", auth).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    page.body["items"][0]["object"].clone()
}

/// `(version, built)` of an item's kept document.
async fn kept(pool: &PgPool, id: &str) -> Option<(i64, Option<i64>)> {
    sqlx::query_as("SELECT version, built FROM content_docs WHERE content_id = $1")
        .bind(id.parse::<i64>().unwrap())
        .fetch_optional(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn documents_are_kept_until_their_item_changes(pool: PgPool) {
    // Kept in memory for a minute, and no listener: only versions can tell
    // this server that an item changed.
    let app = TestApp::with_config(&pool, modules(), |config| {
        config.cache.items_seconds = 60;
    })
    .await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let said = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({
                "body_html": "<p>Lunch?</p>",
                "poll": { "question": "Where?", "options": ["Here", "There"], "hidden_results": true },
            }),
        )
        .await;
    assert_eq!(said.status, StatusCode::CREATED, "{}", said.body);
    let post = said.body["object"]["id"].as_str().unwrap().to_owned();
    app.kernel.run_pending().await.unwrap();
    // Built ahead of the first reader, at the version creating it left
    // (adding the poll counted as a change).
    let (created, built) = kept(&pool, &post).await.unwrap();
    assert_eq!(built, Some(created));

    let seen = first(&app, &Auth::None).await;
    assert_eq!(seen["card"]["text"], "Lunch?");
    assert_eq!(seen["poll"]["question"], "Where?");
    assert_eq!(seen["poll"]["results_visible"], false);
    assert!(seen["poll"]["options"][0]["votes"].is_null());
    assert!(seen["viewer"].is_null());

    // Votes are live and don't touch the document.
    let poll = seen["poll"]["id"].as_str().unwrap().to_owned();
    let option = seen["poll"]["options"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let voted = app
        .put(
            &format!("/api/v1/polls/{poll}/vote"),
            &bob.auth,
            json!({ "option_id": option }),
        )
        .await;
    assert!(voted.status.is_success(), "{}", voted.body);
    assert_eq!(kept(&pool, &post).await, Some((created, Some(created))));
    let bobs = first(&app, &bob.auth).await;
    assert_eq!(bobs["poll"]["results_visible"], true);
    assert_eq!(bobs["poll"]["options"][1]["votes"], 1);
    assert_eq!(
        bobs["poll"]["viewer"]["voted"].as_str(),
        Some(option.as_str())
    );
    assert_eq!(bobs["poll"]["viewer"]["can_vote"], false);
    let guests = first(&app, &Auth::None).await;
    assert_eq!(guests["poll"]["voters"], 1);
    assert!(guests["poll"]["options"][1]["votes"].is_null());

    // An edit gives the item a new version in its own transaction, so the
    // next page shows it at once, from this server's memory or any other.
    let edited = app
        .patch(
            &format!("/api/v1/feed-posts/{post}"),
            &ana.auth,
            json!({ "body_html": "<p>Lunch at noon?</p>" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    let (version, _) = kept(&pool, &post).await.unwrap();
    assert!(version > created);
    assert_eq!(
        first(&app, &bob.auth).await["card"]["text"],
        "Lunch at noon?"
    );
    assert_eq!(kept(&pool, &post).await, Some((version, Some(version))));

    // A document built for an older version is never used.
    sqlx::query("UPDATE content_docs SET doc = jsonb_set(doc, '{text}', '\"Stale\"')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("SELECT content_docs_stale(ARRAY[$1::bigint])")
        .bind(post.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        first(&app, &Auth::None).await["card"]["text"],
        "Lunch at noon?"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_cached_viewer_context_follows_memberships(pool: PgPool) {
    let app = TestApp::with_config(&pool, modules(), |config| {
        config.cache.sessions_seconds = 60;
        config.cache.items_seconds = 60;
    })
    .await;
    let live = app.listen().await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let group = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Club", "visibility": "closed" }),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let said = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Members only</p>", "context_id": group }),
        )
        .await;
    assert_eq!(said.status, StatusCode::CREATED, "{}", said.body);
    app.kernel.run_pending().await.unwrap();
    live.settle().await;
    let club = format!("/api/v1/profiles/{group}/timeline");
    let count = |auth: Auth| {
        let app = &app;
        let club = club.clone();
        async move {
            app.get(&club, &auth).await.body["items"]
                .as_array()
                .map_or(0, Vec::len)
        }
    };
    // Outsiders and guests see nothing, and bob's context is now cached.
    assert_eq!(count(bob.auth.clone()).await, 0);
    assert_eq!(count(Auth::None).await, 0);

    let joined = app
        .post(
            &format!("/api/v1/groups/{group}/membership"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert!(joined.status.is_success(), "{}", joined.body);
    assert!(
        live.until(|| async { count(bob.auth.clone()).await == 1 })
            .await
    );
    // A member who doesn't moderate gets no delete on someone else's post.
    let page = app.get(&club, &bob.auth).await.body;
    assert_eq!(page["items"][0]["object"]["viewer"]["can_delete"], false);

    let left = app
        .delete(&format!("/api/v1/groups/{group}/membership"), &bob.auth)
        .await;
    assert!(left.status.is_success(), "{}", left.body);
    assert!(
        live.until(|| async { count(bob.auth.clone()).await == 0 })
            .await
    );
}
