//! An in-process app for module integration tests: the real router and
//! kernel on a per-test database, a manual clock, captured email and
//! helpers to create signed-in members.
//!
//! Tests run the way servers do, so they guard what makes una-rs fast:
//! - The in-memory caches are on, with production lifetimes, and the
//!   change listener runs. Every request first waits until the listener
//!   has applied every change committed before it, so a read after a write
//!   is deterministic, and a write path that leaves a cache stale fails the
//!   module's own read-after-write tests.
//! - `Kernel::run_pending` delivers every job and event twice, so a
//!   handler that isn't idempotent fails its module's tests.
//!
//! What a test starts from is made through the routes by `app.post_by(&ana)`
//! and the like (`builders.rs`).
//!
//! [`guardrails`] holds the checks over a whole list of modules: query
//! budgets, triggers, foreign-key indexes and what the document promises,
//! for this repository and for a site that adds its own modules.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod builders;
mod fakes;
pub mod guardrails;
pub mod isolation;
mod letters;
mod recorded;
mod replica;
mod reply;
mod statements;
mod travel;

pub use builders::{Builder, Made};
pub use fakes::{Answer, Asked, FakeHttp, fake_http};
pub use letters::mailboxes;
pub use recorded::Notified;
pub use replica::Replica;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use chrono::{DateTime, TimeZone, Utc};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use una_core::{Clock, Id, ManualClock};
use una_db::Db;
use una_kernel::{
    AppState, CacheConfig, Config, IdSource, Kernel, KernelOptions, Manifest, Module, Registrar,
    Registry, Roles,
};
use una_mail::{Mailer, SentEmail};

pub use serde_json;

/// Prints what an `internal` problem was, which its body doesn't say: a test
/// that fails on one then shows why.
fn print_fault(uri: &str, response: &axum::response::Response) {
    if let Some(una_kernel::http::Fault(fault)) = response.extensions().get() {
        eprintln!("{uri} answered an internal error: {fault}");
    }
}

