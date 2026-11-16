//! The devices a session takes push notifications on, shown with it on the
//! sessions list. The notify module keeps them (it registers and sends to
//! them) and installs a [`SessionDevicesSource`]; without it no session has
//! any. A device belongs to the session that registered it: signing out or
//! revoking the session removes it.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::Serialize;
use una_core::{Id, Result};
use una_kernel::{AppState, PushService};
use utoipa::ToSchema;

/// A device that takes push notifications for the account.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PushDevice {
    pub id: Id,
    pub provider: PushService,
    /// The app that registered it, as it said: a bundle id or package name.
    pub app: Option<String>,
    /// The language its notifications are worded in; the account's when
    /// `null`.
    pub locale: Option<String>,
    pub created_at: DateTime<Utc>,
    /// When it last registered or was sent a notification.
    pub last_used_at: DateTime<Utc>,
}

/// Where the sessions list reads each session's devices from.
pub trait SessionDevicesSource: Send + Sync + 'static {
    /// The devices of each of `sessions`, in one query.
    fn devices<'a>(
        &'a self,
        state: &'a AppState,
        sessions: &'a [Id],
    ) -> BoxFuture<'a, Result<HashMap<Id, Vec<PushDevice>>>>;
}

/// The installed [`SessionDevicesSource`].
#[derive(Default)]
pub struct SessionDevices(RwLock<Option<Arc<dyn SessionDevicesSource>>>);

impl SessionDevices {
    pub fn install(&self, source: Arc<dyn SessionDevicesSource>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Some(source);
    }

    /// Each session's devices; none without a source.
    pub(crate) async fn of(
        &self,
        state: &AppState,
        sessions: &[Id],
    ) -> Result<HashMap<Id, Vec<PushDevice>>> {
        let source = self.0.read().unwrap_or_else(|e| e.into_inner()).clone();
        match source {
            Some(source) if !sessions.is_empty() => source.devices(state, sessions).await,
            _ => Ok(HashMap::new()),
        }
    }
}
