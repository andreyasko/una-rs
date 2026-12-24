//! What deleting a profile or an account does to what it wrote and holds,
//! across the modules (docs/web-member-settings.md, gaps 10 and 12): a
//! profile that owns groups stays, and `delete_content` erases its items,
//! comments and messages in the background, every job run twice.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_testkit::{Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::with_modules(pool, modules::all(), |_| {}).await
}

async fn created(app: &TestApp, uri: &str, who: &Member, body: Value) -> Value {
    let reply = app.post(uri, &who.auth, body).await;
    assert!(reply.status.is_success(), "{uri}: {}", reply.body);
    reply.body
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

async fn organization(app: &TestApp, member: &Member) -> Id {
    let org = created(
        app,
        "/api/v1/profiles",
        member,
        json!({ "kind": "organization", "display_name": "Ana's Boats", "handle": "boats" }),
    )
    .await;
    serde_json::from_value(org["id"].clone()).unwrap()
}

async fn act_as(app: &TestApp, member: &Member, profile: Id) {
    let reply = app
        .put(
            "/api/v1/me/active-profile",
            &member.auth,
            json!({ "profile_id": profile }),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

async fn comment(app: &TestApp, who: &Member, item: &str, parent: Option<&str>) -> String {
    id(&created(
        app,
        &format!("/api/v1/content/{item}/comments"),
        who,
        json!({ "body": "A comment", "parent_id": parent }),
    )
    .await)
}

async fn comments_count(pool: &PgPool, item: &str) -> i32 {
    sqlx::query_scalar("SELECT comments FROM content_stats WHERE content_id = $1")
        .bind(item.parse::<i64>().unwrap())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// A profile that owns a group isn't deleted until the group has another
/// owner or is gone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_that_owns_groups_stays(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let group = id(&created(
        &app,
        "/api/v1/groups",
        &ana,
        json!({ "display_name": "Sailing" }),
    )
    .await);
    act_as(&app, &ana, ana.profile_id).await;
    app.confirm(&ana).await;

    let refused = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    refused.assert_problem(StatusCode::CONFLICT, "owns_groups");
    assert!(
        refused.body["detail"].as_str().unwrap().contains('1'),
        "{}",
        refused.body
    );

    // Once the group is deleted, the profile may go.
    act_as(&app, &ana, org).await;
    let gone = app
        .delete(&format!("/api/v1/groups/{group}"), &ana.auth)
        .await;
    assert!(gone.status.is_success(), "{}", gone.body);
    let deleted = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
}

/// With `delete_content`, what the profile wrote goes: its post with the
/// comments on it, a comment of its with no replies, its message (a
/// deleted message in the conversation); a comment of its that was
/// answered stays as a placeholder with no words or author. Counters
/// follow. What another profile of the account wrote stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_a_profile_with_its_content_erases_what_it_wrote(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let kept = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Ana's", "body_html": "<p>Stays</p>" }),
    )
    .await);
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let post = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Boats", "body_html": "<p>For sale</p>" }),
    )
    .await);
    comment(&app, &bob, &post, None).await;
    let bobs = id(&created(
        &app,
        "/api/v1/posts",
        &bob,
        json!({ "title": "Bob's", "body_html": "<p>Ask me</p>" }),
    )
    .await);
    let answered = comment(&app, &ana, &bobs, None).await;
    let reply = comment(&app, &bob, &bobs, Some(&answered)).await;
    let lone = comment(&app, &ana, &bobs, None).await;
    // Its own reply under its own comment goes first, so that one goes too.
    let own_thread = comment(&app, &ana, &bobs, None).await;
    comment(&app, &ana, &bobs, Some(&own_thread)).await;
    assert_eq!(comments_count(&pool, &bobs).await, 5);
    let conversation = created(
        &app,
        "/api/v1/conversations",
        &ana,
        json!({ "member_ids": [bob.profile_id], "text": "Hi Bob" }),
    )
    .await;
    let conversation = id(&conversation);
    created(
        &app,
        &format!("/api/v1/conversations/{conversation}/messages"),
        &bob,
        json!({ "text": "Hi" }),
    )
    .await;
    act_as(&app, &ana, ana.profile_id).await;
    app.confirm(&ana).await;

    let deleted = app
        .delete(
            &format!("/api/v1/profiles/{org}?delete_content=true"),
            &ana.auth,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;

    assert_eq!(
        app.get(&format!("/api/v1/posts/{post}"), &bob.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE author_id = $1")
        .bind(org.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 1, "the placeholder alone");
    let thread = app
        .get(&format!("/api/v1/content/{bobs}/comments"), &bob.auth)
        .await;
    assert_eq!(thread.status, StatusCode::OK, "{}", thread.body);
    let items = thread.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{}", thread.body);
    assert_eq!(items[0]["id"], json!(answered));
    assert_eq!(items[0]["deleted"], json!(true));
    assert_eq!(items[0]["body"], "");
    assert!(items[0]["author"].is_null());
    let replies = app
        .get(&format!("/api/v1/comments/{answered}/replies"), &bob.auth)
        .await;
    assert_eq!(replies.body["items"][0]["id"], json!(reply));
    assert!(replies.body["items"][0].get("deleted").is_none());
    // Bob's reply and the placeholder above it.
    assert_eq!(comments_count(&pool, &bobs).await, 2);
    let lone_there: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM content WHERE id = $1)")
            .bind(lone.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!lone_there);

    let messages = app
        .get(
            &format!("/api/v1/conversations/{conversation}/messages"),
            &bob.auth,
        )
        .await;
    assert_eq!(messages.status, StatusCode::OK, "{}", messages.body);
    let by_deleted: Vec<&Value> = messages.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["deleted"] == json!(true))
        .collect();
    assert_eq!(by_deleted.len(), 1, "{}", messages.body);
    assert_eq!(by_deleted[0]["body_html"], "");
    assert_eq!(
        messages.body["items"].as_array().unwrap().len(),
        2,
        "bob's stays"
    );

    // The account's person keeps what it wrote.
    assert_eq!(
        app.get(&format!("/api/v1/posts/{kept}"), &bob.auth)
            .await
            .status,
        StatusCode::OK
    );

    // Bob deletes his reply: the placeholder answers nothing now and goes,
    // and the item's count with it.
    let removed = app
        .delete(&format!("/api/v1/comments/{reply}"), &bob.auth)
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    let thread = app
        .get(&format!("/api/v1/content/{bobs}/comments"), &bob.auth)
        .await;
    assert_eq!(thread.body["items"], json!([]), "{}", thread.body);
    assert_eq!(comments_count(&pool, &bobs).await, 0);
    let placeholder_there: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM content WHERE id = $1)")
            .bind(answered.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!placeholder_there);
}

