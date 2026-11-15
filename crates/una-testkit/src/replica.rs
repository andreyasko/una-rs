//! A read replica a test holds behind the primary, for what readers see
//! before a write has reached the standby they read from.
//!
//! It stands in for a streaming standby whose replay is paused: it shows
//! everything committed before [`Replica::hold`] and nothing after, until
//! [`Replica::catch_up`]. That is a snapshot of the test's own database,
//! exported by a transaction the replica keeps open and imported by every
//! read on its pool. A delayed standby would make the same test a race
//! against a clock; this one involves no clock, so a test of it can't pass
//! or fail by timing. Every read runs in a read-only transaction, so a
//! write sent to `Db::ro` fails here as it fails on a standby.

use std::sync::{Arc, Mutex};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgConnection, PgPool};

/// See the module documentation. Clones share the replica.
#[derive(Clone)]
pub struct Replica {
    inner: Arc<Inner>,
}

struct Inner {
    options: PgConnectOptions,
    /// The snapshot reads import while the replica is held.
    snapshot: Mutex<Option<String>>,
    /// The transaction that exported it; a snapshot can be imported only
    /// while that transaction is open.
    holder: tokio::sync::Mutex<Option<PgConnection>>,
}

impl Inner {
    /// How a read on the replica starts: at the held snapshot, when there
    /// is one.
    fn begin(&self) -> String {
        match self.snapshot.lock().unwrap().as_deref() {
            Some(id) => format!(
                "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; SET TRANSACTION SNAPSHOT '{id}'"
            ),
            None => "BEGIN READ ONLY".to_owned(),
        }
    }
}

impl Replica {
    pub(crate) fn new(primary: &PgPool) -> Self {
        Self {
            inner: Arc::new(Inner {
                options: (*primary.connect_options()).clone(),
                snapshot: Mutex::new(None),
                holder: tokio::sync::Mutex::new(None),
            }),
        }
    }

    /// The pool `Db::ro` reads from. Each connection taken from it starts
    /// a read-only transaction (at the held snapshot, when there is one)
    /// and rolls it back when it's returned, so no connection keeps an
    /// old view after the replica catches up.
    pub(crate) fn pool(&self) -> PgPool {
        let (idle, opened) = (self.inner.clone(), self.inner.clone());
        PgPoolOptions::new()
            .max_connections(10)
            .min_connections(0)
            // sqlx calls one hook for an idle connection and the other for
            // one it has just opened; each is handed out in a transaction.
            .before_acquire(move |conn, _| {
                let begin = idle.begin();
                Box::pin(async move {
                    sqlx::raw_sql(AssertSqlSafe(begin)).execute(conn).await?;
                    Ok(true)
                })
            })
            .after_connect(move |conn, _| {
                let begin = opened.begin();
                Box::pin(async move {
                    sqlx::raw_sql(AssertSqlSafe(begin)).execute(conn).await?;
                    Ok(())
                })
            })
            .after_release(|conn, _| {
                Box::pin(async move {
                    // A connection that can't end its transaction is closed
                    // rather than handed out with it.
                    Ok(sqlx::raw_sql("ROLLBACK").execute(conn).await.is_ok())
                })
            })
            .connect_lazy_with(self.inner.options.clone())
    }

    /// Stops the replica where the primary is now: reads see what was
    /// committed before this call, and nothing committed after it, until
    /// [`catch_up`](Self::catch_up).
    pub async fn hold(&self) {
        self.catch_up().await;
        let mut holder = self.inner.options.connect().await.unwrap();
        sqlx::raw_sql("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut holder)
            .await
            .unwrap();
        let id: String = sqlx::query_scalar("SELECT pg_export_snapshot()")
            .fetch_one(&mut holder)
            .await
            .unwrap();
        // It goes into SQL as text (`SET TRANSACTION SNAPSHOT` takes no
        // parameters), so make sure it is what Postgres hands out.
        assert!(
            id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
            "unexpected snapshot id {id:?}"
        );
        *self.inner.holder.lock().await = Some(holder);
        *self.inner.snapshot.lock().unwrap() = Some(id);
    }

    /// Lets the replica replay everything: reads see the primary as it is.
    pub async fn catch_up(&self) {
        *self.inner.snapshot.lock().unwrap() = None;
        if let Some(holder) = self.inner.holder.lock().await.take() {
            holder.close().await.unwrap();
        }
    }
}
