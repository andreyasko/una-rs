//! A profile's own fields (gender, birthday, an admin's custom ones), as
//! the writes that make and edit profiles send them. The fields module
//! defines them, checks the values and stores them; identity only passes
//! what a write sends to the [`ProfileFieldsHook`] it installs, so a
//! profile and its fields are saved in one transaction.

use std::sync::{Arc, RwLock};

use chrono::{DateTime, NaiveDate, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::RoleSet;
use una_core::{FieldError, Id};
use una_kernel::AppState;
use una_kernel::http::ApiResult;
use utoipa::ToSchema;

use crate::model::ProfileKind;

/// One field of a profile to set, clear or change the audience of.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct FieldInput {
    /// The field's name, from `GET /profiles/fields`.
    pub field: String,
    /// The new value, of the field's type; `null` clears it. Left out, the
    /// value stays and only `audience` changes.
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<FieldValue>)]
    pub value: Option<Option<FieldValue>>,
    /// Who may see the value, where the field lets its owner choose and the
    /// writer holds `fields.set_privacy`. Left out, a value keeps the
    /// audience it had, and a new one gets the field's default.
    pub audience: Option<FieldAudience>,
}

/// A field's value, tagged with the field's type. Text is plain; a
/// `rich_text` value is HTML, sanitized before it is kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FieldValue {
    /// One line.
    Text {
        value: String,
    },
    /// Several lines.
    Textarea {
        value: String,
    },
    RichText {
        value_html: String,
    },
    Number {
        value: f64,
    },
    Date {
        value: NaiveDate,
    },
    Datetime {
        value: DateTime<Utc>,
    },
    Boolean {
        value: bool,
    },
    /// One of the list's values.
    Select {
        value: String,
    },
    /// One of the list's values.
    Radio {
        value: String,
    },
    /// Some of the list's values.
    MultiSelect {
        values: Vec<String>,
    },
    /// Some of the list's values.
    Checkboxes {
        values: Vec<String>,
    },
    /// From `min` to `max`, both included.
    Range {
        min: f64,
        max: f64,
    },
}

impl FieldValue {
    /// The type it is tagged with, as field definitions name types.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
            Self::Textarea { .. } => "textarea",
            Self::RichText { .. } => "rich_text",
            Self::Number { .. } => "number",
            Self::Date { .. } => "date",
            Self::Datetime { .. } => "datetime",
            Self::Boolean { .. } => "boolean",
            Self::Select { .. } => "select",
            Self::Radio { .. } => "radio",
            Self::MultiSelect { .. } => "multi_select",
            Self::Checkboxes { .. } => "checkboxes",
            Self::Range { .. } => "range",
        }
    }
}

/// Who may see one field's value. A profile isn't posted into a group, so
/// the content audience `context` doesn't apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FieldAudience {
    Public,
    /// Anyone signed in.
    Members,
    /// The owner's followers and friends.
    Followers,
    Friends,
    /// Only the owner.
    Private,
}

impl FieldAudience {
    /// As the database's `audience` type spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Members => "members",
            Self::Followers => "followers",
            Self::Friends => "friends",
            Self::Private => "private",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "public" => Self::Public,
            "members" => Self::Members,
            "followers" => Self::Followers,
            "friends" => Self::Friends,
            "private" => Self::Private,
            _ => return None,
        })
    }
}

/// The form a write comes from, which decides the fields it may send and
/// the ones it must.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldsForm {
    /// Signing up, or adding a profile to an account.
    Signup,
    /// Editing a profile.
    Edit,
}

/// What a write sends for a profile's fields.
#[derive(Debug, Clone, Copy)]
pub struct FieldsWrite<'a> {
    pub kind: ProfileKind,
    pub form: FieldsForm,
    /// The roles the writer acts with, for the permissions a field needs.
    pub roles: &'a RoleSet,
    pub inputs: &'a [FieldInput],
}

/// Checks and saves profile fields: installed by the fields module.
pub trait ProfileFieldsHook: Send + Sync + 'static {
    /// Checks a write before anything is written. Problems with the inputs
    /// are added to `errors`, so they are answered with the rest of the
    /// form's; `Err` refuses the write outright (a permission it needs).
    fn check(
        &self,
        state: &AppState,
        write: &FieldsWrite<'_>,
        errors: &mut Vec<FieldError>,
    ) -> una_core::Result<Box<dyn FieldsSave>>;

    /// Removes every value of these profiles and frees the unique ones they
    /// hold, in the caller's transaction: their account is being deleted.
    fn forget<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        profiles: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<()>>;
}

/// The checked values of one write, saved after the profile's row.
pub trait FieldsSave: Send + Sync {
    /// Writes them in the caller's transaction. A value another profile
    /// already has, for a field no two may share, refuses the write.
    fn save<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        profile_id: Id,
    ) -> BoxFuture<'a, ApiResult<()>>;
}

/// The hook identity passes fields to, once the fields module installs it.
#[derive(Default)]
pub struct ProfileFields(RwLock<Option<Arc<dyn ProfileFieldsHook>>>);

impl ProfileFields {
    pub fn install(&self, hook: Arc<dyn ProfileFieldsHook>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    /// Without the fields module there are no fields, so any sent is unknown.
    pub(crate) fn check(
        &self,
        state: &AppState,
        write: &FieldsWrite<'_>,
        errors: &mut Vec<FieldError>,
    ) -> una_core::Result<Box<dyn FieldsSave>> {
        let hook = self.0.read().unwrap_or_else(|e| e.into_inner()).clone();
        match hook {
            Some(hook) => hook.check(state, write, errors),
            None => {
                errors.extend(write.inputs.iter().enumerate().map(|(i, _)| {
                    FieldError::new(
                        format!("fields[{i}].field"),
                        "unknown_field",
                        "This site has no such field.",
                    )
                }));
                Ok(Box::new(NoFields))
            }
        }
    }

    /// Without the fields module no profile has values to remove.
    pub(crate) async fn forget(
        &self,
        conn: &mut PgConnection,
        profiles: &[Id],
    ) -> una_core::Result<()> {
        let hook = self.0.read().unwrap_or_else(|e| e.into_inner()).clone();
        match hook {
            Some(hook) if !profiles.is_empty() => hook.forget(conn, profiles).await,
            _ => Ok(()),
        }
    }
}

struct NoFields;

impl FieldsSave for NoFields {
    fn save<'a>(&'a self, _: &'a mut PgConnection, _: Id) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async { Ok(()) })
    }
}