async fn stats(pool: &PgPool, profile: Id) -> (i32, i32, i32) {
    sqlx::query_as("SELECT followers, following, friends FROM profile_stats WHERE profile_id = $1")
        .bind(profile.get())
        .fetch_optional(pool)
        .await
        .unwrap()
        .unwrap_or((0, 0, 0))
}

async fn count(pool: &PgPool, sql: &str, id: i64) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Deleting a profile drops what it was tied to, both ways: follows,
/// friendships, friend requests, the mutes and blocks it made, its group
/// memberships; the others' counts and the group's member count go down.
/// What it marked stays, as it asked nothing more.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_profiles_ties_go_with_their_counts(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let group = id(&created(
        &app,
        "/api/v1/groups",
        &bob,
        json!({ "display_name": "Sailing" }),
    )
    .await);
    let bobs = id(&created(
        &app,
        "/api/v1/posts",
        &bob,
        json!({ "title": "Bob's", "body_html": "<p>Hi</p>" }),
    )
    .await);
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let on = |who: &Member, what: &str| format!("/api/v1/profiles/{}/{what}", who.profile_id);
    created(&app, &on(&bob, "follow"), &ana, json!({})).await;
    let back = app
        .post(
            &format!("/api/v1/profiles/{org}/follow"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert!(back.status.is_success(), "{}", back.body);
    created(&app, &on(&cyd, "friend"), &ana, json!({})).await;
    let accept = app
        .post(
            &format!("/api/v1/profiles/{org}/friend"),
            &cyd.auth,
            json!({}),
        )
        .await;
    assert!(accept.status.is_success(), "{}", accept.body);
    created(&app, &on(&dan, "friend"), &ana, json!({})).await;
    created(&app, &on(&dan, "mute"), &ana, json!({})).await;
    let eve = app.member("eve").await;
    created(&app, &on(&eve, "block"), &ana, json!({})).await;
    created(
        &app,
        &format!("/api/v1/groups/{group}/membership"),
        &ana,
        json!({}),
    )
    .await;
    let reacted = app
        .put(
            &format!("/api/v1/content/{bobs}/reaction"),
            &ana.auth,
            json!({ "kind": "like" }),
        )
        .await;
    assert!(reacted.status.is_success(), "{}", reacted.body);
    assert_eq!(stats(&pool, bob.profile_id).await, (1, 1, 0));
    assert_eq!(stats(&pool, cyd.profile_id).await, (1, 1, 1));
    let group_id = group.parse::<i64>().unwrap();
    let members = "SELECT member_count::bigint FROM groups WHERE id = $1";
    assert_eq!(count(&pool, members, group_id).await, 2);
    act_as(&app, &ana, ana.profile_id).await;
    app.confirm(&ana).await;

    let deleted = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;

    assert_eq!(stats(&pool, bob.profile_id).await, (0, 0, 0));
    assert_eq!(stats(&pool, cyd.profile_id).await, (0, 0, 0));
    assert_eq!(stats(&pool, org).await, (0, 0, 0));
    let o = org.get();
    for sql in [
        "SELECT count(*) FROM follows WHERE follower_id = $1 OR followee_id = $1",
        "SELECT count(*) FROM friendships WHERE a_id = $1 OR b_id = $1",
        "SELECT count(*) FROM friend_requests WHERE from_id = $1 OR to_id = $1",
        "SELECT count(*) FROM mutes WHERE muter_id = $1",
        "SELECT count(*) FROM blocks WHERE blocker_id = $1",
        "SELECT count(*) FROM group_members WHERE profile_id = $1",
    ] {
        assert_eq!(count(&pool, sql, o).await, 0, "{sql}");
    }
    assert_eq!(count(&pool, members, group_id).await, 1);
    // What it marked stays: it asked for nothing more.
    let reactions = "SELECT count(*) FROM reactions WHERE profile_id = $1";
    assert_eq!(count(&pool, reactions, o).await, 1);
    let connections = app
        .get(
            &format!("/api/v1/profiles/{}/connections", bob.profile_id),
            &dan.auth,
        )
        .await;
    assert_eq!(connections.body["followers"], 0, "{}", connections.body);
}

/// Deleting the account drops its profiles' ties as deleting each would,
/// and erases what they marked with the counts they added to: reactions,
/// votes, poll votes, favorites, and reactions to and saves of messages.
/// What they wrote stays, as it asked nothing more.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_the_account_erases_its_marks(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = created(
        &app,
        "/api/v1/posts",
        &bob,
        json!({ "title": "Bob's", "body_html": "<p>Vote</p>",
                "poll": { "question": "Which?", "options": ["One", "Two"] } }),
    )
    .await;
    let item = id(&post);
    let poll = post["poll"]["id"].as_str().unwrap().to_owned();
    let option = post["poll"]["options"][0]["id"].clone();
    let follow = format!("/api/v1/profiles/{}/follow", bob.profile_id);
    created(&app, &follow, &ana, json!({})).await;
    for (uri, body) in [
        (
            format!("/api/v1/content/{item}/reaction"),
            json!({ "kind": "like" }),
        ),
        (
            format!("/api/v1/content/{item}/vote"),
            json!({ "value": 1 }),
        ),
        (format!("/api/v1/content/{item}/favorite"), json!({})),
        (
            format!("/api/v1/polls/{poll}/vote"),
            json!({ "option_id": option }),
        ),
    ] {
        let reply = app.put(&uri, &ana.auth, body).await;
        assert!(reply.status.is_success(), "{uri}: {}", reply.body);
    }
    let conversation = created(
        &app,
        "/api/v1/conversations",
        &bob,
        json!({ "member_ids": [ana.profile_id], "text": "Hi Ana" }),
    )
    .await;
    let message = conversation["last_message"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for uri in [
        format!("/api/v1/messages/{message}/reactions/%F0%9F%91%8D"),
        format!("/api/v1/messages/{message}/save"),
    ] {
        let reply = app.put(&uri, &ana.auth, json!({})).await;
        assert!(reply.status.is_success(), "{uri}: {}", reply.body);
    }
    let mine = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Ana's", "body_html": "<p>Stays</p>" }),
    )
    .await);
    let item_id = item.parse::<i64>().unwrap();
    let stat =
        |column: &str| format!("SELECT {column}::bigint FROM content_stats WHERE content_id = $1");
    assert_eq!(count(&pool, &stat("reactions"), item_id).await, 1);
    assert_eq!(stats(&pool, bob.profile_id).await, (1, 0, 0));

    let gone = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "current_password": "a long passphrase" }),
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;

    for column in ["reactions", "favorites", "score_up"] {
        assert_eq!(count(&pool, &stat(column), item_id).await, 0, "{column}");
    }
    let reaction_counts =
        "SELECT coalesce(sum(count), 0)::bigint FROM reaction_counts WHERE target_id = $1";
    assert_eq!(count(&pool, reaction_counts, item_id).await, 0);
    let polls = "SELECT voters::bigint FROM polls WHERE content_id = $1";
    assert_eq!(count(&pool, polls, item_id).await, 0);
    let options = "SELECT sum(o.votes)::bigint FROM poll_options o JOIN polls p ON p.id = o.poll_id WHERE p.content_id = $1";
    assert_eq!(count(&pool, options, item_id).await, 0);
    let a = ana.profile_id.get();
    for sql in [
        "SELECT count(*) FROM reactions WHERE profile_id = $1",
        "SELECT count(*) FROM votes WHERE profile_id = $1",
        "SELECT count(*) FROM poll_votes WHERE profile_id = $1",
        "SELECT count(*) FROM favorites WHERE profile_id = $1",
        "SELECT count(*) FROM message_reactions WHERE profile_id = $1",
        "SELECT count(*) FROM message_saves WHERE profile_id = $1",
        "SELECT count(*) FROM follows WHERE follower_id = $1",
    ] {
        assert_eq!(count(&pool, sql, a).await, 0, "{sql}");
    }
    assert_eq!(stats(&pool, bob.profile_id).await, (0, 0, 0));
    // What it wrote stays without `delete_content`.
    assert_eq!(
        app.get(&format!("/api/v1/posts/{mine}"), &bob.auth)
            .await
            .status,
        StatusCode::OK
    );
}

