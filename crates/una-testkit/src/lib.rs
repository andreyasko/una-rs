//! An in-process app for module integration tests: the real router and
//! kernel on a per-test database, a manual clock, captured email and
//! helpers to create signed-in members.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use chrono::{TimeZone, Utc};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use una_core::{Clock, Id, ManualClock};
use una_db::Db;
use una_kernel::{AppState, Config, Kernel, KernelOptions, Module, Registry};
use una_mail::{Mailer, SentEmail};

pub use serde_json;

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

#[derive(Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub body: Value,
}

impl Reply {
    pub fn code(&self) -> Option<&str> {
        self.body["code"].as_str()
    }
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
        let mut config = Config::for_tests();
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
        config.http.app_url = Some("https://app.example".into());
        let media_dir = std::env::temp_dir().join(format!("una-test-media-{}", rand_suffix()));
        config.sections.insert(
            "media".into(),
            json!({ "local_path": media_dir.to_string_lossy() }),
        );
        configure(&mut config);
        let mut all = core_modules();
        all.extend(modules);
        let clock = Arc::new(ManualClock::new(
            Utc.with_ymd_and_hms(2026, 11, 3, 12, 0, 0).unwrap(),
        ));
        let options = KernelOptions {
            clock: Some(clock.clone() as Arc<dyn Clock>),
            metrics: None,
        };
        // Guests see each page as it is now, not as it was a moment ago.
        sqlx::query("INSERT INTO settings (key, value) VALUES ('layout', '{\"guest_cache_seconds\": 0}') ON CONFLICT DO NOTHING")
            .execute(pool)
            .await
            .unwrap();
        let mut kernel = Kernel::new(
            config,
            Registry::build(&all).unwrap(),
            Db::from_pool(pool.clone()),
            options,
        )
        .await
        .unwrap();
        let router = una_api::app(&mut kernel);
        Self {
            router,
            kernel,
            clock,
        }
    }

    pub fn state(&self) -> &AppState {
        self.kernel.state()
    }

    /// Runs queued jobs, then returns every email sent so far.
    pub async fn emails(&self) -> Vec<SentEmail> {
        self.kernel.run_pending().await.unwrap();
        self.state().ext::<Mailer>().captured()
    }

    pub async fn call(&self, method: Method, uri: &str, auth: &Auth, body: Option<Value>) -> Reply {
        let mut request = Request::builder().method(method).uri(uri);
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
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    /// A POST whose response is read as text, for streamed responses
    /// (server-sent events), once the stream has ended.
    pub async fn post_text(&self, uri: &str, auth: &Auth, body: Value) -> (StatusCode, String) {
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
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Sends `bytes` as multipart field `file` to `/api/v1/uploads`.
    pub async fn upload(&self, auth: &Auth, filename: &str, bytes: &[u8]) -> Reply {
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
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Reply {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    /// A GET returning the raw response, for downloads. `url` may be absolute.
    pub async fn raw(&self, url: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let path = url.split_once("://").map_or(url, |(_, rest)| {
            &rest[rest.find('/').unwrap_or(rest.len())..]
        });
        let response = self
            .router
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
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

    /// Runs the change listener, as servers do, so in-memory caches hear of
    /// changes; returns once it listens and has caught up. Pair it with a
    /// configuration that turns the caches on (`config.cache`). The
    /// listener stops when the returned value is dropped.
    pub async fn listen(&self) -> Listening {
        let shutdown = tokio_util::sync::CancellationToken::new();
        let tasks = self
            .kernel
            .spawn(una_kernel::Roles { worker: false }, shutdown.clone());
        let pool = self.state().db().rw();
        for _ in 0..250 {
            let listening: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                                WHERE datname = current_database() AND query ILIKE 'LISTEN%' AND state = 'idle')",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if listening {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        // Connecting makes the listener forget everything once; let it.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        Listening {
            _tasks: tasks,
            shutdown,
        }
    }

    /// Gives a member's account a role, such as `moderator`.
    pub async fn grant(&self, member: &Member, role: &str) {
        una_acl::assign_role(self.state().db(), member.account_id, role, None, None)
            .await
            .unwrap();
    }
}

/// The change listener [`TestApp::listen`] started.
pub struct Listening {
    _tasks: tokio::task::JoinSet<()>,
    shutdown: tokio_util::sync::CancellationToken,
}

impl Listening {
    /// Waits until `check` holds, for at most two seconds: notifications
    /// arrive a moment after the commit that sent them.
    pub async fn until<F, Fut>(&self, mut check: F) -> bool
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = bool>,
    {
        for _ in 0..100 {
            if check().await {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        false
    }

    /// Lets notifications already sent arrive before going on.
    pub async fn settle(&self) {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
}

impl Drop for Listening {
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
