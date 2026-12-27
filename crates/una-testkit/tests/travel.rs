//! `TestApp::travel` moves time for the app and its database alike: what
//! waits, resets or ends by either does so.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{AssertSqlSafe, PgPool};
use una_acl::{Acl, RoleSet};
use una_core::{Clock, Error};
use una_kernel::{
    AppState, Enqueue, Job, Manifest, Module, PermissionSpec, Quota, Registrar, roles,
};
use una_testkit::{Member, TestApp};

const DAY: Duration = Duration::from_hours(24);

struct Bakery;

impl Module for Bakery {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "bakery",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.job::<Ring>();
        r.job::<Sweep>();
        r.cron("bakery.sweep", "0 15 3 * * *", Sweep);
        r.permission(PermissionSpec {
            key: "bakery.order",
            description: "Order bread",
            granted_to: roles::MEMBERS,
            quota: Some(Quota {
                count: 2,
                period_secs: 3_600,
            }),
            sensitive: false,
        });
    }
}

/// The oven's timer.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Ring;

impl Job for Ring {
    const KIND: &'static str = "bakery.ring";

    async fn run(self, _state: AppState) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Sweep;

impl Job for Sweep {
    const KIND: &'static str = "bakery.sweep";

    async fn run(self, _state: AppState) -> anyhow::Result<()> {
        Ok(())
    }
}

/// What is done every minute.
struct Clockwork;

impl Module for Clockwork {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "clockwork",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.job::<Tick>();
        r.cron("clockwork.tick", "0 * * * * *", Tick);
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Tick;

impl Job for Tick {
    const KIND: &'static str = "clockwork.tick";

