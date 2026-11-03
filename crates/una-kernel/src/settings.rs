//! Typed site settings.
//!
//! Each module declares a [`SettingsGroup`]: a struct with compiled-in
//! defaults and validation, stored as one JSON document in `settings`.
//! Reads come from an in-memory snapshot and never touch the database. A
//! change is validated, written, and announced with `NOTIFY` so every node
//! reloads it.

use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tracing::{error, warn};
use una_core::{Error, FieldError};
use una_db::Db;

use crate::listener;

pub trait SettingsGroup: Serialize + DeserializeOwned + Default + Send + Sync + 'static {
    /// Storage key, normally the owning module's name.
    const KEY: &'static str;

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        Ok(())
    }
}

type Erased = Arc<dyn Any + Send + Sync>;

#[derive(Clone, Copy)]
pub(crate) struct SettingsEntry {
    key: &'static str,
    decode: fn(Value) -> Result<Erased, String>,
    default: fn() -> Erased,
}

impl SettingsEntry {
    pub(crate) fn of<S: SettingsGroup>() -> Self {
        Self {
            key: S::KEY,
            decode: |value| {
                let settings: S = serde_json::from_value(value).map_err(|e| e.to_string())?;
                settings.validate().map_err(|errors| {
                    errors
                        .iter()
                        .map(|e| format!("{}: {}", e.field, e.message))
                        .collect::<Vec<_>>()
                        .join("; ")
                })?;
                Ok(Arc::new(settings))
            },
            default: || Arc::new(S::default()),
        }
    }
}

#[derive(Clone)]
pub struct Settings(Arc<Inner>);

struct Inner {
    entries: HashMap<&'static str, SettingsEntry>,
    values: ArcSwap<HashMap<&'static str, Erased>>,
}

impl Settings {
    pub(crate) fn new(entries: Vec<SettingsEntry>) -> anyhow::Result<Self> {
        let mut by_key = HashMap::new();
        for entry in entries {
            if by_key.insert(entry.key, entry).is_some() {
                anyhow::bail!("settings group `{}` is registered twice", entry.key);
            }
        }
        let values = by_key.values().map(|e| (e.key, (e.default)())).collect();
        Ok(Self(Arc::new(Inner {
            entries: by_key,
            values: ArcSwap::from_pointee(values),
        })))
    }

    /// The current value of a group; its defaults if nothing is stored.
    pub fn get<S: SettingsGroup>(&self) -> Arc<S> {
        let current = self.0.values.load().get(S::KEY).cloned();
        match current.map(Arc::downcast::<S>) {
            Some(Ok(settings)) => settings,
            _ => {
                warn!(key = S::KEY, "settings group read but never registered");
                Arc::new(S::default())
            }
        }
    }

    /// Validates, stores and broadcasts a new value for a group.
    pub async fn update<S: SettingsGroup>(&self, db: &Db, value: S) -> una_core::Result<()> {
        if !self.0.entries.contains_key(S::KEY) {
            return Err(Error::not_found("settings group"));
        }
        value.validate().map_err(Error::Invalid)?;
        let json = serde_json::to_value(&value).map_err(anyhow::Error::from)?;

        let mut tx = db.rw().begin().await?;
        sqlx::query!(
            "INSERT INTO settings (key, value) VALUES ($1, $2)
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
            S::KEY,
            json,
        )
        .execute(&mut *tx)
        .await?;
        listener::notify_change(
            &mut tx,
            &format!("{}{}", listener::SETTINGS_CHANGED, S::KEY),
        )
        .await?;
        tx.commit().await?;

        self.store(S::KEY, Arc::new(value));
        Ok(())
    }

    /// Replaces the snapshot with what is stored, falling back to defaults.
    pub(crate) async fn load_all(&self, db: &Db) -> anyhow::Result<()> {
        let keys: Vec<String> = self.0.entries.keys().map(|k| (*k).to_owned()).collect();
        let rows = sqlx::query!("SELECT key, value FROM settings WHERE key = ANY($1)", &keys)
            .fetch_all(db.rw())
            .await?;
        let mut values: HashMap<&'static str, Erased> = self
            .0
            .entries
            .values()
            .map(|e| (e.key, (e.default)()))
            .collect();
        for row in rows {
            if let Some(entry) = self.0.entries.get(row.key.as_str())
                && let Some(value) = decode(entry, row.value)
            {
                values.insert(entry.key, value);
            }
        }
        self.0.values.store(Arc::new(values));
        Ok(())
    }

    pub(crate) async fn reload(&self, db: &Db, key: &str) -> anyhow::Result<()> {
        let Some(entry) = self.0.entries.get(key).copied() else {
            return Ok(());
        };
        let stored = sqlx::query_scalar!("SELECT value FROM settings WHERE key = $1", key)
            .fetch_optional(db.rw())
            .await?;
        let value = stored
            .and_then(|v| decode(&entry, v))
            .unwrap_or_else(|| (entry.default)());
        self.store(entry.key, value);
        Ok(())
    }

    fn store(&self, key: &'static str, value: Erased) {
        self.0.values.rcu(|current| {
            let mut next = HashMap::clone(current);
            next.insert(key, value.clone());
            next
        });
    }
}

fn decode(entry: &SettingsEntry, value: Value) -> Option<Erased> {
    match (entry.decode)(value) {
        Ok(v) => Some(v),
        Err(e) => {
            error!(
                key = entry.key,
                error = e,
                "stored settings are invalid; using defaults"
            );
            None
        }
    }
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("groups", &self.0.entries.keys())
            .finish()
    }
}
