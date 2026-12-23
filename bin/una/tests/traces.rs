//! What a server exports as OpenTelemetry traces (`una_kernel::trace`,
//! `docs/operations.md`, "Traces"): a span for each request, job, workflow
//! step, call out and statement, in one trace across the outbox, and
//! nothing in any of them that a member wrote or that names a row.
//!
//! One test, alone in its binary: the exporter is the process's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::sync::{Arc, Mutex};

use anyhow::Context as _;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use opentelemetry_sdk::trace::{InMemorySpanExporter, Sampler, SdkTracerProvider, SpanData};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, fmt};
use una_kernel::outbound::{self, Url};
use una_kernel::{Manifest, Module, Registrar, Workflow, WorkflowContext, WorkflowResult};
use una_testkit::{Auth, TestApp};

/// In what the test writes, asks for and answers with; never in a span.
const SECRET: &str = "xylophone";
const NUMBER: &str = "424242424242";

/// Each type of span there is, and everything one may say. A new type needs
/// a row and a case below that puts [`SECRET`] wherever its value could come
/// from. A key added here is a promise that its value is never something a
/// member wrote, or an id.
const SPANS: &[(&str, &[&str])] = &[
    (
        "request",
        &[
            "error.type",
            "http.request.method",
            "http.response.status_code",
            "http.route",
        ],
    ),
    (
        "job",
        &[
            "error.type",
            "una.job.attempt",
            "una.job.kind",
            "una.job.outcome",
        ],
    ),
    (
        "step",
        &["error.type", "una.workflow.kind", "una.workflow.step"],
    ),
    (
        "outbound",
        &[
            "error.type",
            "http.request.method",
            "http.response.status_code",
        ],
    ),
    (
        "statement",
        &[
            "db.collection.name",
            "db.operation.name",
            "db.response.returned_rows",
            "db.system.name",
        ],
    ),
];

/// A workflow whose one step writes a value into its SQL and calls another
/// server, with the secret in every part of the call and of its error.
#[derive(Serialize, Deserialize)]
struct Calls {
    url: String,
}

impl Workflow for Calls {
    const KIND: &'static str = "traced.calls";

    async fn run(self, ctx: &mut WorkflowContext) -> WorkflowResult<Value> {
        let url = Url::parse(&self.url).map_err(anyhow::Error::from)?;
        ctx.step(&format!("call:{NUMBER}"), |state| async move {
            sqlx::query("SELECT id FROM posts WHERE title = 'from xylophone'")
                .execute(state.db().rw())
                .await?;
            let headers = HeaderMap::from_iter([(AUTHORIZATION, HeaderValue::from_static(SECRET))]);
            let form = [(SECRET, NUMBER)];
            let answer = outbound::post_form::<Value>(&url, true, &form, headers, 1024)
                .await
                .with_context(|| format!("asking {url}"))?;
            Ok(answer.value)
        })
        .await
    }
}

struct Traced;

impl Module for Traced {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "traced",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.workflow::<Calls>();
    }
}

/// What the log wrote.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Exports to memory, with the log beside it as `init_tracing` sets it up.
fn export() -> (InMemorySpanExporter, Log) {
    let exporter = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_simple_exporter(exporter.clone())
        .with_sampler(Sampler::ParentBased(Box::new(Sampler::AlwaysOn)))
        .build();
    una_kernel::trace::install(provider).unwrap();
    let log = Log::default();
    let writer = log.clone();
    let lines = fmt::layer()
        .with_writer(move || writer.clone())
        .with_filter(EnvFilter::new("info,sqlx=warn"));
    tracing_subscriber::registry()
        .with(lines)
        .with(una_kernel::trace::statements())
        .init();
    (exporter, log)
}

/// The spans exported since the last look.
fn exported(exporter: &InMemorySpanExporter) -> Vec<SpanData> {
    let spans = exporter.get_finished_spans().unwrap();
    exporter.reset();
    spans
}

fn attributes(span: &SpanData) -> BTreeMap<String, String> {
    span.attributes
        .iter()
        .map(|kv| (kv.key.to_string(), kv.value.to_string()))
        .collect()
}

fn named<'a>(spans: &'a [SpanData], name: &str) -> &'a SpanData {
    spans
        .iter()
        .find(|span| span.name == name)
        .unwrap_or_else(|| {
            let names: Vec<_> = spans.iter().map(|span| &span.name).collect();
            panic!("no span `{name}` in {names:?}")
        })
}

fn children<'a>(spans: &'a [SpanData], parent: &SpanData) -> Vec<&'a SpanData> {
    spans
        .iter()
        .filter(|span| {
            span.parent_span_id == parent.span_context.span_id()
                && span.span_context.trace_id() == parent.span_context.trace_id()
        })
        .collect()
}

