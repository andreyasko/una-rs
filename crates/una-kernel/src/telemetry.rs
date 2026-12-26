//! Logging, tracing and metrics setup for the `una` binary, and the list of
//! every metric a process exports ([`METRICS`]). The spans are in
//! [`trace`](crate::trace).

use std::time::Duration;

use anyhow::Context;
use metrics_exporter_prometheus::{Matcher, PrometheusBuilder};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer as _, fmt};

pub use metrics_exporter_prometheus::PrometheusHandle;

use crate::AppState;
use crate::config::{Environment, LogFormat, TelemetryConfig};

/// How often the gauges are read again. Scrapes between two readings see
/// the same numbers, so alerts shouldn't look at windows shorter than this.
pub(crate) const SAMPLE_EVERY: Duration = Duration::from_secs(15);

/// Where a count of rows stops: a backlog of millions is reported as this
/// many rather than counted on every node every few seconds.
pub const COUNT_CAP: i64 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricKind {
    Counter,
    Gauge,
    Histogram,
}

impl MetricKind {
    /// As Prometheus's `# TYPE` line names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Counter => "counter",
            Self::Gauge => "gauge",
            Self::Histogram => "histogram",
        }
    }
}

/// A metric this server exports: operators build dashboards and alerts on
/// its name and labels, so changing either breaks them.
#[derive(Debug, Clone, Copy)]
pub struct MetricSpec {
    pub name: &'static str,
    pub kind: MetricKind,
    pub labels: &'static [&'static str],
    /// The `# HELP` line, and the row in `docs/operations.md`.
    pub help: &'static str,
}

