//! A profile's own fields (gender, birthday, an admin's custom ones), as
//! the writes that make and edit profiles send them. The fields module
//! defines them, checks the values and stores them; identity only passes
//! what a write sends to the [`ProfileFieldsHook`] it installs, so a
//! profile and its fields are saved in one transaction. Lists of people
//! and profile search filter by fields the same way: the hook resolves
//! the `where` conditions a client sends into a [`FieldFilter`], which
//! identity's and search's queries bind as arrays.

use std::sync::{Arc, RwLock};

use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::RoleSet;
use una_core::{FieldError, Id};
use una_kernel::AppState;
use una_kernel::http::{ApiError, ApiResult};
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

/// Whether HTML holds nothing but what an emptied editor leaves: paragraphs
/// and line breaks. Anything else may show something.
fn is_blank_html(html: &str) -> bool {
    const LEFT: [&str; 6] = ["<p>", "</p>", "<br>", "<br/>", "<br />", "&nbsp;"];
    let mut rest = html.trim_start();
    while let Some(after) = LEFT.iter().find_map(|left| rest.strip_prefix(left)) {
        rest = after.trim_start();
    }
    rest.is_empty()
}

impl FieldValue {
    /// Whether it says nothing, which clears the field as `null` does.
    pub(crate) fn is_blank(&self) -> bool {
        match self {
            Self::Text { value } | Self::Textarea { value } => value.trim().is_empty(),
            Self::RichText { value_html } => is_blank_html(value_html),
            Self::MultiSelect { values } | Self::Checkboxes { values } => values.is_empty(),
            _ => false,
        }
    }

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

/// Who may see one field's value, or a profile, and who may contact it.
/// A profile isn't posted into a group, so the content audience `context`
/// doesn't apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "audience", rename_all = "lowercase")]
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

    /// Resolves a list's `where` conditions against the fields as they are
    /// defined now, or refuses them with a `400`. Never touches the
    /// database. `request.conditions` is never empty and holds at most
    /// [`MAX_FILTERS`].
    fn filter(&self, state: &AppState, request: &FilterRequest<'_>) -> ApiResult<FieldFilter>;
}

/// Conditions one list may have.
pub const MAX_FILTERS: usize = 8;

/// What a list of profiles asks of their fields.
#[derive(Debug, Clone, Copy)]
pub struct FilterRequest<'a> {
    /// The `where` conditions as sent, `<field>:<op>:<value>`.
    pub conditions: &'a [String],
    /// The only kind of profile the list holds, whose fields alone may be
    /// named (`/people`: persons); `None` for both kinds.
    pub kind: Option<ProfileKind>,
    /// Who asks: values for members match only for someone signed in.
    pub signed_in: bool,
    pub roles: &'a RoleSet,
}

/// Which stored values of a condition's field a search may match, by
/// their `audience`, for this viewer. A value for followers, friends or
/// its owner alone never matches, for anyone: a search would reveal it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i16)]
pub enum Reach {
    /// None: the field's fixed audience is one the viewer isn't in.
    Nothing = 0,
    /// Values whose owner chose `public`.
    Public = 1,
    /// Values whose owner chose `public` or `members`.
    Members = 2,
    /// Every value: the field's fixed audience lets the viewer see them all,
    /// whatever was stored with them.
    Every = 3,
}

/// What a condition asks of one value, in the column its type uses. Bounds
/// are inclusive; a missing one is open.
#[derive(Debug, Clone, PartialEq)]
pub enum Wanted {
    Text(String),
    Number(Option<f64>, Option<f64>),
    Date(Option<NaiveDate>, Option<NaiveDate>),
    Time(Option<DateTime<Utc>>, Option<DateTime<Utc>>),
    Bool(bool),
}

/// Values one condition may have, of those the viewer may find, for the
/// queries to test only the profiles that have them. A condition with
/// more is common: profiles are walked instead, [`SCAN_LIMIT`] at most.
pub const FEW_CANDIDATES: i64 = 2_000;

/// Profiles one filtered page walks at most, matching or not, shared out
/// over its conditions (a page with two walks half as many), as each is a
/// lookup of every profile walked. A page that reaches it before it is
/// full holds the matches found, maybe none, and a `next_cursor` from
/// which the next page walks on.
pub const SCAN_LIMIT: i64 = 3_000;

