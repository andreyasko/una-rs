//! Checks a module adds to `PUT /admin/settings/{key}` for its own group,
//! for what the group's `validate` can't see: the database, or another
//! part of the site (the menus the `navigation` group names). Installed in
//! `Registrar::install`; each answers `422` with its fields under `errors`.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use serde_json::Value;
use una_core::Result;
use una_kernel::AppState;

/// A check of a group's new value, as it was sent (before defaults fill
/// it in): an error refuses the change.
pub type SettingsCheck =
    Arc<dyn Fn(AppState, Value) -> BoxFuture<'static, Result<()>> + Send + Sync>;

#[derive(Default)]
pub struct SettingsChecks(RwLock<HashMap<&'static str, Vec<SettingsCheck>>>);

impl SettingsChecks {
    /// Adds a check for the group stored under `key`.
    pub fn install(&self, key: &'static str, check: SettingsCheck) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .entry(key)
            .or_default()
            .push(check);
    }

    pub(crate) async fn check(&self, state: &AppState, key: &str, value: &Value) -> Result<()> {
        let checks = self
            .0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
            .unwrap_or_default();
        for check in checks {
            check(state.clone(), value.clone()).await?;
        }
        Ok(())
    }
}