/// Waits until `n` statements in this test's database wait for a row or an
/// advisory lock another transaction holds. `conn` is the one holding it, so the wait takes no
/// connection from the requests. For a test of what two changes at once do:
/// each is known to have come as far as the row before it is let go.
///
/// # Panics
/// When they aren't waiting after half a minute.
pub async fn blocked(conn: &mut sqlx::PgConnection, n: i64) {
    for _ in 0..3_000 {
        // A transaction otherwise keeps seeing the activity it saw first.
        sqlx::query("SELECT pg_stat_clear_snapshot()")
            .execute(&mut *conn)
            .await
            .expect("forgetting the activity seen before");
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock'
               AND wait_event IN ('transactionid', 'tuple', 'advisory')",
        )
        .fetch_one(&mut *conn)
        .await
        .expect("reading what waits for a lock");
        if waiting >= n {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{n} statements should be waiting for a lock by now");
}

/// Answers `request` when `change`, a statement on the row `$1`, is
/// committed after the request has read the row and before it writes: the
/// change is made in a transaction of its own, let go of once the request
/// waits for it. For a test of what a write does with a row that is no
/// longer what it read:
///
/// ```ignore
/// let hidden = "UPDATE content SET state = 'hidden' WHERE id = $1";
/// let edited = meanwhile(&pool, hidden, id, app.patch(&path, &ana.auth, edit)).await;
/// ```
///
/// # Panics
/// When the request hasn't waited for the row after half a minute.
pub async fn meanwhile<R: Future>(
    pool: &PgPool,
    change: &'static str,
    id: &str,
    request: R,
) -> R::Output {
    let id: Id = id.parse().expect("an id");
    let mut other = pool.begin().await.expect("a connection of its own");
    let changed = sqlx::query(change)
        .bind(id.get())
        .execute(&mut *other)
        .await
        .expect("the change made meanwhile");
    assert_ne!(changed.rows_affected(), 0, "nothing to change at {id}");
    let release = async {
        blocked(&mut other, 1).await;
        other.commit().await.expect("committing the change");
    };
    let (answer, ()) = tokio::join!(request, release);
    answer
}

/// What a module outside the tree tests on: the platform's migrations and
/// those `modules` bring, as a server composes them. `#[sqlx::test]` wants
/// a static, so keep it in one:
///
/// ```ignore
/// static MIGRATOR: LazyLock<Migrator> =
///     LazyLock::new(|| una_testkit::migrator(&[Arc::new(NotesModule)]));
///
/// #[sqlx::test(migrator = "MIGRATOR")]
/// async fn notes_are_kept(pool: PgPool) { /* ... */ }
/// ```
///
/// Panics when two of them share a version, naming both.
pub fn migrator(modules: &[Arc<dyn Module>]) -> Migrator {
    una_kernel::migrator(modules).unwrap_or_else(|e| panic!("{e:#}"))
}

/// The core modules every test app starts with.
pub fn core_modules() -> Vec<Arc<dyn Module>> {
    vec![
        Arc::new(una_api::SystemModule),
        Arc::new(una_acl::AclModule),
        Arc::new(una_mail::MailModule),
        Arc::new(una_identity::IdentityModule),
    ]
}

pub struct TestApp {
    pub router: Router,
    pub kernel: Kernel,
    pub clock: Arc<ManualClock>,
    next_sync: AtomicU64,
    /// Up to when time has passed for this app: `None` before it travels.
    travelled: Mutex<Option<DateTime<Utc>>>,
    shutdown: tokio_util::sync::CancellationToken,
    _tasks: tokio::task::JoinSet<()>,
}

/// Notices the listener has applied, so a test knows it caught up. Each
/// app's markers carry its own `app`: two apps on one database (two
/// servers, for a test of what reaches the other) hear each other's.
struct Synced {
    app: String,
    seen: AtomicU64,
}

const SYNC_TOPIC: &str = "testkit.sync";

/// Whether the test kit sent `query`, and not what the test counts.
fn is_testkits(query: &str) -> bool {
    query.contains("/* testkit */")
}

/// Registers the listener's catch-up marker.
struct TestkitModule;

impl Module for TestkitModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "testkit",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.extension(|_state: AppState| async {
            Ok(Synced {
                app: rand_suffix(),
                seen: AtomicU64::new(0),
            })
        });
        r.on_change_detail(
            SYNC_TOPIC,
            |state: AppState, detail: Option<String>| async move {
                let synced = state.ext::<Synced>();
                let n = detail
                    .as_deref()
                    .and_then(|d| d.split_once(':'))
                    .filter(|(app, _)| *app == synced.app)
                    .and_then(|(_, n)| n.parse::<u64>().ok());
                if let Some(n) = n {
                    synced.seen.fetch_max(n, Ordering::AcqRel);
                }
                Ok(())
            },
        );
    }
}

/// The app's database, with one connection for its requests and jobs.
///
/// A request that holds a connection (an open transaction) while it takes
/// another is answered as long as there is one to take. A server whose
/// requests each hold one and wait for a second answers nobody until they
/// time out. Here there is no second, so the first such request fails its
/// test, as `503 overloaded`. Take what the open transaction needs before
/// it begins, or read it on the transaction. Only a test of several requests
/// at once needs more than one: see [`racing`].
fn one_connection(pool: &PgPool) -> Db {
    if pool.connect_options().get_application_name() == Some(RACING) {
        return Db::from_pool(pool.clone());
    }
    let one = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect_lazy_with((*pool.connect_options()).clone());
    Db::from_pools(one, pool.clone())
}

const RACING: &str = "una-racing";

/// `pool` for the app of a test whose requests run at once and wait for each
/// other in the database, each holding a connection meanwhile. Any other
/// test's app has one connection, so that a request needing two fails:
///
/// ```ignore
/// let app = app(&racing(&pool)).await;
/// ```
pub fn racing(pool: &PgPool) -> PgPool {
    let options = pool.connect_options().as_ref().clone();
    PgPoolOptions::new()
        .max_connections(10)
        .connect_lazy_with(options.application_name(RACING))
}

/// How a request authenticates.
#[derive(Debug, Clone)]
pub enum Auth {
    None,
    Bearer(String),
}

/// A signed-in native client and its active profile.
#[derive(Debug, Clone)]
pub struct Member {
    pub auth: Auth,
    pub account_id: Id,
    pub profile_id: Id,
}

/// An answer: its status and JSON body. Its assertions are in `reply.rs`.
#[derive(Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub body: Value,
}