/// An upload of a small picture, by its id.
async fn upload(app: &TestApp, who: &Member) -> String {
    let image = image::RgbImage::from_pixel(16, 12, image::Rgb([200, 100, 50]));
    let mut bytes = Vec::new();
    image
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    let upload = app.upload(&who.auth, "boat.jpg", &bytes).await;
    assert_eq!(upload.status, StatusCode::CREATED, "{}", upload.body);
    id(&upload.body)
}

/// Makes an upload a profile's `avatar` or `cover`.
async fn set_picture(app: &TestApp, who: &Member, profile: Id, which: &str, media: &str) {
    let set = app
        .put(
            &format!("/api/v1/profiles/{profile}/{which}"),
            &who.auth,
            json!({ "media_id": media }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
}

/// Every upload, and whether it expires.
async fn uploads(pool: &PgPool) -> Vec<(String, bool)> {
    sqlx::query_as("SELECT id::text, expires_at IS NOT NULL FROM media ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

/// The pictures a profile's row names: its avatar and its cover.
async fn pictures(pool: &PgPool, profile: Id) -> (Option<i64>, Option<i64>) {
    sqlx::query_as("SELECT avatar_media_id, cover_media_id FROM profiles WHERE id = $1")
        .bind(profile.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Runs the uploads' cleanup as if every upload let go had expired.
async fn prune(app: &TestApp, pool: &PgPool) {
    sqlx::query(
        "UPDATE media SET expires_at = now() - interval '1 minute' WHERE expires_at IS NOT NULL",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, 'media.prune_uploads', 'null')")
        .execute(pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
}

/// An erased item's uploads expire with it, and the uploads' prune deletes
/// them with their stored files.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_erased_items_uploads_go(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let media = upload(&app, &ana).await;
    created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Boats", "body_html": "<p>For sale</p>", "media_ids": [media] }),
    )
    .await;
    act_as(&app, &ana, ana.profile_id).await;
    app.confirm(&ana).await;
    let deleted = app
        .delete(
            &format!("/api/v1/profiles/{org}?delete_content=true"),
            &ana.auth,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    let media_id = media.parse::<i64>().unwrap();
    let expiring =
        "SELECT count(*) FROM media WHERE id = $1 AND content_id IS NULL AND expires_at <= now()";
    assert_eq!(count(&pool, expiring, media_id).await, 1);

    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, 'media.prune_uploads', 'null')")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        count(&pool, "SELECT count(*) FROM media WHERE id = $1", media_id).await,
        0
    );
}

/// Without `delete_content`, what the profile wrote stays, under a
/// profile no one can open; deleting the account with it erases what its
/// profiles wrote.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn content_goes_only_when_asked(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let theirs = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Boats", "body_html": "<p>For sale</p>" }),
    )
    .await);
    act_as(&app, &ana, ana.profile_id).await;
    let mine = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Mine", "body_html": "<p>Hello</p>" }),
    )
    .await);
    app.confirm(&ana).await;
    let deleted = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    assert_eq!(
        app.get(&format!("/api/v1/posts/{theirs}"), &bob.auth)
            .await
            .status,
        StatusCode::OK
    );

    let gone = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "current_password": "a long passphrase", "delete_content": true }),
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
    for post in [&theirs, &mine] {
        assert_eq!(
            app.get(&format!("/api/v1/posts/{post}"), &bob.auth)
                .await
                .status,
            StatusCode::NOT_FOUND
        );
    }
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE author_id = ANY($1)")
        .bind(vec![org.get(), ana.profile_id.get()])
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// An erased event with a talk waits for its talk, which goes a batch at
/// a time, then goes too; until then it is deleted for everyone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_erased_events_talk_goes_first(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let org = organization(&app, &ana).await;
    act_as(&app, &ana, org).await;
    let event = id(&created(
        &app,
        "/api/v1/events",
        &ana,
        json!({
            "title": "Regatta",
            "starts_at": "2099-01-01T18:00:00Z",
            "timezone": "Europe/Berlin",
            "location": "The bay",
        }),
    )
    .await);
    let talk = app
        .put(
            &format!("/api/v1/events/{event}/conversation"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(talk.status.is_success(), "{}", talk.body);
    let talk = id(&talk.body);
    act_as(&app, &ana, ana.profile_id).await;
    app.confirm(&ana).await;
    let deleted = app
        .delete(
            &format!("/api/v1/profiles/{org}?delete_content=true"),
            &ana.auth,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    app.sync().await;

    let event_id = event.parse::<i64>().unwrap();
    let state: Option<String> = sqlx::query_scalar("SELECT state::text FROM content WHERE id = $1")
        .bind(event_id)
        .fetch_optional(&pool)
        .await
        .unwrap();
    let talk_there: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM conversations WHERE id = $1)")
            .bind(talk.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    // The talk's deletion ran in the same round; the event waits for the
    // next look, a minute on, and is deleted for everyone meanwhile.
    assert!(!talk_there);
    assert_eq!(state.as_deref(), Some("deleted"));
    assert_eq!(
        app.get(&format!("/api/v1/events/{event}"), &ana.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'social.erase_profile'")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let left: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM content WHERE id = $1)")
        .bind(event_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!left);
}

/// A deleted profile names no pictures, and its uploads expire and are
/// deleted; one another profile of the account also shows stays. What it
/// wrote shows no picture of it from then on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_profiles_pictures_go(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let org = organization(&app, &ana).await;
    let (face, shared) = (upload(&app, &ana).await, upload(&app, &ana).await);
    set_picture(&app, &ana, org, "avatar", &face).await;
    set_picture(&app, &ana, org, "cover", &shared).await;
    set_picture(&app, &ana, ana.profile_id, "avatar", &shared).await;
    act_as(&app, &ana, org).await;
    let post = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Boats", "body_html": "<p>For sale</p>" }),
    )
    .await);
    act_as(&app, &ana, ana.profile_id).await;
    app.kernel.run_pending().await.unwrap();
    let post = format!("/api/v1/posts/{post}");
    let image = format!("/api/v1/images/{face}");
    assert_eq!(
        app.get(&post, &bob.auth).await.body["author"]["avatar"],
        image.as_str()
    );
    assert_eq!(app.raw(&image).await.0, StatusCode::OK);

    app.confirm(&ana).await;
    let deleted = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(pictures(&pool, org).await, (None, None));
    assert_eq!(
        uploads(&pool).await,
        [(face.clone(), true), (shared.clone(), false)]
    );
    let after = app.get(&post, &bob.auth).await;
    assert_eq!(after.status, StatusCode::OK, "{}", after.body);
    assert!(after.body["author"]["avatar"].is_null(), "{}", after.body);
    assert_eq!(app.raw(&image).await.0, StatusCode::NOT_FOUND);

    prune(&app, &pool).await;
    assert_eq!(uploads(&pool).await, [(shared.clone(), false)]);
    assert_eq!(
        pictures(&pool, ana.profile_id).await,
        (Some(shared.parse().unwrap()), None)
    );
}

