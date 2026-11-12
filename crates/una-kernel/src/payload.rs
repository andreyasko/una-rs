//! Payloads that go by a name: a notification's `data` by its `kind`, a
//! sync change's `data` by its `type`. A module declares each with the type
//! it sends, so the API document can describe the pair as a union clients
//! switch on, instead of "any JSON".

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

/// One named payload: what `kind` carries.
#[derive(Clone)]
pub struct PayloadSpec {
    pub kind: &'static str,
    pub description: &'static str,
    pub(crate) module: &'static str,
    name: fn() -> String,
    schemas: fn() -> Vec<(String, Value)>,
    check: fn(&Value) -> Result<(), String>,
}

impl PayloadSpec {
    /// A payload written as JSON and checked against `T` before it's kept.
    pub fn new<T: ToSchema + DeserializeOwned>(
        kind: &'static str,
        description: &'static str,
    ) -> Self {
        Self {
            check: |value| {
                serde_json::from_value::<T>(value.clone())
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
            ..Self::of::<T>(kind, description)
        }
    }

    /// A payload that is always built from `T` itself, so needs no check.
    pub fn of<T: ToSchema>(kind: &'static str, description: &'static str) -> Self {
        Self {
            kind,
            description,
            module: "",
            name: || T::name().into_owned(),
            schemas: || {
                let mut all = vec![(T::name().into_owned(), T::schema())];
                T::schemas(&mut all);
                all.into_iter()
                    .map(|(name, schema)| (name, serde_json::to_value(schema).unwrap_or_default()))
                    .collect()
            },
            check: |_| Ok(()),
        }
    }

    pub fn module(&self) -> &'static str {
        self.module
    }

    /// The payload type's name in the API document.
    pub fn schema_name(&self) -> String {
        (self.name)()
    }

    /// The payload type's schema and those it refers to, by name.
    pub fn schemas(&self) -> Vec<(String, Value)> {
        (self.schemas)()
    }

    /// Why `value` isn't this payload, if it isn't.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        (self.check)(value)
    }
}

impl std::fmt::Debug for PayloadSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PayloadSpec")
            .field("kind", &self.kind)
            .finish()
    }
}

/// A payload with nothing in it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NoData {}
