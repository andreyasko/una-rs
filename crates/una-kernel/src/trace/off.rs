//! `trace` in a build without the `otel` feature: nothing.

use std::future::Future;

use tracing_subscriber::layer::Identity;

use super::{Described, Parent, Role, Value};
use crate::config::{Environment, TelemetryConfig};

pub(super) struct Span;

impl Span {
    pub(super) fn start(_: Role, _: Parent<'_>, _: impl FnOnce() -> Described) -> Self {
        Self
    }

    pub(super) async fn run<F: Future>(&self, work: F) -> F::Output {
        work.await
    }

    pub(super) fn set(&self, _: &'static str, _: Value) {}

    pub(super) fn fail(&self, _: &'static str) {}
}

pub(crate) fn current() -> Option<String> {
    None
}

pub(crate) fn layer(_: &TelemetryConfig, _: Environment) -> anyhow::Result<Option<Identity>> {
    Ok(None)
}

/// Sends the spans that haven't been, and stops exporting. Call it last.
pub async fn shutdown() {}
