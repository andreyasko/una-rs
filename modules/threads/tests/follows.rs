//! Who is told of what is written: whoever wrote in a thread or follows it,
//! and whoever follows a channel, and nobody else.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use support::{World, id_of, world};
use una_testkit::{Auth, Member};

impl World {
    async fn follow(&self, who: &Member, what: &str) {
        self.app
            .put(
                &format!("/api/v1/threads/{what}/follow"),
                &who.auth,
                json!({}),
            )
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }

    async fn unfollow(&self, who: &Member, what: &str) {
        self.app
            .delete(&format!("/api/v1/threads/{what}/follow"), &who.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }

    /// The threads notifications `who` hasn't read, the last one first, and
    /// marks them read.
    async fn told(&self, who: &Member) -> Vec<Value> {
        self.app.kernel.run_pending().await.unwrap();
        let list = self.app.get("/api/v1/notifications", &who.auth).await;
        self.app
            .post("/api/v1/notifications/read", &who.auth, json!({}))
            .await;
        list.assert_ok()["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["read"] == false && n["kind"].as_str().unwrap().starts_with("threads."))
            .cloned()
            .collect()
    }

    async fn is_told_nothing(&self, who: &Member) {
        assert_eq!(self.told(who).await, Vec::<Value>::new());
    }

    async fn following(&self, who: &Auth, message: &str) -> Value {
        self.message(who, message).await.assert_ok()["following"].clone()
    }
}

/// Whoever wrote in a thread hears of what is written under it, at any
/// depth, once, and is never told of their own.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn writing_in_a_thread_follows_it(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "Shall we meet?").await;
    let yes = w.replies(&w.ben, &root, "Yes").await;
    let told = w.told(&w.ann).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["kind"], "threads.reply");
    assert_eq!(told[0]["actor"]["id"], w.ben.profile_id.to_string());
    assert_eq!(
        told[0]["data"],
        json!({ "channel_id": w.channel, "thread_id": root, "message_id": yes })
    );
    assert_eq!(told[0]["item"]["title"], "Shall we meet?");
    w.is_told_nothing(&w.ben).await;

    // Two levels down: both are in the thread above it, and hear of the two
    // replies in one notification.
    let when = w.replies(&w.moderator, &yes, "When?").await;
    w.replies(&w.moderator, &when, "Friday?").await;
    for who in [&w.ann, &w.ben] {
        let told = w.told(who).await;
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0]["data"]["thread_id"], root.as_str());
    }
    for who in [&w.moderator, &w.owner, &w.outsider] {
        w.is_told_nothing(who).await;
    }
    // The moderator answered `yes` and is in the thread it heads, not in the
    // whole of it.
    w.replies(&w.owner, &root, "Not me").await;
    w.is_told_nothing(&w.moderator).await;
    w.replies(&w.ben, &yes, "At six").await;
    assert_eq!(
        w.told(&w.moderator).await[0]["data"]["thread_id"],
        yes.as_str()
    );
}

/// A choice stands for everything under a message until one further down,
/// and writing doesn't change it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_part_of_a_thread_can_be_left(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    let loud = w.replies(&w.ben, &root, "loud").await;
    let quiet = w.replies(&w.ben, &root, "quiet").await;
    let below = w.replies(&w.ben, &quiet, "below").await;
    w.told(&w.ann).await;
    w.unfollow(&w.ann, &format!("messages/{quiet}")).await;
    assert_eq!(w.following(&w.ann.auth, &root).await, true);
    assert_eq!(w.following(&w.ann.auth, &loud).await, true);
    assert_eq!(w.following(&w.ann.auth, &quiet).await, false);
    assert_eq!(w.following(&w.ann.auth, &below).await, false);

    w.replies(&w.ann, &quiet, "still here").await;
    w.replies(&w.ben, &below, "more").await;
    w.is_told_nothing(&w.ann).await;
    w.replies(&w.ben, &loud, "news").await;
    assert_eq!(w.told(&w.ann).await.len(), 1);

    w.follow(&w.ann, &format!("messages/{below}")).await;
    w.replies(&w.ben, &quiet, "beside it").await;
    w.is_told_nothing(&w.ann).await;
    w.replies(&w.ben, &below, "under it").await;
    assert_eq!(w.told(&w.ann).await[0]["data"]["thread_id"], below.as_str());

    // Someone who wrote nothing follows by asking to.
    assert_eq!(w.following(&w.owner.auth, &root).await, false);
    w.follow(&w.owner, &format!("messages/{root}")).await;
    assert_eq!(w.following(&w.owner.auth, &root).await, true);
    w.replies(&w.ben, &root, "last").await;
    assert_eq!(w.told(&w.owner).await.len(), 1);
}