impl MetricSpec {
    /// The metric's row in the table of `docs/operations.md`, which a test
    /// holds to this list.
    pub fn doc_row(&self) -> String {
        let labels = if self.labels.is_empty() {
            "-".to_owned()
        } else {
            self.labels
                .iter()
                .map(|label| format!("`{label}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "| `{}` | {} | {} | {} |",
            self.name,
            self.kind.as_str(),
            labels,
            self.help
        )
    }
}

const fn metric(
    name: &'static str,
    kind: MetricKind,
    labels: &'static [&'static str],
    help: &'static str,
) -> MetricSpec {
    MetricSpec {
        name,
        kind,
        labels,
        help,
    }
}

/// Every metric a `una` process exports, whichever crate in this
/// repository records it; a module outside it declares its own with
/// `Registrar::metric`. A new metric is added here and to
/// `docs/operations.md`; `bin/una/tests/
/// metrics.rs` fails for one that's recorded and not listed, or listed and
/// never recorded. No label may carry an id, a name someone typed or a raw
/// path: each has a small, fixed set of values.
pub const METRICS: &[MetricSpec] = &[
    metric(
        "una_http_requests_total",
        MetricKind::Counter,
        &["method", "route", "status"],
        "Requests answered, by method, route template (`unmatched` when no route fits) and status code.",
    ),
    metric(
        "una_http_request_duration_seconds",
        MetricKind::Histogram,
        &["method", "route", "status"],
        "Time taken to answer a request, in seconds.",
    ),
    metric(
        "una_http_in_flight",
        MetricKind::Gauge,
        &[],
        "Requests this process is answering now, up to `http.max_in_flight`. `/healthz` and `/readyz` aren't counted, nor is a request once its answer has started: an open WebSocket or a download in progress.",
    ),
    metric(
        "una_http_shed_total",
        MetricKind::Counter,
        &["reason"],
        "Requests refused before a handler ran, by `reason`: `process` when `http.max_in_flight` others were being answered (`503 overloaded`), `client` when their address alone held `http.max_in_flight_per_client` places (`429 rate_limited`), and connections closed unanswered, `connection`, when the process held `http.max_connections` others.",
    ),
    metric(
        "una_web_answers_total",
        MetricKind::Counter,
        &["answer"],
        "Answers of the web app (`[web]`), by `answer`: `shell` (the app's page, for any path outside the API a guest gets no page for, a signed-in browser's with its first answers), `page` (a page rendered for guests, docs/web-public.md), `not_modified` (a `304` for a page, the shell or a file), `asset` (a hashed file under `/assets/`), `file` (another file of the build at its own path, such as `/sw.js`), `redirect` (a `301` from one of UNA's addresses), `seo` (`/robots.txt`, the sitemaps and the pictures of link previews, `/og/<id>`) and `not_found` (an address with no page, an asset the build doesn't have, or a path that names a missing file such as `/favicon.ico`).",
    ),
    metric(
        "una_db_pool_connections",
        MetricKind::Gauge,
        &["pool", "state"],
        "Open connections of this process's pools: `pool` is `rw` (the primary), `ro` (the replica, when one is configured) or `direct` (past the pooler), `state` is `idle` or `in_use`.",
    ),
    metric(
        "una_db_pool_max_connections",
        MetricKind::Gauge,
        &["pool"],
        "The most connections the pool opens. Requests wait for a connection once `in_use` reaches it.",
    ),
    metric(
        "una_jobs_total",
        MetricKind::Counter,
        &["kind", "outcome"],
        "Job runs by job kind and outcome: `ok`, `retry` (failed and queued again), `dead` (failed for the last time) or `lost` (the run lost its lease and was stopped, or ended without it; the job runs again unless that was its last attempt).",
    ),
    metric(
        "una_job_duration_seconds",
        MetricKind::Histogram,
        &["kind"],
        "Time one run of a job took, in seconds.",
    ),
    metric(
        "una_job_wait_seconds",
        MetricKind::Histogram,
        &["kind"],
        "Time between a job becoming due and a worker starting it, in seconds, by job kind. A retry counts from the end of its backoff; a job taken back from a worker that stopped counts from when it was first due.",
    ),
    metric(
        "una_jobs",
        MetricKind::Gauge,
        &["status"],
        "Jobs in the queue: `queued` (due now), `scheduled` (due later, among them retries waiting out their backoff), `running` and `dead`. Each count stops at 100000.",
    ),
    metric(
        "una_jobs_oldest_due_seconds",
        MetricKind::Gauge,
        &[],
        "How long the job that has been due longest has waited for a worker, in seconds; 0 when nothing is due.",
    ),
    metric(
        "una_outbox_pending",
        MetricKind::Gauge,
        &[],
        "Events written and not yet handed to their subscribers as jobs. The count stops at 100000.",
    ),
    metric(
        "una_outbox_oldest_pending_seconds",
        MetricKind::Gauge,
        &[],
        "Age of the oldest such event, in seconds; 0 when none waits.",
    ),
    metric(
        "una_node_id",
        MetricKind::Gauge,
        &[],
        "The node id this process stamps into the ids it makes; -1 while it holds none and can make no id.",
    ),
    metric(
        "una_node_reserved_seconds",
        MetricKind::Gauge,
        &[],
        "How far past this process's clock its ids are reserved, in seconds: a little under 30 normally. At 0 or below it can make no id until its reservation is renewed.",
    ),
    metric(
        "una_cache_lookups_total",
        MetricKind::Counter,
        &["cache", "outcome"],
        "Entries asked of an in-memory cache, by cache and outcome: `hit` or `miss`. A cache that is turned off counts nothing.",
    ),
    metric(
        "una_cache_entries",
        MetricKind::Gauge,
        &["cache"],
        "Entries the cache holds in this process.",
    ),
    metric(
        "una_cache_evictions_total",
        MetricKind::Counter,
        &["cache"],
        "Entries dropped because the cache was full; a full cache starts over. Entries forgotten because their row changed aren't counted.",
    ),
    metric(
        "una_timeline_fan_out_lag_seconds",
        MetricKind::Histogram,
        &[],
        "Time from an activity being recorded to its last home inbox row being committed, in seconds. Recorded once for each run of the fan-out job, so a run that is retried or delivered twice counts again.",
    ),
    metric(
        "una_timeline_inbox_rows_total",
        MetricKind::Counter,
        &["reason"],
        "Home inbox rows fan-out wrote, by why the recipient gets the activity: `self` (its author), `followed`, `picked` (a friend its author showed it to) or `context` (a member of its group). A row is counted once however often the job runs.",
    ),
    metric(
        "una_realtime_connections",
        MetricKind::Gauge,
        &[],
        "WebSocket connections open on this process.",
    ),
    metric(
        "una_realtime_refused_total",
        MetricKind::Counter,
        &["reason"],
        "WebSocket connections this process turned away: `node` when it held `realtime.max_connections` (the handshake answered `503 overloaded`), `profile` when the profile had `realtime.max_connections_per_profile` (closed with 1013).",
    ),
    metric(
        "una_realtime_outbox_rows",
        MetricKind::Gauge,
        &[],
        "Realtime messages waiting in the database to be relayed over Valkey; 0 without Valkey. The count stops at 100000.",
    ),
    metric(
        "una_realtime_relayed_rows_total",
        MetricKind::Counter,
        &[],
        "Rows this process took from that table and published.",
    ),
    metric(
        "una_realtime_published_total",
        MetricKind::Counter,
        &[],
        "Messages this process published over Valkey.",
    ),
    metric(
        "una_realtime_received_total",
        MetricKind::Counter,
        &[],
        "Messages this process received over Valkey.",
    ),
    metric(
        "una_mail_sent_total",
        MetricKind::Counter,
        &["class", "outcome"],
        "Emails handed to the transport, by `class` (`system`, `notification` or `news`) and `outcome`: `sent`, or `failed` when the transport refused it (the job tries again).",
    ),
    metric(
        "una_export_builds_total",
        MetricKind::Counter,
        &["outcome"],
        "Members' data exports finished (`POST /me/export`), by `outcome`: `ready`, or `failed` when its third run failed or it hadn't finished in a day (the member may ask again at once).",
    ),
    metric(
        "una_export_build_duration_seconds",
        MetricKind::Histogram,
        &[],
        "Time a data export's build took to put the archive together and store it, in seconds, for the run that finished it (a build that stopped and carried on counts its last run).",
    ),
    metric(
        "una_identity_external_requests_total",
        MetricKind::Counter,
        &["kind", "step", "outcome"],
        "Calls to sign-in providers, by the provider's `kind` (`google`, `apple`, `microsoft` or `oidc`, never its id), `step` (`metadata` for its discovery document, `keys` for its JWKS, `token` for exchanging a sign-in's code, `userinfo` for the person's claims) and `outcome`: `ok`, or why it failed: `refused` (an address that isn't public, or not https), `network`, `timeout`, `status` (an answer other than 2xx), `too_large`, `malformed`, `wrong_issuer` (a discovery document naming another issuer), `code_refused` (the token endpoint refused a sign-in's code, or answered no id token) or `unsupported` (a kind whose sign-in this server doesn't do yet: Apple).",
    ),
    metric(
        "una_push_sent_total",
        MetricKind::Counter,
        &["provider", "outcome"],
        "Pushes handed to a provider, by `provider` (`apns`, `fcm`, `onesignal` or `webpush`) and `outcome`: `delivered`; `invalid_token` when the provider no longer knows the device (its row is removed); `retry` when it asked to be tried later (a later job does); `failed` when it refused the device's token, counted against the device, which is removed after three in a row; `error` when the provider couldn't be reached, refused our credentials or configuration, or failed itself (the job tries again, and the device isn't blamed); `capped` when the device had had `push.per_minute` already and the push was dropped; `quiet` when its kind keeps quiet for a while after a push of the same notification and this one fell inside that time (`messages.push_quiet_seconds`), counted for each device it would have gone to; `dropped` when a push couldn't be made to fit what the service takes (it's logged, and not tried again).",
    ),
    metric(
        "una_notify_email_waiting",
        MetricKind::Gauge,
        &[],
        "Notifications waiting out the hold (`notify.email_hold_seconds`), or their kind's quiet time after an email (`messages.email_quiet_seconds`), before they go out by email, each once however many jobs its recipient has queued, up to 100,000.",
    ),
];

const DURATION_BUCKETS: &[f64] = &[
    0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0,
];

/// Waits behind a queue: a backlog is minutes long, and buckets that stop
/// at 30 s would say only that there is one.
const WAIT_BUCKETS: &[f64] = &[
    0.005, 0.025, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 300.0, 900.0, 3600.0,
];
const WAITS: &[&str] = &["una_job_wait_seconds", "una_timeline_fan_out_lag_seconds"];

pub fn init_tracing(config: &TelemetryConfig, environment: Environment) -> anyhow::Result<()> {
    let filter = match std::env::var("RUST_LOG") {
        Ok(directives) if !directives.is_empty() => EnvFilter::try_new(directives),
        _ => EnvFilter::try_new(&config.log_filter),
    }
    .context("invalid log filter")?;
    let format = config.log_format.unwrap_or(match environment {
        Environment::Production => LogFormat::Json,
        _ => LogFormat::Pretty,
    });
    // Logs go to stderr so commands' output on stdout stays clean.
    let logs = match format {
        LogFormat::Json => fmt::layer()
            .json()
            .flatten_event(true)
            .with_current_span(true)
            .with_writer(std::io::stderr)
            .boxed(),
        LogFormat::Pretty => fmt::layer().compact().with_writer(std::io::stderr).boxed(),
    };
    // The filter is the logs' alone: a statement's span is made from an
    // event the logs normally leave out.
    let traces = crate::trace::layer(config, environment)?;
    tracing_subscriber::registry()
        .with(logs.with_filter(filter))
        .with(traces)
        .try_init()?;
    if config.traces() && !crate::trace::COMPILED {
        tracing::warn!(
            "a trace endpoint is set, but this binary was built without the `otel` feature: no traces are exported"
        );
    }
    Ok(())
}

/// An environment variable that is set to something: OpenTelemetry's count
/// as unset when they are empty.
pub(crate) fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Installs the process-wide Prometheus recorder and describes every
/// metric to it.
pub fn install_metrics() -> anyhow::Result<PrometheusHandle> {
    let mut builder = PrometheusBuilder::new()
        .set_buckets_for_metric(Matcher::Suffix("_seconds".into()), DURATION_BUCKETS)?;
    // A full name is matched before a suffix.
    for name in WAITS {
        builder = builder.set_buckets_for_metric(Matcher::Full((*name).into()), WAIT_BUCKETS)?;
    }
    let handle = builder
        .install_recorder()
        .context("installing the metrics recorder")?;
    describe(METRICS);
    Ok(handle)
}

/// Gives the process's recorder each metric's `# HELP` line: the
/// platform's from [`install_metrics`], the modules' that declare theirs
/// with `Registrar::metric` from `Kernel::new`.
pub fn describe(specs: &[MetricSpec]) {
    for spec in specs {
        match spec.kind {
            MetricKind::Counter => metrics::describe_counter!(spec.name, spec.help),
            MetricKind::Gauge => metrics::describe_gauge!(spec.name, spec.help),
            MetricKind::Histogram => metrics::describe_histogram!(spec.name, spec.help),
        }
    }
}

/// Reads the kernel's gauges: the pools from memory, the queue and the
/// outbox with one bounded query each on the primary.
pub(crate) async fn sample(state: &AppState) -> anyhow::Result<()> {
    let ids = state.ids();
    metrics::gauge!("una_node_id").set(ids.node().map_or(-1.0, f64::from));
    let reserved_ms = ids
        .ceiling_ms()
        .map_or(0, |ceiling| ceiling - state.clock().now_ms());
    metrics::gauge!("una_node_reserved_seconds").set(reserved_ms as f64 / 1000.0);

    for pool in state.db().pool_use() {
        metrics::gauge!("una_db_pool_connections", "pool" => pool.pool, "state" => "idle")
            .set(f64::from(pool.idle));
        metrics::gauge!("una_db_pool_connections", "pool" => pool.pool, "state" => "in_use")
            .set(f64::from(pool.in_use));
        metrics::gauge!("una_db_pool_max_connections", "pool" => pool.pool)
            .set(f64::from(pool.max));
    }

    // The database's clock for both ends of an age, whichever node asks.
    let jobs = sqlx::query!(
        r#"SELECT
             (SELECT count(*) FROM (SELECT 1 FROM jobs
               WHERE status = 'queued' AND run_at <= now() LIMIT $1) due) AS "queued!",
             (SELECT count(*) FROM (SELECT 1 FROM jobs
               WHERE status = 'queued' AND run_at > now() LIMIT $1) later) AS "scheduled!",
             (SELECT count(*) FROM (SELECT 1 FROM jobs
               WHERE status = 'running' LIMIT $1) running) AS "running!",
             (SELECT count(*) FROM (SELECT 1 FROM jobs
               WHERE status = 'dead' LIMIT $1) dead) AS "dead!",
             COALESCE((SELECT GREATEST(EXTRACT(EPOCH FROM now() - min(run_at)), 0)
                         FROM jobs WHERE status = 'queued'), 0)::float8 AS "oldest_due!""#,
        COUNT_CAP,
    )
    .fetch_one(state.db().rw())
    .await
    .context("reading the job queue")?;
    for (status, count) in [
        ("queued", jobs.queued),
        ("scheduled", jobs.scheduled),
        ("running", jobs.running),
        ("dead", jobs.dead),
    ] {
        metrics::gauge!("una_jobs", "status" => status).set(count as f64);
    }
    metrics::gauge!("una_jobs_oldest_due_seconds").set(jobs.oldest_due);

    // Ids are in time order, so the first pending row by id is the oldest
    // one and the index on pending ids finds it without a scan.
    let outbox = sqlx::query!(
        r#"SELECT
             (SELECT count(*) FROM (SELECT 1 FROM outbox
               WHERE dispatched_at IS NULL LIMIT $1) pending) AS "pending!",
             COALESCE((SELECT GREATEST(EXTRACT(EPOCH FROM now() - created_at), 0)
                         FROM outbox WHERE dispatched_at IS NULL
                        ORDER BY id LIMIT 1), 0)::float8 AS "oldest!""#,
        COUNT_CAP,
    )
    .fetch_one(state.db().rw())
    .await
    .context("reading the outbox")?;
    metrics::gauge!("una_outbox_pending").set(outbox.pending as f64);
    metrics::gauge!("una_outbox_oldest_pending_seconds").set(outbox.oldest);
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn names_are_unique_and_follow_the_conventions() {
        let mut seen = std::collections::HashSet::new();
        for spec in METRICS {
            assert!(seen.insert(spec.name), "{} is listed twice", spec.name);
            assert!(spec.name.starts_with("una_"), "{}", spec.name);
            assert_eq!(
                spec.kind == MetricKind::Counter,
                spec.name.ends_with("_total"),
                "{}: counters, and only counters, end in _total",
                spec.name
            );
            assert!(
                spec.kind != MetricKind::Histogram || spec.name.ends_with("_seconds"),
                "{}: a histogram says its unit",
                spec.name
            );
            assert!(!spec.help.contains('|'), "{}: breaks the table", spec.name);
        }
    }

    /// The table in `docs/operations.md` is this list, row for row.
    #[test]
    fn the_documented_table_is_this_list() {
        let doc = include_str!("../../../docs/operations.md");
        let documented: Vec<&str> = doc
            .lines()
            .filter(|line| line.starts_with("| `una_"))
            .collect();
        let listed: Vec<String> = METRICS.iter().map(MetricSpec::doc_row).collect();
        assert_eq!(
            documented,
            listed,
            "docs/operations.md and telemetry::METRICS disagree; the rows should read:\n{}",
            listed.join("\n")
        );
    }
}
