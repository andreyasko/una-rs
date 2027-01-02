//! Two changes to the same item's marks or comments at once: each counts
//! once, and neither waits for the other in a circle. The tests drive the
//! overlap with a row lock of their own ([`overlap`]) instead of hoping
//! for it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ops::Deref;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use tokio::sync::{Semaphore, SemaphorePermit};
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::{Id, Result};
use una_kernel::AppState;
use una_social::{CommentChange, CommentHooks, CommentRegistry};
use una_testkit::{Member, TestApp, blocked, racing};

/// Holds an item's counters.
const STATS: &str = "SELECT 1 FROM content_stats WHERE content_id = $1 FOR UPDATE";
/// Holds an item's count of likes.
const LIKES: &str =
    "SELECT 1 FROM reaction_counts WHERE target_id = $1 AND kind = 'like' FOR UPDATE";
/// Holds a comment's own row, with its count of replies.
const REPLIES: &str = "SELECT 1 FROM comments WHERE id = $1 FOR UPDATE";
/// Holds a comment's shared row.
const CONTENT: &str = "SELECT 1 FROM content WHERE id = $1 FOR UPDATE";

/// How many of these tests run at once in one process. sqlx gives them 20
/// connections between them, at most five each, and a test keeps its share
/// until it ends: with more running, the requests of an overlap wait for
/// connections that the others hold.
static TURNS: Semaphore = Semaphore::const_new(4);

/// The app, with its test's turn.
struct App {
    app: TestApp,
    _turn: SemaphorePermit<'static>,
}

impl Deref for App {
    type Target = TestApp;

    fn deref(&self) -> &TestApp {
        &self.app
    }
}

async fn app(pool: &PgPool) -> App {
    let turn = TURNS.acquire().await.unwrap();
    let app = TestApp::new(
        &racing(pool),
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
        ],
    )
    .await;
    App { app, _turn: turn }
}

async fn item(app: &TestApp, author: &Member) -> Id {
    let id = app.state().new_id().unwrap();
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    let new = NewContent {
        kind: "note",
        author_id: author.profile_id,
        anonymous: false,
        context_id: None,
        audience: Audience::Public,
        state: ContentState::Published,
        moderation: Moderation::Approved,
        publish_at: None,
        comments_enabled: true,
    };
    una_content::insert(&mut conn, id, &new).await.unwrap();
    id
}

/// Runs `first` until it waits for the row `lock` holds, then `second`
/// until it waits too, and lets both go on: whatever each does before that
/// row, it does before the other commits.
async fn overlap<A, B>(
    pool: &PgPool,
    lock: &'static str,
    id: Id,
    first: A,
    second: B,
) -> (A::Output, B::Output)
where
    A: Future,
    B: Future,
{
    let mut gate = pool.begin().await.unwrap();
    let held = sqlx::query(lock)
        .bind(id.get())
        .execute(&mut *gate)
        .await
        .unwrap();
    assert_eq!(held.rows_affected(), 1, "nothing to hold");
    let rest = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(second, release).0
    };
    futures::join!(first, rest)
}

async fn react(app: &TestApp, who: &Member, item: Id, kind: &str) -> StatusCode {
    let path = format!("/api/v1/content/{item}/reaction");
    app.put(&path, &who.auth, json!({ "kind": kind }))
        .await
        .status
}

async fn unreact(app: &TestApp, who: &Member, item: Id) -> StatusCode {
    let path = format!("/api/v1/content/{item}/reaction");
    app.delete(&path, &who.auth).await.status
}

async fn vote(app: &TestApp, who: &Member, item: Id, value: i16) -> StatusCode {
    let path = format!("/api/v1/content/{item}/vote");
    app.put(&path, &who.auth, json!({ "value": value }))
        .await
        .status
}

async fn stats(app: &TestApp, who: &Member, item: impl std::fmt::Display) -> Value {
    let path = format!("/api/v1/content/{item}/social");
    app.get(&path, &who.auth).await.assert_ok()["stats"].clone()
}