/// Deleting the account lets go of the pictures of all its profiles, one
/// two of them share too; a group's picture that its owner uploaded is the
/// group's, and stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_accounts_pictures_go(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let org = organization(&app, &ana).await;
    let (face, shared, clubs) = (
        upload(&app, &ana).await,
        upload(&app, &ana).await,
        upload(&app, &ana).await,
    );
    set_picture(&app, &ana, ana.profile_id, "avatar", &face).await;
    set_picture(&app, &ana, ana.profile_id, "cover", &shared).await;
    set_picture(&app, &ana, org, "avatar", &shared).await;
    let club: Id = serde_json::from_value(
        created(
            &app,
            "/api/v1/groups",
            &ana,
            json!({ "display_name": "Sailing" }),
        )
        .await["id"]
            .clone(),
    )
    .unwrap();
    set_picture(&app, &ana, club, "avatar", &clubs).await;
    let bobs = upload(&app, &bob).await;
    set_picture(&app, &bob, bob.profile_id, "avatar", &bobs).await;
    app.kernel.run_pending().await.unwrap();

    let gone = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "current_password": "a long passphrase" }),
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(pictures(&pool, ana.profile_id).await, (None, None));
    assert_eq!(pictures(&pool, org).await, (None, None));
    assert_eq!(
        uploads(&pool).await,
        [
            (face, true),
            (shared, true),
            (clubs.clone(), false),
            (bobs.clone(), false)
        ]
    );
    prune(&app, &pool).await;
    assert_eq!(uploads(&pool).await, [(clubs, false), (bobs, false)]);
}

