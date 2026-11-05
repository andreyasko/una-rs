//! Topics: channels for what isn't one profile's, such as Studio's
//! dashboard and moderation queues. Modules install each with the check a
//! viewer must pass to subscribe; connections are checked when they
//! subscribe and again every half minute.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use una_core::Result;
use una_identity::Viewer;
use una_kernel::AppState;

/// Whether `viewer` may subscribe; an error refuses.
pub type Authorize = Arc<dyn Fn(AppState, Viewer) -> BoxFuture<'static, Result<()>> + Send + Sync>;

#[derive(Default)]
pub struct Topics(RwLock<HashMap<String, Authorize>>);

impl Topics {
    pub fn install(&self, topic: &str, authorize: Authorize) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(topic.to_owned(), authorize);
    }

    /// A topic for holders of `permission`.
    pub fn install_for(&self, topic: &str, permission: &'static str) {
        self.install(
            topic,
            Arc::new(move |state: AppState, viewer: Viewer| {
                Box::pin(
                    async move { state.ext::<una_acl::Acl>().check(&viewer.roles, permission) },
                )
            }),
        );
    }

    pub(crate) async fn authorize(&self, state: &AppState, viewer: &Viewer, topic: &str) -> bool {
        let check = self
            .0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(topic)
            .cloned();
        match check {
            Some(check) => check(state.clone(), viewer.clone()).await.is_ok(),
            None => false,
        }
    }
}
