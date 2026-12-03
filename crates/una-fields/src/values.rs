//! Checking what a profile write sends for its fields, and saving it in
//! the write's transaction: a fixed number of statements whatever the
//! number of fields.

use std::collections::HashSet;
use std::sync::Arc;

use axum::http::StatusCode;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use futures::future::BoxFuture;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use una_acl::Acl;
use una_core::{Error, FieldError, Id};
use una_identity::{
    FieldAudience, FieldFilter, FieldInput, FieldValue, FieldsForm, FieldsSave, FieldsWrite,
    FilterRequest, ProfileFieldsHook,
};
use una_kernel::AppState;
use una_kernel::http::{ApiError, ApiResult};

use crate::defs::{
    Definitions, FieldDef, FieldDisplay, FieldForm, FieldType, MAX_CHOICES, MAX_FIELDS_PER_FORM,
    MAX_TEXT_CHARS, Snapshot,
};
use crate::permissions;

/// Sanitized HTML of a rich text value may be this long, its words
/// counting against [`MAX_TEXT_CHARS`].
const MAX_HTML_CHARS: usize = 20_000;

/// The fields module's checks, installed into identity.
pub(crate) struct Hook;

impl ProfileFieldsHook for Hook {
    fn check(
        &self,
        state: &AppState,
        write: &FieldsWrite<'_>,
        errors: &mut Vec<FieldError>,
    ) -> una_core::Result<Box<dyn FieldsSave>> {
        let snapshot = state.ext::<Definitions>().current();
        let today = state.clock().now().date_naive();
        let staff = state
            .ext::<Acl>()
            .allows(write.roles, permissions::VIEW_HIDDEN);
        let checked = check(&snapshot, write, staff, today, errors);
        if checked.chooses_audience {
            state
                .ext::<Acl>()
                .check(write.roles, permissions::SET_PRIVACY)?;
        }
        Ok(Box::new(checked.save))
    }

    fn forget<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        profiles: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<()>> {
        Box::pin(forget(conn, profiles))
    }

    fn filter(&self, state: &AppState, request: &FilterRequest<'_>) -> ApiResult<FieldFilter> {
        let snapshot = state.ext::<Definitions>().current();
        crate::filter::resolve(&snapshot, request, state.clock().now().date_naive())
    }
}

struct Checked {
    save: Save,
    /// Some input sets who sees a value, which needs a permission.
    chooses_audience: bool,
}

/// `staff`: the writer holds `fields.view_hidden`, and may write fields
/// limited to roles they don't hold.
fn check(
    snapshot: &Snapshot,
    write: &FieldsWrite<'_>,
    staff: bool,
    today: NaiveDate,
    errors: &mut Vec<FieldError>,
) -> Checked {
    let save = Save {
        edit: write.form == FieldsForm::Edit,
        changes: Vec::new(),
    };
    let mut chooses_audience = false;
    if write.inputs.len() > MAX_FIELDS_PER_FORM as usize {
        errors.push(FieldError::new(
            "fields",
            "too_many",
            format!("Send at most {MAX_FIELDS_PER_FORM} fields."),
        ));
        return Checked {
            save,
            chooses_audience,
        };
    }
    let form = FieldForm::of(write.kind);
    let display = match write.form {
        FieldsForm::Signup => FieldDisplay::Signup,
        FieldsForm::Edit => FieldDisplay::Edit,
    };
    let mut seen = HashSet::new();
    let mut found = Found {
        save,
        given: HashSet::new(),
        refused: HashSet::new(),
    };
    for (i, input) in write.inputs.iter().enumerate() {
        let Some(def) = form.and_then(|form| snapshot.field(form, &input.field)) else {
            errors.push(FieldError::new(
                format!("fields[{i}].field"),
                "unknown_field",
                "This kind of profile has no such field.",
            ));
            continue;
        };
        if !seen.insert(def.id) {
            errors.push(FieldError::new(
                format!("fields[{i}].field"),
                "duplicate",
                "Send each field once.",
            ));
            continue;
        }
        let path = format!("fields.{}", def.name);
        // A field limited to roles the writer doesn't hold isn't in their
        // form, the profile's owner's included.
        if !def.shown_in(display) || !(staff || def.open_to(write.roles)) {
            errors.push(FieldError::new(
                &path,
                "not_in_form",
                "This form doesn't show the field.",
            ));
            found.refused.insert(def.id);
            continue;
        }
        if input.audience.is_some() {
            if def.audience_choosable {
                chooses_audience = true;
            } else {
                errors.push(FieldError::new(
                    format!("{path}.audience"),
                    "audience_fixed",
                    "Who sees this field is set by the site.",
                ));
                found.refused.insert(def.id);
                continue;
            }
        }
        check_input_value(snapshot, def, input, today, &path, &mut found, errors);
    }
    require_signup_fields(snapshot, write, form, staff, &found, errors);
    Checked {
        save: found.save,
        chooses_audience,
    }
}

