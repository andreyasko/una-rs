//! What a workspace's guest sees and may do: the groups they were asked into
//! and the people in them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Member, TestApp};

/// A workspace with a group the guest is in and one they aren't, and a member
/// who is in neither.
struct Scene {
    owner: Owner,
    mel: Member,
    guest: Member,
    shared: String,
    other: String,
}

async fn scene(app: &TestApp) -> Scene {
    let owner = owner(app, "ana").await;
    let shared = group(app, &owner.member, json!({ "display_name": "Shared" })).await;
    let other = group(app, &owner.member, json!({ "display_name": "Other" })).await;
    let mel = joined(app, &owner, "mel", "member", &[]).await;
    let guest = joined(app, &owner, "gil", "guest", &[&shared]).await;
    Scene {
        owner,
        mel,
        guest,
        shared,
        other,
    }
}

async fn status(app: &TestApp, who: &Member, path: &str) -> StatusCode {
    call(app, Method::GET, path, &who.auth, None).await.status
}

async fn listed(app: &TestApp, who: &Member, path: &str) -> Vec<String> {
    let list = call(app, Method::GET, path, &who.auth, None).await;
    assert_eq!(list.status, StatusCode::OK, "{path}: {}", list.body);
    let items = list.body["items"].as_array().unwrap();
    let mut ids: Vec<String> = items.iter().map(|i| text(i, "id")).collect();
    ids.sort();
    ids
}

async fn post(app: &TestApp, who: &Member, body: Value) -> (StatusCode, Value) {
    let made = call(app, Method::POST, "/posts", &who.auth, Some(body)).await;
    (made.status, made.body)
}

