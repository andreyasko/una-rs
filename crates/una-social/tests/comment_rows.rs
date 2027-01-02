//! A comment's shared row goes whenever the comment does, whatever took the
//! comment along: a placeholder above it, or the item it is on.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_testkit::{Member, TestApp, blocked};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
        ],
    )
    .await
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

async fn delete(app: &TestApp, who: &Member, comment: &str) {
    app.delete(&format!("/api/v1/comments/{comment}"), &who.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
}

async fn report(app: &TestApp, who: &Member, comment: &str) {
    app.post(
        &format!("/api/v1/content/{comment}/report"),
        &who.auth,
        json!({ "reason": "spam" }),
    )
    .await
    .assert_status(StatusCode::ACCEPTED);
}

/// Erases `who` with what they wrote, as deleting the account does.
async fn erase(app: &TestApp, pool: &PgPool, who: &Member) {
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, 'social.erase_profile', $1)")
        .bind(json!({ "profile_id": who.profile_id, "content": true }))
        .execute(pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(count(pool, "jobs WHERE last_error IS NOT NULL").await, 0);
}

async fn count(pool: &PgPool, of: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {of}")))
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Shared rows of comments that are no more.
const ORPHANS: &str = "content c WHERE c.kind = 'comment'
     AND NOT EXISTS (SELECT 1 FROM comments cm WHERE cm.id = c.id)";

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_reply_goes_with_the_placeholder_above_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let post = item(&app, &ana).await;
    let top = comment(&app, &ana, post, None).await;
    let gone = comment(&app, &bob, post, Some(&top)).await;
    let under = comment(&app, &bob, post, Some(&gone)).await;
    let last = comment(&app, &cyd, post, Some(&top)).await;
    report(&app, &cyd, &gone).await;
    for (who, id) in [(&bob, &under), (&bob, &gone), (&ana, &top)] {
        delete(&app, who, id).await;
    }
    // Kept while the placeholder is: only marked deleted.
    assert_eq!(count(&pool, "comments").await, 4);

    delete(&app, &cyd, &last).await;
    assert_eq!(count(&pool, "comments").await, 0);
    assert_eq!(count(&pool, ORPHANS).await, 0);
    // What hangs on a shared row went too.
    assert_eq!(count(&pool, "reports").await, 0);

    erase(&app, &pool, &bob).await;
    let bobs = format!("content WHERE author_id = {}", bob.profile_id);
    assert_eq!(count(&pool, &bobs).await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_item_deleted_for_good_takes_its_comments_rows_along(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let post = item(&app, &ana).await;
    let kept_on = item(&app, &cyd).await;
    let first = comment(&app, &bob, post, None).await;
    comment(&app, &cyd, post, Some(&first)).await;
    let deleted = comment(&app, &bob, post, None).await;
    delete(&app, &bob, &deleted).await;
    comment(&app, &bob, kept_on, None).await;

    erase(&app, &pool, &ana).await;
    assert_eq!(count(&pool, ORPHANS).await, 0);
    // Only the item, and the comment on the other one.
    assert_eq!(count(&pool, "content").await, 2);
    assert_eq!(count(&pool, "content_stats").await, 2);

    erase(&app, &pool, &bob).await;
    let bobs = format!("content WHERE author_id = {}", bob.profile_id);
    assert_eq!(count(&pool, &bobs).await, 0);
}

/// Comments go before the item they are on, so that no statement has more
/// of them to delete than it has time for: also when someone deletes one of
/// them at the same moment, which leaves a batch short.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_erased_items_many_comments_go_a_batch_at_a_time(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let (one, other) = (item(&app, &ana).await, item(&app, &ana).await);
    for (item, first) in [(one, 1), (other, 2_001)] {
        rows(&pool, &bob, item, first, 1_250).await;
    }
    for sql in [
        "CREATE TABLE batches (at bigserial, n bigint)",
        "CREATE FUNCTION batch() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
             INSERT INTO batches (n) SELECT count(*) FROM old_rows HAVING count(*) > 0;
             RETURN NULL;
         END $$",
        "CREATE TRIGGER batch AFTER DELETE ON comments REFERENCING OLD TABLE AS old_rows
         FOR EACH STATEMENT EXECUTE FUNCTION batch()",
        "INSERT INTO jobs (id, kind, payload)
         SELECT 1, 'social.erase_profile', jsonb_build_object('profile_id', author_id::text, 'content', true)
         FROM content WHERE kind = 'note' LIMIT 1",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    // The newest on each item: whichever goes first has one in its batch.
    let mut by_hand = pool.begin().await.unwrap();
    sqlx::query("DELETE FROM comments WHERE id IN (1250, 3250)")
        .execute(&mut *by_hand)
        .await
        .unwrap();
    let (ran, ()) = futures::join!(app.kernel.run_pending(), async {
        blocked(&mut by_hand, 1).await;
        by_hand.commit().await.unwrap();
    });
    ran.unwrap();
    let batches: Vec<i64> = sqlx::query_scalar("SELECT n FROM batches ORDER BY at")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(batches.iter().sum::<i64>(), 2_500);
    assert_eq!(batches.iter().max(), Some(&1_000), "{batches:?}");
    assert_eq!(count(&pool, "content").await, 0);
}

/// `n` comments of `who` on `item`, written as SQL, with the ids from `first`.
async fn rows(pool: &PgPool, who: &Member, item: Id, first: i64, n: i64) {
    for sql in [
        "INSERT INTO content (id, kind, author_id, audience, state)
         SELECT $1 + g, 'comment', $4, 'public', 'published' FROM generate_series(0, $2 - 1) g
         WHERE $3 > 0",
        "INSERT INTO comments (id, target_id, body)
         SELECT $1 + g, $3, 'Nice' FROM generate_series(0, $2 - 1) g WHERE $4 > 0",
    ] {
        sqlx::query(sql)
            .bind(first)
            .bind(n)
            .bind(item.get())
            .bind(who.profile_id.get())
            .execute(pool)
            .await
            .unwrap();
    }
}

/// The rows that deletions before the trigger left are swept, those of an
/// author erased since among them, and nothing else is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rows_left_behind_before_are_swept(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let kept_on = item(&app, &cyd).await;
    let doomed = item(&app, &ana).await;
    rows(&pool, &bob, doomed, 1, 1_500).await;
    let hung = comment(&app, &bob, doomed, None).await;
    report(&app, &cyd, &hung).await;
    // One live, and one deleted that a placeholder still holds.
    comment(&app, &bob, kept_on, None).await;
    let top = comment(&app, &cyd, kept_on, None).await;
    let held = comment(&app, &bob, kept_on, Some(&top)).await;
    comment(&app, &bob, kept_on, Some(&top)).await;
    delete(&app, &bob, &held).await;
    delete(&app, &cyd, &top).await;

    for sql in [
        "ALTER TABLE comments DISABLE TRIGGER comments_content_deleted",
        "DELETE FROM content WHERE id = (SELECT min(target_id) FROM comments WHERE id <= 1500)",
        "ALTER TABLE comments ENABLE TRIGGER comments_content_deleted",
        "INSERT INTO comment_rows_sweep (until) SELECT max(id) FROM content",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    assert_eq!(count(&pool, ORPHANS).await, 1_501);
    let since = comment(&app, &ana, kept_on, None).await;

    let sweep = async || {
        sqlx::query(
            "INSERT INTO jobs (id, kind, payload) VALUES (1, 'social.sweep_comment_rows', 'null')",
        )
        .execute(&pool)
        .await
        .unwrap();
        app.kernel.run_pending().await.unwrap();
        assert_eq!(count(&pool, "jobs WHERE last_error IS NOT NULL").await, 0);
    };
    sweep().await;
    assert_eq!(count(&pool, ORPHANS).await, 0);
    assert_eq!(count(&pool, "reports").await, 0);
    assert_eq!(count(&pool, "comments").await, 5);
    // Those five and the item they are on.
    assert_eq!(count(&pool, "content").await, 6);
    // Done for good: the note is gone, and another run changes nothing.
    assert_eq!(count(&pool, "comment_rows_sweep").await, 0);
    sweep().await;
    assert_eq!(count(&pool, "content").await, 6);
    app.get(&format!("/api/v1/content/{since}/social"), &ana.auth)
        .await
        .assert_ok();

    erase(&app, &pool, &bob).await;
    let bobs = format!(
        "content c LEFT JOIN comments cm ON cm.id = c.id
         WHERE c.author_id = {} AND cm.id IS NULL",
        bob.profile_id
    );
    assert_eq!(count(&pool, &bobs).await, 0);
}

/// The sweep takes a batch's rows in the order of their ids, as every change
/// to many does (a group being closed), wherever the table has them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rows_left_behind_are_swept_in_order(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let post = item(&app, &ana).await;
    rows(&pool, &ana, post, 1, 2).await;
    for sql in [
        "ALTER TABLE comments DISABLE TRIGGER comments_content_deleted",
        "DELETE FROM comments",
        "ALTER TABLE comments ENABLE TRIGGER comments_content_deleted",
        // Written again, so the table has it last.
        "UPDATE content SET updated_at = now() WHERE id = 1",
        "INSERT INTO comment_rows_sweep (until) SELECT max(id) FROM content",
        "ANALYZE content, comments, comment_rows_sweep",
        "INSERT INTO jobs (id, kind, payload) VALUES (1, 'social.sweep_comment_rows', 'null')",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    let mut gate = pool.begin().await.unwrap();
    una_content::hold_all(&mut gate, &[1]).await.unwrap();
    let many = async {
        let mut tx = pool.begin().await.unwrap();
        let held = una_content::hold_all(&mut tx, &[1, 2]).await;
        tx.commit().await.unwrap();
        held
    };
    let swept = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(app.kernel.run_pending(), release).0
    };
    let (held, ran) = futures::join!(many, swept);
    held.unwrap();
    ran.unwrap();
    assert_eq!(count(&pool, "jobs WHERE last_error IS NOT NULL").await, 0);
    assert_eq!(count(&pool, ORPHANS).await, 0);
}