/// What checking a write's inputs has found so far.
struct Found {
    save: Save,
    /// Fields with a value, and fields already answered with a problem, for
    /// the required ones a sign-up leaves out.
    given: HashSet<Id>,
    refused: HashSet<Id>,
}

/// Checks an input's value, and adds the change it makes.
fn check_input_value(
    snapshot: &Snapshot,
    def: &Arc<FieldDef>,
    input: &FieldInput,
    today: NaiveDate,
    path: &str,
    found: &mut Found,
    errors: &mut Vec<FieldError>,
) {
    let value = match &input.value {
        // Only the audience changes, on a value already there.
        None => {
            if let Some(audience) = input.audience {
                found.save.changes.push(Change::Audience {
                    def: Arc::clone(def),
                    audience,
                });
            }
            return;
        }
        Some(None) => None,
        Some(Some(value)) => match stored(snapshot, def, value, today) {
            Ok(stored) => stored,
            Err(problem) => {
                errors.push(FieldError::new(path, problem.code, problem.message));
                found.refused.insert(def.id);
                return;
            }
        },
    };
    match value {
        Some(stored) => {
            found.given.insert(def.id);
            found.save.changes.push(Change::Set {
                def: Arc::clone(def),
                stored,
                audience: input.audience,
            });
        }
        None if def.required => {
            errors.push(FieldError::new(path, "required", "Give a value."));
            found.refused.insert(def.id);
        }
        None => found.save.changes.push(Change::Clear { field_id: def.id }),
    }
}

fn require_signup_fields(
    snapshot: &Snapshot,
    write: &FieldsWrite<'_>,
    form: Option<FieldForm>,
    staff: bool,
    found: &Found,
    errors: &mut Vec<FieldError>,
) {
    // A new profile has nothing to keep, so every required field it shows
    // must come with it; an edit only may not clear one.
    if write.form == FieldsForm::Signup
        && let Some(form) = form
    {
        for def in snapshot.fields(form) {
            if def.required
                && def.shown_in(FieldDisplay::Signup)
                && (staff || def.open_to(write.roles))
                && !found.given.contains(&def.id)
                && !found.refused.contains(&def.id)
            {
                errors.push(FieldError::new(
                    format!("fields.{}", def.name),
                    "required",
                    "Give a value.",
                ));
            }
        }
    }
}

struct Problem {
    code: &'static str,
    message: String,
}

fn problem(code: &'static str, message: impl Into<String>) -> Problem {
    Problem {
        code,
        message: message.into(),
    }
}

/// One stored value, in the column its type uses.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    Number(f64),
    Date(NaiveDate),
    Time(DateTime<Utc>),
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stored {
    /// In order: a multi-choice value's choices, a range's low end first.
    pub cells: Vec<Cell>,
    /// The digest of the value as it is compared with other profiles', for
    /// fields no two may share. A digest has one length whatever the value's,
    /// so a long value can't outgrow the key that refuses a second one.
    pub unique: Option<Vec<u8>>,
}