impl TestApp {
    /// `modules` come after the core modules, in dependency order.
    pub async fn new(pool: &PgPool, modules: Vec<Arc<dyn Module>>) -> Self {
        Self::with_config(pool, modules, |_| {}).await
    }

    /// Like [`TestApp::new`], with the configuration changed by `configure`.
    pub async fn with_config(
        pool: &PgPool,
        modules: Vec<Arc<dyn Module>>,
        configure: impl FnOnce(&mut Config),
    ) -> Self {
        let mut all = core_modules();
        all.extend(modules);
        Self::with_modules(pool, all, configure).await
    }

    /// An app of exactly `modules`, core ones included, as the server
    /// binary lists them.
    pub async fn with_modules(
        pool: &PgPool,
        modules: Vec<Arc<dyn Module>>,
        configure: impl FnOnce(&mut Config),
    ) -> Self {
        Self::build(pool, modules, configure, None, one_connection(pool)).await
    }

    /// Like [`TestApp::with_config`], with reads through `Db::ro` going to
    /// a [`Replica`] the test can hold behind the primary, as a server
    /// with `database.read_url` reads from a standby.
    pub async fn with_replica(
        pool: &PgPool,
        modules: Vec<Arc<dyn Module>>,
        configure: impl FnOnce(&mut Config),
    ) -> (Self, Replica) {
        let mut all = core_modules();
        all.extend(modules);
        let replica = Replica::new(pool);
        let db = one_connection(pool).with_read_pool(replica.pool());
        (Self::build(pool, all, configure, None, db).await, replica)
    }

    /// Like [`TestApp::with_modules`], exporting metrics through `metrics`
    /// as a server does, so its gauges are read in the background too.
    /// The recorder is the process's: a test binary that uses this keeps
    /// its counts apart by having nothing else in it.
    pub async fn with_metrics(
        pool: &PgPool,
        modules: Vec<Arc<dyn Module>>,
        metrics: una_kernel::telemetry::PrometheusHandle,
        configure: impl FnOnce(&mut Config),
    ) -> Self {
        Self::build(
            pool,
            modules,
            configure,
            Some(metrics),
            one_connection(pool),
        )
        .await
    }

    async fn build(
        pool: &PgPool,
        modules: Vec<Arc<dyn Module>>,
        configure: impl FnOnce(&mut Config),
        metrics: Option<una_kernel::telemetry::PrometheusHandle>,
        db: Db,
    ) -> Self {
        let mut config = Config::for_tests();
        // The caches as servers run them; the listener keeps them current.
        config.cache = CacheConfig::default();
        // Tests don't reach the internet; those that serve pages turn it on.
        config
            .sections
            .insert("link_previews".into(), json!({ "fetch": false }));
        config
            .sections
            .insert("spam".into(), json!({ "network_checks": false }));
        config
            .sections
            .insert("mail".into(), json!({ "transport": "capture" }));
        // Pushes are kept too, through every service a device may register with.
        config.sections.insert(
            "push".into(),
            json!({ "transport": "capture", "providers": ["apns", "fcm"] }),
        );
        // Tests that run agents serve their model provider on this machine.
        config
            .sections
            .insert("agents".into(), json!({ "allow_private_networks": true }));
        config.http.app_url = Some("https://app.example".into());
        let media_dir = std::env::temp_dir().join(format!("una-test-media-{}", rand_suffix()));
        config.sections.insert(
            "media".into(),
            json!({ "local_path": media_dir.to_string_lossy() }),
        );
        configure(&mut config);
        let mut all = modules;
        all.insert(0, Arc::new(TestkitModule));
        let clock = Arc::new(ManualClock::new(
            Utc.with_ymd_and_hms(2026, 11, 3, 12, 0, 0).unwrap(),
        ));
        let options = KernelOptions {
            clock: Some(clock.clone() as Arc<dyn Clock>),
            metrics,
            redeliver: true,
            // The clock above stands still and jumps by days, and a keeper
            // would write to the database while a test counts statements.
            ids: IdSource::Fixed(0),
        };
        // Guests see each page as it is now, not as it was a moment ago.
        sqlx::query("INSERT INTO settings (key, value) VALUES ('layout', '{\"guest_cache_seconds\": 0}') ON CONFLICT DO NOTHING")
            .execute(pool)
            .await
            .unwrap();
        let mut kernel = Kernel::new(config, Registry::build(&all).unwrap(), db, options)
            .await
            .unwrap();
        // A test app answers pages as `una serve` does.
        una_web::serve(kernel.state()).unwrap();
        let router = una_api::app(&mut kernel);
        let shutdown = tokio_util::sync::CancellationToken::new();
        let tasks = kernel.spawn(Roles { worker: false }, shutdown.clone());
        let app = Self {
            router,
            kernel,
            clock,
            next_sync: AtomicU64::new(0),
            travelled: Mutex::new(None),
            shutdown,
            _tasks: tasks,
        };
        app.sync().await;
        app
    }