/// `where` conditions resolved against the definitions, as arrays a query
/// binds and unnests: one entry per value a profile may have to meet a
/// condition, where entries of one condition (`cond`) are alternatives
/// (`any`) and every condition must hold. Empty: no filter.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FieldFilter {
    /// Conditions, numbered `0..conditions`.
    pub conditions: i32,
    /// The kind of profile whose fields the conditions name; every match is
    /// one.
    pub kind: Option<ProfileKind>,
    /// Some field's conditions contradict each other (`gender:eq:1` and
    /// `gender:eq:2`, disjoint ranges of one date): no profile matches.
    pub impossible: bool,
    pub cond: Vec<i32>,
    pub field: Vec<i64>,
    pub t: Vec<Option<String>>,
    pub n_lo: Vec<Option<f64>>,
    pub n_hi: Vec<Option<f64>>,
    pub d_lo: Vec<Option<NaiveDate>>,
    pub d_hi: Vec<Option<NaiveDate>>,
    pub ts_lo: Vec<Option<DateTime<Utc>>>,
    pub ts_hi: Vec<Option<DateTime<Utc>>>,
    pub b: Vec<Option<bool>>,
    /// [`Reach`] as a number.
    pub reach: Vec<i16>,
    /// Each condition's field, reach, and first and last entry (from 1, as
    /// SQL arrays count), for the test of a profile: one lookup of its
    /// values of the field, then only that condition's entries.
    pub cond_field: Vec<i64>,
    pub cond_reach: Vec<i16>,
    pub cond_first: Vec<i32>,
    pub cond_last: Vec<i32>,
}

impl FieldFilter {
    /// Adds a value that meets condition `cond`; conditions are numbered
    /// from 0 without gaps, and each one's values are added together.
    pub fn push(&mut self, cond: usize, field: Id, wanted: Wanted, reach: Reach) {
        let entry = i32::try_from(self.cond.len() + 1).unwrap_or(i32::MAX);
        if cond == self.cond_field.len() {
            self.cond_field.push(field.get());
            self.cond_reach.push(reach as i16);
            self.cond_first.push(entry);
            self.cond_last.push(entry);
        } else if let Some(last) = self.cond_last.last_mut() {
            *last = entry;
        }
        let cond = i32::try_from(cond).unwrap_or(i32::MAX);
        self.conditions = self.conditions.max(cond.saturating_add(1));
        self.cond.push(cond);
        self.field.push(field.get());
        let (mut t, mut n, mut d, mut ts, mut b) =
            (None, (None, None), (None, None), (None, None), None);
        match wanted {
            Wanted::Text(text) => t = Some(text),
            Wanted::Number(lo, hi) => n = (lo, hi),
            Wanted::Date(lo, hi) => d = (lo, hi),
            Wanted::Time(lo, hi) => ts = (lo, hi),
            Wanted::Bool(value) => b = Some(value),
        }
        self.t.push(t);
        self.n_lo.push(n.0);
        self.n_hi.push(n.1);
        self.d_lo.push(d.0);
        self.d_hi.push(d.1);
        self.ts_lo.push(ts.0);
        self.ts_hi.push(ts.1);
        self.b.push(b);
        self.reach.push(reach as i16);
    }

    /// Whether some condition can match no value for this viewer, or the
    /// conditions contradict each other, so no profile matches and there
    /// is nothing to ask the database.
    pub fn matches_nothing(&self) -> bool {
        self.impossible || self.reach.contains(&(Reach::Nothing as i16))
    }
}

/// A `400` for the `where` condition at `index`: the problem's `code`, and
/// the condition with a code of its own (the same, or a finer one).
pub fn filter_problem(
    code: &'static str,
    index: usize,
    detail_code: &'static str,
    message: impl Into<String>,
) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, code).with_errors(vec![FieldError::new(
        format!("where[{index}]"),
        detail_code,
        message,
    )])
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

    /// Resolves `where` conditions. None: no filter. Without the fields
    /// module there are no fields, so any condition names an unknown one.
    pub fn filter(&self, state: &AppState, request: &FilterRequest<'_>) -> ApiResult<FieldFilter> {
        if request.conditions.is_empty() {
            return Ok(FieldFilter::default());
        }
        if request.conditions.len() > MAX_FILTERS {
            return Err(filter_problem(
                "too_many_filters",
                MAX_FILTERS,
                "too_many_filters",
                format!("Give at most {MAX_FILTERS} conditions."),
            ));
        }
        let hook = self.0.read().unwrap_or_else(|e| e.into_inner()).clone();
        match hook {
            Some(hook) => hook.filter(state, request),
            None => Err(filter_problem(
                "unknown_field",
                0,
                "unknown_field",
                "This site has no profile fields.",
            )),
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
