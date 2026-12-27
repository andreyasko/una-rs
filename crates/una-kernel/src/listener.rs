//! One `LISTEN` connection per process, fanning Postgres notifications out
//! to in-process waiters and caches.

use std::sync::Arc;
use std::time::Duration;

use sqlx::PgConnection;
use sqlx::postgres::PgListener;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing::warn;

use crate::extension;
use crate::state::AppState;

const JOBS: &str = "una_jobs";
const OUTBOX: &str = "una_outbox";
const CHANGES: &str = "una_changes";
pub(crate) const MODULES_CHANGED: &str = "modules";
pub(crate) const SETTINGS_CHANGED: &str = "settings:";
pub(crate) const EXTENSION_CHANGED: &str = "ext:";
/// Sent by the triggers on `i18n_messages`: `i18n:<locale>:<key>` for one
/// override, or `i18n` alone when many changed.
const I18N_CHANGED: &str = "i18n";
/// Sent by the triggers on `i18n_languages`, whatever changed.
const LANGUAGES_CHANGED: &str = "languages";

#[derive(Clone, Default)]
pub(crate) struct Signals {
    pub(crate) jobs: Arc<Notify>,
    pub(crate) outbox: Arc<Notify>,
}

/// Tells every node that cached configuration changed; delivered on commit.
pub(crate) async fn notify_change(conn: &mut PgConnection, what: &str) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(CHANGES)
        .bind(what)
        .execute(conn)
        .await
        .map(|_| ())
}

pub(crate) async fn run(state: AppState, signals: Signals, shutdown: CancellationToken) {
    while !shutdown.is_cancelled() {
        if let Err(e) = listen(&state, &signals, &shutdown).await {
            warn!(error = %e, "notification listener failed; reconnecting");
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
            () = shutdown.cancelled() => {}
        }
    }
}

async fn listen(
    state: &AppState,
    signals: &Signals,
    shutdown: &CancellationToken,
) -> sqlx::Result<()> {
    let mut listener = PgListener::connect_with(&state.db().listener_pool()).await?;
    listener.listen_all([JOBS, OUTBOX, CHANGES]).await?;
    // Anything could have changed while this process wasn't listening.
    catch_up(state, signals).await;

    loop {
        let notification = tokio::select! {
            n = listener.try_recv() => n?,
            () = shutdown.cancelled() => return Ok(()),
        };
        match notification {
            // The connection dropped and was re-established.
            None => catch_up(state, signals).await,
            Some(n) => match n.channel() {
                JOBS => signals.jobs.notify_one(),
                OUTBOX => signals.outbox.notify_one(),
                CHANGES => apply_change(state, n.payload()).await,
                _ => {}
            },
        }
    }
}

async fn apply_change(state: &AppState, what: &str) {
    let result = if what == MODULES_CHANGED {
        state.modules().reload(state.db()).await
    } else if let Some(key) = what.strip_prefix(SETTINGS_CHANGED) {
        state.settings().reload(state.db(), key).await
    } else if what == LANGUAGES_CHANGED {
        state.i18n().reload_languages(state.db()).await
    } else if what == I18N_CHANGED {
        state.i18n().reload_all(state.db()).await
    } else if let Some(change) = what
        .strip_prefix(I18N_CHANGED)
        .and_then(|rest| rest.strip_prefix(':'))
    {
        match change.split_once(':') {
            Some((locale, key)) => state.i18n().reload_one(state.db(), locale, key).await,
            None => state.i18n().reload_all(state.db()).await,
        }
    } else if let Some(change) = what.strip_prefix(EXTENSION_CHANGED) {
        let (topic, detail) = match change.split_once(':') {
            Some((topic, detail)) => (topic, Some(detail)),
            None => (change, None),
        };
        extension::run_hooks(state, Some(topic), detail).await;
        Ok(())
    } else {
        Ok(())
    };
    if let Err(e) = result {
        warn!(change = what, error = %e, "failed to reload after a change notification");
    }
}

pub(crate) async fn catch_up(state: &AppState, signals: &Signals) {
    extension::run_hooks(state, None, None).await;
    if let Err(e) = state.modules().reload(state.db()).await {
        warn!(error = %e, "failed to reload modules");
    }
    if let Err(e) = state.settings().load_all(state.db()).await {
        warn!(error = %e, "failed to reload settings");
    }
    if let Err(e) = state.i18n().reload_all(state.db()).await {
        warn!(error = %e, "failed to reload message overrides");
    }
    if let Err(e) = state.i18n().reload_languages(state.db()).await {
        warn!(error = %e, "failed to reload languages");
    }
    signals.jobs.notify_one();
    signals.outbox.notify_one();
}
