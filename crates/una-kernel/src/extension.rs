//! Module-owned services shared through [`AppState`], and hooks that refresh
//! their caches when another node announces a change.
//!
//! A module registers an initializer; the kernel runs initializers in
//! registration order once the state exists, so an extension can use the
//! extensions of modules registered before it.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use arc_swap::ArcSwap;
use futures::future::BoxFuture;
use sqlx::PgConnection;

use crate::listener;
use crate::state::AppState;

type Erased = Arc<dyn Any + Send + Sync>;
type Init = Box<dyn FnOnce(AppState) -> BoxFuture<'static, anyhow::Result<Erased>> + Send>;
/// Runs with the change's detail, or `None` when anything may have changed
/// (a node reconnecting to the database).
pub(crate) type ChangeHook =
    Arc<dyn Fn(AppState, Option<String>) -> BoxFuture<'static, anyhow::Result<()>> + Send + Sync>;

pub(crate) struct ExtensionInit {
    /// The type the value is stored under; `None` for an initializer that
    /// only installs things and provides nothing.
    pub(crate) type_id: Option<TypeId>,
    pub(crate) type_name: &'static str,
    pub(crate) init: Init,
}

impl ExtensionInit {
    pub(crate) fn new<T, F, Fut>(init: F) -> Self
    where
        T: Send + Sync + 'static,
        F: FnOnce(AppState) -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
    {
        Self {
            type_id: Some(TypeId::of::<T>()),
            type_name: std::any::type_name::<T>(),
            init: Box::new(move |state| {
                Box::pin(async move { Ok(Arc::new(init(state).await?) as Erased) })
            }),
        }
    }
}

impl ExtensionInit {
    /// An initializer run for what it does, named after its module.
    pub(crate) fn install<F, Fut>(module: &'static str, init: F) -> Self
    where
        F: FnOnce(AppState) -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        Self {
            type_id: None,
            type_name: module,
            init: Box::new(move |state| {
                Box::pin(async move {
                    init(state).await?;
                    Ok(Arc::new(()) as Erased)
                })
            }),
        }
    }
}

#[derive(Default)]
pub(crate) struct Extensions {
    values: ArcSwap<HashMap<TypeId, Erased>>,
    pub(crate) hooks: HashMap<&'static str, Vec<ChangeHook>>,
}

impl Extensions {
    pub(crate) fn new(hooks: HashMap<&'static str, Vec<ChangeHook>>) -> Self {
        Self {
            values: ArcSwap::default(),
            hooks,
        }
    }

    pub(crate) fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        let value = self.values.load().get(&TypeId::of::<T>()).cloned()?;
        value.downcast::<T>().ok()
    }

    pub(crate) fn insert(&self, type_id: TypeId, value: Erased) {
        self.values.rcu(|current| {
            let mut next = HashMap::clone(current);
            next.insert(type_id, value.clone());
            next
        });
    }
}

/// Asks every node to run the change hooks registered for `topic`.
/// Delivered when the surrounding transaction commits.
pub async fn notify(conn: &mut PgConnection, topic: &str) -> sqlx::Result<()> {
    listener::notify_change(conn, &format!("{}{topic}", listener::EXTENSION_CHANGED)).await
}

/// Like [`notify`], telling the hooks what changed (an account's id, say).
/// Database triggers send the same payload: `ext:<topic>:<detail>`.
pub async fn notify_detail(conn: &mut PgConnection, topic: &str, detail: &str) -> sqlx::Result<()> {
    listener::notify_change(
        conn,
        &format!("{}{topic}:{detail}", listener::EXTENSION_CHANGED),
    )
    .await
}

/// Runs the hooks for `topic`, or every hook when `topic` is `None`.
pub(crate) async fn run_hooks(state: &AppState, topic: Option<&str>, detail: Option<&str>) {
    let hooks = state
        .extensions()
        .hooks
        .iter()
        .filter(|(t, _)| topic.is_none_or(|topic| topic == **t));
    for (topic, hooks) in hooks {
        for hook in hooks {
            if let Err(e) = hook(state.clone(), detail.map(str::to_owned)).await {
                tracing::warn!(topic, error = format!("{e:#}"), "change hook failed");
            }
        }
    }
}
