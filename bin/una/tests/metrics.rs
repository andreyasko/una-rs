//! What `/metrics` exports is what `una_kernel::telemetry::METRICS` lists
//! and `docs/operations.md` documents: operators build dashboards and
//! alerts on those names and labels.
//!
//! One test, alone in its binary: the recorder is the process's, and a
//! second app would set the same gauges from another database.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderValue, Request, StatusCode};
use futures::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::json;
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;
use una_kernel::telemetry::{METRICS, MetricKind};
use una_testkit::{Auth, TestApp};

/// One sample of the text format: its name, labels and value.
#[derive(Debug)]
struct Sample {
    name: String,
    labels: BTreeMap<String, String>,
    value: f64,
}

/// What a scrape of the admin listener answers.
struct Scrape {
    text: String,
    samples: Vec<Sample>,
}

impl Scrape {
    async fn of(app: &TestApp) -> Self {
        let response = una_api::admin_app(app.state().clone())
            .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        let samples = text
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .map(sample)
            .collect();
        Self { text, samples }
    }

    /// The one sample of `name` with exactly these labels.
    fn value(&self, name: &str, labels: &[(&str, &str)]) -> f64 {
        let wanted: BTreeMap<String, String> = labels
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let found: Vec<&Sample> = self
            .samples
            .iter()
            .filter(|s| s.name == name && s.labels == wanted)
            .collect();
        assert_eq!(found.len(), 1, "{name}{labels:?} in:\n{}", self.text);
        found[0].value
    }

    fn named(&self, name: &str) -> Vec<&Sample> {
        self.samples.iter().filter(|s| s.name == name).collect()
    }
}

/// Parses `name{a="b",c="d"} 1.5`; a label's value may hold braces and
/// commas, as a route template does.
fn sample(line: &str) -> Sample {
    let (head, value) = line.rsplit_once(' ').expect(line);
    let (name, mut rest) = match head.split_once('{') {
        Some((name, rest)) => (name, rest),
        None => (head, ""),
    };
    let mut labels = BTreeMap::new();
    while let Some((key, after)) = rest.split_once("=\"") {
        let mut end = 0;
        let bytes = after.as_bytes();
        while bytes[end] != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        labels.insert(key.to_owned(), after[..end].to_owned());
        rest = after[end + 1..].trim_start_matches([',', '}']);
    }
    Sample {
        name: name.to_owned(),
        labels,
        value: value.parse().expect(line),
    }
}