    /// `f`'s result and how many statements it sent to the database,
    /// counted as sqlx logs them on this test's thread. Changes committed
    /// before are applied first, so the listener's work isn't counted, and
    /// neither are sqlx's type lookups, which a new connection makes once.
    /// A transaction counts what starts and ends it too, unless it is
    /// dropped without a commit or a rollback: sqlx logs neither then.
    pub async fn count_queries<F, Fut, T>(&self, f: F) -> (T, i64)
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = T>,
    {
        let (out, statements) = self.statements(f).await;
        (out, statements.iter().map(|(_, calls)| calls).sum())
    }

    /// Like [`TestApp::count_queries`], with each statement's text and how
    /// many times it ran.
    pub async fn statements<F, Fut, T>(&self, f: F) -> (T, Vec<(String, i64)>)
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = T>,
    {
        let (recorder, _guard) = statements::Recorder::start();
        self.sync().await;
        assert!(
            recorder.take().keys().any(|query| is_testkits(query)),
            "sqlx logs no statements here, so none can be counted"
        );
        let out = f().await;
        let mut statements: Vec<(String, i64)> = recorder
            .take()
            .into_iter()
            .filter(|(query, _)| {
                // sqlx looks up custom types once per new connection.
                !is_testkits(query)
                    && !query.contains("FROM pg_catalog.pg_type")
                    && !query.contains("INNER JOIN pg_catalog.pg_type")
            })
            .collect();
        statements.sort_by_key(|(_, calls)| std::cmp::Reverse(*calls));
        (out, statements)
    }

    /// Waits until the change listener has applied every change committed
    /// so far: notifications arrive in commit order, so once a marker sent
    /// now has arrived, everything before it has too. Requests call it
    /// first; call it after writing to the database directly.
    pub async fn sync(&self) {
        let n = self.next_sync.fetch_add(1, Ordering::AcqRel) + 1;
        let synced = self.state().ext::<Synced>();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            // Sent again until it arrives: the first ones may go out before
            // the listener is listening.
            sqlx::query("SELECT pg_notify('una_changes', $1) /* testkit */")
                .bind(format!("ext:{SYNC_TOPIC}:{}:{n}", synced.app))
                .execute(self.state().db().rw())
                .await
                .unwrap();
            for _ in 0..50 {
                if synced.seen.load(Ordering::Acquire) >= n {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the change listener didn't catch up"
            );
        }
    }

    pub fn state(&self) -> &AppState {
        self.kernel.state()
    }

    /// Tells the background tasks to stop, as a signal tells a server's:
    /// for tests of what stopping does. Nothing runs them again.
    pub fn shut_down(&self) {
        self.shutdown.cancel();
    }

    /// Runs queued jobs, then returns every email sent so far.
    pub async fn emails(&self) -> Vec<SentEmail> {
        self.kernel.run_pending().await.unwrap();
        self.state().ext::<Mailer>().captured()
    }

    pub async fn call(&self, method: Method, uri: &str, auth: &Auth, body: Option<Value>) -> Reply {
        self.call_with(method, uri, auth, body, &[]).await.0
    }