/// Whether an upload is there, and expires.
async fn expires(pool: &PgPool, media: &str) -> Option<bool> {
    sqlx::query_scalar("SELECT expires_at IS NOT NULL FROM media WHERE id = $1")
        .bind(media.parse::<i64>().unwrap())
        .fetch_optional(pool)
        .await
        .unwrap()
}

/// Sends Bob a message from Ana with an upload, and answers the message's
/// address and its conversation's messages'.
async fn message_with(app: &TestApp, ana: &Member, bob: &Member, media: &str) -> (String, String) {
    let conversation = created(
        app,
        "/api/v1/conversations",
        ana,
        json!({ "member_ids": [bob.profile_id], "text": "Hello" }),
    )
    .await;
    let messages = format!("/api/v1/conversations/{}/messages", id(&conversation));
    let sent = created(app, &messages, ana, json!({ "media_ids": [media] })).await;
    (format!("/api/v1/messages/{}", id(&sent)), messages)
}

/// A message's file may become a profile's picture too. Deleting the message
/// leaves it to the profile, and it goes when the profile lets it go. The
/// other way round, a message takes no upload that is a picture already.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_messages_file_stays_a_picture(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for which in ["avatar", "cover"] {
        let media = upload(&app, &ana).await;
        let (message, messages) = message_with(&app, &ana, &bob, &media).await;
        set_picture(&app, &ana, ana.profile_id, which, &media).await;
        let deleted = app.delete(&message, &ana.auth).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
        assert_eq!(expires(&pool, &media).await, Some(false), "{which}");
        prune(&app, &pool).await;
        let image = format!("/api/v1/images/{media}");
        assert_eq!(app.raw(&image).await.0, StatusCode::OK, "{which}");

        let again = app
            .post(&messages, &ana.auth, json!({ "media_ids": [media] }))
            .await;
        assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY, "{which}");

        let cleared = app
            .delete(
                &format!("/api/v1/profiles/{}/{which}", ana.profile_id),
                &ana.auth,
            )
            .await;
        assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.body);
        assert_eq!(expires(&pool, &media).await, Some(true), "{which}");
        prune(&app, &pool).await;
    }
}

