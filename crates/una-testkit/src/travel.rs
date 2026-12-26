//! Time that moves for everything a test app reads it from: its clock and
//! its database, whose `now()` decides most of what expires, waits or
//! resets.
//!
//! The first travel puts a schema of the test's own, `una_clock`, before
//! `pg_catalog` in the database's search path. Its `now()` is Postgres's
//! moved by a constant, so every statement that says `now()` follows,
//! prepared ones and triggers included, and production code knows nothing
//! of it. What was bound to Postgres's `now()` when it was made is bound
//! again: column defaults, and functions with a search path of their own.
//! A test that never travels has none of this.
//!
//! What stays behind:
//! - `CURRENT_DATE`, `CURRENT_TIMESTAMP` and `LOCALTIMESTAMP` in a
//!   statement, which are syntax and not a name a schema can shadow: write
//!   `now()::date`.
//! - What else is bound to Postgres's `now()` when it is made: views,
//!   `CHECK` constraints, row policies, a trigger's `WHEN`, and functions
//!   whose body is SQL and not a string (`RETURN now()`). Put the `now()`
//!   in the statement or in a function with a body in quotes.
//! - Rust that reads the machine's clock itself, as signed file links and
//!   what is said to Stripe do.
//! - A pool or connection the app doesn't have, open since before the
//!   first travel, and the app's own `LISTEN` connection, which only hears
//!   of changes.
//! - A second app on the same database, until it travels too, by nothing
//!   if need be: its clock, its caches and the pools it doesn't share.

use std::time::Duration;

use chrono::{DateTime, Utc};
use sqlx::postgres::PgConnection;
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgPool};
use una_core::Clock;

use crate::TestApp;

/// How long travelling waits for connections and locks a test holds.
const PATIENCE: Duration = Duration::from_secs(5);

/// Postgres's code for a wait ended by `lock_timeout`.
const LOCK_NOT_AVAILABLE: &str = "55P03";

/// The statements that bind to the shadow what is bound to Postgres's own
/// functions: run under a search path that finds the shadow first.
const REBIND: &str = r#"
SELECT format('ALTER TABLE %s ALTER COLUMN %I SET DEFAULT %s', d.adrelid::regclass, a.attname,
              regexp_replace(regexp_replace(regexp_replace(e.text,
                  '\mCURRENT_DATE\M', 'now()::date', 'g'),
                  '\mCURRENT_TIMESTAMP\M(\(\d\))?', 'now()::timestamptz\1', 'g'),
                  '\mLOCALTIMESTAMP\M(\(\d\))?', 'now()::timestamp\1', 'g'))
FROM pg_attrdef d
JOIN pg_attribute a ON a.attrelid = d.adrelid AND a.attnum = d.adnum AND a.attgenerated = ''
CROSS JOIN LATERAL (SELECT pg_get_expr(d.adbin, d.adrelid) AS text) e
WHERE e.text ~ '\m(now|clock_timestamp)\(\)|\m(CURRENT_DATE|CURRENT_TIMESTAMP|LOCALTIMESTAMP)\M'
UNION ALL
-- Postgres looks in `pg_catalog` before a path that doesn't name it, so it is
-- named here: the shadow has to come before it. An empty path is kept as `""`.
SELECT format('ALTER ROUTINE %s SET search_path TO %s', p.oid::regprocedure,
              concat_ws(', ', 'una_clock',
                        CASE WHEN s.path !~ '\mpg_catalog\M' THEN 'pg_catalog' END,
                        nullif(s.path, '""')))
FROM pg_proc p
CROSS JOIN LATERAL unnest(p.proconfig) AS c (setting)
CROSS JOIN LATERAL (SELECT substr(c.setting, length('search_path=') + 1) AS path) s
WHERE c.setting LIKE 'search\_path=%'
"#;

