use std::time::Duration;

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use una_core::NoId;
use una_kernel::AppState;
use una_kernel::http::{ApiError, Json};

const READY_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Serialize)]
pub(crate) struct Health {
    status: &'static str,
}

/// Liveness: the process is serving requests.
pub(crate) async fn live() -> Json<Health> {
    Json(Health { status: "ok" })
}

/// Readiness: the process can reach its database and could make an id
/// now. A node id alone doesn't say so: once its reservation has run out
/// every write would answer `ids_unavailable`.
pub(crate) async fn ready(State(state): State<AppState>) -> Response {
    if let Err(no_id) = state.ids().available() {
        let detail = match no_id {
            NoId::NoNode => "The server holds no node id right now.",
            NoId::Exhausted => "The server's node id reservation has run out.",
            NoId::Stopped => "The server is stopping.",
        };
        return ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "not_ready")
            .with_detail(detail)
            .into_response();
    }
    match tokio::time::timeout(READY_TIMEOUT, state.db().ping()).await {
        Ok(Ok(())) => Json(Health { status: "ok" }).into_response(),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "readiness check failed");
            ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "not_ready").into_response()
        }
        Err(_) => ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "not_ready")
            .with_detail("The database didn't answer in time.")
            .into_response(),
    }
}

pub(crate) async fn metrics(State(state): State<AppState>) -> Response {
    match state.metrics() {
        Some(handle) => (
            [(header::CONTENT_TYPE, "text/plain; version=0.0.4")],
            handle.render(),
        )
            .into_response(),
        None => ApiError::not_found().into_response(),
    }
}
