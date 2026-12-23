//! OpenTelemetry spans: one for each request, job run, workflow step, call
//! out and SQL statement, joined into one trace from the request through the
//! outbox to the jobs it caused (`docs/operations.md`, "Traces").
//!
//! What is exported is only what this module names: route templates, job
//! and workflow kinds, verbs and table names, counts and outcomes. Log
//! spans and events (`tracing`), which carry paths and ids, never are, so a
//! new log field can't end up at a tracing vendor.
//!
//! Without the `otel` feature, or with no endpoint set, a [`Span`] is
//! nothing and running a future in one is running the future.
#![cfg_attr(not(feature = "otel"), allow(dead_code))]

use std::borrow::Cow;
use std::future::Future;

use axum::http::{Method, StatusCode};

#[cfg(feature = "otel")]
mod otel;
#[cfg(feature = "otel")]
use otel as imp;
#[cfg(not(feature = "otel"))]
mod off;
#[cfg(not(feature = "otel"))]
use off as imp;
#[cfg(any(test, feature = "otel"))]
mod statement;

pub use imp::shutdown;
pub(crate) use imp::{current, layer};
#[cfg(feature = "otel")]
pub use otel::{install, statements};

/// Whether this build can export traces.
pub const COMPILED: bool = cfg!(feature = "otel");

/// Who the span's work is for, as OpenTelemetry tells spans apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Server,
    Consumer,
    Client,
    Internal,
}

/// What a span hangs from.
#[derive(Debug, Clone, Copy)]
enum Parent<'a> {
    /// Nothing: it starts a trace.
    None,
    /// The span this task is in, or nothing outside of one.
    Current,
    /// The one [`current`] wrote down when the work was queued.
    Stored(Option<&'a str>),
}

/// An attribute's value. There is no way in for text made at run time
/// other than [`Value::Name`], whose callers pass names from the code.
#[derive(Debug, Clone)]
enum Value {
    Count(i64),
    Fixed(&'static str),
    Name(String),
}

struct Described {
    name: Cow<'static, str>,
    attributes: Vec<(&'static str, Value)>,
}

/// A span, ended when it is dropped.
pub struct Span(imp::Span);

impl Span {
    /// A request, named by its method and route template, never its path;
    /// `None` is a request no route took. It starts a trace: a client's own
    /// `traceparent` isn't believed, or anyone could have the server trace
    /// every request it is sent.
    pub fn request(method: &Method, route: Option<&str>) -> Self {
        Self(imp::Span::start(Role::Server, Parent::None, || {
            let method = known(method);
            let mut attributes = vec![("http.request.method", Value::Fixed(method))];
            let mut name = Cow::Borrowed(if method == OTHER { "HTTP" } else { method });
            if let Some(route) = route {
                name = format!("{name} {route}").into();
                attributes.push(("http.route", Value::Name(route.to_owned())));
            }
            Described { name, attributes }
        }))
    }

    /// A request to another server. Neither its URL nor its host is
    /// exported: members and admins supply them.
    pub(crate) fn outbound(method: &Method) -> Self {
        Self(imp::Span::start(Role::Client, Parent::Current, || {
            let method = known(method);
            Described {
                name: format!("outbound {method}").into(),
                attributes: vec![("http.request.method", Value::Fixed(method))],
            }
        }))
    }

    /// One run of a job, in the trace it was queued in.
    pub(crate) fn job(kind: &str, attempt: i32, queued_in: Option<&str>) -> Self {
        Self(imp::Span::start(
            Role::Consumer,
            Parent::Stored(queued_in),
            || Described {
                name: format!("job {kind}").into(),
                attributes: vec![
                    ("una.job.kind", Value::Name(kind.to_owned())),
                    ("una.job.attempt", Value::Count(attempt.into())),
                ],
            },
        ))
    }

    /// One workflow step that ran rather than being replayed.
    pub(crate) fn step(workflow: &str, step_key: &str) -> Self {
        Self(imp::Span::start(Role::Internal, Parent::Current, || {
            let step = step_name(step_key);
            Described {
                name: format!("step {workflow} {step}").into(),
                attributes: vec![
                    ("una.workflow.kind", Value::Name(workflow.to_owned())),
                    ("una.workflow.step", Value::Name(step.to_owned())),
                ],
            }
        }))
    }

    /// Runs `work` in this span: spans started and jobs queued meanwhile
    /// belong to it. Work it hands to `tokio::spawn` doesn't.
    pub async fn run<F: Future>(&self, work: F) -> F::Output {
        self.0.run(work).await
    }

    /// The status a request was answered with. Only a server error is one
    /// of the span's own, as OpenTelemetry has it for servers.
    pub fn answered(&self, status: StatusCode) {
        self.status(status);
        if status.is_server_error() {
            self.failed("status");
        }
    }

    pub(crate) fn status(&self, status: StatusCode) {
        self.0.set(
            "http.response.status_code",
            Value::Count(status.as_u16().into()),
        );
    }

    /// How a job's run ended, as `una_jobs_total` counts it.
    pub(crate) fn outcome(&self, outcome: &'static str) {
        self.0.set("una.job.outcome", Value::Fixed(outcome));
    }

    /// Marks the span failed. `why` is a word from the code: an error's
    /// message can quote what a member wrote.
    pub(crate) fn failed(&self, why: &'static str) {
        self.0.fail(why);
    }
}

const OTHER: &str = "_OTHER";

/// The method if it is a usual one: a client can send any word as one.
fn known(method: &Method) -> &'static str {
    match *method {
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::PATCH => "PATCH",
        Method::DELETE => "DELETE",
        Method::OPTIONS => "OPTIONS",
        Method::TRACE => "TRACE",
        Method::CONNECT => "CONNECT",
        _ => OTHER,
    }
}

/// The part of a step's key before anything put in at run time: a step per
/// item is keyed `notify:123`, and only `notify` is a name.
fn step_name(key: &str) -> &str {
    let end = key
        .find(|c: char| !(c.is_ascii_lowercase() || matches!(c, '_' | '.')))
        .unwrap_or(key.len());
    &key[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_named_without_what_they_were_keyed_by() {
        for (key, name) in [
            ("fetch", "fetch"),
            ("send_mail", "send_mail"),
            ("notify:7300000000000001", "notify"),
            ("page_12", "page_"),
            ("42", ""),
        ] {
            assert_eq!(step_name(key), name);
        }
    }

    #[test]
    fn a_made_up_method_is_not_exported() {
        let method = Method::from_bytes(b"SECRET").expect("a token");
        assert_eq!(known(&method), OTHER);
    }
}