/// A profile's picture may be attached to a post too. The post's edit, or its
/// erasure, leaves it to the profile. The other way round, a profile takes no
/// upload that is a post's already.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_posts_file_stays_a_picture(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let org = organization(&app, &ana).await;
    for which in ["avatar", "cover"] {
        let media = upload(&app, &ana).await;
        set_picture(&app, &ana, ana.profile_id, which, &media).await;
        let post = id(&created(
            &app,
            "/api/v1/posts",
            &ana,
            json!({ "title": "Boats", "body_html": "<p>Hi</p>", "media_ids": [media] }),
        )
        .await);
        let edited = app
            .patch(
                &format!("/api/v1/posts/{post}"),
                &ana.auth,
                json!({ "media_ids": [] }),
            )
            .await;
        assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
        assert_eq!(expires(&pool, &media).await, Some(false), "{which}, edited");
    }

    let (face, shown) = (upload(&app, &ana).await, upload(&app, &ana).await);
    set_picture(&app, &ana, ana.profile_id, "avatar", &face).await;
    act_as(&app, &ana, org).await;
    created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Boats", "body_html": "<p>Hi</p>", "media_ids": [face, shown] }),
    )
    .await;
    act_as(&app, &ana, ana.profile_id).await;
    let taken = app
        .put(
            &format!("/api/v1/profiles/{}/cover", ana.profile_id),
            &ana.auth,
            json!({ "media_id": shown }),
        )
        .await;
    assert_eq!(
        (taken.status, taken.code()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_input")),
        "{}",
        taken.body
    );
    app.confirm(&ana).await;
    let deleted = app
        .delete(
            &format!("/api/v1/profiles/{org}?delete_content=true"),
            &ana.auth,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(expires(&pool, &face).await, Some(false), "erased");
    assert_eq!(expires(&pool, &shown).await, Some(true));
    prune(&app, &pool).await;
    assert_eq!(expires(&pool, &shown).await, None);
    assert_eq!(
        pictures(&pool, ana.profile_id).await.0,
        Some(face.parse().unwrap())
    );
    assert_eq!(
        app.raw(&format!("/api/v1/images/{face}")).await.0,
        StatusCode::OK
    );
}

/// A message's file attached to a post stays the message's when the post
/// goes, and the post's when the message does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_message_and_a_post_share_a_file(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let media = upload(&app, &ana).await;
    let (message, _) = message_with(&app, &ana, &bob, &media).await;
    let post = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Boats", "body_html": "<p>Hi</p>", "media_ids": [media] }),
    )
    .await);
    let post = format!("/api/v1/posts/{post}");
    let set = async |media_ids: Value| {
        let edited = app
            .patch(&post, &ana.auth, json!({ "media_ids": media_ids }))
            .await;
        assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    };
    set(json!([])).await;
    assert_eq!(expires(&pool, &media).await, Some(false), "the message's");
    set(json!([media])).await;
    let deleted = app.delete(&message, &ana.auth).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    assert_eq!(expires(&pool, &media).await, Some(false), "the post's");
    set(json!([])).await;
    assert_eq!(expires(&pool, &media).await, Some(true), "no one's");
}