const DONE: (StatusCode, StatusCode) = (StatusCode::NO_CONTENT, StatusCode::NO_CONTENT);

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reaction_sent_twice_at_once_counts_once(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = item(&app, &ana).await;
    let both = overlap(
        &pool,
        STATS,
        post,
        react(&app, &bob, post, "like"),
        react(&app, &bob, post, "like"),
    )
    .await;
    assert_eq!(both, DONE);
    let seen = stats(&app, &ana, post).await;
    assert_eq!(seen["reactions"], 1);
    assert_eq!(seen["reaction_counts"], json!({ "like": 1 }));
    // Announced once, too.
    assert_eq!(
        app.published::<una_social::events::Reacted>().await.len(),
        1
    );

    assert_eq!(unreact(&app, &bob, post).await, StatusCode::NO_CONTENT);
    assert_eq!(stats(&app, &ana, post).await["reactions"], 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_vote_sent_twice_at_once_counts_once(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = item(&app, &ana).await;
    let both = overlap(
        &pool,
        STATS,
        post,
        vote(&app, &bob, post, 1),
        vote(&app, &bob, post, 1),
    )
    .await;
    assert_eq!(both, DONE);
    assert_eq!(stats(&app, &ana, post).await["score"], 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reacting_while_another_takes_theirs_back_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = item(&app, &ana).await;
    react(&app, &bob, post, "like").await;
    let both = overlap(
        &pool,
        STATS,
        post,
        react(&app, &ana, post, "like"),
        unreact(&app, &bob, post),
    )
    .await;
    assert_eq!(both, DONE);
    let seen = stats(&app, &ana, post).await;
    assert_eq!(seen["reactions"], 1);
    assert_eq!(seen["reaction_counts"], json!({ "like": 1 }));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_people_trading_reactions_wait_their_turn(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = item(&app, &ana).await;
    react(&app, &ana, post, "like").await;
    react(&app, &bob, post, "love").await;
    let both = overlap(
        &pool,
        LIKES,
        post,
        react(&app, &ana, post, "love"),
        react(&app, &bob, post, "like"),
    )
    .await;
    assert_eq!(both, DONE);
    let seen = stats(&app, &ana, post).await;
    assert_eq!(seen["reactions"], 2);
    assert_eq!(seen["reaction_counts"], json!({ "like": 1, "love": 1 }));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reacting_while_anothers_marks_are_erased_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = item(&app, &ana).await;
    react(&app, &bob, post, "like").await;
    vote(&app, &bob, post, 1).await;
    app.kernel.run_pending().await.unwrap();
    erase(&pool, &bob, false).await;
    let (reacted, ran) = overlap(
        &pool,
        STATS,
        post,
        react(&app, &ana, post, "like"),
        app.kernel.run_pending(),
    )
    .await;
    assert_eq!(reacted, StatusCode::NO_CONTENT);
    ran.unwrap();
    assert_eq!(failures(&pool).await, []);
    let seen = stats(&app, &ana, post).await;
    assert_eq!((&seen["reactions"], &seen["score"]), (&json!(1), &json!(0)));
    assert_eq!(seen["reaction_counts"], json!({ "like": 1 }));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_item_deleted_for_good_while_someone_reacts_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = item(&app, &ana).await;
    let delete = sqlx::query("DELETE FROM content WHERE id = $1").bind(post.get());
    let (reacted, deleted) = overlap(
        &pool,
        STATS,
        post,
        react(&app, &bob, post, "like"),
        delete.execute(&pool),
    )
    .await;
    assert_eq!(reacted, StatusCode::NO_CONTENT);
    assert_eq!(deleted.unwrap().rows_affected(), 1);
}

/// Keeps the comments a kind's module is told are deleted.
#[derive(Default)]
struct Told(Mutex<Vec<Id>>);

impl CommentHooks for Told {
    fn check<'a>(&'a self, _state: &'a AppState, _target: Id) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn deleted<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        change: CommentChange,
    ) -> BoxFuture<'a, Result<()>> {
        self.0.lock().unwrap().push(change.comment_id);
        Box::pin(async { Ok(()) })
    }
}

async fn comment(app: &TestApp, who: &Member, item: Id, parent: Option<&str>) -> String {
    let reply = app
        .post(
            &format!("/api/v1/content/{item}/comments"),
            &who.auth,
            json!({ "body": "Nice", "parent_id": parent }),
        )
        .await;
    reply.assert_status(StatusCode::CREATED);
    reply.body["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_comment_deleted_twice_at_once_counts_once(pool: PgPool) {
    let app = app(&pool).await;
    let told = Arc::new(Told::default());
    app.state()
        .ext::<CommentRegistry>()
        .install("note", told.clone());
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let post = item(&app, &ana).await;
    let first = comment(&app, &bob, post, None).await;
    let doomed = comment(&app, &bob, post, Some(&first)).await;
    comment(&app, &bob, post, Some(&first)).await;

    let path = format!("/api/v1/comments/{doomed}");
    let (one, other) = overlap(
        &pool,
        CONTENT,
        doomed.parse().unwrap(),
        app.delete(&path, &mod_.auth),
        app.delete(&path, &mod_.auth),
    )
    .await;
    assert_eq!(stats(&app, &ana, post).await["comments"], 2);
    let listed = app
        .get(&format!("/api/v1/content/{post}/comments"), &ana.auth)
        .await;
    assert_eq!(listed.assert_page_len(1)[0]["replies"], 1);
    assert_eq!(*told.0.lock().unwrap(), [doomed.parse().unwrap()]);
    // The later one answers as a delete after it would, and is no record.
    one.assert_status(StatusCode::NO_CONTENT);
    let after = app.delete(&path, &mod_.auth).await;
    other.assert_problem(StatusCode::NOT_FOUND, after.code().unwrap());
    let audited: i64 =
        sqlx::query_scalar("SELECT count(*) FROM admin_audit WHERE action = 'moderation.delete'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(audited, 1);
}

/// An item by ana, bob's comment on it, and the comment's address.
async fn commented(app: &TestApp, ana: &Member, bob: &Member) -> (Id, String, String) {
    let post = item(app, ana).await;
    let first = comment(app, bob, post, None).await;
    let path = format!("/api/v1/comments/{first}");
    (post, first, path)
}

/// Cyd's reply to `parent` on `post`.
async fn answer(app: &TestApp, cyd: &Member, post: Id, parent: &str) -> una_testkit::Reply {
    app.post(
        &format!("/api/v1/content/{post}/comments"),
        &cyd.auth,
        json!({ "body": "Nice", "parent_id": parent }),
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_answered_comment_deleted_twice_at_once_stays_a_placeholder(pool: PgPool) {
    let app = app(&pool).await;
    let told = Arc::new(Told::default());
    app.state()
        .ext::<CommentRegistry>()
        .install("note", told.clone());
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, first, path) = commented(&app, &ana, &bob).await;
    answer(&app, &cyd, post, &first)
        .await
        .assert_status(StatusCode::CREATED);
    let (one, other) = overlap(
        &pool,
        REPLIES,
        first.parse().unwrap(),
        app.delete(&path, &bob.auth),
        app.delete(&path, &ana.auth),
    )
    .await;
    one.assert_status(StatusCode::NO_CONTENT);
    other.assert_status(StatusCode::NOT_FOUND);
    assert_eq!(stats(&app, &ana, post).await["comments"], 2);
    let listed = app
        .get(&format!("/api/v1/content/{post}/comments"), &ana.auth)
        .await;
    let kept = &listed.assert_page_len(1)[0];
    assert_eq!(
        (&kept["deleted"], &kept["replies"]),
        (&json!(true), &json!(1))
    );
    // The item's module hears of it: a discussion's answer is none now.
    assert_eq!(*told.0.lock().unwrap(), [first.parse().unwrap()]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reply_written_before_its_comment_is_deleted_keeps_its_place(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, first, path) = commented(&app, &ana, &bob).await;
    let (replied, deleted) = overlap(
        &pool,
        REPLIES,
        first.parse().unwrap(),
        answer(&app, &cyd, post, &first),
        app.delete(&path, &bob.auth),
    )
    .await;
    replied.assert_status(StatusCode::CREATED);
    deleted.assert_status(StatusCode::NO_CONTENT);
    assert_eq!(stats(&app, &ana, post).await["comments"], 2);
    let replies = app.get(&format!("{path}/replies"), &ana.auth).await;
    assert_eq!(replies.assert_page_len(1)[0]["id"], replied.body["id"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reply_to_a_comment_deleted_meanwhile_is_refused(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, first, path) = commented(&app, &ana, &bob).await;
    let (deleted, replied) = overlap(
        &pool,
        REPLIES,
        first.parse().unwrap(),
        app.delete(&path, &bob.auth),
        answer(&app, &cyd, post, &first),
    )
    .await;
    deleted.assert_status(StatusCode::NO_CONTENT);
    // As a reply after it is.
    let after = answer(&app, &cyd, post, &first).await;
    replied.assert_problem(StatusCode::NOT_FOUND, after.code().unwrap());
    assert_eq!(stats(&app, &ana, post).await["comments"], 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_puts_no_words_back_in_a_comment_deleted_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, first, path) = commented(&app, &ana, &bob).await;
    answer(&app, &cyd, post, &first).await;
    let (deleted, edited) = overlap(
        &pool,
        REPLIES,
        first.parse().unwrap(),
        app.delete(&path, &ana.auth),
        app.patch(&path, &bob.auth, json!({ "body": "Still here" })),
    )
    .await;
    deleted.assert_status(StatusCode::NO_CONTENT);
    edited.assert_status(StatusCode::NOT_FOUND);
    let listed = app
        .get(&format!("/api/v1/content/{post}/comments"), &ana.auth)
        .await;
    assert_eq!(listed.assert_page_len(1)[0]["body"], "");
}

/// The last reply under two placeholders goes while someone answers the
/// upper one: each waits for the comments above it before the item's
/// counters, so neither waits for the other in a circle.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_reply_goes_while_a_placeholder_above_it_is_answered(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, top, top_path) = commented(&app, &ana, &bob).await;
    let middle = comment(&app, &bob, post, Some(&top)).await;
    let last = comment(&app, &bob, post, Some(&middle)).await;
    for path in [&top_path, &format!("/api/v1/comments/{middle}")] {
        app.delete(path, &bob.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
    let last = format!("/api/v1/comments/{last}");
    let (deleted, replied) = overlap(
        &pool,
        STATS,
        post,
        app.delete(&last, &bob.auth),
        answer(&app, &cyd, post, &top),
    )
    .await;
    deleted.assert_status(StatusCode::NO_CONTENT);
    // Both places went with the last reply before the answer was there.
    replied.assert_status(StatusCode::NOT_FOUND);
    assert_eq!(stats(&app, &ana, post).await["comments"], 0);
}

/// Queues the erasure of `who`, of what they wrote too with `content`.
async fn erase(pool: &PgPool, who: &Member, content: bool) {
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, 'social.erase_profile', $1)")
        .bind(json!({ "profile_id": who.profile_id, "content": content }))
        .execute(pool)
        .await
        .unwrap();
}

/// Errors of erasures that failed and wait to be tried again.
async fn failures(pool: &PgPool) -> Vec<Option<String>> {
    sqlx::query_scalar("SELECT last_error FROM jobs WHERE kind = 'social.erase_profile'")
        .fetch_all(pool)
        .await
        .unwrap()
}

/// Queues the erasure of what `who` marked under job `id`, and runs it.
async fn unmark(app: &TestApp, pool: &PgPool, id: i64, who: &Member) {
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES ($1, 'social.erase_profile', $2)")
        .bind(id)
        .bind(json!({ "profile_id": who.profile_id, "content": false }))
        .execute(pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
}

/// Two people who liked and saved the same two items are erased at once: the
/// likes of one and the favorites of the other leave the items' counts in
/// one order.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn likes_and_favorites_erased_at_once_wait_for_each_other_in_one_order(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (one, two) = (item(&app, &ana).await, item(&app, &ana).await);
    for post in [one, two] {
        let path = format!("/api/v1/content/{post}/favorite");
        app.put(&path, &cyd.auth, json!({}))
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
    for post in [one, two] {
        assert_eq!(
            react(&app, &bob, post, "like").await,
            StatusCode::NO_CONTENT
        );
    }
    // The table has the first item's counts last, as it has any row moved
    // since it was written, and is read whole while it is small.
    let mut tx = pool.begin().await.unwrap();
    for sql in [
        "CREATE TEMP TABLE moved ON COMMIT DROP AS SELECT * FROM content_stats ORDER BY content_id LIMIT 1",
        "DELETE FROM content_stats WHERE content_id = (SELECT content_id FROM moved)",
        "INSERT INTO content_stats SELECT * FROM moved",
        "ANALYZE content_stats",
    ] {
        sqlx::query(sql).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    app.kernel.run_pending().await.unwrap();
    overlap(
        &pool,
        STATS,
        one,
        unmark(&app, &pool, 1, &bob),
        unmark(&app, &pool, 2, &cyd),
    )
    .await;
    assert_eq!(failures(&pool).await, []);
    for post in [one, two] {
        let left = stats(&app, &ana, post).await;
        assert_eq!(
            (&left["reactions"], &left["favorites"]),
            (&json!(0), &json!(0))
        );
    }
}

/// Two people who voted in the same two polls, one in the one first and the
/// other in the other, are erased at once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn poll_votes_erased_at_once_wait_for_each_other_in_one_order(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let mut polls = Vec::new();
    for _ in 0..2 {
        let post = item(&app, &ana).await;
        for sql in [
            "INSERT INTO polls (id, content_id, question, voters) VALUES ($1, $1, 'Which?', 2)",
            "INSERT INTO poll_options (id, poll_id, position, title, votes) VALUES ($1, $1, 0, 'This', 2)",
        ] {
            sqlx::query(sql)
                .bind(post.get())
                .execute(&pool)
                .await
                .unwrap();
        }
        polls.push(post);
    }
    let (one, two) = (polls[0], polls[1]);
    for (who, poll) in [(&bob, one), (&bob, two), (&cyd, two), (&cyd, one)] {
        sqlx::query("INSERT INTO poll_votes (poll_id, profile_id, option_id) VALUES ($1, $2, $1)")
            .bind(poll.get())
            .bind(who.profile_id.get())
            .execute(&pool)
            .await
            .unwrap();
    }
    app.kernel.run_pending().await.unwrap();
    overlap(
        &pool,
        "SELECT 1 FROM polls WHERE id = $1 FOR UPDATE",
        one,
        unmark(&app, &pool, 1, &bob),
        unmark(&app, &pool, 2, &cyd),
    )
    .await;
    assert_eq!(failures(&pool).await, []);
    let left: Vec<(i32, i32)> = sqlx::query_as(
        "SELECT p.voters, o.votes FROM polls p JOIN poll_options o ON o.poll_id = p.id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(left, [(0, 0), (0, 0)]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_comment_deleted_while_its_author_is_erased_counts_once(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let post = item(&app, &ana).await;
    let first = comment(&app, &cyd, post, None).await;
    let doomed = comment(&app, &bob, post, Some(&first)).await;
    comment(&app, &cyd, post, Some(&first)).await;
    app.kernel.run_pending().await.unwrap();
    erase(&pool, &bob, true).await;

    let path = format!("/api/v1/comments/{doomed}");
    let (deleted, ran) = overlap(
        &pool,
        CONTENT,
        doomed.parse().unwrap(),
        app.delete(&path, &ana.auth),
        app.kernel.run_pending(),
    )
    .await;
    deleted.assert_status(StatusCode::NO_CONTENT);
    ran.unwrap();
    assert_eq!(failures(&pool).await, []);
    assert_eq!(stats(&app, &ana, post).await["comments"], 2);
    let listed = app
        .get(&format!("/api/v1/content/{post}/comments"), &ana.auth)
        .await;
    assert_eq!(listed.assert_page_len(1)[0]["replies"], 1);
}

/// The erasure takes the counters of the item and then of the comment on
/// it; the delete holds the comment and then wants the item's counters.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_comment_deleted_while_marks_on_it_and_its_item_are_erased_goes(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let post = item(&app, &ana).await;
    let first = comment(&app, &cyd, post, None).await;
    let doomed = comment(&app, &cyd, post, Some(&first)).await;
    for marked in [post, doomed.parse().unwrap()] {
        react(&app, &bob, marked, "like").await;
    }
    app.kernel.run_pending().await.unwrap();
    erase(&pool, &bob, false).await;

    let mut gate = pool.begin().await.unwrap();
    sqlx::query(REPLIES)
        .bind(first.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    let path = format!("/api/v1/comments/{doomed}");
    let erased = async {
        blocked(&mut gate, 1).await;
        let mut run = std::pin::pin!(app.kernel.run_pending());
        // It needn't wait for the delete; if it does, both are let go on.
        let ran = tokio::select! {
            ran = &mut run => Some(ran),
            () = blocked(&mut gate, 2) => None,
        };
        gate.commit().await.unwrap();
        match ran {
            Some(ran) => ran,
            None => run.await,
        }
    };
    let (deleted, ran) = futures::join!(app.delete(&path, &cyd.auth), erased);
    ran.unwrap();
    deleted.assert_status(StatusCode::NO_CONTENT);
    assert_eq!(failures(&pool).await, []);
    let seen = stats(&app, &ana, post).await;
    assert_eq!(
        (&seen["reactions"], &seen["comments"]),
        (&json!(0), &json!(1))
    );
}

/// Reports `subject`, an item or a comment, as `who`; answers the path that
/// resolves it.
async fn report(app: &TestApp, pool: &PgPool, who: &Member, subject: &str) -> String {
    app.post(
        &format!("/api/v1/content/{subject}/report"),
        &who.auth,
        json!({ "reason": "spam" }),
    )
    .await
    .assert_status(StatusCode::ACCEPTED);
    let report: i64 =
        sqlx::query_scalar("SELECT id FROM reports WHERE target_id = $1 AND reporter_id = $2")
            .bind(subject.parse::<i64>().unwrap())
            .bind(who.profile_id.get())
            .fetch_one(pool)
            .await
            .unwrap();
    format!("/api/v1/moderation/reports/{report}/resolve")
}

/// Two moderators, each on another report of one item: the first resolves
/// both, and the second is answered as one who comes after.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_reports_of_an_item_resolved_at_once_are_resolved_once(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (moe, mia) = (app.member("moe").await, app.member("mia").await);
    for moderator in [&moe, &mia] {
        app.grant(moderator, "moderator").await;
    }
    let post = item(&app, &ana).await;
    let one = report(&app, &pool, &bob, &post.to_string()).await;
    let other = report(&app, &pool, &cyd, &post.to_string()).await;
    let reject = json!({ "action": "reject" });
    let (first, second) = overlap(
        &pool,
        CONTENT,
        post,
        app.post(&one, &moe.auth, reject.clone()),
        app.post(&other, &mia.auth, reject.clone()),
    )
    .await;
    first.assert_status(StatusCode::NO_CONTENT);
    let after = app.post(&other, &mia.auth, reject).await;
    second.assert_problem(StatusCode::NOT_FOUND, after.code().unwrap());
    let handled: Vec<(String, i64)> =
        sqlx::query_as("SELECT status::text, handled_by FROM reports WHERE target_id = $1")
            .bind(post.get())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        handled,
        [
            ("actioned".to_owned(), moe.account_id.get()),
            ("actioned".to_owned(), moe.account_id.get())
        ]
    );
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit WHERE action = 'moderation.report_reject'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, 1);
}

/// Two moderators approve one held item: the second is told that it isn't
/// waiting any more, and one approval is recorded.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_item_approved_twice_at_once_is_approved_once(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (moe, mia) = (app.member("moe").await, app.member("mia").await);
    for moderator in [&moe, &mia] {
        app.grant(moderator, "moderator").await;
    }
    let post = item(&app, &ana).await;
    sqlx::query("UPDATE content SET moderation = 'pending' WHERE id = $1")
        .bind(post.get())
        .execute(&pool)
        .await
        .unwrap();
    let path = format!("/api/v1/moderation/content/{post}");
    let approve = json!({ "decision": "approve" });
    let (first, second) = overlap(
        &pool,
        CONTENT,
        post,
        app.post(&path, &moe.auth, approve.clone()),
        app.post(&path, &mia.auth, approve),
    )
    .await;
    first.assert_status(StatusCode::NO_CONTENT);
    second.assert_problem(StatusCode::CONFLICT, "not_pending");
    let recorded: Vec<i64> = sqlx::query_scalar(
        "SELECT account_id FROM admin_audit WHERE action = 'moderation.approve'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(recorded, [moe.account_id.get()]);
}

/// Erasing a comment for good takes its reports with it: a moderator who
/// deletes the comment waits for it before its reports, as the erasure does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_report_resolved_while_the_comments_author_is_erased_goes_with_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let moe = app.member("moe").await;
    app.grant(&moe, "moderator").await;
    let (post, doomed, _) = commented(&app, &ana, &bob).await;
    let resolve = report(&app, &pool, &cyd, &doomed).await;
    app.kernel.run_pending().await.unwrap();
    erase(&pool, &bob, true).await;
    let (ran, resolved) = overlap(
        &pool,
        STATS,
        post,
        app.kernel.run_pending(),
        app.post(&resolve, &moe.auth, json!({ "action": "delete" })),
    )
    .await;
    ran.unwrap();
    assert_eq!(failures(&pool).await, []);
    resolved.assert_problem(StatusCode::NOT_FOUND, "not_found");
    assert_eq!(stats(&app, &ana, post).await["comments"], 0);
}

/// Dismissing two reports of an item takes them by id; erasing the item takes
/// them in the same order, whatever order it finds them in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reports_dismissed_while_their_item_is_erased_wait_their_turn(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let moe = app.member("moe").await;
    app.grant(&moe, "moderator").await;
    let post = item(&app, &ana).await;
    // The first report is found last, by the index (its reporter joined
    // later) as in the table (its row was written again since).
    let resolve = report(&app, &pool, &cyd, &post.to_string()).await;
    report(&app, &pool, &bob, &post.to_string()).await;
    let first: i64 =
        sqlx::query_scalar("UPDATE reports SET note = 'Again' WHERE reporter_id = $1 RETURNING id")
            .bind(cyd.profile_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    app.kernel.run_pending().await.unwrap();
    erase(&pool, &ana, true).await;
    let (dismissed, ran) = overlap(
        &pool,
        "SELECT 1 FROM reports WHERE id = $1 FOR UPDATE",
        Id::from_raw(first),
        app.post(&resolve, &moe.auth, json!({ "action": "dismiss" })),
        app.kernel.run_pending(),
    )
    .await;
    ran.unwrap();
    assert_eq!(failures(&pool).await, []);
    dismissed.assert_status(StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM reports")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// A placeholder of ana's (`top`) on her item, with bob's deleted reply
/// (`gone`) and cyd's live one (`last`) under it.
struct Under {
    ana: Member,
    bob: Member,
    cyd: Member,
    post: Id,
    top: String,
    gone: String,
    last: String,
}

async fn under_a_placeholder(app: &TestApp) -> Under {
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, top, top_path) = commented(app, &ana, &ana).await;
    let gone = comment(app, &bob, post, Some(&top)).await;
    let last = comment(app, &cyd, post, Some(&top)).await;
    for (path, who) in [
        (&format!("/api/v1/comments/{gone}"), &bob),
        (&top_path, &ana),
    ] {
        app.delete(path, &who.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
    Under {
        ana,
        bob,
        cyd,
        post,
        top,
        gone,
        last,
    }
}

/// An erased comment that was deleted before hangs under a placeholder whose
/// last live reply goes at the same moment, and takes it along.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_reply_erased_while_its_placeholder_goes_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let Under {
        ana,
        bob,
        cyd,
        post,
        top,
        last,
        ..
    } = under_a_placeholder(&app).await;
    app.kernel.run_pending().await.unwrap();
    erase(&pool, &bob, true).await;

    let last = format!("/api/v1/comments/{last}");
    let (deleted, ran) = overlap(
        &pool,
        REPLIES,
        top.parse().unwrap(),
        app.delete(&last, &cyd.auth),
        app.kernel.run_pending(),
    )
    .await;
    ran.unwrap();
    assert_eq!(failures(&pool).await, []);
    deleted.assert_status(StatusCode::NO_CONTENT);
    assert_eq!(stats(&app, &ana, post).await["comments"], 0);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE author_id = $1")
        .bind(bob.profile_id.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// The same, with the delete held up at the reply that was deleted before,
/// which both want.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_reply_erased_as_its_placeholder_takes_it_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let Under {
        ana,
        bob,
        cyd,
        post,
        gone,
        last,
        ..
    } = under_a_placeholder(&app).await;
    app.kernel.run_pending().await.unwrap();
    erase(&pool, &bob, true).await;
    let last = format!("/api/v1/comments/{last}");
    let (deleted, ran) = overlap(
        &pool,
        REPLIES,
        gone.parse().unwrap(),
        app.delete(&last, &cyd.auth),
        app.kernel.run_pending(),
    )
    .await;
    ran.unwrap();
    assert_eq!(failures(&pool).await, []);
    deleted.assert_status(StatusCode::NO_CONTENT);
    assert_eq!(stats(&app, &ana, post).await["comments"], 0);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE kind = 'comment'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// A comment nobody answered goes with no placeholder: an edit that read it
/// before finds nothing to write either.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_puts_no_words_in_an_unanswered_comment_deleted_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let (_, first, path) = commented(&app, &ana, &bob).await;
    let (deleted, edited) = overlap(
        &pool,
        REPLIES,
        first.parse().unwrap(),
        app.delete(&path, &ana.auth),
        app.patch(&path, &bob.auth, json!({ "body": "Still here" })),
    )
    .await;
    deleted.assert_status(StatusCode::NO_CONTENT);
    edited.assert_status(StatusCode::NOT_FOUND);
    let body: String = sqlx::query_scalar("SELECT body FROM comments WHERE id = $1")
        .bind(first.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_ne!(body, "Still here");
}

/// A moderator resolves the report of a reply that was deleted before, as the
/// last live one beside it goes and takes the placeholder above both along.
async fn resolved_as_its_placeholder_goes(pool: PgPool, action: &str) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let moe = app.member("moe").await;
    app.grant(&moe, "moderator").await;
    let (post, top, top_path) = commented(&app, &ana, &ana).await;
    let gone = comment(&app, &bob, post, Some(&top)).await;
    let last = comment(&app, &cyd, post, Some(&top)).await;
    let resolve = report(&app, &pool, &cyd, &gone).await;
    for (path, who) in [
        (&format!("/api/v1/comments/{gone}"), &bob),
        (&top_path, &ana),
    ] {
        app.delete(path, &who.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
    let (path, body) = if action == "approve" {
        (
            format!("/api/v1/moderation/content/{gone}"),
            json!({ "decision": action }),
        )
    } else {
        (resolve, json!({ "action": action }))
    };
    let last = format!("/api/v1/comments/{last}");
    let (deleted, decided) = overlap(
        &pool,
        STATS,
        post,
        app.delete(&last, &cyd.auth),
        app.post(&path, &moe.auth, body),
    )
    .await;
    deleted.assert_status(StatusCode::NO_CONTENT);
    // The report went with the reply.
    decided.assert_problem(StatusCode::NOT_FOUND, "not_found");
    assert_eq!(stats(&app, &ana, post).await["comments"], 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_reply_rejected_as_its_placeholder_goes(pool: PgPool) {
    resolved_as_its_placeholder_goes(pool, "reject").await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_reply_deleted_by_a_moderator_as_its_placeholder_goes(pool: PgPool) {
    resolved_as_its_placeholder_goes(pool, "delete").await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_reply_approved_as_its_placeholder_goes(pool: PgPool) {
    resolved_as_its_placeholder_goes(pool, "approve").await;
}

/// The owner of an item is erased, and its comments with it, as the last
/// live reply under a placeholder goes: the reply beside it that was deleted
/// before is newer, so the erasure comes to that one first and the delete to
/// it last.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_item_erased_as_the_last_reply_in_a_thread_goes(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, top, top_path) = commented(&app, &ana, &bob).await;
    let last = comment(&app, &cyd, post, Some(&top)).await;
    let gone = comment(&app, &bob, post, Some(&top)).await;
    for path in [&format!("/api/v1/comments/{gone}"), &top_path] {
        app.delete(path, &bob.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
    app.kernel.run_pending().await.unwrap();
    erase(&pool, &ana, true).await;
    let last = format!("/api/v1/comments/{last}");
    let (deleted, ran) = overlap(
        &pool,
        STATS,
        post,
        app.delete(&last, &cyd.auth),
        app.kernel.run_pending(),
    )
    .await;
    ran.unwrap();
    assert_eq!(failures(&pool).await, []);
    deleted.assert_status(StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// Two placeholders go with the last reply under them while the marks
/// someone left on both are erased: the erasure takes the two in the order
/// of their ids, and so does the delete, though the lower one is what goes
/// first.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_placeholders_go_while_marks_on_them_are_erased(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, top, top_path) = commented(&app, &ana, &ana).await;
    let middle = comment(&app, &ana, post, Some(&top)).await;
    let last = comment(&app, &cyd, post, Some(&middle)).await;
    for marked in [&top, &middle] {
        react(&app, &bob, marked.parse().unwrap(), "like").await;
    }
    for path in [&top_path, &format!("/api/v1/comments/{middle}")] {
        app.delete(path, &ana.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
    app.kernel.run_pending().await.unwrap();
    erase(&pool, &bob, false).await;
    let last = format!("/api/v1/comments/{last}");
    let (ran, deleted) = overlap(
        &pool,
        STATS,
        top.parse().unwrap(),
        app.kernel.run_pending(),
        app.delete(&last, &cyd.auth),
    )
    .await;
    ran.unwrap();
    assert_eq!(failures(&pool).await, []);
    deleted.assert_status(StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE kind = 'comment'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// The author of the last reply is erased as the marks someone left on that
/// reply and on the placeholder above it are.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_thread_erased_while_marks_on_it_are_erased(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, top, top_path) = commented(&app, &ana, &ana).await;
    let last = comment(&app, &cyd, post, Some(&top)).await;
    for marked in [&top, &last] {
        react(&app, &bob, marked.parse().unwrap(), "like").await;
    }
    app.delete(&top_path, &ana.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
    let whole = async {
        sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (2, 'social.erase_profile', $1)")
            .bind(json!({ "profile_id": cyd.profile_id, "content": true }))
            .execute(&pool)
            .await
            .unwrap();
        app.kernel.run_pending().await.unwrap();
    };
    overlap(
        &pool,
        STATS,
        top.parse().unwrap(),
        unmark(&app, &pool, 1, &bob),
        whole,
    )
    .await;
    assert_eq!(failures(&pool).await, []);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE kind = 'comment'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// The last reply under a placeholder goes for good, its shared row too,
/// while `mark` is made on it: answered as one made after.
async fn marked_as_it_goes(pool: PgPool, mark: &str, body: Value) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let (post, top, top_path) = commented(&app, &ana, &ana).await;
    let last = comment(&app, &cyd, post, Some(&top)).await;
    app.delete(&top_path, &ana.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    let path = format!("/api/v1/content/{last}/{mark}");
    let of_last = format!("/api/v1/comments/{last}");
    let (deleted, marked) = overlap(
        &pool,
        STATS,
        last.parse().unwrap(),
        app.delete(&of_last, &cyd.auth),
        app.put(&path, &bob.auth, body.clone()),
    )
    .await;
    deleted.assert_status(StatusCode::NO_CONTENT);
    let after = app.put(&path, &bob.auth, body).await;
    marked.assert_problem(StatusCode::NOT_FOUND, after.code().unwrap());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reaction_to_a_comment_deleted_meanwhile_is_refused(pool: PgPool) {
    marked_as_it_goes(pool, "reaction", json!({ "kind": "like" })).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_vote_on_a_comment_deleted_meanwhile_is_refused(pool: PgPool) {
    marked_as_it_goes(pool, "vote", json!({ "value": 1 })).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_comment_deleted_meanwhile_is_no_favorite(pool: PgPool) {
    marked_as_it_goes(pool, "favorite", json!({})).await;
}
