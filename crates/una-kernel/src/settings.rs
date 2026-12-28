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
use sqlx::PgConnection;
use tracing::{error, warn};
use una_core::{Error, FieldError};
use una_db::Db;

use crate::listener;

pub trait SettingsGroup:
    Serialize + DeserializeOwned + Default + utoipa::ToSchema + Send + Sync + 'static
{
    /// Storage key, normally the owning module's name.
    const KEY: &'static str;

    /// The part of Studio (a `studio.*` permission) whose app changes this
    /// group, besides `studio.configuration`, Studio's settings app, which
    /// changes every group: `studio.appearance` for the designer's,
    /// `studio.content` for a content module's. `None` for configuration
    /// alone.
    const STUDIO: Option<&'static str> = None;

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        Ok(())
    }
}

type Erased = Arc<dyn Any + Send + Sync>;

pub(crate) enum DecodeError {
    Malformed(String),
    Invalid(Vec<FieldError>),
}

impl DecodeError {
    fn describe(&self) -> String {
        match self {
            Self::Malformed(e) => e.clone(),
            Self::Invalid(errors) => errors
                .iter()
                .map(|e| format!("{}: {}", e.field, e.message))
                .collect::<Vec<_>>()
                .join("; "),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SettingsEntry {
    pub(crate) key: &'static str,
    module: &'static str,
    studio: Option<&'static str>,
    decode: fn(Value) -> Result<(Erased, Value), DecodeError>,
    default: fn() -> Erased,
    encode: fn(&Erased) -> Value,
    schema: fn() -> Value,
}

impl SettingsEntry {
    pub(crate) fn of<S: SettingsGroup>(module: &'static str) -> Self {
        Self {
            key: S::KEY,
            module,
            studio: S::STUDIO,
            decode: |value| {
                let settings: S = serde_json::from_value(value)
                    .map_err(|e| DecodeError::Malformed(e.to_string()))?;
                settings.validate().map_err(DecodeError::Invalid)?;
                // Normalized: every field present, defaults filled in.
                let normalized = serde_json::to_value(&settings)
                    .map_err(|e| DecodeError::Malformed(e.to_string()))?;
                Ok((Arc::new(settings), normalized))
            },
            default: || Arc::new(S::default()),
            encode: |value| {
                value
                    .clone()
                    .downcast::<S>()
                    .ok()
                    .and_then(|s| serde_json::to_value(&*s).ok())
                    .unwrap_or(Value::Null)
            },
            // Self-contained: the types a group refers to (an enum of
            // choices, a list's items) are in its `$defs`, not only in the
            // API document, which may not describe them at all.
            schema: crate::layout::schema_of::<S>,
        }
    }
}

/// One settings group as an administrator sees it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SettingsGroupInfo {
    pub key: &'static str,
    /// The module that declares it.
    pub module: &'static str,
    /// JSON Schema of the group's value, for generating forms. It is
    /// self-contained: the types it refers to are in its `$defs`.
    pub schema: Value,
    pub value: Value,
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
        let json = serde_json::to_value(&value).map_err(anyhow::Error::from)?;
        self.update_json(db, S::KEY, json).await.map(|_| ())
    }

    /// Validates, stores and broadcasts a group's value given as JSON, as
    /// an admin API receives it. Missing fields take their defaults.
    /// Returns the normalized value.
    pub async fn update_json(&self, db: &Db, key: &str, value: Value) -> una_core::Result<Value> {
        let mut tx = db.rw().begin().await?;
        let written = self.write_json(&mut tx, key, value).await?;
        tx.commit().await?;
        Ok(written.committed())
    }

    /// [`Settings::update_json`] in the caller's transaction, for a
    /// change that something else must be written with. Every server
    /// learns of it when the transaction commits; this one has it as
    /// soon as the caller says it did ([`WrittenSettings::committed`]).
    pub async fn write_json(
        &self,
        conn: &mut PgConnection,
        key: &str,
        value: Value,
    ) -> una_core::Result<WrittenSettings> {
        let entry = *self
            .0
            .entries
            .get(key)
            .ok_or(Error::not_found("settings group"))?;
        let (typed, normalized) = (entry.decode)(value).map_err(|e| match e {
            DecodeError::Invalid(errors) => Error::Invalid(errors),
            DecodeError::Malformed(message) => Error::invalid("value", "malformed", message),
        })?;
        let stored = sqlx::query_scalar!(
            "SELECT value FROM settings WHERE key = $1 FOR UPDATE",
            entry.key
        )
        .fetch_optional(&mut *conn)
        .await?;
        sqlx::query!(
            "INSERT INTO settings (key, value) VALUES ($1, $2)
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
            entry.key,
            normalized,
        )
        .execute(&mut *conn)
        .await?;
        listener::notify_change(
            conn,
            &format!("{}{}", listener::SETTINGS_CHANGED, entry.key),
        )
        .await?;
        // What this server answered with until now counts too: a row changed
        // by hand reaches it with this save.
        let answered = self.0.values.load().get(entry.key).map(entry.encode);
        Ok(WrittenSettings {
            settings: self.clone(),
            key: entry.key,
            typed,
            changed: stored.as_ref() != Some(&normalized) || answered.as_ref() != Some(&normalized),
            normalized,
        })
    }

    /// Whether `key` is a group, and the part of Studio that changes it
    /// besides `studio.configuration` ([`SettingsGroup::STUDIO`]).
    pub fn studio_part(&self, key: &str) -> Option<Option<&'static str>> {
        self.0.entries.get(key).map(|e| e.studio)
    }