/// What `field_unique_values` keeps of a normalized value.
fn digest(key: &str) -> Vec<u8> {
    Sha256::digest(key.as_bytes()).to_vec()
}

/// A value checked as a profile write checks it, for values that come
/// from elsewhere (the importer): the cells to store, `None` for an empty
/// one, or the problem `code` a write would answer, so nothing is kept
/// that a write would refuse.
pub fn check_value(
    snapshot: &Snapshot,
    def: &FieldDef,
    value: &FieldValue,
    today: NaiveDate,
) -> Result<Option<Stored>, &'static str> {
    stored(snapshot, def, value, today).map_err(|p| p.code)
}

/// A value as stored, `None` for an empty one (blank text, no choices),
/// which clears the field, or why it can't be.
fn stored(
    snapshot: &Snapshot,
    def: &FieldDef,
    value: &FieldValue,
    today: NaiveDate,
) -> Result<Option<Stored>, Problem> {
    if value.type_name() != def.field_type.as_str() {
        return Err(problem(
            "wrong_type",
            format!("The field takes a `{}` value.", def.field_type.as_str()),
        ));
    }
    let rules = &def.rules;
    let cells = match value {
        FieldValue::Text { value } | FieldValue::Textarea { value } => return text(def, value),
        FieldValue::RichText { value_html } => {
            let rich = una_content::html::sanitize(value_html);
            if rich.text.trim().is_empty() {
                return Ok(None);
            }
            lengths(rules, rich.text.trim().chars().count())?;
            if rich.html.chars().count() > MAX_HTML_CHARS {
                return Err(problem(
                    "too_long",
                    format!("Use at most {MAX_HTML_CHARS} characters of HTML."),
                ));
            }
            Stored {
                cells: vec![Cell::Text(rich.html)],
                unique: None,
            }
        }
        FieldValue::Number { value } => {
            number(rules, *value)?;
            // One spelling for each number: 0 and -0 are the same value.
            let value = if *value == 0.0 { 0.0 } else { *value };
            single(def, Cell::Number(value), value.to_string())
        }
        FieldValue::Date { value } => {
            plausible_year(value.year())?;
            age(rules, *value, today)?;
            single(def, Cell::Date(*value), value.to_string())
        }
        FieldValue::Datetime { value } => {
            plausible_year(value.year())?;
            Stored {
                cells: vec![Cell::Time(*value)],
                unique: None,
            }
        }
        FieldValue::Boolean { value } => Stored {
            cells: vec![Cell::Bool(*value)],
            unique: None,
        },
        FieldValue::Select { value } | FieldValue::Radio { value } => {
            choice(snapshot, def, value)?;
            single(def, Cell::Text(value.clone()), value.clone())
        }
        FieldValue::MultiSelect { values } | FieldValue::Checkboxes { values } => {
            return choices(snapshot, def, values);
        }
        FieldValue::Range { min, max } => {
            number(rules, *min)?;
            number(rules, *max)?;
            if min > max {
                return Err(problem(
                    "min_above_max",
                    "The low end is above the high end.",
                ));
            }
            Stored {
                cells: vec![Cell::Number(*min), Cell::Number(*max)],
                unique: None,
            }
        }
    };
    Ok(Some(cells))
}

/// A value of one cell, keyed for a unique field by `key`.
fn single(def: &FieldDef, cell: Cell, key: String) -> Stored {
    Stored {
        cells: vec![cell],
        unique: def.unique.then(|| digest(&key)),
    }
}