/// Who follows a channel hears of the threads started there, and not of
/// the replies.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_channels_followers_hear_of_new_threads(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let news = w.open("news", json!({ "starters": "admins" })).await;
    let path = format!("channels/{news}");
    w.follow(&w.ann, &path).await;
    w.follow(&w.owner, &path).await;
    let seen = |who: &Member| {
        let auth = who.auth.clone();
        let path = format!("/api/v1/threads/{path}");
        let app = &w.app;
        async move { app.get(&path, &auth).await.assert_ok()["viewer"]["following"].clone() }
    };
    assert_eq!(seen(&w.ann).await, true);
    assert_eq!(seen(&w.ben).await, false);

    let started = w.start(&w.owner, &news, "Version two is out").await;
    let started = id_of(&started.body);
    let told = w.told(&w.ann).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["kind"], "threads.started");
    assert_eq!(
        told[0]["data"],
        json!({ "channel_id": news, "channel": "news", "message_id": started })
    );
    assert_eq!(told[0]["item"]["title"], "Version two is out");
    w.is_told_nothing(&w.owner).await;
    w.is_told_nothing(&w.ben).await;

    w.replies(&w.ben, &started, "Hooray").await;
    w.says(&w.owner, "in another channel").await;
    w.is_told_nothing(&w.ann).await;

    w.unfollow(&w.ann, &path).await;
    w.start(&w.owner, &news, "Version three").await;
    w.is_told_nothing(&w.ann).await;
}

/// Following is for those who read the channel, and tells nobody who no
/// longer does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn who_cant_read_a_channel_hears_nothing_of_it(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    let (thread, channel) = (
        format!("messages/{root}"),
        format!("channels/{}", w.channel),
    );
    for what in [&thread, &channel] {
        let path = format!("/api/v1/threads/{what}/follow");
        w.app
            .put(&path, &Auth::None, json!({}))
            .await
            .assert_problem(StatusCode::UNAUTHORIZED, "unauthenticated");
        w.app
            .put(&path, &w.outsider.auth, json!({}))
            .await
            .assert_problem(StatusCode::NOT_FOUND, "not_found");
    }
    w.app
        .delete(
            &format!("/api/v1/threads/{thread}/follow"),
            &w.outsider.auth,
        )
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");

    w.follow(&w.ben, &thread).await;
    w.follow(&w.ben, &channel).await;
    w.leave(&w.ben).await;
    w.replies(&w.owner, &root, "a reply").await;
    w.says(&w.owner, "a thread").await;
    w.is_told_nothing(&w.ben).await;
    w.unfollow(&w.ben, &channel).await;
}

/// Someone who blocks another isn't told of what they write.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn who_is_blocked_tells_nothing(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    w.app
        .post(
            &format!("/api/v1/profiles/{}/block", w.ben.profile_id),
            &w.ann.auth,
            json!({}),
        )
        .await;
    let hello = w.replies(&w.owner, &root, "hello").await;
    w.told(&w.ann).await;
    w.replies(&w.ben, &hello, "from ben").await;
    w.is_told_nothing(&w.ann).await;
    assert_eq!(w.told(&w.owner).await.len(), 1);
}

/// A held message is told of when a moderator approves it, and not a second
/// time when an edit had it held again. One deleted before its followers
/// were told is told of to nobody.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_held_message_is_told_of_once(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    w.settings(json!({ "review_new": true })).await;
    w.app.grant(&w.outsider, "moderator").await;
    let held = w.replies(&w.ben, &root, "held").await;
    w.is_told_nothing(&w.ann).await;
    approve(&w, &held).await;
    assert_eq!(w.told(&w.ann).await.len(), 1);
    let before = w.message(&w.ann.auth, &root).await.assert_ok()["active_at"].clone();

    sqlx::query("UPDATE content SET moderation = 'pending' WHERE id = $1::bigint")
        .bind(held.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    w.app.sync().await;
    approve(&w, &held).await;
    w.is_told_nothing(&w.ann).await;
    let after = w.message(&w.ann.auth, &root).await.assert_ok()["active_at"].clone();
    assert_eq!(after, before);

    w.settings(json!({})).await;
    let gone = w.replies(&w.ben, &held, "gone").await;
    w.delete(&w.ben, &gone)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    w.is_told_nothing(&w.ann).await;
}

async fn approve(w: &World, message: &str) {
    w.app
        .post(
            &format!("/api/v1/moderation/content/{message}"),
            &w.outsider.auth,
            json!({ "decision": "approve" }),
        )
        .await
        .assert_status(StatusCode::NO_CONTENT);
}