fn is_root(span: &SpanData) -> bool {
    span.parent_span_id.to_string() == "0000000000000000"
}

/// Which row of [`SPANS`] a span is.
fn type_of(span: &SpanData) -> &'static str {
    // The kind is OpenTelemetry's own enum, which this crate doesn't name.
    match (format!("{:?}", span.span_kind).as_str(), &*span.name) {
        ("Server", _) => "request",
        ("Consumer", name) if name.starts_with("job ") => "job",
        ("Internal", name) if name.starts_with("step ") => "step",
        ("Client", name) if name.starts_with("outbound ") => "outbound",
        ("Client", _) if attributes(span).contains_key("db.system.name") => "statement",
        _ => panic!("a span of no type in SPANS: {span:?}"),
    }
}

/// Nothing exported says what was written, asked for or about whom. Returns
/// the types of span there were.
fn say_nothing(spans: &[SpanData], ids: &[String]) -> BTreeSet<&'static str> {
    let mut types = BTreeSet::new();
    for span in spans {
        assert!(span.events.is_empty(), "{span:?}");
        assert!(span.links.is_empty(), "{span:?}");
        let (name, allowed) = SPANS
            .iter()
            .find(|(name, _)| *name == type_of(span))
            .unwrap();
        types.insert(*name);
        let mut said = format!("{} {:?}", span.name, span.status);
        for (key, value) in attributes(span) {
            assert!(allowed.contains(&key.as_str()), "`{key}` in {span:?}");
            said = format!("{said} {value}");
        }
        for secret in [SECRET, NUMBER, "127.0.0.1", "@"] {
            assert!(!said.contains(secret), "{secret} in {said}");
        }
        for id in ids {
            assert!(!said.contains(id), "{id} in {said}");
        }
    }
    types
}