fn text(def: &FieldDef, value: &str) -> Result<Option<Stored>, Problem> {
    let rules = &def.rules;
    let text = value.trim();
    if text.is_empty() {
        return Ok(None);
    }
    // One line holds no line breaks of any kind, Unicode's line and
    // paragraph separators included; several lines may, and tabs.
    let lines = def.field_type == FieldType::Textarea;
    let allowed = |c: char| match c {
        '\n' | '\r' | '\t' => lines,
        '\u{2028}' | '\u{2029}' => lines,
        c => !c.is_control(),
    };
    if !text.chars().all(allowed) {
        return Err(problem("invalid_characters", "Use no control characters."));
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    lengths(rules, text.chars().count())?;
    if let Some(pattern) = &def.pattern
        && !pattern.is_match(&text)
    {
        return Err(problem("pattern_mismatch", "The value has the wrong form."));
    }
    let key = text.to_lowercase();
    Ok(Some(single(def, Cell::Text(text), key)))
}

fn choices(
    snapshot: &Snapshot,
    def: &FieldDef,
    values: &[String],
) -> Result<Option<Stored>, Problem> {
    let rules = &def.rules;
    if values.is_empty() {
        return Ok(None);
    }
    if values.len() > MAX_CHOICES {
        return Err(problem(
            "too_many",
            format!("Choose at most {MAX_CHOICES}."),
        ));
    }
    let mut chosen = HashSet::new();
    for value in values {
        choice(snapshot, def, value)?;
        if !chosen.insert(value.as_str()) {
            return Err(problem("duplicate_choice", "Choose each value once."));
        }
    }
    if rules.min_choices.is_some_and(|n| values.len() < n as usize) {
        return Err(problem("too_few", "Choose more values."));
    }
    if rules.max_choices.is_some_and(|n| values.len() > n as usize) {
        return Err(problem("too_many", "Choose fewer values."));
    }
    Ok(Some(Stored {
        cells: values.iter().cloned().map(Cell::Text).collect(),
        unique: None,
    }))
}

fn lengths(rules: &crate::defs::FieldRules, chars: usize) -> Result<(), Problem> {
    let max = rules
        .max_length
        .map_or(MAX_TEXT_CHARS, |n| (n as usize).min(MAX_TEXT_CHARS));
    if chars > max {
        return Err(problem(
            "too_long",
            format!("Use at most {max} characters."),
        ));
    }
    if let Some(min) = rules.min_length
        && chars < min as usize
    {
        return Err(problem(
            "too_short",
            format!("Use at least {min} characters."),
        ));
    }
    Ok(())
}

fn number(rules: &crate::defs::FieldRules, value: f64) -> Result<(), Problem> {
    if !value.is_finite() {
        return Err(problem("out_of_range", "Give a finite number."));
    }
    if rules.integer && value.fract() != 0.0 {
        return Err(problem("not_integer", "Give a whole number."));
    }
    if rules.min.is_some_and(|min| value < min) || rules.max.is_some_and(|max| value > max) {
        return Err(problem("out_of_range", "The number is out of range."));
    }
    Ok(())
}

/// Dates far outside a lifetime are typing mistakes, and some can't be
/// stored at all.
fn plausible_year(year: i32) -> Result<(), Problem> {
    if (1..=9999).contains(&year) {
        Ok(())
    } else {
        Err(problem("out_of_range", "Give a year from 1 to 9999."))
    }
}

/// UNA's age check (`date_range`, the birthday's 18 to 99): the age in
/// whole years on the server's today, both ends included.
fn age(rules: &crate::defs::FieldRules, born: NaiveDate, today: NaiveDate) -> Result<(), Problem> {
    if rules.min_age.is_none() && rules.max_age.is_none() {
        return Ok(());
    }
    let years = today.years_since(born).map(i64::from).unwrap_or(-1);
    let low = rules.min_age.map_or(0, i64::from);
    let high = rules.max_age.map_or(i64::MAX, i64::from);
    if years < low || years > high {
        let range = match (rules.min_age, rules.max_age) {
            (Some(min), Some(max)) => format!("from {min} to {max}"),
            (Some(min), None) => format!("at least {min}"),
            (None, Some(max)) => format!("at most {max}"),
            (None, None) => unreachable!("one is set"),
        };
        return Err(problem(
            "age_out_of_range",
            format!("The age must be {range}."),
        ));
    }
    Ok(())
}

fn choice(snapshot: &Snapshot, def: &FieldDef, value: &str) -> Result<(), Problem> {
    let listed = def
        .list
        .as_deref()
        .and_then(|key| snapshot.list(key))
        .is_some_and(|list| list.contains(value));
    if listed {
        Ok(())
    } else {
        Err(problem("not_a_choice", "Choose one of the field's values."))
    }
}

enum Change {
    Set {
        def: Arc<FieldDef>,
        stored: Stored,
        /// The one the writer chose; otherwise the value keeps its own, or
        /// a new one gets the field's default. Where the owner may not
        /// choose, it is always the field's default.
        audience: Option<FieldAudience>,
    },
    Clear {
        field_id: Id,
    },
    /// Who sees a value already there, which stays as it is. A field with
    /// no value has no audience to keep, so the write is refused for it.
    Audience {
        def: Arc<FieldDef>,
        audience: FieldAudience,
    },
}

/// The checked changes of one write.
struct Save {
    /// The profile exists and may have values to keep audiences from.
    edit: bool,
    changes: Vec<Change>,
}

/// The rows of `profile_field_values` to insert, as one array per column.
#[derive(Default)]
struct Rows {
    field: Vec<i64>,
    ord: Vec<i16>,
    t: Vec<Option<String>>,
    n: Vec<Option<f64>>,
    d: Vec<Option<NaiveDate>>,
    ts: Vec<Option<DateTime<Utc>>>,
    b: Vec<Option<bool>>,
    audience: Vec<String>,
}

impl Rows {
    fn push(&mut self, field: Id, ord: usize, cell: &Cell, audience: FieldAudience) {
        self.field.push(field.get());
        // At most MAX_CHOICES cells, which fits.
        self.ord.push(i16::try_from(ord).unwrap_or(i16::MAX));
        let (mut t, mut n, mut d, mut ts, mut b) = (None, None, None, None, None);
        match cell {
            Cell::Text(text) => t = Some(text.clone()),
            Cell::Number(number) => n = Some(*number),
            Cell::Date(date) => d = Some(*date),
            Cell::Time(time) => ts = Some(*time),
            Cell::Bool(bool) => b = Some(*bool),
        }
        self.t.push(t);
        self.n.push(n);
        self.d.push(d);
        self.ts.push(ts);
        self.b.push(b);
        self.audience.push(audience.as_str().to_owned());
    }
}

impl FieldsSave for Save {
    fn save<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        profile_id: Id,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(self.write(conn, profile_id))
    }
}