fn sorted(ids: &[String]) -> Vec<String> {
    let mut ids = ids.to_vec();
    ids.sort();
    ids
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guest_sees_their_groups_and_the_people_in_them(pool: PgPool) {
    let app = app(&pool).await;
    let s = scene(&app).await;
    let (ana, gil) = (&s.owner.member, &s.guest);
    let [ana_id, mel_id, gil_id] = [ana, &s.mel, gil].map(|m| m.profile_id.to_string());

    assert_eq!(
        listed(&app, gil, "/people").await,
        sorted(&[ana_id.clone(), gil_id.clone()])
    );
    assert_eq!(listed(&app, gil, "/groups").await, [s.shared.as_str()]);
    for (path, seen) in [
        (format!("/profiles/{ana_id}"), true),
        (format!("/profiles/{mel_id}"), false),
        (format!("/groups/{}", s.shared), true),
        (format!("/groups/{}", s.other), false),
    ] {
        let expected = if seen {
            StatusCode::OK
        } else {
            StatusCode::NOT_FOUND
        };
        assert_eq!(status(&app, gil, &path).await, expected, "{path}");
    }
    // Who isn't a guest sees them all, the guest with them.
    assert_eq!(
        listed(&app, &s.mel, "/people").await,
        sorted(&[ana_id, mel_id.clone(), gil_id])
    );

    // Somebody new in the group is there at once, and gone when they leave.
    let membership = format!("/groups/{}/membership", s.shared);
    let join = call(
        &app,
        Method::POST,
        &membership,
        &s.mel.auth,
        Some(json!({})),
    )
    .await;
    assert_eq!(join.status, StatusCode::OK, "{}", join.body);
    app.sync().await;
    let path = format!("/profiles/{mel_id}");
    assert_eq!(status(&app, gil, &path).await, StatusCode::OK);
    let left = call(&app, Method::DELETE, &membership, &s.mel.auth, None).await;
    assert!(left.status.is_success(), "{}", left.body);
    app.sync().await;
    assert_eq!(status(&app, gil, &path).await, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guest_reads_and_writes_in_their_groups_alone(pool: PgPool) {
    let app = app(&pool).await;
    let s = scene(&app).await;
    let (ana, gil) = (&s.owner.member, &s.guest);
    let words = |group: Option<&str>| json!({ "title": "Words", "body_html": "<p>Words</p>", "context_id": group });
    let mut posts = Vec::new();
    for group in [Some(s.shared.as_str()), Some(s.other.as_str()), None] {
        let (status, made) = post(&app, ana, words(group)).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        posts.push(text(&made, "id"));
    }
    assert_eq!(listed(&app, gil, "/posts").await, [posts[0].as_str()]);
    for (post, expected) in
        posts
            .iter()
            .zip([StatusCode::OK, StatusCode::NOT_FOUND, StatusCode::NOT_FOUND])
    {
        let path = format!("/posts/{post}");
        assert_eq!(status(&app, gil, &path).await, expected);
        assert_eq!(status(&app, &s.mel, &path).await, StatusCode::OK);
    }

    let (status_in, made) = post(&app, gil, words(Some(&s.shared))).await;
    assert_eq!(status_in, StatusCode::CREATED, "{made}");
    let (refused, body) = post(&app, gil, words(None)).await;
    assert_eq!(
        (refused, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("guests_post_in_groups"))
    );
    // A group they aren't in answers as one that isn't there.
    let (unknown, _) = post(&app, gil, words(Some(&s.other))).await;
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    let made = call(
        &app,
        Method::POST,
        "/groups",
        &gil.auth,
        Some(json!({ "display_name": "Mine" })),
    )
    .await;
    assert_eq!(made.status, StatusCode::FORBIDDEN);

    // What they're no longer in, they no longer see.
    let path = format!("/groups/{}/members/{}", s.shared, gil.profile_id);
    let out = call(&app, Method::DELETE, &path, &ana.auth, None).await;
    assert!(out.status.is_success(), "{}", out.body);
    app.sync().await;
    let path = format!("/posts/{}", posts[0]);
    assert_eq!(status(&app, gil, &path).await, StatusCode::NOT_FOUND);
}

/// Opening a group needs an invitation to it: by a member, or a link.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guest_enters_a_group_by_invitation(pool: PgPool) {
    let app = app(&pool).await;
    let s = scene(&app).await;
    let (ana, gil) = (&s.owner.member, &s.guest);
    let membership = format!("/groups/{}/membership", s.other);
    let join = async |body: Value| {
        call(&app, Method::POST, &membership, &gil.auth, Some(body))
            .await
            .status
    };
    assert_eq!(join(json!({})).await, StatusCode::NOT_FOUND);
    assert_eq!(
        join(json!({ "token": "made up" })).await,
        StatusCode::NOT_FOUND
    );
    let path = format!("/groups/{}/invite-links", s.other);
    let link = call(&app, Method::POST, &path, &ana.auth, Some(json!({}))).await;
    assert_eq!(link.status, StatusCode::CREATED, "{}", link.body);
    let token = text(&link.body, "token");
    assert_eq!(join(json!({ "token": token })).await, StatusCode::OK);
    app.sync().await;
    let path = format!("/groups/{}", s.other);
    assert_eq!(status(&app, gil, &path).await, StatusCode::OK);
}

/// Being written to needs no group, and lets the two know of each other.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_conversation_lets_a_guest_know_who_is_in_it(pool: PgPool) {
    let app = app(&pool).await;
    let s = scene(&app).await;
    let start = async |by: &Member, with: &Member| {
        let body = json!({ "member_ids": [with.profile_id] });
        let path = "/conversations";
        call(&app, Method::POST, path, &by.auth, Some(body)).await
    };
    let unknown = start(&s.guest, &s.mel).await;
    // Starting one isn't a guest's to do, whoever it is with.
    assert_eq!(unknown.status, StatusCode::FORBIDDEN, "{}", unknown.body);
    let made = start(&s.mel, &s.guest).await;
    assert!(made.status.is_success(), "{}", made.body);
    app.sync().await;
    let path = format!("/profiles/{}", s.mel.profile_id);
    assert_eq!(status(&app, &s.guest, &path).await, StatusCode::OK);
}

/// Naming a guest where they aren't tells them nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guest_hears_of_nothing_outside_their_groups(pool: PgPool) {
    let app = app(&pool).await;
    let s = scene(&app).await;
    for who in [&s.guest, &s.mel] {
        let handle = if who.profile_id == s.guest.profile_id {
            "gil"
        } else {
            "mel"
        };
        let path = format!("/profiles/{}", who.profile_id);
        let named = call(
            &app,
            Method::PATCH,
            &path,
            &who.auth,
            Some(json!({ "handle": handle })),
        )
        .await;
        assert_eq!(named.status, StatusCode::OK, "{}", named.body);
    }
    let told = async |who: &Member| {
        app.kernel.run_pending().await.unwrap();
        let list = call(&app, Method::GET, "/notifications", &who.auth, None).await;
        let items = list.body["items"].as_array().unwrap();
        items
            .iter()
            .filter(|n| n["kind"] == "social.mentioned")
            .count()
    };
    let words = |group: Option<&str>| json!({ "title": "Words", "body_html": "<p>Ask @gil or @mel</p>", "context_id": group });
    let (status, _) = post(&app, &s.owner.member, words(None)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!((told(&s.guest).await, told(&s.mel).await), (0, 1));
    let (status, _) = post(&app, &s.owner.member, words(Some(&s.shared))).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(told(&s.guest).await, 1);
    // Nor does a guest reach who they don't know of by naming them.
    let before = told(&s.mel).await;
    let (status, _) = post(&app, &s.guest, words(Some(&s.shared))).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(told(&s.mel).await, before);
}

/// Nobody makes themselves known to a guest they share nothing with.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guest_is_followed_by_those_they_know_of(pool: PgPool) {
    let app = app(&pool).await;
    let s = scene(&app).await;
    let (ana, gil) = (&s.owner.member, &s.guest);
    let tie = async |who: &Member, how: &str| {
        let path = format!("/profiles/{}/{how}", gil.profile_id);
        let tied = call(&app, Method::POST, &path, &who.auth, Some(json!({}))).await;
        (tied.status, tied.body["code"].as_str().map(str::to_owned))
    };
    let heard = async || {
        app.kernel.run_pending().await.unwrap();
        let mut answers = String::new();
        for path in ["/notifications", "/me/friend-requests"] {
            let list = call(&app, Method::GET, path, &gil.auth, None).await;
            assert_eq!(list.status, StatusCode::OK, "{}", list.body);
            answers += &list.body.to_string();
        }
        [&s.mel, ana].map(|m| answers.contains(&m.profile_id.to_string()))
    };
    for how in ["follow", "friend"] {
        let refused = (StatusCode::FORBIDDEN, Some("guest_out_of_reach".to_owned()));
        assert_eq!(tie(&s.mel, how).await, refused);
        assert!(tie(ana, how).await.0.is_success());
    }
    assert_eq!(heard().await, [false, true]);

    // Asked while the two shared a group, which they no longer do.
    let membership = format!("/groups/{}/membership", s.shared);
    let join = Some(json!({}));
    let joined = call(&app, Method::POST, &membership, &s.mel.auth, join).await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    assert!(tie(&s.mel, "friend").await.0.is_success());
    let asking = async || {
        let list = call(&app, Method::GET, "/me/friend-requests", &gil.auth, None).await;
        list.body["items"].as_array().unwrap().len()
    };
    assert_eq!(asking().await, 2);
    let left = call(&app, Method::DELETE, &membership, &s.mel.auth, None).await;
    assert!(left.status.is_success(), "{}", left.body);
    assert_eq!(asking().await, 1);
}