    /// [`call`](Self::call) with extra request headers, also returning the
    /// response's headers.
    pub async fn call_with(
        &self,
        method: Method,
        uri: &str,
        auth: &Auth,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> (Reply, axum::http::HeaderMap) {
        self.sync().await;
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Auth::Bearer(token) = auth {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        print_fault(uri, &response);
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let reply = Reply {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        };
        self.check_problem(uri, &headers, &reply);
        (reply, headers)
    }

    /// Fails the test when a problem's `code` is missing from the
    /// document's `ProblemCode` enum, which clients generated from the
    /// document switch on. The source scan
    /// (`Guardrails::problem_codes_are_listed`) sees only literal codes;
    /// this sees every code a test's request is answered with.
    fn check_problem(&self, uri: &str, headers: &axum::http::HeaderMap, reply: &Reply) {
        let is_problem = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with(una_kernel::http::PROBLEM_JSON));
        let Some(code) = reply.code().filter(|_| is_problem) else {
            return;
        };
        let declared = una_api::PROBLEM_CODES.contains(&code)
            || self.kernel.state().problem_codes().contains(&code);
        assert!(
            declared,
            "{uri} answered problem code `{code}`, which the API document's `ProblemCode` \
             does not list: declare it with `Registrar::problem_code` (or add it to \
             `una_api::PROBLEM_CODES` in this repository)"
        );
    }

    /// A POST whose response is read as text, for streamed responses
    /// (server-sent events), once the stream has ended.
    pub async fn post_text(&self, uri: &str, auth: &Auth, body: Value) -> (StatusCode, String) {
        self.sync().await;
        let mut request = Request::post(uri).header(header::CONTENT_TYPE, "application/json");
        if let Auth::Bearer(token) = auth {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let response = self
            .router
            .clone()
            .oneshot(request.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        print_fault(uri, &response);
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Sends `bytes` as multipart field `file` to `/api/v1/uploads`.
    pub async fn upload(&self, auth: &Auth, filename: &str, bytes: &[u8]) -> Reply {
        self.sync().await;
        let boundary = "una-test-boundary";
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let mut request = Request::post("/api/v1/uploads").header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        );
        if let Auth::Bearer(token) = auth {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let response = self
            .router
            .clone()
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        print_fault("/api/v1/uploads", &response);
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let reply = Reply {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        };
        self.check_problem("/api/v1/uploads", &headers, &reply);
        reply
    }

    /// A GET returning the raw response, for downloads. `url` may be absolute.
    pub async fn raw(&self, url: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        self.raw_as(url, &Auth::None).await
    }

    /// [`raw`](Self::raw) as `auth`, for a download only a session may make.
    pub async fn raw_as(
        &self,
        url: &str,
        auth: &Auth,
    ) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        self.sync().await;
        let path = url.split_once("://").map_or(url, |(_, rest)| {
            &rest[rest.find('/').unwrap_or(rest.len())..]
        });
        let mut request = Request::get(path);
        if let Auth::Bearer(token) = auth {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let response = self
            .router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        print_fault(path, &response);
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        (status, headers, bytes)
    }

    pub async fn get(&self, uri: &str, auth: &Auth) -> Reply {
        self.call(Method::GET, uri, auth, None).await
    }

    pub async fn post(&self, uri: &str, auth: &Auth, body: Value) -> Reply {
        self.call(Method::POST, uri, auth, Some(body)).await
    }

    pub async fn put(&self, uri: &str, auth: &Auth, body: Value) -> Reply {
        self.call(Method::PUT, uri, auth, Some(body)).await
    }

    pub async fn patch(&self, uri: &str, auth: &Auth, body: Value) -> Reply {
        self.call(Method::PATCH, uri, auth, Some(body)).await
    }

    pub async fn delete(&self, uri: &str, auth: &Auth) -> Reply {
        self.call(Method::DELETE, uri, auth, None).await
    }

    /// Registers and verifies a member whose handle is `name`.
    pub async fn member(&self, name: &str) -> Member {
        let reply = self
            .post(
                "/api/v1/auth/register",
                &Auth::None,
                json!({
                    "email": format!("{name}@example.com"),
                    "password": "a long passphrase",
                    "display_name": name,
                    "handle": name,
                    "client": "native",
                }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        let account_id: Id = serde_json::from_value(reply.body["account_id"].clone()).unwrap();
        let profile_id: Id = serde_json::from_value(reply.body["profile"]["id"].clone()).unwrap();
        una_identity::mark_email_verified(self.state().db(), account_id)
            .await
            .unwrap();
        Member {
            auth: Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned()),
            account_id,
            profile_id,
        }
    }

    /// A member of another workspace than everyone else's, the second, whose
    /// handle there is `name`.
    pub async fn member_elsewhere(&self, name: &str) -> Member {
        let mut member = self.member(&format!("{name}_here")).await;
        let here = member.profile_id;
        member.profile_id = self.act_elsewhere(&member, name).await;
        sqlx::query("UPDATE profiles SET status = 'deleted', handle = NULL WHERE id = $1")
            .bind(here.get())
            .execute(self.state().db().rw())
            .await
            .unwrap();
        self.sync().await;
        member
    }

    /// Gives `member` a profile called `name` in the second workspace, which
    /// their sessions act as from now on. No route makes either yet.
    pub async fn act_elsewhere(&self, member: &Member, name: &str) -> Id {
        let db = self.state().db().rw();
        let profile = self.state().new_id().unwrap();
        sqlx::query(
            "INSERT INTO workspaces (id, name) VALUES (2, 'Second') ON CONFLICT DO NOTHING",
        )
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO profiles (id, account_id, kind, handle, display_name, workspace_id)
             VALUES ($1, $2, 'person', $3::text::citext, $3, 2)",
        )
        .bind(profile.get())
        .bind(member.account_id.get())
        .bind(name)
        .execute(db)
        .await
        .unwrap();
        sqlx::query("UPDATE sessions SET active_profile_id = $1 WHERE account_id = $2")
            .bind(profile.get())
            .bind(member.account_id.get())
            .execute(db)
            .await
            .unwrap();
        self.sync().await;
        profile
    }

    /// Confirms it's the member (their test password), so the session may
    /// make admin changes for the next ten minutes.
    pub async fn confirm(&self, member: &Member) {
        let reply = self
            .post(
                "/api/v1/me/confirm",
                &member.auth,
                json!({ "password": "a long passphrase" }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    }

    /// Gives `role` the sensitive `permission` (a site's grant: nobody holds
    /// one by default) and opens it on the member's session with a reason,
    /// after confirming it's them, as a holder does before reading
    /// what it reaches (docs/access-model.md, A5).
    pub async fn elevate(&self, member: &Member, role: &str, permission: &str) {
        self.state()
            .ext::<una_acl::Acl>()
            .set_grant(
                self.state().db(),
                role,
                permission,
                Some(una_acl::Grant {
                    allowed: true,
                    quota: None,
                }),
            )
            .await
            .unwrap();
        self.confirm(member).await;
        let reply = self
            .post(
                "/api/v1/me/elevations",
                &member.auth,
                json!({ "permission": permission, "reason": "A test reads past an audience" }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    }

    /// The change listener every test app runs, for waiting on changes
    /// made outside a request.
    pub async fn listen(&self) -> Listening<'_> {
        self.sync().await;
        Listening { app: self }
    }

    /// Gives a member's account a role, such as `moderator`, which it holds
    /// whichever profile it acts as.
    pub async fn grant(&self, member: &Member, role: &str) {
        una_acl::assign_role(self.state().db(), member.account_id, role, None, None)
            .await
            .unwrap();
    }

    /// Gives a profile a role, which it holds while it acts.
    pub async fn grant_profile(&self, profile: Id, role: &str) {
        una_acl::assign_profile_role(self.state().db(), profile, role, None, None)
            .await
            .unwrap();
    }

    /// Gives a member's account a Studio role, such as `owner` (every part
    /// of Studio) or `operator`.
    pub async fn grant_studio(&self, member: &Member, role: &str) {
        let mut tx = self.state().db().rw().begin().await.unwrap();
        una_acl::grant_studio_role_in(&mut tx, member.account_id, role, None, None)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
}

/// The change listener, as [`TestApp::listen`] returns it.
pub struct Listening<'a> {
    app: &'a TestApp,
}

impl Listening<'_> {
    /// Waits until `check` holds, for at most two seconds, catching up with
    /// the listener before each try.
    pub async fn until<F, Fut>(&self, mut check: F) -> bool
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = bool>,
    {
        for _ in 0..100 {
            self.app.sync().await;
            if check().await {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        false
    }

    /// Lets every change committed so far reach the caches.
    pub async fn settle(&self) {
        self.app.sync().await;
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

fn rand_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}