impl Save {
    async fn write(&self, conn: &mut PgConnection, profile_id: Id) -> ApiResult<()> {
        if self.changes.is_empty() {
            return Ok(());
        }
        let profile = profile_id.get();

        let kept = self.kept_audiences(&mut *conn, profile).await?;

        let mut plan = self.plan(&kept);
        // Claims are taken in one order everywhere, so two writes that want
        // each other's values wait for one another instead of deadlocking.
        plan.claims
            .sort_unstable_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let claim_field: Vec<i64> = plan.claims.iter().map(|c| c.0).collect();
        let claim_digest: Vec<Vec<u8>> = plan.claims.iter().map(|c| c.1.clone()).collect();

        replace_values(&mut *conn, profile, &plan, &claim_field, &claim_digest).await?;
        self.set_audiences(&mut *conn, profile, &plan).await?;
        claim(
            &mut *conn,
            profile,
            &plan.claims,
            &claim_field,
            &claim_digest,
        )
        .await?;
        Ok(())
    }

    /// The audiences chosen for values about to be replaced, by field.
    async fn kept_audiences(
        &self,
        conn: &mut PgConnection,
        profile: i64,
    ) -> ApiResult<Vec<(i64, String)>> {
        // The audiences of values being replaced without one chosen, where
        // their owner may choose; elsewhere the field's default applies.
        let keep: Vec<i64> = self
            .changes
            .iter()
            .filter_map(|c| match c {
                Change::Set {
                    def,
                    audience: None,
                    ..
                } if self.edit && def.audience_choosable => Some(def.id.get()),
                _ => None,
            })
            .collect();
        Ok(if keep.is_empty() {
            Vec::new()
        } else {
            sqlx::query!(
                r#"SELECT DISTINCT ON (field_id) field_id, audience::text AS "audience!"
                   FROM profile_field_values
                   WHERE profile_id = $1 AND field_id = ANY($2)
                   ORDER BY field_id, ord"#,
                profile,
                &keep,
            )
            .fetch_all(&mut *conn)
            .await
            .map_err(database)?
            .into_iter()
            .map(|r| (r.field_id, r.audience))
            .collect()
        })
    }