/// A guest made a member sees the rest at once, and the other way round.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_of_role_changes_what_is_seen(pool: PgPool) {
    let app = app(&pool).await;
    let s = scene(&app).await;
    let path = format!("/groups/{}", s.other);
    for (role, expected) in [("member", StatusCode::OK), ("guest", StatusCode::NOT_FOUND)] {
        let set = set_role(&app, &s.owner.member, &s.owner.workspace, &s.guest, role).await;
        assert!(set.status.is_success(), "{}", set.body);
        app.sync().await;
        assert_eq!(status(&app, &s.guest, &path).await, expected, "{role}");
        let posts = if role == "member" { 1 } else { 0 };
        let words = json!({ "title": "Words", "body_html": "<p>Words</p>" });
        post(&app, &s.owner.member, words).await;
        assert!(listed(&app, &s.guest, "/posts").await.len() >= posts);
        if posts == 0 {
            assert!(listed(&app, &s.guest, "/posts").await.is_empty());
        }
    }
}

/// The threads of all one's groups (`/threads`) are a guest's own groups'
/// alone, and the other's are not there by their addresses either.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guests_threads_are_of_their_groups(pool: PgPool) {
    let app = app(&pool).await;
    let s = scene(&app).await;
    let mut started = Vec::new();
    let mut channels = Vec::new();
    for group in [&s.shared, &s.other] {
        let body = json!({ "context_id": group, "slug": "general", "name": "General" });
        let path = "/threads/channels";
        let made = call(&app, Method::POST, path, &s.owner.member.auth, Some(body)).await;
        assert!(made.status.is_success(), "{}", made.body);
        let channel = text(&made.body, "id");
        let path = format!("/threads/channels/{channel}/messages");
        let words = json!({ "body_html": "<p>Launch words</p>" });
        let made = call(&app, Method::POST, &path, &s.owner.member.auth, Some(words)).await;
        assert!(made.status.is_success(), "{}", made.body);
        started.push(text(&made.body, "id"));
        channels.push(channel);
    }
    app.sync().await;
    for path in ["/threads", "/threads?q=launch"] {
        assert_eq!(listed(&app, &s.owner.member, path).await, sorted(&started));
        assert_eq!(listed(&app, &s.guest, path).await, started[..1], "{path}");
    }
    let groups = call(&app, Method::GET, "/threads/groups", &s.guest.auth, None).await;
    assert_eq!(groups.status, StatusCode::OK, "{}", groups.body);
    let said = groups.body.to_string();
    assert!(
        said.contains(&s.shared) && !said.contains(&s.other),
        "{said}"
    );
    let path = format!("/threads/channels?context_id={}", s.other);
    assert!(listed(&app, &s.guest, &path).await.is_empty());
    for path in [
        format!("/threads/channels/{}", channels[1]),
        format!("/threads/channels/{}/messages", channels[1]),
        format!("/threads/messages/{}", started[1]),
    ] {
        assert_eq!(
            status(&app, &s.guest, &path).await,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}
