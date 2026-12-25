//! The server's listeners: how many connections a process holds, how long
//! one may stay silent, and what becomes of them when the process stops.

use std::future::pending;
use std::net::SocketAddr;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use hyper::Request;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt as _;
use tracing::{debug, warn};
use una_kernel::config::HttpConfig;

/// Connections of the metrics listener: a scraper holds one or two.
const ADMIN_CONNECTIONS: usize = 64;

/// What a listener allows its connections.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// Connections held at once; one more is closed unanswered. 0 for no
    /// limit.
    pub connections: usize,
    /// From accepting a connection to the end of its first request's
    /// headers.
    pub headers: Option<Duration>,
    /// From an answer to the end of the next request's headers.
    pub idle: Option<Duration>,
    /// What connections still being answered get when the server stops.
    pub drain: Duration,
    /// Called for each connection closed unanswered.
    pub refused: fn(),
}

impl Limits {
    pub(crate) fn api(http: &HttpConfig) -> Self {
        Self {
            connections: http.max_connections,
            headers: millis(http.header_timeout_ms),
            idle: millis(http.idle_timeout_ms),
            drain: crate::SHUTDOWN_GRACE,
            refused: || {
                metrics::counter!("una_http_shed_total", "reason" => "connection").increment(1);
            },
        }
    }

    pub(crate) fn admin(http: &HttpConfig) -> Self {
        Self {
            connections: ADMIN_CONNECTIONS,
            refused: || warn!("the metrics listener holds as many connections as it takes"),
            ..Self::api(http)
        }
    }
}

fn millis(ms: u64) -> Option<Duration> {
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// Answers connections until `shutdown` is cancelled, then lets those being
/// answered finish within `limits.drain`.
pub(crate) async fn serve(
    mut listener: TcpListener,
    app: Router,
    limits: Limits,
    shutdown: CancellationToken,
) {
    let places = (limits.connections > 0).then(|| {
        Arc::new(Semaphore::new(
            limits.connections.min(Semaphore::MAX_PERMITS),
        ))
    });
    let builder = Arc::new(builder(&limits));
    let app = app.with_state(());
    // Dropped with it, so that one still open after the drain is cut.
    let mut open = JoinSet::new();
    loop {
        // Axum's `accept`: it waits out a process that has no descriptor to
        // spare rather than fail.
        let (stream, peer) = tokio::select! {
            () = shutdown.cancelled() => break,
            Some(_) = open.join_next(), if !open.is_empty() => continue,
            accepted = axum::serve::Listener::accept(&mut listener) => accepted,
        };
        let place = match &places {
            None => None,
            Some(places) => match places.clone().try_acquire_owned() {
                Ok(place) => Some(place),
                Err(_) => {
                    (limits.refused)();
                    continue;
                }
            },
        };
        open.spawn(answer(
            builder.clone(),
            app.clone(),
            Connection {
                stream,
                peer,
                headers: limits.headers,
                shutdown: shutdown.clone(),
                _place: place,
            },
        ));
    }
    drop(listener);
    let drained = timeout(limits.drain, async {
        while open.join_next().await.is_some() {}
    });
    if drained.await.is_err() {
        warn!(
            connections = open.len(),
            "connections cut: they didn't finish in time"
        );
    }
}

/// HTTP/1.1, and HTTP/2 for a proxy that speaks it without TLS.
fn builder(limits: &Limits) -> Builder<TokioExecutor> {
    let mut builder = Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        // Hyper starts this as soon as it waits for a request, so it is the
        // time a connection may be idle as well.
        .header_read_timeout(limits.idle);
    // An idle connection of HTTP/2 is asked whether anyone is there.
    builder
        .http2()
        .timer(TokioTimer::new())
        .keep_alive_interval(limits.idle);
    builder
}

struct Connection {
    stream: TcpStream,
    peer: SocketAddr,
    headers: Option<Duration>,
    shutdown: CancellationToken,
    /// Given back when the connection ends or becomes a WebSocket, which
    /// `realtime.max_connections` counts.
    _place: Option<OwnedSemaphorePermit>,
}

async fn answer(builder: Arc<Builder<TokioExecutor>>, app: Router, connection: Connection) {
    let Connection {
        stream,
        peer,
        headers,
        shutdown,
        _place,
    } = connection;
    let asked = Arc::new(AtomicBool::new(false));
    let service = service_fn({
        let asked = asked.clone();
        move |request: Request<Incoming>| {
            asked.store(true, Ordering::Relaxed);
            let mut request = request.map(Body::new);
            request.extensions_mut().insert(ConnectInfo(peer));
            app.clone().oneshot(request)
        }
    });
    let mut served = pin!(builder.serve_connection_with_upgrades(TokioIo::new(stream), service));
    // Hyper has no limit of its own until it knows which HTTP it is, which
    // a connection that sends nothing never says.
    let mut late = pin!(async {
        match headers {
            Some(headers) => sleep(headers).await,
            None => pending().await,
        }
    });
    let (mut waiting, mut stopping) = (true, false);
    loop {
        tokio::select! {
            ended = served.as_mut() => {
                if let Err(e) = ended {
                    debug!(error = e, "connection ended");
                }
                return;
            }
            () = &mut late, if waiting => {
                if !asked.load(Ordering::Relaxed) {
                    return;
                }
                waiting = false;
            }
            () = shutdown.cancelled(), if !stopping => {
                served.as_mut().graceful_shutdown();
                stopping = true;
            }
        }
    }
}

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;
