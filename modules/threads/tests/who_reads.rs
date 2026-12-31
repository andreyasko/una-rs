//! Who reads a channel, who writes in it, and what is said to everyone
//! else: that there is nothing there.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use support::{World, said, world};
use una_testkit::{Auth, Member};

/// Nothing of the channel or the message is there for `who`, by any way to
/// them.
async fn sees_nothing(w: &World, who: &Auth, message: &str) {
    let (channel, group) = (&w.channel, &w.group);
    for path in [
        format!("threads/channels/{channel}"),
        format!("threads/channels/{channel}/messages"),
        format!("threads/messages/{message}"),
        format!("threads/messages/{message}/replies"),
        format!("threads/messages/{message}/revisions"),
    ] {
        w.app
            .get(&format!("/api/v1/{path}"), who)
            .await
            .assert_problem(StatusCode::NOT_FOUND, "not_found");
    }
    w.app
        .get(&format!("/api/v1/threads/channels?context_id={group}"), who)
        .await
        .assert_page_len(0);
}

/// Nor can they write there, or do anything to it.
async fn changes_nothing(w: &World, who: &Member, message: &str) {
    let edit = json!({ "expected_revision": 1, "body_html": "mine" });
    for reply in [
        w.start(who, &w.channel, "in").await,
        w.answer(who, message, "in").await,
        w.edit(who, message, edit).await,
        w.delete(who, message).await,
        w.app
            .put(
                &format!("/api/v1/content/{message}/reaction"),
                &who.auth,
                json!({ "kind": "like" }),
            )
            .await,
    ] {
        reply.assert_problem(StatusCode::NOT_FOUND, "not_found");
    }
}