/// The caches `docs/operations.md` names, from its table of them.
fn documented_caches() -> BTreeSet<String> {
    let doc = include_str!("../../../docs/operations.md");
    let (_, caches) = doc.split_once("### Caches").unwrap();
    caches
        .lines()
        .take_while(|line| !line.starts_with("## "))
        .filter_map(|line| line.strip_prefix("| `"))
        .filter_map(|line| line.split_once('`'))
        .map(|(name, _)| name.to_owned())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn metrics_are_the_listed_ones_and_the_gauges_say_what_is_waiting(pool: PgPool) {
    let handle = una_kernel::telemetry::install_metrics().unwrap();
    // The web app from the small build its own tests serve.
    let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/una-web/tests/fixture/dist");
    let app = TestApp::with_metrics(&pool, modules::all(), handle, |config| {
        config.sections.insert("web".into(), json!({ "dir": web }));
        config.sections.insert(
            "sign_in".into(),
            json!({ "allow_private_networks": true, "providers": { "down": {
                "kind": "oidc", "issuer": "http://127.0.0.1:1", "client_id": "c", "client_secret": "s",
            } } }),
        );
    })
    .await;

    // A request, a second one that finds its session in memory, and the
    // jobs they caused.
    let ana = app.member("ana").await;
    for _ in 0..2 {
        let me = app.get("/api/v1/me/dashboard", &ana.auth).await;
        assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    }
    // A feed post, for what fan-out records.
    let posted = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Hello</p>" }),
        )
        .await;
    assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.body);
    assert!(app.kernel.run_pending().await.unwrap() > 0);
    // An export of ana's data, built (and mailed about).
    app.confirm(&ana).await;
    let asked = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
    app.kernel.run_pending().await.unwrap();
    // A follow, whose notification email waits out its hold, and which is
    // pushed at once to the phone ana registered.
    let device = app
        .post(
            "/api/v1/me/push-devices",
            &ana.auth,
            json!({ "provider": "apns", "token": "00112233445566778899aabbccddeeff" }),
        )
        .await;
    assert_eq!(device.status, StatusCode::OK, "{}", device.body);
    let bob = app.member("bob").await;
    let followed = app
        .post(
            &format!("/api/v1/profiles/{}/follow", ana.profile_id),
            &bob.auth,
            json!({}),
        )
        .await;
    assert!(followed.status.is_success(), "{}", followed.body);
    app.kernel.run_pending().await.unwrap();
    // A second job for ana, as one queued to run after a running one is:
    // her notification still counts once.
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload, run_at, unique_key)
         SELECT id + 1, kind, payload, run_at, unique_key || ':after:1' FROM jobs
         WHERE kind = 'notify.email'",
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();

    // Each answer of the web app's: the shell, the same shell for another
    // page from the tag the client holds, a hashed file, a file at the top
    // and an asset the build doesn't have.
    let page = |uri: &str, tag: Option<&str>| {
        let mut request = Request::get(uri);
        if let Some(tag) = tag {
            request = request.header("if-none-match", tag);
        }
        app.router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
    };
    let shell = page("/notifications", None).await.unwrap();
    assert_eq!(shell.status(), StatusCode::OK);
    let tag = shell.headers()["etag"].to_str().unwrap().to_owned();
    for (uri, tag, status) in [
        ("/sign-in", Some(tag.as_str()), StatusCode::NOT_MODIFIED),
        ("/assets/index-Ab12Cd34.js", None, StatusCode::OK),
        ("/sw.js", None, StatusCode::OK),
        ("/assets/gone-00000000.js", None, StatusCode::NOT_FOUND),
        // The guests' home, rendered (its splash); an old UNA address; robots.txt.
        ("/", None, StatusCode::OK),
        ("/index.php", None, StatusCode::MOVED_PERMANENTLY),
        ("/robots.txt", None, StatusCode::OK),
    ] {
        assert_eq!(page(uri, tag).await.unwrap().status(), status, "{uri}");
    }

    // The provider's discovery document is asked for, and can't be had.
    app.state()
        .ext::<una_identity::ExternalProviders>()
        .metadata("down")
        .await
        .unwrap_err();

    app.kernel.sample_metrics().await.unwrap();
    let before = Scrape::of(&app).await;
    for answer in [
        "shell",
        "not_modified",
        "asset",
        "file",
        "not_found",
        "page",
        "redirect",
        "seo",
    ] {
        assert_eq!(
            before.value("una_web_answers_total", &[("answer", answer)]),
            1.0,
            "{answer}"
        );
    }
    let unreachable = [
        ("kind", "oidc"),
        ("step", "metadata"),
        ("outcome", "network"),
    ];
    assert_eq!(
        before.value("una_identity_external_requests_total", &unreachable),
        1.0
    );
    // The two members' confirmation emails and ana's export's went out;
    // ana's notification waits.
    let system = [("class", "system"), ("outcome", "sent")];
    assert_eq!(before.value("una_mail_sent_total", &system), 3.0);
    assert_eq!(
        before.value("una_export_builds_total", &[("outcome", "ready")]),
        1.0
    );
    assert_eq!(before.value("una_notify_email_waiting", &[]), 1.0);
    let pushed = [("provider", "apns"), ("outcome", "delivered")];
    assert_eq!(before.value("una_push_sent_total", &pushed), 1.0);
    assert_eq!(before.value("una_realtime_connections", &[]), 0.0);
    assert_eq!(before.value("una_realtime_outbox_rows", &[]), 0.0);
    assert_eq!(before.value("una_outbox_pending", &[]), 0.0);
    assert_eq!(before.value("una_outbox_oldest_pending_seconds", &[]), 0.0);
    assert_eq!(before.value("una_jobs_oldest_due_seconds", &[]), 0.0);

    // An open socket.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let Auth::Bearer(token) = &ana.auth else {
        unreachable!()
    };
    let mut request = format!("ws://{address}/api/v1/realtime")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket
        .send(Message::text(json!({ "type": "hello" }).to_string()))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), socket.next())
        .await
        .expect("the socket answers hello")
        .unwrap()
        .unwrap();

    // Work nobody is doing: an event no dispatcher took, a job due two
    // minutes ago, one due tomorrow, a dead one and a realtime message no
    // server relays.
    let db = app.state().db().rw();
    sqlx::query(
        "INSERT INTO outbox (id, event_type, payload, created_at)
         VALUES ($1, 'metrics.waiting', '{}', now() - interval '90 seconds')",
    )
    .bind(app.state().new_id().unwrap().get())
    .execute(db)
    .await
    .unwrap();
    for (status, due_in_seconds) in [("queued", -120.0), ("queued", 86_400.0), ("dead", -3_600.0)] {
        sqlx::query(
            "INSERT INTO jobs (id, kind, status, run_at)
             VALUES ($1, 'metrics.nobody', $2::job_status, now() + make_interval(secs => $3))",
        )
        .bind(app.state().new_id().unwrap().get())
        .bind(status)
        .bind(due_in_seconds)
        .execute(db)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO realtime_outbox (channel, payload) VALUES ('una_realtime', '{}')")
        .execute(db)
        .await
        .unwrap();

    app.kernel.sample_metrics().await.unwrap();
    let scrape = Scrape::of(&app).await;

    // Every listed metric is exported under its name, type and labels,
    // with its description.
    for spec in METRICS {
        assert!(
            scrape
                .text
                .contains(&format!("# TYPE {} {}\n", spec.name, spec.kind.as_str())),
            "{} isn't exported as a {}:\n{}",
            spec.name,
            spec.kind.as_str(),
            scrape.text
        );
        assert!(
            scrape.text.contains(&format!("# HELP {} ", spec.name)),
            "{} has no description",
            spec.name
        );
        let series = match spec.kind {
            MetricKind::Histogram => scrape.named(&format!("{}_count", spec.name)),
            _ => scrape.named(spec.name),
        };
        assert!(!series.is_empty(), "{} has no samples", spec.name);
        let listed: BTreeSet<&str> = spec.labels.iter().copied().collect();
        for sample in series {
            let exported: BTreeSet<&str> = sample.labels.keys().map(String::as_str).collect();
            assert_eq!(exported, listed, "labels of {}", spec.name);
        }
    }
    // And nothing is exported that isn't listed.
    let listed: BTreeSet<&str> = METRICS.iter().map(|m| m.name).collect();
    let exported: BTreeSet<&str> = scrape
        .text
        .lines()
        .filter_map(|line| line.strip_prefix("# TYPE "))
        .filter_map(|line| line.split(' ').next())
        .collect();
    assert_eq!(
        exported, listed,
        "add new metrics to telemetry::METRICS and docs/operations.md"
    );

    // The caches are the documented ones.
    let caches: BTreeSet<String> = scrape
        .named("una_cache_entries")
        .iter()
        .map(|s| s.labels["cache"].clone())
        .collect();
    assert_eq!(caches, documented_caches());
    let sessions = [("cache", "identity.sessions")];
    let hit = [("cache", "identity.sessions"), ("outcome", "hit")];
    let miss = [("cache", "identity.sessions"), ("outcome", "miss")];
    assert!(scrape.value("una_cache_lookups_total", &hit) >= 1.0);
    assert!(scrape.value("una_cache_lookups_total", &miss) >= 1.0);
    assert!(scrape.value("una_cache_entries", &sessions) >= 1.0);
    assert_eq!(scrape.value("una_cache_evictions_total", &sessions), 0.0);

    // What waits is counted, and how long it has waited.
    let grew = |name: &str, labels: &[(&str, &str)]| {
        scrape.value(name, labels) - before.value(name, labels)
    };
    assert_eq!(grew("una_jobs", &[("status", "queued")]), 1.0);
    assert_eq!(grew("una_jobs", &[("status", "scheduled")]), 1.0);
    assert_eq!(grew("una_jobs", &[("status", "dead")]), 1.0);
    assert_eq!(grew("una_jobs", &[("status", "running")]), 0.0);
    let due = scrape.value("una_jobs_oldest_due_seconds", &[]);
    assert!((120.0..180.0).contains(&due), "{due}");
    assert_eq!(scrape.value("una_outbox_pending", &[]), 1.0);
    let pending = scrape.value("una_outbox_oldest_pending_seconds", &[]);
    assert!((90.0..150.0).contains(&pending), "{pending}");
    assert_eq!(scrape.value("una_realtime_connections", &[]), 1.0);
    assert_eq!(scrape.value("una_realtime_outbox_rows", &[]), 1.0);
    // The socket was taken: nothing was turned away.
    for reason in ["node", "profile"] {
        assert_eq!(
            scrape.value("una_realtime_refused_total", &[("reason", reason)]),
            0.0
        );
    }
    // The open socket holds no place among the requests in flight: its
    // handshake was one, and is over.
    assert_eq!(scrape.value("una_http_in_flight", &[]), 0.0);
    for reason in ["process", "client", "connection"] {
        assert_eq!(
            scrape.value("una_http_shed_total", &[("reason", reason)]),
            0.0
        );
    }

    // The pool is reported once, under the name of the primary's.
    let pools: BTreeSet<&str> = scrape
        .named("una_db_pool_max_connections")
        .iter()
        .map(|s| s.labels["pool"].as_str())
        .collect();
    assert_eq!(pools, BTreeSet::from(["rw"]));
    let max = scrape.value("una_db_pool_max_connections", &[("pool", "rw")]);
    let pool = app.state().db().rw();
    assert_eq!(max, f64::from(pool.options().get_max_connections()));
    let open = scrape.value(
        "una_db_pool_connections",
        &[("pool", "rw"), ("state", "idle")],
    ) + scrape.value(
        "una_db_pool_connections",
        &[("pool", "rw"), ("state", "in_use")],
    );
    assert!((1.0..=max).contains(&open), "{open}");

    // Requests and jobs were counted where they ran.
    let dashboard = [
        ("method", "GET"),
        ("route", "/api/v1/me/dashboard"),
        ("status", "200"),
    ];
    assert_eq!(scrape.value("una_http_requests_total", &dashboard), 2.0);
    // Each job that ran had its wait recorded, and the post reached its
    // author's inbox.
    let waits: f64 = scrape
        .named("una_job_wait_seconds_count")
        .iter()
        .map(|s| s.value)
        .sum();
    let runs: f64 = scrape.named("una_jobs_total").iter().map(|s| s.value).sum();
    assert_eq!(waits, runs);
    let own = [("reason", "self")];
    assert_eq!(scrape.value("una_timeline_inbox_rows_total", &own), 1.0);
    assert!(scrape.value("una_timeline_fan_out_lag_seconds_count", &[]) >= 1.0);
    assert!(
        scrape
            .named("una_jobs_total")
            .iter()
            .any(|s| s.labels["outcome"] == "ok" && s.value >= 1.0)
    );
}
