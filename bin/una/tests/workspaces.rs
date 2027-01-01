//! Workspaces (docs/workspaces.md) across every module: somebody of one can't
//! tie anything of theirs to what is in another, whatever route they take.
//! `guardrails.rs` asks every route for what is in another; here are the
//! requests that take more than an id to be answered, each of which works for
//! somebody of the same workspace.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::isolation::Holdings;
use una_testkit::{Member, TestApp};

const THUMB: &str = "%F0%9F%91%8D";

/// What ana has in the first workspace.
struct There {
    ana: Member,
    post: String,
    poll: String,
    option: String,
    group: String,
    link: String,
    channel: String,
    thread: String,
    conversation: String,
    message: String,
}

async fn done(app: &TestApp, method: Method, path: &str, who: &Member, body: Value) -> Value {
    let uri = format!("/api/v1{path}");
    let reply = app.call(method, &uri, &who.auth, Some(body)).await;
    assert!(
        reply.status.is_success(),
        "{path}: {} {}",
        reply.status,
        reply.body
    );
    reply.body
}

#[track_caller]
fn id(body: &Value) -> String {
    let id = body["id"].as_str();
    id.unwrap_or_else(|| panic!("no id: {body}")).to_owned()
}

impl There {
    async fn new(app: &TestApp) -> Self {
        let ana = app.member("ana").await;
        let (bob, eve) = (app.member("bob").await, app.member("eve").await);
        let post = app
            .post_by(&ana)
            .text("Words of ana")
            .with_poll()
            .create()
            .await;
        let shown = app
            .get(&format!("/api/v1/posts/{}", post.id), &ana.auth)
            .await;
        let poll = &shown.body["poll"];
        let group = app.group_by(&ana).create().await.id.to_string();
        let link = format!("/groups/{group}/invite-links");
        let link = done(app, Method::POST, &link, &ana, json!({})).await;
        let body =
            json!({ "context_id": group, "slug": "words", "name": "Words", "readers": "everyone" });
        let channel = id(&done(app, Method::POST, "/threads/channels", &ana, body).await);
        let thread = format!("/threads/channels/{channel}/messages");
        let body = json!({ "body_html": "<p>A thread of ana's</p>" });
        let thread = id(&done(app, Method::POST, &thread, &ana, body).await);
        let conversation = app.conversation_by(&ana, &[&bob, &eve]).title("Ours");
        let conversation = conversation.create().await;
        let message = app.message_by(&ana, &conversation.id).create().await;
        Self {
            post: post.id.to_string(),
            poll: id(poll),
            option: id(&poll["options"][0]),
            group,
            link: link["token"].as_str().unwrap().to_owned(),
            channel,
            thread,
            conversation: conversation.id.to_string(),
            message: message.id.to_string(),
            ana,
        }
    }

    /// Requests that tie who asks, or something of theirs, to what is there.
    fn ties(&self) -> Vec<(Method, String, Value)> {
        let ana = self.ana.profile_id;
        let (post, group, message) = (&self.post, &self.group, &self.message);
        let html = "<p>Words</p>";
        let starts = "2030-05-01T10:00:00Z";
        let event = json!({ "title": "E", "body_html": html, "starts_at": starts, "timezone": "UTC", "context_id": group });
        let mut ties = vec![
            (Method::POST, format!("/profiles/{ana}/follow"), json!({})),
            (Method::POST, format!("/profiles/{ana}/friend"), json!({})),
            (Method::POST, format!("/profiles/{ana}/block"), json!({})),
            (Method::POST, format!("/profiles/{ana}/mute"), json!({})),
            (Method::POST, format!("/profiles/{ana}/dismiss"), json!({})),
            (Method::GET, format!("/profiles/{ana}"), json!(null)),
            (
                Method::POST,
                "/conversations".into(),
                json!({ "member_ids": [ana], "text": "Hi" }),
            ),
            (
                Method::POST,
                format!("/conversations/{}/messages", self.conversation),
                json!({ "text": "Hi" }),
            ),
            (
                Method::PUT,
                format!("/messages/{message}/reactions/{THUMB}"),
                json!({}),
            ),
            (Method::PUT, format!("/messages/{message}/save"), json!({})),
            (
                Method::POST,
                format!("/content/{post}/comments"),
                json!({ "body": "Hi" }),
            ),
            (
                Method::PUT,
                format!("/content/{post}/reaction"),
                json!({ "kind": "like" }),
            ),
            (Method::PUT, format!("/content/{post}/favorite"), json!({})),
            (
                Method::PUT,
                format!("/polls/{}/vote", self.poll),
                json!({ "option_id": self.option }),
            ),
            (
                Method::POST,
                format!("/groups/{group}/membership"),
                json!({}),
            ),
            // A link opens the group to whoever has it, of its workspace.
            (
                Method::POST,
                format!("/groups/{group}/membership"),
                json!({ "token": self.link }),
            ),
            (
                Method::POST,
                format!("/threads/channels/{}/messages", self.channel),
                json!({ "body_html": html }),
            ),
            (
                Method::POST,
                format!("/threads/messages/{}/replies", self.thread),
                json!({ "body_html": html }),
            ),
            (
                Method::PUT,
                format!("/threads/messages/{}/follow", self.thread),
                json!({}),
            ),
            (Method::POST, "/events".into(), event),
            (
                Method::POST,
                "/posts".into(),
                json!({ "title": "T", "body_html": html, "audience": "selected", "selected_profiles": [ana] }),
            ),
        ];
        for route in ["/posts", "/discussions"] {
            let body = json!({ "title": "T", "body_html": html, "context_id": group });
            ties.push((Method::POST, route.into(), body));
        }
        let body = json!({ "body_html": html, "context_id": group });
        ties.push((Method::POST, "/feed-posts".into(), body));
        for (kind, subject) in [
            ("content", post),
            ("profile", &ana.to_string()),
            ("group", group),
            ("message", message),
        ] {
            let body = json!({ "subject_type": kind, "subject_id": subject, "reason": "spam" });
            ties.push((Method::POST, "/reports".into(), body));
        }
        ties
    }
}