/// A server that answers with the secret and keeps the headers it was sent.
async fn other_server() -> (String, Arc<Mutex<Vec<HeaderMap>>>) {
    let asked: Arc<Mutex<Vec<HeaderMap>>> = Arc::default();
    let seen = asked.clone();
    let router = axum::Router::new().fallback(move |headers: HeaderMap| async move {
        seen.lock().unwrap().push(headers);
        ([("x-said", SECRET)], axum::Json(json!({ SECRET: NUMBER })))
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/{SECRET}/{NUMBER}?q={SECRET}",
        listener.local_addr().unwrap()
    );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, asked)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_request_and_what_it_causes_are_one_trace_that_says_nothing_private(pool: PgPool) {
    let (exporter, log) = export();
    let mut all = modules::all();
    all.push(Arc::new(Traced));
    let app = TestApp::with_modules(&pool, all, |_| {}).await;
    let ana = app.member("ana").await;
    app.kernel.run_pending().await.unwrap();
    exported(&exporter);

    // A client's own trace is not joined.
    let theirs = "4bf92f3577b34da6a3ce929d0e0e4736";
    let (posted, _) = app
        .call_with(
            Method::POST,
            "/api/v1/posts",
            &ana.auth,
            Some(json!({ "title": SECRET, "body_html": format!("<p>{SECRET} {NUMBER}</p>") })),
            &[
                ("traceparent", &format!("00-{theirs}-00f067aa0ba902b7-01")),
                ("tracestate", &format!("una={SECRET}")),
                ("baggage", &format!("una={SECRET}")),
                ("user-agent", SECRET),
                ("referer", &format!("https://{SECRET}.example/{NUMBER}")),
                ("idempotency-key", SECRET),
            ],
        )
        .await;
    assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.body);
    let post = posted.body["id"].as_str().unwrap().to_owned();
    let ids = [
        post.clone(),
        ana.profile_id.to_string(),
        ana.account_id.to_string(),
    ];

    let mut types = BTreeSet::new();
    let asked = exported(&exporter);
    let request = named(&asked, "POST /api/v1/posts").clone();
    assert!(is_root(&request));
    assert_ne!(request.span_context.trace_id().to_string(), theirs);
    let said = attributes(&request);
    assert_eq!(said["http.route"], "/api/v1/posts");
    assert_eq!(said["http.response.status_code"], "201");
    // Its statements, one of which wrote the event with the trace on it.
    let statements = children(&asked, &request);
    let wrote = statements
        .iter()
        .find(|span| span.name == "INSERT outbox")
        .expect("the event's insert");
    assert_eq!(attributes(wrote)["db.collection.name"], "outbox");
    assert!(wrote.start_time >= request.start_time && wrote.end_time <= request.end_time);
    types.extend(say_nothing(&asked, &ids));

    // Its event's subscribers, and the jobs those queue, are in the trace.
    app.kernel.run_pending().await.unwrap();
    let ran = exported(&exporter);
    let jobs: Vec<_> = children(&ran, &request);
    assert!(!jobs.is_empty(), "no job under the request");
    for job in &jobs {
        let said = attributes(job);
        assert_eq!(job.name, format!("job {}", said["una.job.kind"]));
        assert_eq!(said["una.job.outcome"], "ok");
        assert_eq!(said["una.job.attempt"], "1");
        let own = children(&ran, job);
        assert!(own.iter().any(|span| span.name == "DELETE jobs"), "{own:?}");
    }
    // Asking for jobs and handing out events belong to no trace.
    assert!(ran.iter().all(|span| span.name != "UPDATE outbox"));
    types.extend(say_nothing(&ran, &ids));

    // A row is asked for by a path that names it, and the span by a
    // template that doesn't; a path no route has isn't in one at all.
    let read = app.get(&format!("/api/v1/posts/{post}"), &ana.auth).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    let lost = app
        .get(
            &format!("/api/v1/{SECRET}/{NUMBER}?q={SECRET}"),
            &Auth::None,
        )
        .await;
    assert_eq!(lost.status, StatusCode::NOT_FOUND);
    app.get("/healthz", &Auth::None).await;
    let asked = exported(&exporter);
    let read = named(&asked, "GET /api/v1/posts/{id}");
    assert_eq!(attributes(read)["http.route"], "/api/v1/posts/{id}");
    let lost = named(&asked, "GET");
    assert!(!attributes(lost).contains_key("http.route"));
    let requests = asked.iter().filter(|span| is_root(span)).count();
    assert_eq!(requests, 2, "a probe has no span");
    types.extend(say_nothing(&asked, &ids));

    // A job nothing traced queued starts a trace, down to the call its
    // workflow's step makes; the other server isn't told of it.
    let (url, called) = other_server().await;
    una_kernel::workflow::start(app.state(), &Calls { url })
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let ran = exported(&exporter);
    let run = named(&ran, "job kernel.workflow_run");
    assert!(is_root(run));
    let steps: Vec<_> = children(&ran, run)
        .into_iter()
        .filter(|span| span.name.starts_with("step "))
        .collect();
    assert_eq!(steps.len(), 1, "a step delivered twice runs once");
    assert_eq!(steps[0].name, "step traced.calls call");
    let made = children(&ran, steps[0]);
    let names: BTreeSet<&str> = made.iter().map(|span| &*span.name).collect();
    assert_eq!(names, BTreeSet::from(["SELECT posts", "outbound POST"]));
    let call = named(&ran, "outbound POST");
    assert_eq!(attributes(call)["http.response.status_code"], "200");
    let called = called.lock().unwrap().clone();
    assert_eq!(called.len(), 1);
    assert!(!called[0].contains_key("traceparent"));
    types.extend(say_nothing(&ran, &ids));

    // One that fails says that it did, not the error, which quotes the URL.
    let url = format!("http://127.0.0.1:1/{SECRET}/{NUMBER}?q={SECRET}");
    una_kernel::workflow::start(app.state(), &Calls { url })
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let error: String =
        sqlx::query_scalar("SELECT error FROM workflow_steps WHERE status = 'failed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(error.contains(SECRET), "{error}");
    let ran = exported(&exporter);
    for (name, why) in [
        ("job kernel.workflow_run", "job_failed"),
        ("step traced.calls call", "step_failed"),
        ("outbound POST", "network"),
    ] {
        assert_eq!(attributes(named(&ran, name))["error.type"], why);
    }
    types.extend(say_nothing(&ran, &ids));
    let listed: BTreeSet<&str> = SPANS.iter().map(|(name, _)| *name).collect();
    assert_eq!(types, listed, "a type of span nothing here makes");

    // Work a request that wasn't sampled queued isn't either.
    app.post(
        "/api/v1/posts",
        &ana.auth,
        json!({ "title": "Quiet", "body_html": "<p>Hello</p>" }),
    )
    .await
    .assert_status(StatusCode::CREATED);
    exported(&exporter);
    let changed = sqlx::query(
        "UPDATE outbox SET trace = regexp_replace(trace, '01$', '00')
         WHERE dispatched_at IS NULL AND trace LIKE '00-%-01'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(changed.rows_affected() > 0);
    assert!(app.kernel.run_pending().await.unwrap() > 0);
    let ran = exported(&exporter);
    assert!(ran.is_empty(), "{ran:?}");

    // Reading statements off sqlx's events takes no line from the log and
    // adds none to it.
    for n in 0..3 {
        sqlx::query("SELECT 1").execute(&pool).await.unwrap();
        tracing::info!("line {n}");
    }
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    for n in 0..3 {
        assert!(log.contains(&format!("line {n}")), "line {n} is missing");
    }
    assert!(!log.contains("sqlx::query"), "{log}");
}
