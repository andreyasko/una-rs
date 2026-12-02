//! Polls, link previews and the spam check in feeds.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Auth, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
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
            Arc::new(una_admin::AdminModule),
            Arc::new(una_layout::LayoutModule),
        ],
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn feed_posts_carry_polls(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let poll = json!({ "question": "Lunch?", "options": ["Soup", "Salad", "Both"] });

    // A poll needs no text, but must be valid.
    let bad = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "poll": { "question": "Lunch?", "options": ["Soup"] } }),
        )
        .await;
    assert_eq!(bad.body["errors"][0]["field"], "poll.options");
    // Every rule the body breaks comes back in one answer.
    let eleven: Vec<String> = (1..=11).map(|n| n.to_string()).collect();
    let both = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "media_ids": eleven, "poll": { "question": " ", "options": ["Soup"] } }),
        )
        .await;
    assert_eq!(
        both.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        both.body
    );
    let fields: Vec<&str> = both.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["media_ids", "poll.question", "poll.options"]);
    let posted = app
        .post("/api/v1/feed-posts", &ana.auth, json!({ "poll": poll }))
        .await;
    assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.body);
    let poll_id = posted.body["object"]["poll"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let soup = posted.body["object"]["poll"]["options"][0]["id"].clone();
    app.put(
        &format!("/api/v1/polls/{poll_id}/vote"),
        &bob.auth,
        json!({ "option_id": soup }),
    )
    .await;

    app.kernel.run_pending().await.unwrap();
    let feed = app
        .get(
            &format!("/api/v1/profiles/{}/timeline", ana.profile_id),
            &bob.auth,
        )
        .await;
    let item = &feed.body["items"][0]["object"];
    assert_eq!(item["poll"]["question"], "Lunch?");
    assert_eq!(item["poll"]["voters"], 1);
    assert_eq!(item["poll"]["viewer"]["voted"], soup);
    assert_eq!(item["links"], json!([]));

    // Each feed post has a page, with its comments.
    let id = posted.body["object"]["id"].as_str().unwrap();
    let page = app
        .get(
            &format!("/api/v1/layout/resolve?path=/feed-posts/{id}"),
            &bob.auth,
        )
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let blocks = page.body["cells"][0]["blocks"].as_array().unwrap();
    assert_eq!(blocks[0]["kind"], "timeline.feed_post");
    assert_eq!(blocks[0]["data"]["object"]["poll"]["question"], "Lunch?");
    assert_eq!(blocks[1]["kind"], "social.comments");

    // Posts and discussions take one too.
    let post = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "Poll post", "body_html": "<p>Vote below.</p>", "poll": poll }),
        )
        .await;
    assert_eq!(post.status, StatusCode::CREATED, "{}", post.body);
    assert_eq!(post.body["poll"]["options"].as_array().unwrap().len(), 3);
    let discussion = app
        .post(
            "/api/v1/discussions",
            &ana.auth,
            json!({ "title": "Which?", "body_html": "<p>Pick one.</p>", "poll": poll }),
        )
        .await;
    assert_eq!(
        discussion.status,
        StatusCode::CREATED,
        "{}",
        discussion.body
    );
    assert_eq!(discussion.body["poll"]["question"], "Lunch?");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn held_posts_reach_feeds_once_approved(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&boss, "moderator").await;
    app.post(
        &format!("/api/v1/profiles/{}/follow", ana.profile_id),
        &bob.auth,
        json!({}),
    )
    .await;

    // A new account's post full of links waits for a moderator.
    let body = "<p>https://a.example/1 https://b.example/2 https://c.example/3</p>";
    let post = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "Deals", "body_html": body }),
        )
        .await;
    assert_eq!(post.status, StatusCode::CREATED, "{}", post.body);
    assert_eq!(post.body["moderation"], "pending");
    let id = post.body["id"].as_str().unwrap();
    app.kernel.run_pending().await.unwrap();
    let home = app.get("/api/v1/feeds/home", &bob.auth).await;
    assert!(home.body["items"].as_array().unwrap().is_empty());
    assert_eq!(
        app.get(&format!("/api/v1/posts/{id}"), &bob.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Approving it in the shared queue announces it like any post.
    let decided = app
        .post(
            &format!("/api/v1/moderation/content/{id}"),
            &boss.auth,
            json!({ "decision": "approve" }),
        )
        .await;
    assert_eq!(decided.status, StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
    let home = app.get("/api/v1/feeds/home", &bob.auth).await;
    assert_eq!(home.body["items"][0]["object"]["id"], id);
    assert_eq!(
        app.get(&format!("/api/v1/posts/{id}"), &Auth::None)
            .await
            .status,
        StatusCode::OK
    );

    // A held feed post stays off feeds too, and an edit into spam takes a
    // published one back to review.
    let fine = app
        .post(
            "/api/v1/feed-posts",
            &bob.auth,
            json!({ "body_html": "<p>Hello there</p>" }),
        )
        .await;
    let fine_id = fine.body["object"]["id"].as_str().unwrap();
    let edited = app
        .patch(
            &format!("/api/v1/feed-posts/{fine_id}"),
            &bob.auth,
            json!({ "body_html": body }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(
        app.get(&format!("/api/v1/feed-posts/{fine_id}"), &ana.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let queue = app.get("/api/v1/moderation/pending", &boss.auth).await;
    assert_eq!(queue.body["items"][0]["id"], fine_id);
}
