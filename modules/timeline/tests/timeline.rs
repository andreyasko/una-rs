#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderValue, StatusCode};
use futures::StreamExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_util::sync::CancellationToken;
use una_kernel::{Job, Roles};
use una_testkit::{Auth, Member, TestApp, meanwhile};

async fn app(pool: &PgPool) -> TestApp {
    app_with(pool, |_| {}).await
}

async fn app_with(pool: &PgPool, configure: impl FnOnce(&mut una_kernel::Config)) -> TestApp {
    TestApp::with_config(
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
        ],
        configure,
    )
    .await
}

/// Writes a feed post and returns its activity.
async fn say(app: &TestApp, who: &Member, body: Value) -> Value {
    let reply = app.post("/api/v1/feed-posts", &who.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body
}

fn text(body: &str) -> Value {
    json!({ "body_html": format!("<p>{body}</p>") })
}

async fn follow(app: &TestApp, who: &Member, whom: &Member) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/follow", whom.profile_id),
            &who.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

/// Each activity as `verb:text-or-title`, after background jobs ran.
async fn feed(app: &TestApp, who: &Auth, path: &str) -> Vec<String> {
    app.kernel.run_pending().await.unwrap();
    let reply = app.get(&format!("/api/v1/{path}"), who).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    labels(&reply.body)
}

fn labels(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            let card = &a["object"]["card"];
            let what = card["title"]
                .as_str()
                .unwrap_or_else(|| card["text"].as_str().unwrap());
            format!("{}:{what}", a["verb"].as_str().unwrap())
        })
        .collect()
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn activities_come_from_every_kind(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "A post", "body_html": "<p>long</p>" }),
        )
        .await;
    assert_eq!(post.status, StatusCode::CREATED);
    let discussion = app
        .post(
            "/api/v1/discussions",
            &ana.auth,
            json!({ "title": "A question", "body_html": "<p>?</p>" }),
        )
        .await;
    assert_eq!(discussion.status, StatusCode::CREATED);
    let said = say(&app, &ana, text("Hello")).await;
    assert_eq!(said["object"]["card"]["body_html"], "<p>Hello</p>");
    assert_eq!(said["actor"]["handle"], "ana");
    let draft = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "Draft", "body_html": "<p>x</p>", "status": "draft" }),
        )
        .await;
    assert_eq!(draft.status, StatusCode::CREATED);

    let mine = format!("profiles/{}/timeline", ana.profile_id);
    let expected = strings(&["posted:Hello", "posted:A question", "posted:A post"]);
    assert_eq!(feed(&app, &Auth::None, &mine).await, expected);
    assert_eq!(feed(&app, &bob.auth, "feeds/public").await, expected);
    // Retried events don't post twice.
    let ana_said = feed(&app, &ana.auth, "feeds/home").await;
    assert_eq!(ana_said, expected);

    let path = format!(
        "/api/v1/feed-posts/{}",
        said["object"]["id"].as_str().unwrap()
    );
    let edited = app.patch(&path, &ana.auth, text("Hello again")).await;
    assert_eq!(edited.body["object"]["card"]["text"], "Hello again");
    assert_eq!(
        app.patch(&path, &bob.auth, text("Mine")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.delete(&path, &bob.auth).await.code(),
        Some("permission_denied")
    );
    assert_eq!(
        app.delete(&path, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        feed(&app, &Auth::None, &mine).await,
        strings(&["posted:A question", "posted:A post"])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn anonymous_posts_hide_their_author(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    follow(&app, &bob, &ana).await;
    let reply = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "Secret", "body_html": "<p>x</p>", "anonymous": true }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);

    // Not on ana's timeline, not in her followers' homes.
    let mine = format!("profiles/{}/timeline", ana.profile_id);
    assert!(feed(&app, &bob.auth, &mine).await.is_empty());
    assert!(feed(&app, &bob.auth, "feeds/home").await.is_empty());
    let public = app.get("/api/v1/feeds/public", &bob.auth).await.body;
    assert_eq!(labels(&public), ["posted:Secret"]);
    let item = &public["items"][0];
    assert!(item["actor"].is_null() && item["object"]["author"].is_null());
    // Ana sees her own name on it.
    let own = app.get("/api/v1/feeds/public", &ana.auth).await.body;
    assert_eq!(own["items"][0]["actor"]["handle"], "ana");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn home_feeds_follow_the_graph(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    follow(&app, &bob, &ana).await;
    follow(&app, &cyd, &ana).await;
    say(&app, &ana, text("For everyone")).await;
    say(
        &app,
        &ana,
        json!({ "body_html": "<p>Friends only</p>", "audience": "friends" }),
    )
    .await;
    say(
        &app,
        &ana,
        json!({ "body_html": "<p>Diary</p>", "audience": "private" }),
    )
    .await;
    say(&app, &cyd, text("Cyd here")).await;

    assert_eq!(
        feed(&app, &bob.auth, "feeds/home").await,
        strings(&["posted:For everyone"])
    );
    assert_eq!(
        feed(&app, &ana.auth, "feeds/home").await,
        strings(&["posted:Diary", "posted:Friends only", "posted:For everyone"])
    );

    // Unfollowing empties the home feed; the timeline still shows.
    app.delete(
        &format!("/api/v1/profiles/{}/follow", ana.profile_id),
        &bob.auth,
    )
    .await;
    assert!(feed(&app, &bob.auth, "feeds/home").await.is_empty());
    assert_eq!(
        feed(
            &app,
            &bob.auth,
            &format!("profiles/{}/timeline", ana.profile_id)
        )
        .await,
        strings(&["posted:For everyone"])
    );

    // Muting keeps the follow but leaves the feeds; the timeline still shows.
    app.post(
        &format!("/api/v1/profiles/{}/mute", ana.profile_id),
        &cyd.auth,
        json!({}),
    )
    .await;
    assert_eq!(
        feed(&app, &cyd.auth, "feeds/home").await,
        strings(&["posted:Cyd here"])
    );
    assert_eq!(
        feed(&app, &cyd.auth, "feeds/public").await,
        strings(&["posted:Cyd here"])
    );
    assert_eq!(
        feed(
            &app,
            &cyd.auth,
            &format!("profiles/{}/timeline", ana.profile_id)
        )
        .await,
        strings(&["posted:For everyone"])
    );

    // Blocking takes everything out, both ways.
    let dan = app.member("dan").await;
    follow(&app, &dan, &ana).await;
    say(&app, &ana, text("Later")).await;
    assert_eq!(feed(&app, &dan.auth, "feeds/home").await.len(), 1);
    app.post(
        &format!("/api/v1/profiles/{}/block", dan.profile_id),
        &ana.auth,
        json!({}),
    )
    .await;
    assert!(feed(&app, &dan.auth, "feeds/home").await.is_empty());
    assert!(
        !feed(&app, &dan.auth, "feeds/public")
            .await
            .iter()
            .any(|l| l == "posted:Later")
    );

    assert_eq!(
        app.get("/api/v1/feeds/home", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn home_feed_pages_never_repeat(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    follow(&app, &bob, &ana).await;
    for i in 1..=7 {
        say(&app, &ana, text(&format!("n{i}"))).await;
    }
    app.kernel.run_pending().await.unwrap();
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..5 {
        let path = match &cursor {
            Some(c) => format!("/api/v1/feeds/home?limit=3&cursor={c}"),
            None => "/api/v1/feeds/home?limit=3".to_owned(),
        };
        let page = app.get(&path, &bob.auth).await.body;
        seen.extend(labels(&page));
        match page["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_owned()),
            None => break,
        }
    }
    let expected: Vec<String> = (1..=7).rev().map(|i| format!("posted:n{i}")).collect();
    assert_eq!(seen, expected);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn large_accounts_and_groups_are_read_on_demand(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    follow(&app, &bob, &ana).await;
    // Pretend ana is famous: her posts aren't copied into inboxes.
    sqlx::query("UPDATE profile_stats SET followers = 50000 WHERE profile_id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    say(&app, &ana, text("To the masses")).await;
    app.kernel.run_pending().await.unwrap();
    let inboxed: i64 = sqlx::query_scalar("SELECT count(*) FROM feed_inbox WHERE profile_id = $1")
        .bind(bob.profile_id.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(inboxed, 0);
    assert_eq!(
        feed(&app, &bob.auth, "feeds/home").await,
        strings(&["posted:To the masses"])
    );

    let group = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Huge", "visibility": "closed" }),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let cyd = app.member("cyd").await;
    app.post(
        &format!("/api/v1/groups/{group}/membership"),
        &cyd.auth,
        json!({}),
    )
    .await;
    sqlx::query("UPDATE groups SET member_count = 50000 WHERE id = $1")
        .bind(group.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    say(
        &app,
        &ana,
        json!({ "body_html": "<p>Members news</p>", "context_id": group }),
    )
    .await;
    assert_eq!(
        feed(&app, &cyd.auth, "feeds/home").await,
        strings(&["posted:Members news"])
    );
    // Bob follows ana but isn't a member: members-only news stays in the group.
    assert_eq!(
        feed(&app, &bob.auth, "feeds/home").await,
        strings(&["posted:To the masses"])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn group_activity_stays_with_members(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    follow(&app, &cyd, &ana).await;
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
    app.post(
        &format!("/api/v1/groups/{group}/membership"),
        &bob.auth,
        json!({}),
    )
    .await;
    let outsider = app
        .post(
            "/api/v1/feed-posts",
            &cyd.auth,
            json!({ "body_html": "<p>x</p>", "context_id": group }),
        )
        .await;
    assert_eq!(outsider.code(), Some("not_a_member"));
    let news = say(
        &app,
        &ana,
        json!({ "body_html": "<p>Club news</p>", "context_id": group }),
    )
    .await;
    assert_eq!(news["object"]["audience"], "context");
    assert_eq!(news["owner_id"].as_str(), Some(group.as_str()));

    assert_eq!(
        feed(&app, &bob.auth, "feeds/home").await,
        strings(&["posted:Club news"])
    );
    assert!(feed(&app, &cyd.auth, "feeds/home").await.is_empty());
    let club = format!("profiles/{group}/timeline");
    assert_eq!(
        feed(&app, &bob.auth, &club).await,
        strings(&["posted:Club news"])
    );
    assert!(feed(&app, &cyd.auth, &club).await.is_empty());
    // Nor does the author's own timeline show it to anyone else.
    let anas = format!("profiles/{}/timeline", ana.profile_id);
    assert_eq!(
        feed(&app, &bob.auth, &anas).await,
        strings(&["posted:Club news"])
    );
    assert!(feed(&app, &cyd.auth, &anas).await.is_empty());
    assert!(feed(&app, &Auth::None, &anas).await.is_empty());

    // The group's owner moderates its posts.
    let bobs = say(
        &app,
        &bob,
        json!({ "body_html": "<p>Bob in club</p>", "context_id": group }),
    )
    .await;
    let path = format!(
        "/api/v1/feed-posts/{}",
        bobs["object"]["id"].as_str().unwrap()
    );
    // Cards in the group's feed offer the owner a delete, and no one else
    // who doesn't own the post.
    let can_delete = |items: &Value| items["items"][0]["object"]["viewer"]["can_delete"].clone();
    let timeline = format!("/api/v1/{club}");
    assert_eq!(can_delete(&app.get(&timeline, &ana.auth).await.body), true);
    let ana_news = app.get(&timeline, &bob.auth).await.body;
    assert_eq!(
        ana_news["items"][1]["object"]["viewer"]["can_delete"],
        false
    );
    assert_eq!(
        app.delete(&path, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );

    // Leaving takes the group out of the home feed.
    app.delete(&format!("/api/v1/groups/{group}/membership"), &bob.auth)
        .await;
    assert!(feed(&app, &bob.auth, "feeds/home").await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reposts(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    follow(&app, &cyd, &bob).await;
    follow(&app, &cyd, &ana).await;
    let original = say(&app, &ana, text("Worth sharing")).await;
    let id = original["id"].as_str().unwrap();
    let shared = app
        .post(
            &format!("/api/v1/activities/{id}/repost"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(shared.status, StatusCode::CREATED, "{}", shared.body);
    assert_eq!(shared.body["verb"], "reposted");
    assert_eq!(shared.body["actor"]["handle"], "bob");
    assert_eq!(shared.body["object"]["stats"]["reposts"], 1);
    assert_eq!(shared.body["viewer"]["reposted"], true);
    assert_eq!(shared.body["viewer"]["can_repost"], true);
    // The item says what Bob may do with Ana's feed post: react and comment, not edit.
    let item = &shared.body["object"]["viewer"];
    assert_eq!(
        (&item["can_react"], &item["can_comment"], &item["can_edit"]),
        (&json!(true), &json!(true), &json!(false))
    );
    let again = app
        .post(
            &format!("/api/v1/activities/{id}/repost"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(
        (again.status, again.body["id"].as_str()),
        (StatusCode::OK, shared.body["id"].as_str())
    );

    // On bob's timeline; once in cyd's home, as the newer repost.
    assert_eq!(
        feed(
            &app,
            &Auth::None,
            &format!("profiles/{}/timeline", bob.profile_id)
        )
        .await,
        strings(&["reposted:Worth sharing"])
    );
    assert_eq!(
        feed(&app, &cyd.auth, "feeds/home").await,
        strings(&["reposted:Worth sharing"])
    );
    // The public feed lists posts, not reposts.
    assert_eq!(
        feed(&app, &cyd.auth, "feeds/public").await,
        strings(&["posted:Worth sharing"])
    );
    let notes = app.get("/api/v1/notifications", &ana.auth).await.body;
    assert_eq!(notes["items"][0]["kind"], "timeline.reposted");

    let repost_id = shared.body["id"].as_str().unwrap();
    let not_yours = app
        .delete(&format!("/api/v1/activities/{repost_id}"), &ana.auth)
        .await;
    assert_eq!(not_yours.code(), Some("permission_denied"));
    let not_repost = app
        .delete(&format!("/api/v1/activities/{id}"), &ana.auth)
        .await;
    assert_eq!(not_repost.code(), Some("not_a_repost"));
    assert_eq!(
        app.delete(&format!("/api/v1/activities/{repost_id}"), &bob.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let after = app
        .get(&format!("/api/v1/activities/{id}"), &bob.auth)
        .await
        .body;
    assert_eq!(after["object"]["stats"]["reposts"], 0);

    let diary = say(
        &app,
        &ana,
        json!({ "body_html": "<p>x</p>", "audience": "followers" }),
    )
    .await;
    follow(&app, &bob, &ana).await;
    let refused = app
        .post(
            &format!(
                "/api/v1/activities/{}/repost",
                diary["id"].as_str().unwrap()
            ),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(refused.code(), Some("not_repostable"));
    let hidden = say(
        &app,
        &ana,
        json!({ "body_html": "<p>y</p>", "audience": "private" }),
    )
    .await;
    let unseen = app
        .post(
            &format!(
                "/api/v1/activities/{}/repost",
                hidden["id"].as_str().unwrap()
            ),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(unseen.status, StatusCode::NOT_FOUND);

    // Reactions show on the item, for the one who reacted.
    let liked = app
        .put(
            &format!(
                "/api/v1/content/{}/reaction",
                shared.body["object"]["id"].as_str().unwrap()
            ),
            &bob.auth,
            json!({ "kind": "like" }),
        )
        .await;
    assert_eq!(liked.status, StatusCode::NO_CONTENT);
    let post = original["object"]["id"].as_str().unwrap();
    let mine = app
        .get(&format!("/api/v1/feed-posts/{post}"), &ana.auth)
        .await
        .body;
    assert_eq!(
        (
            &mine["object"]["viewer"]["can_edit"],
            &mine["object"]["viewer"]["reaction"]
        ),
        (&json!(true), &json!(null))
    );
    let bobs = app
        .get(&format!("/api/v1/feed-posts/{post}"), &bob.auth)
        .await
        .body;
    assert_eq!(bobs["object"]["viewer"]["reaction"], "like");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pinned_sticky_and_promoted(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&boss, "moderator").await;
    follow(&app, &bob, &ana).await;
    let mut ids = Vec::new();
    for i in 1..=5 {
        ids.push(
            say(&app, &ana, text(&format!("n{i}"))).await["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    let mark = |what: &str, id: &str| format!("/api/v1/activities/{id}/{what}");
    assert_eq!(
        app.post(&mark("pin", &ids[0]), &bob.auth, json!({}))
            .await
            .code(),
        Some("permission_denied")
    );
    assert_eq!(
        app.post(&mark("pin", &ids[0]), &ana.auth, json!({}))
            .await
            .body["pinned"],
        true
    );
    let mine = format!("profiles/{}/timeline", ana.profile_id);
    assert_eq!(
        feed(&app, &Auth::None, &mine).await,
        strings(&[
            "posted:n1",
            "posted:n5",
            "posted:n4",
            "posted:n3",
            "posted:n2"
        ])
    );
    for id in &ids[1..3] {
        app.post(&mark("pin", id), &ana.auth, json!({})).await;
    }
    assert_eq!(
        app.post(&mark("pin", &ids[3]), &ana.auth, json!({}))
            .await
            .code(),
        Some("pin_limit")
    );
    // Pins stay on the timeline, not the public feed.
    assert_eq!(
        feed(&app, &Auth::None, "feeds/public").await[0],
        "posted:n5"
    );

    assert_eq!(
        app.post(&mark("stick", &ids[3]), &ana.auth, json!({}))
            .await
            .code(),
        Some("permission_denied")
    );
    app.post(&mark("stick", &ids[3]), &boss.auth, json!({}))
        .await;
    assert_eq!(
        feed(&app, &Auth::None, "feeds/public").await,
        strings(&[
            "posted:n4",
            "posted:n5",
            "posted:n3",
            "posted:n2",
            "posted:n1"
        ])
    );

    let other = say(&app, &boss, text("Announcement")).await;
    app.post(
        &mark("promote", other["id"].as_str().unwrap()),
        &boss.auth,
        json!({}),
    )
    .await;
    assert_eq!(
        feed(&app, &bob.auth, "feeds/home").await[0],
        "posted:Announcement"
    );
    app.delete(&mark("promote", other["id"].as_str().unwrap()), &boss.auth)
        .await;
    assert!(
        !feed(&app, &bob.auth, "feeds/home")
            .await
            .contains(&"posted:Announcement".to_owned())
    );
}

/// A profile's timeline is what's on it and what the profile did elsewhere,
/// read as two lists: each activity once, in one order over the pages.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_timeline_pages_through_what_is_on_it_and_what_was_done_elsewhere(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let group = app
        .post(
            "/api/v1/groups",
            &bob.auth,
            json!({ "display_name": "Club", "visibility": "public" }),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let joined = app
        .post(
            &format!("/api/v1/groups/{group}/membership"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(joined.status.is_success(), "{}", joined.body);
    let in_group =
        |body: &str| json!({ "body_html": format!("<p>{body}</p>"), "context_id": group });

    let first = say(&app, &ana, text("own 1")).await;
    let club = say(&app, &ana, in_group("club 1")).await;
    say(&app, &bob, in_group("bob's")).await;
    say(&app, &bob, text("bob's own")).await;
    say(&app, &ana, text("own 2")).await;
    say(&app, &ana, in_group("club 2")).await;
    let secret = json!({ "title": "Secret", "body_html": "<p>x</p>", "anonymous": true });
    let secret = app.post("/api/v1/posts", &ana.auth, secret).await;
    assert_eq!(secret.status, StatusCode::CREATED, "{}", secret.body);
    say(&app, &ana, text("own 3")).await;
    app.kernel.run_pending().await.unwrap();
    // Ana pins on her timeline, and the group's owner hers on the group's,
    // which leaves it where it was on her own.
    for (activity, by) in [(&first, &ana), (&club, &bob)] {
        let path = format!(
            "/api/v1/activities/{}/pin",
            activity["id"].as_str().unwrap()
        );
        let pinned = app.post(&path, &by.auth, json!({})).await;
        assert_eq!(pinned.body["pinned"], true, "{}", pinned.body);
    }

    let anas = ["own 1", "own 3", "club 2", "own 2", "club 1"];
    let clubs = ["club 1", "club 2", "bob's"];
    for (profile, expected) in [
        (&ana.profile_id.to_string(), &anas[..]),
        (&group, &clubs[..]),
    ] {
        for limit in 1..=6 {
            let mut seen = Vec::new();
            let mut cursor = String::new();
            loop {
                let path = format!("/api/v1/profiles/{profile}/timeline?limit={limit}{cursor}");
                let page = app.get(&path, &Auth::None).await.body;
                seen.extend(labels(&page));
                match page["next_cursor"].as_str() {
                    Some(c) => cursor = format!("&cursor={c}"),
                    None => break,
                }
            }
            let expected: Vec<String> = expected.iter().map(|t| format!("posted:{t}")).collect();
            assert_eq!(seen, expected, "pages of {limit}");
        }
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn hot_and_for_you(pool: PgPool) {
    let app = app(&pool).await;
    let people = [
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    ];
    let [ana, bob, cyd, dan] = &people;
    follow(&app, dan, ana).await;
    let quiet = say(&app, ana, text("Quiet")).await;
    let liked = say(&app, ana, text("Liked")).await;
    let loved = say(&app, bob, text("Loved")).await;
    let react = |activity: &Value, who: &Member| {
        let object = activity["object"]["id"].as_str().unwrap().to_owned();
        let auth = who.auth.clone();
        let app = &app;
        async move {
            let r = app
                .put(
                    &format!("/api/v1/content/{object}/reaction"),
                    &auth,
                    json!({ "kind": "like" }),
                )
                .await;
            assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
        }
    };
    for who in [bob, cyd] {
        react(&liked, who).await;
    }
    for who in [ana, cyd, dan] {
        react(&loved, who).await;
    }
    app.post(
        &format!(
            "/api/v1/content/{}/comments",
            loved["object"]["id"].as_str().unwrap()
        ),
        &dan.auth,
        json!({ "body": "great" }),
    )
    .await;
    react(&quiet, bob).await;
    una_timeline::RankHot
        .run(app.state().clone())
        .await
        .unwrap();
    // One reaction is below the threshold.
    assert_eq!(
        feed(&app, &Auth::None, "feeds/hot").await,
        strings(&["posted:Loved", "posted:Liked"])
    );
    // Recomputing moves things in place.
    for who in [ana, bob, cyd] {
        react(&quiet, who).await;
    }
    una_timeline::RankHot
        .run(app.state().clone())
        .await
        .unwrap();
    assert_eq!(feed(&app, &Auth::None, "feeds/hot").await.len(), 3);

    // For You: two from home, one from hot, without repeats.
    let mixed = feed(&app, &dan.auth, "feeds/for-you").await;
    assert_eq!(
        mixed,
        strings(&["posted:Liked", "posted:Quiet", "posted:Loved"])
    );
    let guest = feed(&app, &Auth::None, "feeds/for-you").await;
    assert_eq!(guest.len(), 3);
}

/// The ranking goes through more posts than it scores at once, and drops the
/// scores of what cooled down or left the window wherever it stands.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn hot_scores_are_computed_a_batch_at_a_time(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let first = app.state().new_id().unwrap().get();
    // Nothing here holds a copy of these rows to be told of.
    for table in ["content", "content_stats", "activities"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "ALTER TABLE {table} DISABLE TRIGGER USER"
        )))
        .execute(&pool)
        .await
        .unwrap();
    }
    for sql in [
        "INSERT INTO content (id, kind, author_id, audience, state, published_at)
         SELECT $1 + i, 'timeline.post', $2, 'public', 'published', now() FROM generate_series(1, 10001) i",
        "INSERT INTO content_stats (content_id, reactions)
         SELECT $1 + i, 5 FROM generate_series(1, 10001) i WHERE $2::bigint IS NOT NULL
         ON CONFLICT (content_id) DO UPDATE SET reactions = 5",
        "INSERT INTO activities (id, verb, actor_id, object_id, owner_id)
         SELECT $1 + i, 'posted', $2, $1 + i, $2 FROM generate_series(1, 10001) i",
    ] {
        sqlx::query(sql)
            .bind(first)
            .bind(ana.profile_id.get())
            .execute(&pool)
            .await
            .unwrap();
    }
    let scored = async || -> Vec<i64> {
        sqlx::query_scalar("SELECT activity_id - $1 FROM hot_scores ORDER BY activity_id")
            .bind(first)
            .fetch_all(&pool)
            .await
            .unwrap()
    };
    let rank = async || {
        una_timeline::RankHot
            .run(app.state().clone())
            .await
            .unwrap()
    };
    rank().await;
    assert_eq!(scored().await, (1..=10_001).collect::<Vec<i64>>());
    let scores: i64 = sqlx::query_scalar("SELECT count(DISTINCT score) FROM hot_scores")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(scores, 1, "scored as of one moment");

    // Some in each batch cool down, at its ends too, and one leaves the window.
    let cooled = [1i64, 5_000, 5_001, 7_000, 10_001];
    sqlx::query("UPDATE content_stats SET reactions = 0 WHERE content_id - $1 = ANY($2)")
        .bind(first)
        .bind(cooled.as_slice())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "WITH old AS (INSERT INTO activities (id, verb, actor_id, object_id)
                      SELECT 5, 'reposted', $1, object_id FROM activities LIMIT 1 RETURNING id)
         INSERT INTO hot_scores (activity_id, score) SELECT id, 9 FROM old",
    )
    .bind(ana.profile_id.get())
    .execute(&pool)
    .await
    .unwrap();
    rank().await;
    let left: Vec<i64> = (1..=10_001).filter(|i| !cooled.contains(i)).collect();
    assert_eq!(scored().await, left);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn followers_hear_about_new_activity(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    follow(&app, &bob, &ana).await;
    let shutdown = CancellationToken::new();
    let mut tasks = app.kernel.spawn(Roles { worker: true }, shutdown.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let connect = |m: &Member| {
        let Auth::Bearer(token) = &m.auth else {
            unreachable!()
        };
        let mut request = format!("ws://{address}/api/v1/realtime")
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
        tokio_tungstenite::connect_async(request)
    };
    let (mut bob_socket, _) = connect(&bob).await.unwrap();
    let (mut cyd_socket, _) = connect(&cyd).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;

    say(&app, &ana, text("Live")).await;
    let message = tokio::time::timeout(Duration::from_secs(10), bob_socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
    // A hint to refetch, without the activity itself.
    assert_eq!(
        message,
        json!({ "type": "feed.new", "data": { "feed": "home" } })
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(500), cyd_socket.next())
            .await
            .is_err(),
        "cyd doesn't follow ana"
    );
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn fan_out_goes_in_batches(pool: PgPool) {
    // Two inbox rows a transaction, so five followers take three.
    let app = app_with(&pool, |config| {
        config
            .sections
            .insert("timeline".into(), json!({ "fan_out_batch": 2 }));
    })
    .await;
    let ana = app.member("ana").await;
    let mut followers = Vec::new();
    for name in ["bob", "cyd", "dan", "eve", "fay"] {
        let member = app.member(name).await;
        follow(&app, &member, &ana).await;
        followers.push(member);
    }
    say(&app, &ana, text("Hello all")).await;
    for member in &followers {
        assert_eq!(
            feed(&app, &member.auth, "feeds/home").await,
            strings(&["posted:Hello all"]),
        );
    }
    // Once each, however often the job is delivered (run_pending runs it twice).
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM feed_inbox")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 6);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn accounts_away_get_their_feed_back_when_they_return(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let cyd = app.member("cyd").await;
    follow(&app, &bob, &ana).await;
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
    let joined = app
        .post(
            &format!("/api/v1/groups/{group}/membership"),
            &cyd.auth,
            json!({}),
        )
        .await;
    assert!(joined.status.is_success(), "{}", joined.body);

    // Bob and Cyd haven't been seen for two months.
    let away = [bob.account_id.get(), cyd.account_id.get()];
    sqlx::query("UPDATE accounts SET active_at = now() - interval '60 days' WHERE id = ANY($1)")
        .bind(&away[..])
        .execute(&pool)
        .await
        .unwrap();
    // A shorter expiry makes the session cache read the rows again, as it
    // would for sessions that old.
    sqlx::query(
        "UPDATE sessions SET last_seen_at = now() - interval '60 days', expires_at = expires_at - interval '1 second'
         WHERE account_id = ANY($1)",
    )
    .bind(&away[..])
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;

    say(&app, &ana, text("While you were away")).await;
    say(
        &app,
        &ana,
        json!({ "body_html": "<p>Club news</p>", "context_id": group }),
    )
    .await;
    app.kernel.run_pending().await.unwrap();
    let copied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM feed_inbox WHERE profile_id = ANY($1) AND reason <> 'self'",
    )
    .bind(&[bob.profile_id.get(), cyd.profile_id.get()][..])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(copied, 0, "fan-out skips accounts that are away");

    // Coming back rebuilds what fan-out skipped.
    for member in [&bob, &cyd] {
        app.get("/api/v1/me", &member.auth).await;
    }
    assert_eq!(
        feed(&app, &bob.auth, "feeds/home").await,
        strings(&["posted:While you were away"])
    );
    assert_eq!(
        feed(&app, &cyd.auth, "feeds/home").await,
        strings(&["posted:Club news"])
    );
    // And from then on they get copies again.
    say(&app, &ana, text("Welcome back")).await;
    assert_eq!(
        feed(&app, &bob.auth, "feeds/home").await,
        strings(&["posted:Welcome back", "posted:While you were away"])
    );
}

/// A profile's timeline is its audience's: everyone `visible_to` doesn't
/// reach is refused, and a group's timeline, whose privacy is the group's
/// own, is untouched. What it posted keeps its own audience elsewhere,
/// under an author shown by name alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profiles_timeline_is_for_its_audience(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let member = app.member("member").await;
    let follower = app.member("follower").await;
    follow(&app, &follower, &ana).await;
    let friend = app.member("friend").await;
    for (who, whom) in [(&friend, &ana), (&ana, &friend)] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/friend", whom.profile_id),
                &who.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    let blocked = app.member("blocked").await;
    let blocker = app.member("blocker").await;
    for (who, whom) in [(&ana, &blocked), (&blocker, &ana)] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/block", whom.profile_id),
                &who.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    let staff = app.member("staff").await;
    app.grant(&staff, "moderator").await;
    // Past a profile's audience only under an elevation (A5).
    app.elevate(&staff, "moderator", "identity.profiles.view_restricted")
        .await;
    say(&app, &ana, text("hello")).await;
    let set = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "about": "Sails." }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    app.kernel.run_pending().await.unwrap();

    let viewers: [(&str, Auth); 8] = [
        ("guest", Auth::None),
        ("member", member.auth.clone()),
        ("follower", follower.auth.clone()),
        ("friend", friend.auth.clone()),
        ("blocked", blocked.auth.clone()),
        ("blocker", blocker.auth.clone()),
        ("owner", ana.auth.clone()),
        ("staff", staff.auth.clone()),
    ];
    let uri = format!("/api/v1/profiles/{}/timeline", ana.profile_id);
    for (audience, reached) in [
        // A block hides ana's posts from both sides already; the timeline
        // itself stays open while the profile is public.
        (
            "public",
            &[
                "guest", "member", "follower", "friend", "blocked", "blocker", "owner", "staff",
            ][..],
        ),
        (
            "members",
            &["member", "follower", "friend", "owner", "staff"],
        ),
        ("followers", &["follower", "friend", "owner", "staff"]),
        ("friends", &["friend", "owner", "staff"]),
        ("private", &["owner", "staff"]),
    ] {
        let set = app
            .patch(
                &format!("/api/v1/profiles/{}", ana.profile_id),
                &ana.auth,
                json!({ "visible_to": audience }),
            )
            .await;
        assert_eq!(set.status, StatusCode::OK, "{}", set.body);
        for (who, auth) in &viewers {
            let reply = app.get(&uri, auth).await;
            let at = format!("{audience} profile, {who}");
            if reached.contains(who) {
                assert_eq!(reply.status, StatusCode::OK, "{at}: {}", reply.body);
                let shown = usize::from(!matches!(*who, "blocked" | "blocker"));
                assert_eq!(
                    reply.body["items"].as_array().unwrap().len(),
                    shown,
                    "{at}: {}",
                    reply.body
                );
            } else {
                assert_eq!(reply.status, StatusCode::FORBIDDEN, "{at}: {}", reply.body);
                assert_eq!(reply.code(), Some("profile_restricted"), "{at}");
                assert!(reply.body.get("items").is_none(), "{at}");
            }
        }
    }

    // Ana is private now. Her public post is still in the public feed, by
    // its own audience, and its author is the copy anyone may be shown:
    // changed with the profile, without a word to the caches.
    let public = app.get("/api/v1/feeds/public", &member.auth).await;
    let author = &public.body["items"][0]["object"]["author"];
    assert_eq!(author["handle"], "ana", "{}", public.body);
    assert_eq!(
        (
            &author["about"],
            &author["restricted"],
            &author["visible_to"]
        ),
        (&json!(""), &json!(true), &json!("private"))
    );
    let set = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "visible_to": "public" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let public = app.get("/api/v1/feeds/public", &member.auth).await;
    let author = &public.body["items"][0]["object"]["author"];
    assert_eq!(
        (&author["about"], &author["restricted"]),
        (&json!("Sails."), &json!(false))
    );

    // An empty timeline is refused all the same, and one of a profile that
    // doesn't exist is empty, as before.
    let quiet = app.member("quiet").await;
    let set = app
        .patch(
            &format!("/api/v1/profiles/{}", quiet.profile_id),
            &quiet.auth,
            json!({ "visible_to": "friends" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let reply = app
        .get(
            &format!("/api/v1/profiles/{}/timeline", quiet.profile_id),
            &member.auth,
        )
        .await;
    assert_eq!(reply.code(), Some("profile_restricted"), "{}", reply.body);
    let reply = app
        .get("/api/v1/profiles/12345/timeline", &Auth::None)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["items"], json!([]));

    // A group's timeline answers by the group's own privacy.
    let group = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Crew", "handle": "crew" }),
        )
        .await;
    assert_eq!(group.status, StatusCode::CREATED, "{}", group.body);
    let reply = app
        .get(
            &format!(
                "/api/v1/profiles/{}/timeline",
                group.body["id"].as_str().unwrap()
            ),
            &Auth::None,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_delete_answer_follows_timeline_moderate(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moderator) = (app.member("ana").await, app.member("moe").await);
    app.grant(&moderator, "moderator").await;
    let said = say(&app, &ana, text("Mine")).await;
    let timeline = format!("/api/v1/profiles/{}/timeline", ana.profile_id);
    let can_delete = |items: &Value| items["items"][0]["object"]["viewer"]["can_delete"].clone();
    assert_eq!(
        can_delete(&app.get(&timeline, &moderator.auth).await.body),
        true
    );

    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "moderator",
            una_timeline::permissions::MODERATE,
            Some(una_acl::Grant {
                allowed: false,
                quota: None,
            }),
        )
        .await
        .unwrap();
    assert_eq!(
        can_delete(&app.get(&timeline, &moderator.auth).await.body),
        false
    );
    let path = format!(
        "/api/v1/feed-posts/{}",
        said["object"]["id"].as_str().unwrap()
    );
    assert_eq!(
        app.delete(&path, &moderator.auth).await.status,
        StatusCode::FORBIDDEN
    );
}

/// A member whose standing limits them keeps the composer block, so clients can say why it is off, and a post
/// itself is refused with the standing's own code: an unconfirmed email, then a suspension.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_limited_member_keeps_the_composer_and_is_refused_the_post(pool: PgPool) {
    let app = app(&pool).await;
    let reply = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({
                "email": "uma@example.com",
                "password": "a long passphrase",
                "display_name": "Uma",
                "client": "native",
            }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let uma = Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned());
    let account: una_core::Id = serde_json::from_value(reply.body["account_id"].clone()).unwrap();
    let post = json!({ "body_html": "<p>Hello</p>" });

    let composer = app.get("/api/v1/feeds/composer", &uma).await;
    assert_eq!(composer.status, StatusCode::OK, "{}", composer.body);
    assert_eq!(composer.body, json!({ "context_id": null }));
    let refused = app.post("/api/v1/feed-posts", &uma, post.clone()).await;
    refused.assert_problem(StatusCode::FORBIDDEN, "email_unverified");

    una_identity::mark_email_verified(app.state().db(), account)
        .await
        .unwrap();
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(account.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        app.get("/api/v1/feeds/composer", &uma).await.status,
        StatusCode::OK
    );
    let refused = app.post("/api/v1/feed-posts", &uma, post).await;
    refused.assert_problem(StatusCode::FORBIDDEN, "account_suspended");
}

/// The composer block's answer (`timeline.post`): one's own timeline on the home page and one's own profile, a
/// group one may post into, and a refusal anywhere else, so the block isn't shown there.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_composer_says_where_a_post_goes(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let at = |id: Option<String>| match id {
        Some(id) => format!("/api/v1/feeds/composer?id={id}"),
        None => "/api/v1/feeds/composer".to_owned(),
    };
    let answer = |reply: una_testkit::Reply| {
        (
            reply.status,
            reply.body["context_id"].clone(),
            reply.body["code"].clone(),
        )
    };

    // The home, and one's own page: one's own timeline.
    for id in [None, Some(ana.profile_id.to_string())] {
        let reply = app.get(&at(id), &ana.auth).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(reply.body, json!({ "context_id": null }));
    }
    // Someone else's page, and guests: no composer.
    let theirs = app
        .get(&at(Some(bob.profile_id.to_string())), &ana.auth)
        .await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND, "{}", theirs.body);
    assert_eq!(
        app.get(&at(None), &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );

    // A group: its members, as its policy says; outsiders and a secret group's are refused.
    let group = |name: &str, visibility: &str| {
        let (app, ana) = (&app, &ana);
        let body = json!({ "display_name": name, "visibility": visibility });
        async move {
            app.post("/api/v1/groups", &ana.auth, body).await.body["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let club = group("Club", "public").await;
    let hidden = group("Hidden", "secret").await;
    let join = app
        .post(
            &format!("/api/v1/groups/{club}/membership"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert!(join.status.is_success(), "{}", join.body);
    assert_eq!(
        answer(app.get(&at(Some(club.clone())), &ana.auth).await),
        (StatusCode::OK, json!(club), Value::Null)
    );
    assert_eq!(
        answer(app.get(&at(Some(club.clone())), &bob.auth).await),
        (StatusCode::OK, json!(club), Value::Null)
    );
    assert_eq!(
        answer(app.get(&at(Some(club.clone())), &cyd.auth).await),
        (StatusCode::FORBIDDEN, Value::Null, json!("not_a_member"))
    );
    assert_eq!(
        app.get(&at(Some(hidden)), &cyd.auth).await.status,
        StatusCode::NOT_FOUND
    );
    // Only admins post: a member is refused, as a post would be.
    let policy = app
        .patch(
            &format!("/api/v1/groups/{club}"),
            &ana.auth,
            json!({ "post_policy": "admins" }),
        )
        .await;
    assert!(policy.status.is_success(), "{}", policy.body);
    assert_eq!(
        answer(app.get(&at(Some(club.clone())), &bob.auth).await),
        (StatusCode::FORBIDDEN, Value::Null, json!("admins_only"))
    );
    let refused = app
        .post(
            "/api/v1/feed-posts",
            &bob.auth,
            json!({ "body_html": "<p>Hi</p>", "context_id": club }),
        )
        .await;
    assert_eq!(refused.body["code"], "admins_only", "{}", refused.body);

    // Without the permission to post: nowhere.
    sqlx::query(
        "INSERT INTO role_permissions (role, permission, allowed) VALUES ('member', 'timeline.post', false)
         ON CONFLICT (role, permission) DO UPDATE SET allowed = false",
    )
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        app.get(&at(None), &ana.auth).await.status,
        StatusCode::FORBIDDEN
    );
}

/// An edit that read a feed post before it was deleted writes nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_writes_nothing_in_a_feed_post_deleted_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = say(&app, &ana, text("Plan")).await["object"]["id"].clone();
    let id = id.as_str().unwrap();
    let path = format!("/api/v1/feed-posts/{id}");
    let edit = app.patch(&path, &ana.auth, text("Again"));
    let deleted = "UPDATE content SET state = 'deleted' WHERE id = $1";
    let edited = meanwhile(&pool, deleted, id, edit).await;
    edited.assert_status(StatusCode::NOT_FOUND);
    let body: String = sqlx::query_scalar("SELECT body_text FROM feed_posts WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(body, "Plan");
}