    async fn run(self, _state: AppState) -> anyhow::Result<()> {
        Ok(())
    }
}

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(pool, vec![Arc::new(Bakery)]).await
}

async fn roles_of(app: &TestApp, member: &Member) -> Vec<String> {
    let me = app.get("/api/v1/me", &member.auth).await;
    me.assert_ok();
    serde_json::from_value(me.body["roles"].clone()).unwrap()
}

/// Its database's time now, and the real one.
async fn times(app: &TestApp) -> (DateTime<Utc>, DateTime<Utc>) {
    sqlx::query_as("SELECT now(), pg_catalog.now()")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap()
}

fn close(a: DateTime<Utc>, b: DateTime<Utc>) -> bool {
    (a - b).abs() < chrono::Duration::minutes(1)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_row_written_after_travel_is_stamped_with_the_moved_time(pool: PgPool) {
    let app = app(&pool).await;
    // Every statement signing up makes has run, and is prepared.
    app.member("ana").await;
    for (days, name) in [(30, "bob"), (60, "cyd")] {
        app.travel(30 * DAY).await;
        let member = app.member(name).await;
        // One is stamped by the column's default and one by the statement.
        let (created, expires): (DateTime<Utc>, DateTime<Utc>) =
            sqlx::query_as("SELECT created_at, expires_at FROM sessions WHERE account_id = $1")
                .bind(member.account_id.get())
                .fetch_one(app.state().db().rw())
                .await
                .unwrap();
        let (now, real) = times(&app).await;
        assert_eq!((now - real).num_days(), days);
        assert!(close(created, now), "{created} {now}");
        assert!(
            close(expires, now + chrono::Duration::days(30)),
            "{expires}"
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn travels_add_up_for_the_clock_and_the_database(pool: PgPool) {
    let app = app(&pool).await;
    let started = Utc::now();
    app.travel(DAY).await;
    app.travel(DAY).await;
    let (now, _) = times(&app).await;
    let expected = started + chrono::Duration::days(2);
    for time in [now, app.clock.now(), app.clock.database_now()] {
        assert!(close(time, expected), "{time} {expected}");
    }
}

/// A database's clock is seldom quite the machine's: a time stamped by the
/// one and looked at by the other has come after the same travel.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_time_stamped_by_either_clock_has_come(pool: PgPool) {
    let app = app(&pool).await;
    for apart in [500, -500] {
        let (now, _) = times(&app).await;
        let apart_now = now - Utc::now() + chrono::Duration::milliseconds(apart);
        app.clock.set_database_ahead(apart_now);
        let due = now.max(app.clock.database_now()) + chrono::Duration::days(1);
        app.travel(DAY).await;
        let (now, _) = times(&app).await;
        assert!(now >= due, "the database's, {apart} ms apart: {now} {due}");
        let now = app.clock.database_now();
        assert!(now >= due, "the machine's, {apart} ms apart: {now} {due}");
    }
    // The app's own clock, moved by itself since.
    app.clock.advance(chrono::Duration::minutes(1));
    let due = app.clock.now() + chrono::Duration::days(1);
    app.travel(DAY).await;
    let (now, _) = times(&app).await;
    assert!(now >= due, "the app's, moved ahead: {now} {due}");
}

/// Triggers, functions with a search path of their own and what a pool
/// opens later read the moved time too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_the_database_runs_itself_reads_the_moved_time(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query("INSERT INTO admin_audit (id, action, target) VALUES (1, 'test.row', 'x')")
        .execute(&pool)
        .await
        .unwrap();
    let removed = || async {
        sqlx::query("DELETE FROM admin_audit WHERE id = 1")
            .execute(&pool)
            .await
    };
    // `audit_append_only` keeps a row for its 400 days.
    app.travel(399 * DAY).await;
    removed().await.expect_err("still kept");
    app.travel(2 * DAY).await;
    assert_eq!(removed().await.unwrap().rows_affected(), 1);

    let mut later = una_db::Db::from_pool(pool.clone())
        .listener_pool()
        .acquire()
        .await
        .unwrap();
    let ahead: bool = sqlx::query_scalar("SELECT now() > pg_catalog.now() + interval '400 days'")
        .fetch_one(&mut *later)
        .await
        .unwrap();
    assert!(ahead);
}

/// What a module's own migrations may well say.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn functions_and_defaults_of_any_form_read_the_moved_time(pool: PgPool) {
    let app = app(&pool).await;
    let functions = [
        ("bare", "''"),
        ("plain", "public"),
        ("temp", "public, pg_temp"),
        ("named", "public, pg_catalog"),
    ];
    for (name, path) in functions {
        let sql = format!(
            "CREATE FUNCTION {name}() RETURNS timestamptz LANGUAGE plpgsql SECURITY DEFINER
             SET search_path = {path} AS 'BEGIN RETURN now(); END'"
        );
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::raw_sql(
        "CREATE TABLE stamps (
             id int,
             short timestamptz DEFAULT CURRENT_TIMESTAMP(3),
             whole timestamptz DEFAULT CURRENT_TIMESTAMP,
             local timestamp DEFAULT LOCALTIMESTAMP,
             rough timestamp DEFAULT LOCALTIMESTAMP(0),
             day date DEFAULT CURRENT_DATE + 1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.travel(10 * DAY).await;

    let (now, _) = times(&app).await;
    for (name, path) in functions {
        let sql = format!("SELECT {name}()");
        let read: DateTime<Utc> = sqlx::query_scalar(AssertSqlSafe(sql))
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(close(read, now), "search_path = {path}: {read} {now}");
    }
    sqlx::query("INSERT INTO stamps (id) VALUES (1)")
        .execute(&pool)
        .await
        .unwrap();
    for column in ["short", "whole", "local", "rough", "day - 1"] {
        let sql = format!("SELECT {column} > pg_catalog.now() + interval '8 days' FROM stamps");
        let moved: bool = sqlx::query_scalar(AssertSqlSafe(sql))
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(moved, "{column}");
    }
    let to_the_ms: bool =
        sqlx::query_scalar("SELECT short = date_trunc('milliseconds', short) FROM stamps")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(to_the_ms, "the default's precision is kept");
}

/// Another app on the database moves its time for good, and this one's
/// pools follow when it travels itself.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_second_app_follows_once_it_travels(pool: PgPool) {
    let first = app(&pool).await;
    let (second, _replica) = TestApp::with_replica(&pool, vec![], |_| {}).await;
    let ahead = async || {
        sqlx::query_scalar::<_, bool>("SELECT now() > pg_catalog.now() + interval '9 days'")
            .fetch_one(second.state().db().ro())
            .await
            .unwrap()
    };
    // Its read pool has a connection open from here on.
    assert!(!ahead().await);
    first.travel(10 * DAY).await;
    second.travel(Duration::ZERO).await;
    assert!(ahead().await);
    assert!(close(second.clock.now(), times(&first).await.0));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_delayed_job_runs_once_its_time_has_come(pool: PgPool) {
    let app = app(&pool).await;
    let state = app.state();
    let mut conn = pool.acquire().await.unwrap();
    Enqueue::new(&Ring)
        .unwrap()
        .run_at(state.clock().database_now() + chrono::Duration::hours(2))
        .send(&mut conn, state.ids())
        .await
        .unwrap();
    drop(conn);

    app.travel(Duration::from_hours(1)).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(app.queued::<Ring>().await, [Ring]);

    app.travel(Duration::from_hours(1)).await;
    app.kernel.run_pending().await.unwrap();
    assert!(app.queued::<Ring>().await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_cron_entry_that_came_due_is_queued_once(pool: PgPool) {
    let app = app(&pool).await;
    app.travel(Duration::ZERO).await;
    assert!(app.queued::<Sweep>().await.is_empty());

    app.travel(DAY).await;
    assert_eq!(app.queued::<Sweep>().await, [Sweep]);
    app.kernel.run_pending().await.unwrap();
    assert!(app.queued::<Sweep>().await.is_empty());

    app.travel(7 * DAY).await;
    assert_eq!(app.queued::<Sweep>().await, [Sweep]);
}

/// A test takes time to run between its travels, and a server would have
/// queued what came due in it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_cron_entry_that_came_due_between_two_travels_is_queued(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(Clockwork)]).await;
    let (now, _) = times(&app).await;
    // To just before the start of a minute, however long travelling takes.
    let minute = now.timestamp() - now.timestamp() % 60 + 120;
    let minute = DateTime::from_timestamp(minute, 0).unwrap();
    let ahead = minute - now - chrono::Duration::seconds(2);
    app.travel(ahead.to_std().unwrap()).await;
    app.kernel.run_pending().await.unwrap();
    while times(&app).await.0 <= minute {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(app.queued::<Tick>().await.is_empty());

    app.travel(Duration::ZERO).await;
    assert_eq!(app.queued::<Tick>().await, [Tick]);
    app.kernel.run_pending().await.unwrap();
    app.travel(Duration::ZERO).await;
    assert!(app.queued::<Tick>().await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_hourly_quota_resets(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (acl, db) = (app.state().ext::<Acl>(), app.state().db());
    let member = RoleSet::from_names(["member".to_owned()]);
    let order = || acl.consume(db, ana.account_id, &member, "bakery.order");
    let left = || async {
        let usage = acl.usage(db, ana.account_id, &member, "bakery.order").await;
        usage.unwrap().remaining
    };
    // To the start of an hour, so that none ends between the orders.
    let into_the_hour = times(&app).await.0.timestamp() % 3_600;
    app.travel(Duration::from_secs(3_600 - into_the_hour as u64))
        .await;
    order().await.unwrap();
    order().await.unwrap();
    assert!(matches!(order().await, Err(Error::RateLimited { .. })));

    app.travel(Duration::from_hours(1)).await;
    assert_eq!(left().await, Some(2));
    order().await.unwrap();
    assert_eq!(left().await, Some(1));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_role_ends_with_its_term(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let term = Some(2 * DAY);
    una_acl::assign_role(app.state().db(), ana.account_id, "moderator", term, None)
        .await
        .unwrap();
    let feature = format!("/api/v1/profiles/{}/featured", ana.profile_id);
    app.travel(DAY).await;
    // The session, with its roles, is in memory from here on.
    assert!(roles_of(&app, &ana).await.contains(&"moderator".to_owned()));
    app.put(&feature, &ana.auth, json!({})).await.assert_ok();

    app.travel(DAY).await;
    assert!(!roles_of(&app, &ana).await.contains(&"moderator".to_owned()));
    app.put(&feature, &ana.auth, json!({}))
        .await
        .assert_status(StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_session_lives_while_it_is_used_and_then_expires(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    // Each request gives it 30 days more.
    for _ in 0..3 {
        app.travel(20 * DAY).await;
        app.get("/api/v1/me", &ana.auth).await.assert_ok();
    }
    app.travel(31 * DAY).await;
    app.get("/api/v1/me", &ana.auth)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
}