    /// What the changes delete, insert, claim and set the audience of.
    fn plan(&self, kept: &[(i64, String)]) -> Plan<'_> {
        let mut replaced = Vec::new();
        let mut rows = Rows::default();
        let mut claims: Vec<(i64, Vec<u8>, &str)> = Vec::new();
        let (mut audience_field, mut audience_value) = (Vec::new(), Vec::new());
        for change in &self.changes {
            match change {
                Change::Set {
                    def,
                    stored,
                    audience,
                } => {
                    replaced.push(def.id.get());
                    let audience = if def.audience_choosable {
                        audience
                            .or_else(|| {
                                kept.iter()
                                    .find(|(id, _)| *id == def.id.get())
                                    .and_then(|(_, a)| FieldAudience::parse(a))
                            })
                            .unwrap_or(def.audience_default)
                    } else {
                        def.audience_default
                    };
                    for (ord, cell) in stored.cells.iter().enumerate() {
                        rows.push(def.id, ord, cell, audience);
                    }
                    if let Some(digest) = &stored.unique {
                        claims.push((def.id.get(), digest.clone(), def.name.as_str()));
                    }
                }
                Change::Clear { field_id } => replaced.push(field_id.get()),
                Change::Audience { def, audience } => {
                    audience_field.push(def.id.get());
                    audience_value.push(audience.as_str().to_owned());
                }
            }
        }
        Plan {
            replaced,
            rows,
            claims,
            audience_field,
            audience_value,
        }
    }

    /// Sets the audiences chosen alone, refusing one for a field with no value.
    async fn set_audiences(
        &self,
        conn: &mut PgConnection,
        profile: i64,
        plan: &Plan<'_>,
    ) -> ApiResult<()> {
        if !plan.audience_field.is_empty() {
            let updated = sqlx::query_scalar!(
                "UPDATE profile_field_values v SET audience = u.a::audience
                 FROM UNNEST($2::bigint[], $3::text[]) AS u(f, a)
                 WHERE v.profile_id = $1 AND v.field_id = u.f
                 RETURNING v.field_id",
                profile,
                &plan.audience_field,
                &plan.audience_value,
            )
            .fetch_all(&mut *conn)
            .await
            .map_err(database)?;
            // An audience alone, for a field with no value (a new profile's,
            // or one cleared or never given): there is nothing for it to
            // apply to, and keeping it without a value would leave a choice
            // no one can see. Refused rather than dropped.
            let unset: Vec<FieldError> = self
                .changes
                .iter()
                .filter_map(|c| match c {
                    Change::Audience { def, .. } if !updated.contains(&def.id.get()) => {
                        Some(FieldError::new(
                            format!("fields.{}.audience", def.name),
                            "no_value",
                            "Give the field a value to choose who sees it.",
                        ))
                    }
                    _ => None,
                })
                .collect();
            if !unset.is_empty() {
                return Err(Error::Invalid(unset).into());
            }
        }
        Ok(())
    }
}

