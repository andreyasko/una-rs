//! A session used again after a while is marked as seen once, however many
//! requests come with it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use futures::future::join_all;
use sqlx::PgPool;
use una_testkit::{Member, TestApp};

/// Notes every statement that writes to sessions, and how many rows it
/// wrote. `pg_stat_statements` can't say: its table is the whole server's,
/// and while other tests fill it, a statement that ran once may be dropped
/// before it is read.
async fn note_marks(pool: &PgPool) {
    sqlx::raw_sql(
        "CREATE TABLE marks (written bigint NOT NULL);
         CREATE FUNCTION note_mark() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             INSERT INTO marks SELECT count(*) FROM written;
             RETURN NULL;
         END $$;
         CREATE TRIGGER note_mark AFTER UPDATE ON sessions
             REFERENCING NEW TABLE AS written
             FOR EACH STATEMENT EXECUTE FUNCTION note_mark();",
    )
    .execute(pool)
    .await
    .unwrap();
}

/// The member comes back after half an hour with six requests at once, all
/// of which read the session before any may mark it: the statements that
/// marked it, and the rows they wrote.
async fn come_back(app: &TestApp, pool: &PgPool, ana: &Member) -> (i64, i64) {
    sqlx::query("UPDATE sessions SET last_seen_at = now() - interval '30 minutes'")
        .execute(pool)
        .await
        .unwrap();
    una_identity::forget_sessions(app.state(), ana.account_id);
    app.sync().await;
    sqlx::query("TRUNCATE marks").execute(pool).await.unwrap();

    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM sessions FOR UPDATE")
        .fetch_all(&mut *held)
        .await
        .unwrap();
    let requests = join_all((0..6).map(|_| app.get("/api/v1/me", &ana.auth)));
    let (replies, ()) = tokio::join!(requests, async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        held.commit().await.unwrap();
    });
    for reply in replies {
        reply.assert_ok();
    }
    sqlx::query_as("SELECT count(*), COALESCE(sum(written), 0)::bigint FROM marks")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn requests_at_once_mark_a_session_once(pool: PgPool) {
    let app = TestApp::new(&pool, Vec::new()).await;
    let ana = app.member("ana").await;
    note_marks(&pool).await;
    for round in 0..5 {
        assert_eq!(come_back(&app, &pool, &ana).await, (1, 1), "round {round}");
    }
}

/// Servers don't share their sessions' cache; neither does one without it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn requests_to_several_servers_mark_a_session_once(pool: PgPool) {
    let app = TestApp::with_config(&pool, Vec::new(), |config| {
        config.cache.sessions_seconds = 0;
    })
    .await;
    let ana = app.member("ana").await;
    note_marks(&pool).await;
    for round in 0..5 {
        let (_, rows) = come_back(&app, &pool, &ana).await;
        assert_eq!(rows, 1, "round {round}");
    }
}