/// A thread whose first message was deleted goes on, and so does telling of
/// it: of the reply itself.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_thread_without_its_first_message_is_followed(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.owner, "root").await;
    w.replies(&w.ann, &root, "one").await;
    w.delete(&w.owner, &root)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    let two = w.replies_to_place(&root).await;
    let told = w.told(&w.ann).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["data"]["thread_id"], root.as_str());
    assert_eq!(told[0]["object_id"], two.as_str());
    assert_eq!(told[0]["item"]["title"], "two");
}

impl World {
    /// A reply of Ben's under the first reply to `root`.
    async fn replies_to_place(&self, root: &str) -> String {
        let first = self.under(&self.ann.auth, root).await;
        let first = first.body["items"][0]["id"].as_str().unwrap().to_owned();
        self.replies(&self.ben, &first, "two").await
    }
}

/// More followers than one job tells: each page is a job, and each follower
/// hears once, but for one who left the thread while the jobs waited.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn many_followers_are_told_by_several_jobs(pool: PgPool) {
    const TELL: &str = "threads.tell_followers";
    let w = world(&pool, "public").await;
    w.change(&w.owner, &w.channel, json!({ "readers": "everyone" }))
        .await
        .assert_ok();
    let root = w.says(&w.ann, "root").await;
    w.unfollow(&w.ann, &format!("messages/{root}")).await;
    for sql in [
        "INSERT INTO accounts (id, email) SELECT i, i || '@example.org' FROM generate_series(1, 501) i",
        "INSERT INTO profiles (id, account_id, kind, display_name) SELECT i, i, 'person', 'Reader' FROM generate_series(1, 501) i",
        "INSERT INTO thread_follows (message_id, profile_id, following)
         SELECT m.id, i, true FROM thread_messages m, generate_series(1, 501) i",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO paused_job_kinds (kind) VALUES ($1)")
        .bind(TELL)
        .execute(&pool)
        .await
        .unwrap();
    w.replies(&w.ben, &root, "hello all").await;
    w.app.kernel.run_pending().await.unwrap();
    let pages: Vec<i32> = sqlx::query_scalar(
        "SELECT jsonb_array_length(payload->'followers') FROM jobs WHERE kind = $1 ORDER BY id",
    )
    .bind(TELL)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(pages, [500, 1]);
    for sql in [
        "UPDATE thread_follows SET following = false WHERE profile_id = 7",
        "DELETE FROM paused_job_kinds",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    w.app.kernel.run_pending().await.unwrap();
    let (told, most, left): (i64, i32, bool) = sqlx::query_as(
        "SELECT count(DISTINCT recipient_id), max(actors), bool_or(recipient_id = 7)
         FROM notifications WHERE kind = 'threads.reply'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((told, most, left), (500, 1, false));
}

/// A message has no page yet. What is told of threads is shown in the app
/// alone, and a mention, which goes out by email too, leads to whoever wrote
/// it and not to a page that isn't there.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn nothing_leads_to_a_page_a_message_lacks(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let settings = w
        .app
        .get("/api/v1/me/notification-settings", &w.ann.auth)
        .await;
    for kind in ["threads.reply", "threads.started"] {
        let row = settings
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["kind"] == kind)
            .unwrap();
        let channels = row["channels"].as_array().unwrap();
        let names: Vec<&Value> = channels.iter().map(|c| &c["channel"]).collect();
        assert_eq!(names, ["in_app"], "{row}");
    }

    let root = w.says(&w.ann, "root").await;
    w.follow(&w.ann, &format!("channels/{}", w.channel)).await;
    w.replies(&w.ben, &root, "a reply").await;
    w.says(&w.ben, "a thread").await;
    let sent = emails(&w, "ann").await;
    assert!(sent.is_empty(), "{sent:?}");
    let told = w.told(&w.ann).await;
    assert_eq!(told.len(), 2, "{told:?}");
    for note in &told {
        assert!(note["item"].is_object(), "{note}");
        assert_eq!(note["item"]["path"], Value::Null, "{note}");
    }

    w.says(&w.ben, "@ann, look").await;
    let sent = emails(&w, "ann").await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    let page = sent[0]
        .split_whitespace()
        .find(|word| word.starts_with("https://app.example/"));
    let ben = format!("https://app.example/people/{}", w.ben.profile_id);
    assert_eq!(page, Some(ben.as_str()), "{}", sent[0]);
}

/// The words of the notification emails `member` got, once what was held
/// has gone out.
async fn emails(w: &World, member: &str) -> Vec<String> {
    w.app.kernel.run_pending().await.unwrap();
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'notify.email'")
        .execute(&w.pool)
        .await
        .unwrap();
    w.app.kernel.run_pending().await.unwrap();
    let sent = w.app.emails().await.into_iter();
    sent.filter(|e| e.to == format!("{member}@example.com") && !e.subject.starts_with("Confirm"))
        .map(|e| e.body)
        .collect()
}