    /// `value` as the group `key` would store it: every field present,
    /// defaults filled in (`404` for no such group, `422` for a value it
    /// refuses). Nothing is written.
    pub fn normalize(&self, key: &str, value: Value) -> una_core::Result<Value> {
        let entry = self
            .0
            .entries
            .get(key)
            .ok_or(Error::not_found("settings group"))?;
        let (_, normalized) = (entry.decode)(value).map_err(|e| match e {
            DecodeError::Invalid(errors) => Error::Invalid(errors),
            DecodeError::Malformed(message) => Error::invalid("value", "malformed", message),
        })?;
        Ok(normalized)
    }

    /// Every group with its schema and current value, sorted by key.
    pub fn groups(&self) -> Vec<SettingsGroupInfo> {
        let values = self.0.values.load();
        let mut groups: Vec<SettingsGroupInfo> = self
            .0
            .entries
            .values()
            .map(|entry| SettingsGroupInfo {
                key: entry.key,
                module: entry.module,
                schema: (entry.schema)(),
                value: values
                    .get(entry.key)
                    .map_or(Value::Null, |v| (entry.encode)(v)),
            })
            .collect();
        groups.sort_by_key(|g| g.key);
        groups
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

/// A group's value written in a transaction that hasn't committed yet
/// ([`Settings::write_json`]). Dropped, as when the transaction is rolled
/// back, it changes nothing in memory.
#[must_use = "say when the transaction committed, or this server waits for the announcement"]
pub struct WrittenSettings {
    settings: Settings,
    key: &'static str,
    typed: Erased,
    changed: bool,
    normalized: Value,
}

impl WrittenSettings {
    /// Whether what is stored is another value than before, as the first
    /// one saved always is.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// The normalized value as it is stored, before the commit: what an
    /// audit row written in the same transaction records.
    pub fn value(&self) -> &Value {
        &self.normalized
    }

    /// The transaction committed: this server answers with the value
    /// from now on. Returns the normalized value.
    pub fn committed(self) -> Value {
        self.settings.store(self.key, self.typed);
        self.normalized
    }
}

fn decode(entry: &SettingsEntry, value: Value) -> Option<Erased> {
    match (entry.decode)(value) {
        Ok((v, _)) => Some(v),
        Err(e) => {
            error!(
                key = entry.key,
                error = e.describe(),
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
