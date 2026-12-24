//! `trace` through the OpenTelemetry SDK.

use std::fmt;
use std::future::Future;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use anyhow::Context as _;
use opentelemetry::context::FutureExt as _;
use opentelemetry::propagation::TextMapPropagator as _;
use opentelemetry::trace::{
    SpanKind, Status, TraceContextExt as _, Tracer as _, TracerProvider as _,
};
use opentelemetry::{Context, KeyValue};
use opentelemetry_otlp::{SpanExporter, WithExportConfig as _};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::propagation::TraceContextPropagator;
use opentelemetry_sdk::resource::{EnvResourceDetector, TelemetryResourceDetector};
use opentelemetry_sdk::trace::{Sampler, SdkTracer, SdkTracerProvider};
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::subscriber::Interest;
use tracing::{Event, Subscriber, warn};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::dynamic_filter_fn;
use tracing_subscriber::layer;
use tracing_subscriber::registry::LookupSpan;

use super::{Described, Parent, Role, Value, statement};
use crate::config::{Environment, TelemetryConfig};
use crate::telemetry::env;

/// The header a span's context is written down as, W3C Trace Context's.
const TRACEPARENT: &str = "traceparent";
/// What sqlx logs each statement under once it has ended.
const STATEMENTS: &str = "sqlx::query";
/// How long a stopping process waits for the collector.
const FLUSH: Duration = Duration::from_secs(5);

/// The process's exporter, as the metrics recorder and the log subscriber
/// are the process's: spans are made where no state is at hand.
static EXPORTING: OnceLock<(SdkTracerProvider, SdkTracer)> = OnceLock::new();

/// Exports the process's spans through `provider`. Fails the second time.
pub fn install(provider: SdkTracerProvider) -> anyhow::Result<()> {
    let tracer = provider.tracer("una");
    EXPORTING
        .set((provider, tracer))
        .map_err(|_| anyhow::anyhow!("traces are exported already"))
}

/// The exporter `config` and the `OTEL_*` variables ask for, installed,
/// and the layer that makes its statements' spans.
pub(crate) fn layer<S>(
    config: &TelemetryConfig,
    environment: Environment,
) -> anyhow::Result<Option<impl Layer<S> + use<S>>>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    if !config.traces() {
        return Ok(None);
    }
    install(provider(config, environment)?)?;
    Ok(Some(statements()))
}

fn provider(
    config: &TelemetryConfig,
    environment: Environment,
) -> anyhow::Result<SdkTracerProvider> {
    let mut exporter = SpanExporter::builder().with_http();
    // A variable wins over the file, as RUST_LOG does, and the exporter
    // reads those itself: the endpoint, headers, timeout and compression.
    if let Some(endpoint) = &config.otlp_endpoint
        && env("OTEL_EXPORTER_OTLP_ENDPOINT").is_none()
        && env("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT").is_none()
    {
        exporter = exporter.with_endpoint(format!("{}/v1/traces", endpoint.trim_end_matches('/')));
    }
    let exporter = exporter.build().context("setting up the trace exporter")?;
    let mut provider = SdkTracerProvider::builder()
        .with_resource(resource(environment))
        .with_batch_exporter(exporter);
    if env("OTEL_TRACES_SAMPLER").is_none() {
        provider = provider.with_sampler(Sampler::ParentBased(Box::new(
            Sampler::TraceIdRatioBased(config.trace_sample_ratio),
        )));
    }
    Ok(provider.build())
}

/// Who is exporting: `una` unless the variables name it otherwise.
fn resource(environment: Environment) -> Resource {
    let builder = Resource::builder_empty()
        .with_service_name("una")
        .with_attributes([
            KeyValue::new("service.version", env!("CARGO_PKG_VERSION")),
            KeyValue::new(
                "deployment.environment.name",
                match environment {
                    Environment::Development => "development",
                    Environment::Test => "test",
                    Environment::Production => "production",
                },
            ),
        ])
        .with_detectors(&[
            Box::new(TelemetryResourceDetector),
            Box::new(EnvResourceDetector::new()),
        ]);
    match env("OTEL_SERVICE_NAME") {
        Some(name) => builder.with_service_name(name),
        None => builder,
    }
    .build()
}

/// Sends the spans that haven't been, and stops exporting. Call it last.
pub async fn shutdown() {
    let Some((provider, _)) = EXPORTING.get() else {
        return;
    };
    let provider = provider.clone();
    let stopped = tokio::task::spawn_blocking(move || provider.shutdown_with_timeout(FLUSH)).await;
    match stopped {
        Ok(Ok(())) => {}
        Ok(Err(e)) => warn!(error = %e, "the last traces weren't exported"),
        Err(e) => warn!(error = %e, "the last traces weren't exported"),
    }
}

/// The span this task is in, to be kept with work it queues: also one that
/// isn't sampled, so the work isn't either.
pub(crate) fn current() -> Option<String> {
    Context::map_current(|context| {
        let span = context.span();
        let span = span.span_context();
        span.is_valid().then(|| {
            format!(
                "00-{}-{}-{:02x}",
                span.trace_id(),
                span.span_id(),
                span.trace_flags()
            )
        })
    })
}