async fn is_nothing_to_anyone_else(pool: &PgPool, visibility: &str) {
    let w = world(pool, visibility).await;
    let message = w.says(&w.ann, "<p>for members</p>").await;
    w.replies(&w.ben, &message, "yes").await;
    sees_nothing(&w, &w.outsider.auth, &message).await;
    sees_nothing(&w, &Auth::None, &message).await;
    changes_nothing(&w, &w.outsider, &message).await;
    // Nor to the site's staff, who aren't in the group.
    w.app.grant(&w.outsider, "admin").await;
    sees_nothing(&w, &w.outsider.auth, &message).await;
    for path in [
        "threads/channels".to_owned(),
        format!("threads/channels/{}/messages", w.channel),
        format!("threads/messages/{message}/replies"),
    ] {
        w.app
            .post(&format!("/api/v1/{path}"), &Auth::None, json!({}))
            .await
            .assert_status(StatusCode::UNAUTHORIZED);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_closed_groups_channel_is_nothing_to_anyone_else(pool: PgPool) {
    is_nothing_to_anyone_else(&pool, "closed").await;
}

/// Of a public group too, whose posts anyone reads.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_public_groups_members_channel_is_nothing_to_anyone_else(pool: PgPool) {
    is_nothing_to_anyone_else(&pool, "public").await;
}

/// A secret group's are not even said to be there.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_secret_groups_channel_is_nothing_to_anyone_else(pool: PgPool) {
    is_nothing_to_anyone_else(&pool, "secret").await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_public_groups_channel_can_be_open_to_everyone(pool: PgPool) {
    let mut w = world(&pool, "public").await;
    w.channel = w.open("news", json!({ "readers": "everyone" })).await;
    let message = w.says(&w.ann, "<p>news</p>").await;
    for who in [&Auth::None, &w.outsider.auth] {
        assert_eq!(said(&w.threads(who, "").await.body), ["<p>news</p>"]);
        w.message(who, &message).await.assert_ok();
        let path = format!("/api/v1/threads/channels?context_id={}", w.group);
        let list = w.app.get(&path, who).await;
        // `general` is the members' still.
        assert_eq!(list.assert_page_len(1)[0]["slug"], "news");
    }
    let guest = w.message(&Auth::None, &message).await;
    assert_eq!(guest.body["message"]["viewer"], Value::Null);
    assert_eq!(guest.body["channel"]["viewer"], Value::Null);
    let reader = w.message(&w.outsider.auth, &message).await;
    assert_eq!(
        reader.body["channel"]["viewer"],
        json!({ "can_start": false, "can_reply": false, "can_manage": false, "following": false })
    );
    // Reading isn't being in it.
    w.start(&w.outsider, &w.channel, "hello")
        .await
        .assert_problem(StatusCode::FORBIDDEN, "not_a_member");
    w.answer(&w.outsider, &message, "hello")
        .await
        .assert_problem(StatusCode::FORBIDDEN, "not_a_member");

    // The group closes, and the channel with it, at once.
    w.change_group(json!({ "visibility": "closed" })).await;
    sees_nothing(&w, &w.outsider.auth, &message).await;
    sees_nothing(&w, &Auth::None, &message).await;
    w.message(&w.ben.auth, &message).await.assert_ok();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn who_leaves_the_group_leaves_what_they_wrote(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let message = w.says(&w.ann, "<p>mine</p>").await;
    w.replies(&w.ben, &message, "yes").await;
    w.leave(&w.ann).await;
    let edit = json!({ "expected_revision": 1, "body_html": "changed" });
    w.edit(&w.ann, &message, edit)
        .await
        .assert_problem(StatusCode::FORBIDDEN, "not_a_member");
    for path in [
        format!("threads/channels/{}", w.channel),
        format!("threads/channels/{}/messages", w.channel),
        format!("threads/messages/{message}/replies"),
    ] {
        w.app
            .get(&format!("/api/v1/{path}"), &w.ann.auth)
            .await
            .assert_problem(StatusCode::NOT_FOUND, "not_found");
    }
    // What they said stays theirs to read and to take back.
    let own = w.message(&w.ann.auth, &message).await;
    assert_eq!(own.assert_ok()["message"]["body_html"], "<p>mine</p>");
    // Not the channel, whose name may have changed since.
    assert_eq!(own.body["channel"], Value::Null);
    w.delete(&w.ann, &message)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(said(&w.threads(&w.ben.auth, "").await.body), ["-"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_blocked_authors_words_are_not_shown(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "<p>root</p>").await;
    let alone = w.says(&w.ann, "<p>alone</p>").await;
    let reply = w.replies(&w.owner, &root, "<p>reply</p>").await;
    let blocked = w
        .app
        .post(
            &format!("/api/v1/profiles/{}/block", w.ann.profile_id),
            &w.ben.auth,
            json!({}),
        )
        .await;
    assert!(blocked.status.is_success(), "{}", blocked.body);
    // Their place stays where others answered, and says nothing.
    assert_eq!(said(&w.threads(&w.ben.auth, "").await.body), ["-"]);
    let opened = w.message(&w.ben.auth, &reply).await;
    assert_eq!(opened.assert_ok()["ancestors"][0]["message"], Value::Null);
    w.message(&w.ben.auth, &alone)
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");
    w.answer(&w.ben, &root, "hey")
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");
    assert_eq!(
        w.threads(&w.owner.auth, "").await.body["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_announcement_channel_is_started_in_by_admins(pool: PgPool) {
    let mut w = world(&pool, "closed").await;
    w.channel = w.open("news", json!({ "starters": "admins" })).await;
    w.start(&w.ann, &w.channel, "me too")
        .await
        .assert_problem(StatusCode::FORBIDDEN, "admins_only");
    let news = w.says(&w.owner, "news").await;
    w.replies(&w.ann, &news, "good").await;
    let seen = w
        .app
        .get(
            &format!("/api/v1/threads/channels/{}", w.channel),
            &w.ann.auth,
        )
        .await;
    assert_eq!(
        seen.assert_ok()["viewer"],
        json!({ "can_start": false, "can_reply": true, "can_manage": false, "following": false })
    );
    // Where only a group's admins post, only they write here.
    w.change_group(json!({ "post_policy": "admins" })).await;
    w.answer(&w.ann, &news, "again")
        .await
        .assert_problem(StatusCode::FORBIDDEN, "admins_only");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_archived_channel_is_read_and_not_written(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let message = w.says(&w.ann, "<p>before</p>").await;
    let archived = w
        .change(&w.owner, &w.channel, json!({ "archived": true }))
        .await;
    assert!(archived.assert_ok()["archived_at"].is_string());
    let edit = json!({ "expected_revision": 1, "body_html": "after" });
    for reply in [
        w.start(&w.ann, &w.channel, "after").await,
        w.answer(&w.ben, &message, "after").await,
        w.edit(&w.ann, &message, edit.clone()).await,
    ] {
        reply.assert_problem(StatusCode::FORBIDDEN, "channel_archived");
    }
    let read = w.message(&w.ann.auth, &message).await;
    assert_eq!(read.assert_ok()["message"]["viewer"]["can_edit"], false);
    assert_eq!(read.body["message"]["viewer"]["can_delete"], true);
    let list =
        |archived: &str| format!("/api/v1/threads/channels?context_id={}{archived}", w.group);
    w.app.get(&list(""), &w.ann.auth).await.assert_page_len(0);
    w.app
        .get(&list("&archived=true"), &w.ann.auth)
        .await
        .assert_page_len(1);
    w.change(&w.owner, &w.channel, json!({ "archived": false }))
        .await
        .assert_ok();
    w.edit(&w.ann, &message, edit).await.assert_ok();
    w.change(&w.owner, &w.channel, json!({ "archived": true }))
        .await;
    w.delete(&w.ann, &message)
        .await
        .assert_status(StatusCode::NO_CONTENT);
}

/// The group's moderator takes a message away, and so does the site's
/// staff; both are written down, and the author's own isn't.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn moderators_delete_and_it_is_audited(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let one = w.says(&w.ann, "one").await;
    let two = w.says(&w.ann, "two").await;
    let three = w.says(&w.ann, "three").await;
    w.delete(&w.ben, &one)
        .await
        .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
    let offered = w.message(&w.moderator.auth, &one).await;
    assert_eq!(offered.assert_ok()["message"]["viewer"]["can_delete"], true);
    assert_eq!(offered.body["message"]["viewer"]["can_edit"], false);
    w.delete(&w.moderator, &one)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    w.app.grant(&w.ben, "moderator").await;
    w.delete(&w.ben, &two)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    w.delete(&w.ann, &three)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    let audited: Vec<(String, Value)> = sqlx::query_as(
        "SELECT target, details FROM admin_audit WHERE action = 'moderation.delete' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let by = |by: &str| json!({ "kind": "thread_message", "by": by, "context": w.group });
    assert_eq!(
        audited,
        [(one, by("group_moderator")), (two, by("permission"))]
    );
}

/// A report on a message reaches the site's moderators, who read it by the
/// report alone, and what they decide counts.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reported_message_is_read_and_removed(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    let bad = w.replies(&w.ben, &root, "<p>bad words</p>").await;
    w.app.grant(&w.outsider, "moderator").await;
    w.message(&w.outsider.auth, &bad)
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");
    w.app
        .post(
            "/api/v1/reports",
            &w.ann.auth,
            json!({ "subject_type": "content", "subject_id": bad, "reason": "spam" }),
        )
        .await
        .assert_ok();
    let reports = w
        .app
        .get("/api/v1/moderation/reports", &w.outsider.auth)
        .await;
    let report = reports.assert_page_len(1)[0].clone();
    let read = w.message(&w.outsider.auth, &bad).await;
    assert_eq!(read.assert_ok()["message"]["body_html"], "<p>bad words</p>");
    // The report opens the message, not the conversation.
    assert_eq!(read.body["ancestors"][0]["message"], Value::Null);
    assert_eq!(read.body["channel"], Value::Null);
    w.app
        .post(
            &format!(
                "/api/v1/moderation/reports/{}/resolve",
                report["id"].as_str().unwrap()
            ),
            &w.outsider.auth,
            json!({ "action": "delete" }),
        )
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(w.count(&root).await, 0);
    w.message(&w.ann.auth, &bad)
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");
}

/// A mention in a channel tells those who read it, and nobody else.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_mention_tells_only_who_reads_the_channel(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let message = w.says(&w.ann, "<p>@ben and @dan look</p>").await;
    w.app.kernel.run_pending().await.unwrap();
    let told = w.app.get("/api/v1/notifications", &w.ben.auth).await;
    let kinds: Vec<&Value> = told.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| &n["kind"])
        .collect();
    assert!(
        kinds
            .iter()
            .any(|k| k.as_str().unwrap().contains("mention")),
        "{kinds:?}"
    );
    let other = w.app.get("/api/v1/notifications", &w.outsider.auth).await;
    assert!(!other.body.to_string().contains(&message), "{}", other.body);
}