/// Nothing of somebody's is tied to what is in another workspace: each is
/// refused, even a moderator, and nothing is left of it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn nothing_is_tied_across(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let there = There::new(&app).await;
    let zoe = app.member_elsewhere("zoe").await;
    let max = app.member_elsewhere("max").await;
    app.grant(&max, "admin").await;
    app.grant(&max, "moderator").await;
    app.confirm(&max).await;
    for who in [&zoe, &max] {
        for (method, path, body) in there.ties() {
            let uri = format!("/api/v1{path}");
            let body = (method != Method::GET).then_some(body);
            let reply = app
                .call(method.clone(), &uri, &who.auth, body.clone())
                .await;
            let refused = matches!(
                reply.status,
                StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY | StatusCode::FORBIDDEN
            );
            assert!(
                refused,
                "{method} {path} {body:?}: {} {}",
                reply.status, reply.body
            );
        }
    }
    let ties: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM profiles z WHERE z.workspace_id = 2 AND (
             EXISTS (SELECT 1 FROM follows WHERE follower_id = z.id)
             OR EXISTS (SELECT 1 FROM friend_requests WHERE from_id = z.id)
             OR EXISTS (SELECT 1 FROM blocks WHERE blocker_id = z.id)
             OR EXISTS (SELECT 1 FROM mutes WHERE muter_id = z.id)
             OR EXISTS (SELECT 1 FROM group_members WHERE profile_id = z.id)
             OR EXISTS (SELECT 1 FROM conversation_members WHERE profile_id = z.id)
             OR EXISTS (SELECT 1 FROM reports WHERE reporter_id = z.id))",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ties, 0);
}

/// The same requests by somebody of the same workspace are answered, so it
/// is the workspace that refused them above.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_same_is_done_within_one(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let there = There::new(&app).await;
    let mut refused = Vec::new();
    for (n, (method, path, body)) in there.ties().into_iter().enumerate() {
        // Somebody new each time, whom an earlier one hasn't changed, who is
        // where the thing is asked of its members.
        sqlx::query("DELETE FROM rate_limits")
            .execute(&pool)
            .await
            .unwrap();
        let cyd = app.member(&format!("cyd{n}")).await;
        if path.starts_with("/threads") || body["context_id"].is_string() {
            app.join(&cyd, &there.group).await;
        }
        if !path.ends_with("/friend") {
            app.befriend(&cyd, &there.ana).await;
        }
        let add = format!("/conversations/{}/members", there.conversation);
        let who = json!({ "profile_ids": [cyd.profile_id] });
        done(&app, Method::POST, &add, &there.ana, who).await;
        let uri = format!("/api/v1{path}");
        let body = (method != Method::GET).then_some(body);
        let reply = app.call(method, &uri, &cyd.auth, body).await;
        if !reply.status.is_success() {
            refused.push(format!("{path} {} {}", reply.status, reply.body["code"]));
        }
    }
    assert!(refused.is_empty(), "{refused:#?}");
}

/// Holding what is in another workspace, a client is told it is gone, as of
/// what never was, and nothing of it. So is a guest of the workspace, of what
/// is in none of their groups, a channel open to everyone among it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_is_held_from_another_is_gone(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let there = There::new(&app).await;
    let theirs = Holdings::of_everything(&pool, &[], &["ana"], &[]).await;
    let zoe = app.member_elsewhere("zoe").await;
    let gil = app.member("gil").await;
    sqlx::query("UPDATE profiles SET workspace_role = 'guest' WHERE id = $1")
        .bind(gil.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let held = [
        "activity",
        "conversation",
        "messages",
        "connections",
        "page",
    ]
    .into_iter()
    .flat_map(|kind| theirs.asked.values().map(move |id| (kind, id)));
    let holds: Vec<Value> = held
        .map(|(kind, id)| json!({ "type": kind, "id": id, "version": "1" }))
        .collect();
    let body = json!({ "holds": holds });
    let told = |reply: una_testkit::Reply| {
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let changes = reply.body["changes"].as_array().unwrap().clone();
        changes
            .into_iter()
            .filter(|c| !c["data"].is_null())
            .collect::<Vec<Value>>()
    };
    let hers = app
        .post("/api/v1/sync", &there.ana.auth, body.clone())
        .await;
    assert!(told(hers).len() > 3, "ana is told of her own");
    for who in [&zoe, &gil] {
        let theirs = app.post("/api/v1/sync", &who.auth, body.clone()).await;
        let told = told(theirs);
        assert!(told.is_empty(), "{told:#?}");
    }

    let eve = app.member("eve_too").await;
    for (who, expected) in [(&eve, StatusCode::OK), (&gil, StatusCode::NOT_FOUND)] {
        for path in [
            format!("/threads/channels/{}", there.channel),
            format!("/threads/messages/{}", there.thread),
        ] {
            let reply = app.get(&format!("/api/v1{path}"), &who.auth).await;
            assert_eq!(reply.status, expected, "{path}: {}", reply.body);
        }
    }
}