/// The context [`current`] wrote. Anything else starts a trace.
fn stored(trace: &str) -> Context {
    let carrier = std::collections::HashMap::from([(TRACEPARENT.to_owned(), trace.to_owned())]);
    TraceContextPropagator::new().extract_with_context(&Context::new(), &carrier)
}

/// The context with the span in it, when the process exports any.
pub(super) struct Span(Option<Context>);

impl Span {
    pub(super) fn start(
        role: Role,
        parent: Parent<'_>,
        describe: impl FnOnce() -> Described,
    ) -> Self {
        let Some((_, tracer)) = EXPORTING.get() else {
            return Self(None);
        };
        let parent = match parent {
            Parent::Current => Context::current(),
            Parent::Stored(Some(trace)) => stored(trace),
            Parent::None | Parent::Stored(None) => Context::new(),
        };
        let Described { name, attributes } = describe();
        let span = tracer
            .span_builder(name)
            .with_kind(role.into())
            .with_attributes(attributes.into_iter().map(|(k, v)| KeyValue::new(k, v)))
            .start_with_context(tracer, &parent);
        Self(Some(parent.with_span(span)))
    }

    pub(super) async fn run<F: Future>(&self, work: F) -> F::Output {
        match &self.0 {
            Some(context) => work.with_context(context.clone()).await,
            None => work.await,
        }
    }

    pub(super) fn set(&self, key: &'static str, value: Value) {
        if let Some(context) = &self.0 {
            context.span().set_attribute(KeyValue::new(key, value));
        }
    }

    pub(super) fn fail(&self, why: &'static str) {
        if let Some(context) = &self.0 {
            let span = context.span();
            span.set_attribute(KeyValue::new("error.type", why));
            span.set_status(Status::error(""));
        }
    }
}

impl From<Role> for SpanKind {
    fn from(role: Role) -> Self {
        match role {
            Role::Server => Self::Server,
            Role::Consumer => Self::Consumer,
            Role::Client => Self::Client,
            Role::Internal => Self::Internal,
        }
    }
}

impl From<Value> for opentelemetry::Value {
    fn from(value: Value) -> Self {
        match value {
            Value::Count(count) => count.into(),
            Value::Fixed(text) => text.into(),
            Value::Name(text) => text.into(),
        }
    }
}

/// Makes a span of each statement that ends inside a sampled one. sqlx
/// says so in a log event with the time it took, which this reads whatever
/// the log filter hides. Statements outside a trace, such as the worker
/// asking for jobs, make none.
pub fn statements<S>() -> impl Layer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    let filter = dynamic_filter_fn(|meta: &tracing::Metadata<'_>, _: &layer::Context<'_, S>| {
        meta.target() == STATEMENTS
            && *meta.level() <= tracing::Level::DEBUG
            && Context::map_current(|context| context.span().is_recording())
    })
    .with_callsite_filter(|meta| {
        if meta.target() == STATEMENTS {
            Interest::sometimes()
        } else {
            Interest::never()
        }
    })
    // Not the default, every level: each `trace!` would then be asked about.
    .with_max_level_hint(LevelFilter::DEBUG);
    Statements.with_filter(filter)
}

struct Statements;

impl<S: Subscriber> Layer<S> for Statements {
    fn on_event(&self, event: &Event<'_>, _: layer::Context<'_, S>) {
        let Some((_, tracer)) = EXPORTING.get() else {
            return;
        };
        let mut ended = Ended::default();
        event.record(&mut ended);
        // Empty when the summary is the whole statement.
        let sql = if ended.sql.is_empty() {
            &ended.summary
        } else {
            &ended.sql
        };
        let named = statement::name(sql);
        let mut attributes = vec![
            KeyValue::new("db.system.name", "postgresql"),
            KeyValue::new("db.operation.name", named.verb),
            KeyValue::new("db.response.returned_rows", ended.rows),
        ];
        let mut name = named.verb.to_owned();
        if let Some(table) = named.table {
            name = format!("{name} {table}");
            attributes.push(KeyValue::new("db.collection.name", table));
        }
        let end = SystemTime::now();
        let parent = Context::current();
        let mut span = tracer
            .span_builder(name)
            .with_kind(SpanKind::Client)
            .with_start_time(end.checked_sub(ended.took).unwrap_or(end))
            .with_attributes(attributes)
            .start_with_context(tracer, &parent);
        opentelemetry::trace::Span::end_with_timestamp(&mut span, end);
    }
}

/// What sqlx logs of a statement. The text is read for its name only.
#[derive(Default)]
struct Ended {
    summary: String,
    sql: String,
    rows: i64,
    took: Duration,
}

impl Visit for Ended {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "summary" => value.clone_into(&mut self.summary),
            "db.statement" => value.clone_into(&mut self.sql),
            _ => {}
        }
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        if field.name() == "rows_returned" {
            self.rows = i64::try_from(value).unwrap_or(i64::MAX);
        }
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        if field.name() == "elapsed_secs" {
            self.took = Duration::try_from_secs_f64(value).unwrap_or_default();
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn fmt::Debug) {}
}