/// What one write deletes, inserts, claims and sets the audience of.
struct Plan<'s> {
    replaced: Vec<i64>,
    rows: Rows,
    /// Unique values wanted: the field, the digest and its name.
    claims: Vec<(i64, Vec<u8>, &'s str)>,
    audience_field: Vec<i64>,
    audience_value: Vec<String>,
}

/// Locks the claims involved, then replaces the values.
async fn replace_values(
    conn: &mut PgConnection,
    profile: i64,
    plan: &Plan<'_>,
    claim_field: &[i64],
    claim_digest: &[Vec<u8>],
) -> ApiResult<()> {
    if !plan.claims.is_empty() {
        // Every claim row this write will delete or wants, locked in
        // that order before any is changed.
        sqlx::query!(
            "SELECT 1 AS locked FROM field_unique_values
                 WHERE (profile_id = $1 AND field_id = ANY($2))
                    OR (field_id, digest) IN (SELECT f, d FROM UNNEST($3::bigint[], $4::bytea[]) AS u(f, d))
                 ORDER BY field_id, digest
                 FOR UPDATE",
            profile,
            &plan.replaced,
            claim_field,
            claim_digest,
        )
        .fetch_all(&mut *conn)
        .await
        .map_err(database)?;
    }
    if !plan.replaced.is_empty() {
        sqlx::query!(
            "DELETE FROM profile_field_values WHERE profile_id = $1 AND field_id = ANY($2)",
            profile,
            &plan.replaced,
        )
        .execute(&mut *conn)
        .await
        .map_err(database)?;
        // Whatever the field says now: one that was unique when the
        // value was claimed may not be any more.
        sqlx::query!(
            "DELETE FROM field_unique_values WHERE profile_id = $1 AND field_id = ANY($2)",
            profile,
            &plan.replaced,
        )
        .execute(&mut *conn)
        .await
        .map_err(database)?;
    }
    if !plan.rows.field.is_empty() {
        sqlx::query!(
            "INSERT INTO profile_field_values (profile_id, field_id, ord, t, n, d, ts, b, audience)
                 SELECT $1, f, o, t, n, d, ts, b, a::audience
                 FROM UNNEST($2::bigint[], $3::smallint[], $4::text[], $5::float8[], $6::date[],
                             $7::timestamptz[], $8::bool[], $9::text[])
                      AS u(f, o, t, n, d, ts, b, a)",
            profile,
            &plan.rows.field,
            &plan.rows.ord,
            &plan.rows.t as &[Option<String>],
            &plan.rows.n as &[Option<f64>],
            &plan.rows.d as &[Option<NaiveDate>],
            &plan.rows.ts as &[Option<DateTime<Utc>>],
            &plan.rows.b as &[Option<bool>],
            &plan.rows.audience,
        )
        .execute(&mut *conn)
        .await
        .map_err(database)?;
    }
    Ok(())
}

/// Takes the unique values claimed, refusing those another profile holds.
async fn claim(
    conn: &mut PgConnection,
    profile: i64,
    claims: &[(i64, Vec<u8>, &str)],
    claim_field: &[i64],
    claim_digest: &[Vec<u8>],
) -> ApiResult<()> {
    if !claims.is_empty() {
        // A value another profile holds is skipped rather than raising
        // a unique violation, which would abort the transaction; one
        // being written by a concurrent transaction waits for it. They
        // are inserted in the order they were locked.
        let claimed = sqlx::query_scalar!(
            "INSERT INTO field_unique_values (field_id, digest, profile_id)
                 SELECT f, d, $1 FROM UNNEST($2::bigint[], $3::bytea[]) WITH ORDINALITY AS u(f, d, i)
                 ORDER BY i
                 ON CONFLICT DO NOTHING
                 RETURNING field_id",
            profile,
            claim_field,
            claim_digest,
        )
        .fetch_all(&mut *conn)
        .await
        .map_err(database)?;
        let taken: Vec<FieldError> = claims
            .iter()
            .filter(|(id, _, _)| !claimed.contains(id))
            .map(|(_, _, name)| {
                FieldError::new(
                    format!("fields.{name}"),
                    "taken",
                    "Another profile has this value.",
                )
            })
            .collect();
        if !taken.is_empty() {
            return Err(ApiError::new(StatusCode::CONFLICT, "field_value_taken").with_errors(taken));
        }
    }
    Ok(())
}