impl TestApp {
    /// Lets `by` pass, for the app and its database alike. What waited for
    /// a time is due, what had an end has ended, cron entries that came due
    /// are queued (once each; [`run_pending`](una_kernel::Kernel::run_pending)
    /// runs them), and what is written from now on is stamped with the
    /// moved time. Two travels add up. There is no way back: every row
    /// there is would lie in the future.
    ///
    /// The app's clock stands still, weeks behind the database, until the
    /// first travel; that brings it to the database's time and lets `by`
    /// pass from there. Make a time to wait for from
    /// [`Clock::database_now`], which both agree on before it too.
    ///
    /// # Panics
    /// When a connection is still taken from one of the app's pools a few
    /// seconds into the first travel, since it would stay in the old time:
    /// end transactions before, and start workers after.
    pub async fn travel(&self, by: Duration) {
        let by = chrono::Duration::from_std(by).expect("a time chrono can add");
        let db = self.state().db();
        // A connection of its own has the search path a travel before set.
        let mut conn = db.rw().connect_options().connect().await.unwrap();
        let (from, ahead): (DateTime<Utc>, i64) = sqlx::query_as(
            "SELECT now(), (extract(epoch FROM now() - pg_catalog.now()) * 1000000)::bigint",
        )
        .fetch_one(&mut conn)
        .await
        .unwrap();
        // The database's clock may run a little behind this machine's, or
        // ahead of it, and either stamps what the other finds due: both go
        // on from the later of the two, or from the app's own clock when a
        // test has moved that further.
        let machine = Utc::now();
        let to = from.max(self.clock.database_now()).max(self.clock.now()) + by;
        let ahead = chrono::Duration::microseconds(ahead) + (to - from);
        let first = !shadowed(&mut conn).await;
        move_database(&mut conn, ahead, first).await;
        conn.close().await.unwrap();
        // What came due while the test ran since the last travel counts too.
        let before = self.travelled.lock().unwrap().replace(to);
        // Not only when the database moves first: another app on it may have
        // moved it, and knows nothing of this one's pools.
        if before.is_none() {
            for pool in [db.rw(), db.ro(), db.direct(), db.aside()] {
                reopen(pool).await;
            }
        }
        self.clock.set(to);
        self.clock.set_database_ahead(to - machine);
        self.sync().await;
        let since = before.unwrap_or(from);
        self.kernel.time_passed(since, to).await.unwrap();
    }
}

async fn shadowed(conn: &mut PgConnection) -> bool {
    sqlx::query_scalar("SELECT to_regnamespace('una_clock') IS NOT NULL")
        .fetch_one(conn)
        .await
        .unwrap()
}

async fn move_database(conn: &mut PgConnection, ahead: chrono::Duration, first: bool) {
    let ahead = ahead.num_microseconds().expect("less than 292,000 years");
    let mut sql = format!("SET LOCAL lock_timeout = '{}s';", PATIENCE.as_secs());
    // Constants rather than a table: Postgres puts them in the statement's
    // plan, which reads what it read before, and makes the plan again when
    // they change.
    let shadow = format!(
        "CREATE OR REPLACE FUNCTION una_clock.now() RETURNS timestamptz
             LANGUAGE sql STABLE PARALLEL SAFE
             AS 'SELECT pg_catalog.now() + interval ''{ahead} microseconds''';
         CREATE OR REPLACE FUNCTION una_clock.clock_timestamp() RETURNS timestamptz
             LANGUAGE sql VOLATILE PARALLEL SAFE
             AS 'SELECT pg_catalog.clock_timestamp() + interval ''{ahead} microseconds''';"
    );
    if first {
        let bound: Vec<String> = sqlx::query_scalar(REBIND)
            .fetch_all(&mut *conn)
            .await
            .unwrap();
        let (database, path): (String, String) = sqlx::query_as(
            "SELECT quote_ident(current_database()), current_setting('search_path')",
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        // After the schemas there are, so that tables are still made there.
        let path = format!("{path}, una_clock, pg_catalog");
        sql.push_str("CREATE SCHEMA una_clock;");
        sql.push_str(&shadow);
        sql.push_str(&format!("SET LOCAL search_path TO {path};"));
        for statement in bound {
            sql.push_str(&statement);
            sql.push(';');
        }
        sql.push_str(&format!(
            "ALTER DATABASE {database} SET search_path TO {path};"
        ));
    } else {
        sql.push_str(&shadow);
    }
    let mut tx = conn.begin().await.unwrap();
    if let Err(e) = sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut *tx).await {
        let code = e.as_database_error().and_then(|e| e.code());
        let hint = match code.as_deref() {
            Some(LOCK_NOT_AVAILABLE) => " (is a transaction still open?)",
            _ => "",
        };
        panic!("moving the database's time{hint}: {e}");
    }
    tx.commit().await.unwrap();
}

/// Closes every connection of `pool`, which opens others with the search
/// path the database has now.
async fn reopen(pool: &PgPool) {
    let deadline = std::time::Instant::now() + PATIENCE;
    let mut held = Vec::new();
    // All of them at once, so that none is missed.
    while held.len() < pool.size() as usize {
        match pool.try_acquire() {
            Some(conn) => held.push(conn),
            None => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "a connection is still taken from the app's pool: end the test's \
                     transactions before it travels, and start workers after"
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }
    for conn in held {
        conn.close().await.unwrap();
    }
}