/// A handle is somebody's in each workspace, and a profile stays in its own.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_has_its_workspace_for_good(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let ana = app.member("ana").await;
    let other = app.member_elsewhere("ana").await;
    let by_handle = async |who: &Member| {
        let reply = app.get("/api/v1/profiles/by-handle/ana", &who.auth).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        id(&reply.body)
    };
    assert_eq!(by_handle(&ana).await, ana.profile_id.to_string());
    assert_eq!(by_handle(&other).await, other.profile_id.to_string());
    // Guests are in the site's own.
    let guest = una_testkit::Auth::None;
    let reply = app.get("/api/v1/profiles/by-handle/ana", &guest).await;
    assert_eq!(id(&reply.body), ana.profile_id.to_string());

    let refused = async |sql: &str| {
        let refused = sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await;
        refused.expect_err(sql).to_string()
    };
    let moved = refused("UPDATE profiles SET workspace_id = 2 WHERE workspace_id = 1").await;
    assert!(moved.contains("stays in its workspace"), "{moved}");
    // With more than one, what makes a profile says which it is in.
    let unsaid = refused(
        "INSERT INTO profiles (id, account_id, kind, display_name)
         SELECT 1, account_id, 'person', 'x' FROM profiles LIMIT 1",
    )
    .await;
    assert!(unsaid.contains("workspace_id"), "{unsaid}");
}

/// The database refuses a tie between two workspaces, whatever wrote it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_database_refuses_ties_across(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let there = There::new(&app).await;
    let zoe = app.member_elsewhere("zoe").await;
    let (ana, zoe) = (there.ana.profile_id, zoe.profile_id);
    let (low, high) = (ana.min(zoe), ana.max(zoe));
    let (group, conversation) = (&there.group, &there.conversation);
    for sql in [
        format!("follows (follower_id, followee_id) VALUES ({zoe}, {ana})"),
        format!("friendships (a_id, b_id) VALUES ({low}, {high})"),
        format!("friend_requests (from_id, to_id) VALUES ({zoe}, {ana})"),
        format!("blocks (blocker_id, blocked_id) VALUES ({zoe}, {ana})"),
        format!("mutes (muter_id, muted_id) VALUES ({zoe}, {ana})"),
        format!("dismissed_profiles (profile_id, dismissed_id) VALUES ({zoe}, {ana})"),
        format!(
            "group_members (group_id, profile_id, role, status) VALUES ({group}, {zoe}, 'member', 'active')"
        ),
        format!(
            "conversation_members (conversation_id, profile_id) VALUES ({conversation}, {zoe})"
        ),
        format!(
            "content (id, kind, author_id, context_id, audience) VALUES (1, 'post', {zoe}, {group}, 'context')"
        ),
    ] {
        let sql = format!("INSERT INTO {sql}");
        let refused = sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
            .execute(&pool)
            .await;
        let error = refused.expect_err(&sql);
        let constraint = error.as_database_error().and_then(|e| e.constraint());
        assert_eq!(constraint, Some("one_workspace"), "{sql}: {error}");
    }
}

/// `@ana` is who has the handle where it is written, and nobody elsewhere.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_mention_stays_in_its_workspace(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let zoe = app.member_elsewhere("zoe").await;
    let told = async |who: &Member| {
        app.kernel.run_pending().await.unwrap();
        let reply = app.get("/api/v1/notifications", &who.auth).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        reply.body["items"].as_array().unwrap().len()
    };
    let says = async |who: &Member| {
        let post = app.post_by(who).text("Ask @ana about it").create().await;
        let body = json!({ "body": "And @ana again" });
        let path = format!("/content/{}/comments", post.id);
        done(&app, Method::POST, &path, who, body).await;
    };
    // Nobody is called that where zoe is.
    says(&zoe).await;
    assert_eq!(told(&ana).await, 0);

    let other = app.member_elsewhere("ana").await;
    says(&zoe).await;
    assert_eq!(told(&ana).await, 0);
    let theirs = told(&other).await;
    assert!(theirs > 0);

    says(&bob).await;
    assert!(told(&ana).await > 0);
    assert_eq!(told(&other).await, theirs);
}