/// Removes the values and claims of profiles whose account is deleted.
pub(crate) async fn forget(conn: &mut PgConnection, profiles: &[Id]) -> una_core::Result<()> {
    let profiles: Vec<i64> = profiles.iter().map(|id| id.get()).collect();
    sqlx::query!(
        "DELETE FROM profile_field_values WHERE profile_id = ANY($1)",
        &profiles,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM field_unique_values WHERE profile_id = ANY($1)",
        &profiles,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A database error, where a deadlock the claims' order didn't prevent
/// is a moment's contention the same request may get past, not a fault.
fn database(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("40P01") => {
            tracing::warn!("profile fields: deadlock while saving, answered as retryable");
            Error::Unavailable {
                reason: "contended",
            }
        }
        // A field deleted and purged between the checks and the save: the
        // write named a field the form no longer has.
        sqlx::Error::Database(db) if db.code().as_deref() == Some("23503") => {
            Error::Invalid(vec![FieldError::new(
                "fields",
                "unknown_field",
                "A field was deleted while this was saved; load the form again.",
            )])
        }
        _ => e.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_count_whole_years_on_today() {
        let rules = crate::defs::FieldRules {
            min_age: Some(18),
            max_age: Some(99),
            ..Default::default()
        };
        let today = NaiveDate::from_ymd_opt(2026, 11, 16).unwrap();
        let ok = |y, m, d| age(&rules, NaiveDate::from_ymd_opt(y, m, d).unwrap(), today).is_ok();
        assert!(ok(2008, 11, 16), "eighteen today");
        assert!(!ok(2008, 11, 17), "eighteen tomorrow");
        assert!(ok(1926, 11, 17), "ninety-nine until tomorrow");
        assert!(!ok(1926, 11, 16), "a hundred today");
        assert!(!ok(2030, 1, 1), "not born yet");
    }

    #[derive(Debug)]
    struct Fake(&'static str);

    impl std::fmt::Display for Fake {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "SQLSTATE {}", self.0)
        }
    }

    impl std::error::Error for Fake {}

    impl sqlx::error::DatabaseError for Fake {
        fn message(&self) -> &str {
            "fake"
        }
        fn code(&self) -> Option<std::borrow::Cow<'_, str>> {
            Some(self.0.into())
        }
        fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
            self
        }
        fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
            self
        }
        fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync + 'static> {
            self
        }
        fn kind(&self) -> sqlx::error::ErrorKind {
            sqlx::error::ErrorKind::Other
        }
    }

    /// A deadlock is answered as a moment's contention to retry; any other
    /// database error is still a fault.
    #[test]
    fn a_deadlock_is_retryable() {
        let deadlock = database(sqlx::Error::Database(Box::new(Fake("40P01"))));
        assert!(matches!(
            deadlock,
            Error::Unavailable {
                reason: "contended"
            }
        ));
        let other = database(sqlx::Error::Database(Box::new(Fake("23505"))));
        assert!(matches!(other, Error::Internal(_)));
        // A field purged meanwhile is the writer's to fix, not a fault.
        let gone = database(sqlx::Error::Database(Box::new(Fake("23503"))));
        assert!(
            matches!(&gone, Error::Invalid(errors) if errors[0].code == "unknown_field"),
            "{gone:?}"
        );
    }
}
