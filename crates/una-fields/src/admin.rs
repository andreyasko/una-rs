//! The admin API for profile fields and their lists, as UNA's Studio
//! forms builder: adding a person's or an organization's fields, changing
//! them, ordering them and deleting them, and the lists choice fields draw
//! from. Labels and help lines are the site's wording of the catalog keys
//! the fields already have (`form.fields.<name>`, its `.help`, and
//! `list.<list>.<value>`), written as message overrides.
//!
//! - A field's type changes only within UNA's related types (one choice,
//!   several choices, a date): what its values mean stays the same. Values
//!   are never converted. A change between types stored alike (a dropdown
//!   and buttons) keeps them as they are; one between a date and a date
//!   and time, which are stored apart, is refused while the field has
//!   values, as is a change of list that some value isn't on.
//! - A list value someone has chosen can't be deleted, nor a list a field
//!   names: the site clears or changes those first, and nothing a profile
//!   says disappears behind an admin's back.
//! - UNA's standard fields (`module = 'identity'`) may be changed and
//!   hidden (no displays) but not deleted, and the standard lists not
//!   deleted.
//! - Deleting a field marks it deleted. Forms, reads and writes drop it at
//!   once, since they go by the definitions every server keeps, which
//!   leave it out; a job then removes its values and claims in batches and
//!   the definition last. Until it has, the name stays taken.

use std::collections::{BTreeMap, HashSet};

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_admin::NEEDS_ADMIN;
use una_core::{Error, FieldError, Id};
use una_identity::{FieldAudience, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query};
use una_kernel::i18n::{self, MessageSource};
use una_kernel::jobs::{Enqueue, Job};
use una_kernel::{AppState, SiteSettings};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::defs::{FieldDisplay, FieldForm, FieldRules, FieldType, MAX_FIELDS_PER_FORM};

/// Lists a site may have.
pub const MAX_LISTS: i64 = 200;
/// Values a list may hold. UNA's countries, seeded, are over it: a list
/// that is can't grow, but keeps what it has.
pub const MAX_LIST_VALUES: i64 = 200;
/// Characters of a label, of a field or of a list or its value.
pub const MAX_LABEL_CHARS: usize = 200;
/// Characters of a field's help line.
pub const MAX_HELP_CHARS: usize = 1_000;
/// Roles a field may be limited to.
const MAX_ROLES: usize = 16;

const NEEDS_CHANGE: &str = "`permission_denied`, `two_factor_required` or `confirmation_required`.";

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_fields, create_field))
        .routes(routes!(reorder_fields))
        .routes(routes!(get_field, update_field, delete_field))
        .routes(routes!(list_lists, create_list))
        .routes(routes!(get_list, update_list, delete_list))
        .routes(routes!(add_list_value))
        .routes(routes!(update_list_value, delete_list_value))
        .routes(routes!(reorder_list_values))
}

// ---------------------------------------------------------------------
// Fields
// ---------------------------------------------------------------------

/// A field as admins see and change it.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminField {
    pub id: Id,
    pub form: FieldForm,
    /// Fixed once the field is made.
    pub name: String,
    #[serde(rename = "type")]
    pub field_type: FieldType,
    /// The types it may change to, its own first: UNA's related types.
    pub types: Vec<FieldType>,
    /// The list a choice field draws from.
    pub list: Option<String>,
    /// What it checks; none where `rules_invalid`.
    pub rules: FieldRules,
    /// The stored rules don't decode (written by hand or by an older
    /// importer): the server leaves the field out of forms and profiles
    /// until a change sends `rules` again.
    pub rules_invalid: bool,
    pub required: bool,
    /// No two profiles may have the same value. Fixed once the field is made.
    pub unique: bool,
    /// Where it appears; none: hidden.
    pub displays: Vec<FieldDisplay>,
    /// Roles that see it, fill it in and find profiles by it, its owner
    /// included, as UNA's level limits bind every viewer; none: everyone
    /// who may see the value.
    pub visible_to: Vec<String>,
    pub audience_default: FieldAudience,
    pub audience_choosable: bool,
    pub searchable: bool,
    pub position: i32,
    /// `identity` for UNA's standard fields, `custom` for the site's own.
    pub module: String,
    /// A standard field: it may be hidden, not deleted.
    pub standard: bool,
    /// `form.fields.<name>`; the help line is `<label_key>.help`.
    pub label_key: String,
    /// The label in each language the site has, as the site shows it.
    /// A language with no words for it is left out.
    pub labels: BTreeMap<String, String>,
    /// The help line in each language, likewise.
    pub help: BTreeMap<String, String>,
}

/// A kind of profile's fields, with the languages they may be worded in.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminFields {
    /// The languages the site has taken up, its default first: those it
    /// serves and those with a row that is switched off. `labels` and
    /// `help` may be written in these. A built-in language the site never
    /// switched on isn't one of them.
    pub locales: Vec<String>,
    /// In display order, at most 100.
    pub fields: Vec<AdminField>,
}

/// `field_defs` as the API reads it.
struct DefRow {
    id: Id,
    form: String,
    name: String,
    field_type: FieldType,
    list_key: Option<String>,
    rules: serde_json::Value,
    required: bool,
    unique_values: bool,
    displays: Vec<String>,
    visible_to: Vec<String>,
    audience_default: String,
    audience_choosable: bool,
    searchable: bool,
    position: i32,
    module: String,
}

impl DefRow {
    /// The stored rules, `None` when they don't decode.
    fn rules(&self) -> Option<FieldRules> {
        serde_json::from_value(self.rules.clone()).ok()
    }

    fn audience(&self) -> FieldAudience {
        FieldAudience::parse(&self.audience_default).unwrap_or(FieldAudience::Private)
    }

    fn displays(&self) -> Vec<FieldDisplay> {
        self.displays
            .iter()
            .filter_map(|d| FieldDisplay::parse(d))
            .collect()
    }

    fn admin(self, words: &Words<'_>) -> AdminField {
        let label_key = format!("form.fields.{}", self.name);
        AdminField {
            labels: words.labels(&label_key),
            help: words.labels(&format!("{label_key}.help")),
            label_key,
            id: self.id,
            form: FieldForm::parse(&self.form).unwrap_or(FieldForm::Person),
            types: self.field_type.related(),
            rules_invalid: self.rules().is_none(),
            rules: self.rules().unwrap_or_default(),
            displays: self.displays(),
            audience_default: self.audience(),
            standard: self.module == STANDARD,
            name: self.name,
            field_type: self.field_type,
            list: self.list_key,
            required: self.required,
            unique: self.unique_values,
            visible_to: self.visible_to,
            audience_choosable: self.audience_choosable,
            searchable: self.searchable,
            position: self.position,
            module: self.module,
        }
    }
}

/// The module of the standard fields and lists.
const STANDARD: &str = "identity";
/// The module of the site's own.
const CUSTOM: &str = "custom";

/// The effective wording of keys in every language the site has, with
/// what this request just wrote over it: every server, this one too,
/// learns of an override only once it is committed and announced.
struct Words<'a> {
    state: &'a AppState,
    locales: Vec<String>,
    written: BTreeMap<(String, String), Option<String>>,
}

impl<'a> Words<'a> {
    fn new(state: &'a AppState) -> Self {
        Self {
            state,
            locales: adopted_locales(state),
            written: BTreeMap::new(),
        }
    }

    fn fields(&self, rows: Vec<DefRow>) -> AdminFields {
        AdminFields {
            locales: self.locales.clone(),
            fields: rows.into_iter().map(|r| r.admin(self)).collect(),
        }
    }

    fn labels(&self, key: &str) -> BTreeMap<String, String> {
        let i18n = self.state.i18n();
        self.locales
            .iter()
            .filter_map(|locale| {
                let text = match self.written.get(&(locale.clone(), key.to_owned())) {
                    Some(Some(written)) => Some(written.clone()),
                    Some(None) => i18n.builtin_message(locale, key).map(str::to_owned),
                    None => i18n.message(locale, key),
                };
                text.map(|t| (locale.clone(), t))
            })
            .collect()
    }
}

/// Labels a request sets (`Some`) or removes (`None`), by language.
type LabelChanges = BTreeMap<String, Option<String>>;

/// Checks label changes for `key` and adds them to `checked` with the
/// language as it is stored.
fn check_labels(
    state: &AppState,
    path: &str,
    key: &str,
    labels: &LabelChanges,
    max_chars: usize,
    checked: &mut Vec<(String, String, Option<String>)>,
    errors: &mut Vec<FieldError>,
) {
    // Only the languages the site has, by their exact tag: `en-US` is not
    // `en`, so a request can't spread one label over made-up tags, and it
    // writes at most one entry per language. One that is switched off
    // takes labels too: it is worded before it goes public.
    let served = adopted_locales(state);
    let mut seen = HashSet::new();
    for (locale, text) in labels {
        let at = format!("{path}.{locale}");
        let normalized = i18n::normalize(locale);
        let Some(served) = served.iter().find(|l| **l == normalized) else {
            errors.push(FieldError::new(
                at,
                "unserved_locale",
                "The site has no messages in that language.",
            ));
            continue;
        };
        if !seen.insert(served.clone()) {
            errors.push(FieldError::new(at, "duplicate", "Give each language once."));
            continue;
        }
        if let Some(text) = text
            && let Err(mut problems) = state.i18n().check_label(&at, served, text, max_chars)
        {
            errors.append(&mut problems);
            continue;
        }
        checked.push((served.clone(), key.to_owned(), text.clone()));
    }
}

/// The languages the site has taken up, served or switched off, its
/// default first: the ones fields are labelled in. A language the server
/// only ships a catalog for, which the site never switched on, isn't one
/// of them.
fn adopted_locales(state: &AppState) -> Vec<String> {
    let site = state.settings().get::<SiteSettings>();
    state.i18n().adopted_locales(&site.default_locale)
}

/// Stores checked label changes in the caller's transaction, and keeps
/// them for the answer.
async fn write_labels(
    conn: &mut PgConnection,
    words: &mut Words<'_>,
    changes: Vec<(String, String, Option<String>)>,
) -> una_core::Result<()> {
    for (locale, key, text) in changes {
        match &text {
            Some(text) => {
                i18n::set_message(conn, &locale, &key, text, MessageSource::Admin).await?;
            }
            None => {
                i18n::remove_message(conn, &locale, &key).await?;
            }
        }
        words.written.insert((locale, key), text);
    }
    Ok(())
}

fn label_map(labels: Option<&BTreeMap<String, String>>) -> LabelChanges {
    labels
        .into_iter()
        .flatten()
        .map(|(l, t)| (l.clone(), Some(t.clone())))
        .collect()
}

/// What a field is to be, as the checks see it before it's stored.
struct Draft {
    field_type: FieldType,
    list: Option<String>,
    /// `None`: the stored rules don't decode and the request sent none,
    /// so they are kept as they are, unchecked.
    rules: Option<FieldRules>,
    unique: bool,
    displays: Vec<FieldDisplay>,
    visible_to: Vec<String>,
}

impl Draft {
    fn check(&self, errors: &mut Vec<FieldError>) {
        if self.field_type.is_choice() && self.list.is_none() {
            errors.push(FieldError::new(
                "list",
                "required",
                "A choice field draws from a list.",
            ));
        }
        if !self.field_type.is_choice() && self.list.is_some() {
            errors.push(FieldError::new(
                "list",
                "not_a_choice_field",
                "Only choice fields have a list.",
            ));
        }
        if let Some(Err(message)) = self.rules.as_ref().map(|r| r.compile(self.field_type)) {
            errors.push(FieldError::new("rules", "invalid_rules", message));
        }
        if self.unique && !self.field_type.can_be_unique() {
            errors.push(FieldError::new(
                "unique",
                "not_allowed",
                "Only text, number, date and single choice fields can be unique.",
            ));
        }
        let role = |r: &String| {
            (1..=32).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        };
        if self.visible_to.len() > MAX_ROLES || !self.visible_to.iter().all(role) {
            errors.push(FieldError::new(
                "visible_to",
                "invalid_roles",
                "Use up to 16 role names.",
            ));
        }
    }

    fn displays(&self) -> Vec<String> {
        // In one order, each once.
        FieldDisplay::ALL
            .iter()
            .filter(|d| self.displays.contains(d))
            .map(|d| d.as_str().to_owned())
            .collect()
    }
}

/// A field's name: `^[a-z][a-z0-9_]{0,31}$`, as `field_defs` checks it.
pub fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    (1..=32).contains(&name.len())
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Holds `key` until the transaction ends, so the writes that take it run
/// one at a time: counts and positions they read stay true until they commit.
async fn advisory(conn: &mut PgConnection, key: &str) -> una_core::Result<()> {
    sqlx::query_scalar!(
        r#"SELECT true AS "locked!" FROM pg_advisory_xact_lock(hashtextextended($1, 0))"#,
        key,
    )
    .fetch_one(conn)
    .await?;
    Ok(())
}

/// Every field's creation, both forms': names are shared by the forms'
/// labels (`form.fields.<name>`), and each form's count and positions.
const DEFINITIONS_LOCK: &str = "fields.definitions";
/// Creating lists, for their count.
const LISTS_LOCK: &str = "fields.lists";

/// Whether a list exists, holding it (`FOR SHARE`) until the transaction
/// ends, so its values can't be removed while a field is pointed at it.
async fn hold_list(conn: &mut PgConnection, key: &str) -> una_core::Result<bool> {
    Ok(
        sqlx::query_scalar!("SELECT key FROM field_lists WHERE key = $1 FOR SHARE", key)
            .fetch_optional(conn)
            .await?
            .is_some(),
    )
}

/// Refuses role names the site doesn't have.
async fn check_roles(conn: &mut PgConnection, roles: &[String]) -> una_core::Result<()> {
    if roles.is_empty() {
        return Ok(());
    }
    let known = sqlx::query_scalar!("SELECT key FROM roles WHERE key = ANY($1)", roles)
        .fetch_all(conn)
        .await?;
    let unknown: Vec<&str> = roles
        .iter()
        .filter(|r| !known.contains(r))
        .map(String::as_str)
        .collect();
    if unknown.is_empty() {
        Ok(())
    } else {
        Err(Error::invalid(
            "visible_to",
            "unknown_role",
            format!("The site has no role {}.", unknown.join(", ")),
        ))
    }
}

/// A write of a definition that names a list another admin deleted
/// meanwhile, or a name another took.
fn definition_error(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("23503") => {
            Error::invalid("list", "unknown_list", "No list has that key.")
        }
        _ => Error::taken(e, "field_name_taken"),
    }
}

async fn field_rows(
    conn: impl sqlx::PgExecutor<'_>,
    form: FieldForm,
) -> una_core::Result<Vec<DefRow>> {
    Ok(sqlx::query_as!(
        DefRow,
        r#"SELECT id AS "id: Id", form, name, type AS "field_type: FieldType", list_key, rules,
                  required, unique_values, displays, visible_to,
                  audience_default::text AS "audience_default!", audience_choosable, searchable,
                  position, module
           FROM field_defs
           WHERE form = $1 AND deleted_at IS NULL
           ORDER BY position, id
           LIMIT $2"#,
        form.as_str(),
        MAX_FIELDS_PER_FORM,
    )
    .fetch_all(conn)
    .await?)
}

async fn field_row(
    conn: impl sqlx::PgExecutor<'_>,
    id: Id,
    lock: bool,
) -> una_core::Result<DefRow> {
    let row = if lock {
        sqlx::query_as!(
            DefRow,
            r#"SELECT id AS "id: Id", form, name, type AS "field_type: FieldType", list_key, rules,
                      required, unique_values, displays, visible_to,
                      audience_default::text AS "audience_default!", audience_choosable, searchable,
                      position, module
               FROM field_defs WHERE id = $1 AND deleted_at IS NULL
               FOR NO KEY UPDATE"#,
            id.get(),
        )
        .fetch_optional(conn)
        .await?
    } else {
        sqlx::query_as!(
            DefRow,
            r#"SELECT id AS "id: Id", form, name, type AS "field_type: FieldType", list_key, rules,
                      required, unique_values, displays, visible_to,
                      audience_default::text AS "audience_default!", audience_choosable, searchable,
                      position, module
               FROM field_defs WHERE id = $1 AND deleted_at IS NULL"#,
            id.get(),
        )
        .fetch_optional(conn)
        .await?
    };
    row.ok_or(Error::not_found("field"))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct FormQuery {
    /// Which profiles' fields.
    #[param(inline)]
    form: FieldForm,
}

/// A kind of profile's fields in display order, at most 100, with their
/// labels and help in each language the site has.
#[utoipa::path(
    get, path = "/admin/fields", tag = "admin", operation_id = "listAdminFields", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(FormQuery),
    responses(
        (status = 200, body = AdminFields),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn list_fields(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<FormQuery>,
) -> ApiResult<Json<AdminFields>> {
    una_admin::require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let rows = field_rows(state.db().ro(), query.form).await?;
    Ok(Json(Words::new(&state).fields(rows)))
}

/// One field, as [`list_fields`] has it.
#[utoipa::path(
    get, path = "/admin/fields/{id}", tag = "admin", operation_id = "getAdminField", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = AdminField),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_field(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<AdminField>> {
    una_admin::require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let row = field_row(state.db().ro(), id, false).await?;
    Ok(Json(row.admin(&Words::new(&state))))
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewField {
    pub form: FieldForm,
    /// `^[a-z][a-z0-9_]{0,31}$`, fixed once made; a deleted field's name
    /// is free again only once its values are gone.
    pub name: String,
    #[serde(rename = "type")]
    pub field_type: FieldType,
    /// The list of a choice field (select, radio, multi_select, checkboxes).
    #[serde(default)]
    pub list: Option<String>,
    #[serde(default)]
    pub rules: FieldRules,
    #[serde(default)]
    pub required: bool,
    /// No two profiles may have the same value (text, number, date and
    /// single choice fields).
    #[serde(default)]
    pub unique: bool,
    #[serde(default)]
    pub displays: Vec<FieldDisplay>,
    #[serde(default)]
    pub visible_to: Vec<String>,
    /// Public unless given.
    #[serde(default)]
    pub audience_default: Option<FieldAudience>,
    #[serde(default)]
    pub audience_choosable: bool,
    #[serde(default)]
    pub searchable: bool,
    /// The label by language (`en`), at most 200 characters each.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// The help line by language, at most 1,000 characters each.
    #[serde(default)]
    pub help: BTreeMap<String, String>,
}

/// Adds a field to a kind of profile, after its others. Its label and
/// help are the site's wording of `form.fields.<name>` and its `.help`.
#[utoipa::path(
    post, path = "/admin/fields", tag = "admin", operation_id = "createField", extensions(("x-una-permission" = json!(["studio.structure"]))),
    request_body = NewField,
    responses(
        (status = 201, body = AdminField),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`field_name_taken`: the form has a field of that name, or had one whose values are still being removed. `field_name_in_other_form`: the other kind of profile has a field of that name (both would share its label). `field_limit`: the form has 100 fields.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: `name` (`invalid_name`), `list` (`required`, `not_a_choice_field`, `unknown_list`), `rules` (`invalid_rules`), `unique` (`not_allowed`), `visible_to` (`invalid_roles`, `unknown_role`), `labels.<locale>` and `help.<locale>` (`unserved_locale` unless the tag is one of the site's `locales`, `duplicate`, `required`, `too_long`, `invalid_placeholder`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn create_field(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(new): Json<NewField>,
) -> ApiResult<(StatusCode, Json<AdminField>)> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let draft = Draft {
        field_type: new.field_type,
        list: new.list.clone(),
        rules: Some(new.rules.clone()),
        unique: new.unique,
        displays: new.displays.clone(),
        visible_to: new.visible_to.clone(),
    };
    let labels = check_new_field(&state, &new, &draft)?;

    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    advisory(&mut tx, DEFINITIONS_LOCK).await?;
    if let Some(list) = &draft.list
        && !hold_list(&mut tx, list).await?
    {
        return Err(Error::invalid("list", "unknown_list", "No list has that key.").into());
    }
    check_roles(&mut tx, &draft.visible_to).await?;
    let form = new.form.as_str();
    let position = next_position(&mut tx, form, &new.name).await?;
    let row = sqlx::query_as!(
        DefRow,
        r#"INSERT INTO field_defs (id, form, name, type, list_key, rules, required, unique_values,
                                  displays, visible_to, audience_default, audience_choosable,
                                  searchable, position, module)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, ($11::text)::audience, $12, $13, $14, $15)
           RETURNING id AS "id: Id", form, name, type AS "field_type: FieldType", list_key, rules,
                     required, unique_values, displays, visible_to,
                     audience_default::text AS "audience_default!", audience_choosable, searchable,
                     position, module"#,
        id.get(),
        form,
        new.name,
        draft.field_type as FieldType,
        draft.list,
        serde_json::to_value(draft.rules.clone().unwrap_or_default()).map_err(|e| Error::Internal(e.into()))?,
        new.required,
        new.unique,
        &draft.displays(),
        &draft.visible_to,
        new.audience_default
            .unwrap_or(FieldAudience::Public)
            .as_str(),
        new.audience_choosable,
        new.searchable,
        position,
        CUSTOM,
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(definition_error)?;
    let mut words = Words::new(&state);
    write_labels(&mut tx, &mut words, labels).await?;
    let details = serde_json::to_value(&new).map_err(|e| Error::Internal(e.into()))?;
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "fields.create",
        &format!("{form}.{}", new.name),
        json!({ "id": id, "field": details }),
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row.admin(&words))))
}

/// Checks a new field; the labels it sets.
fn check_new_field(
    state: &AppState,
    new: &NewField,
    draft: &Draft,
) -> una_core::Result<Vec<(String, String, Option<String>)>> {
    let mut errors = Vec::new();
    if !valid_name(&new.name) {
        errors.push(FieldError::new(
            "name",
            "invalid_name",
            "Lowercase letters, digits and underscores, starting with a letter; at most 32.",
        ));
    }
    draft.check(&mut errors);
    let label_key = format!("form.fields.{}", new.name);
    let mut labels = Vec::new();
    check_labels(
        state,
        "labels",
        &label_key,
        &label_map(Some(&new.labels)),
        MAX_LABEL_CHARS,
        &mut labels,
        &mut errors,
    );
    check_labels(
        state,
        "help",
        &format!("{label_key}.help"),
        &label_map(Some(&new.help)),
        MAX_HELP_CHARS,
        &mut labels,
        &mut errors,
    );
    if !errors.is_empty() {
        return Err(Error::Invalid(errors));
    }
    Ok(labels)
}

/// Refuses a name taken in either form, or a form that is full; the new
/// field's position.
async fn next_position(conn: &mut PgConnection, form: &str, name: &str) -> una_core::Result<i32> {
    let taken = sqlx::query!(
        r#"SELECT EXISTS (SELECT 1 FROM field_defs WHERE form = $1 AND name = $2) AS "taken!",
                  EXISTS (SELECT 1 FROM field_defs WHERE form <> $1 AND name = $2) AS "elsewhere!",
                  (SELECT count(*) FROM field_defs WHERE form = $1 AND deleted_at IS NULL) AS "count!",
                  (SELECT max(position) FROM field_defs WHERE form = $1 AND deleted_at IS NULL) AS last"#,
        form,
        name,
    )
    .fetch_one(&mut *conn)
    .await?;
    if taken.taken {
        return Err(Error::conflict("field_name_taken"));
    }
    // Both forms' fields are worded by `form.fields.<name>`: a second
    // field of that name would share the first one's label.
    if taken.elsewhere {
        return Err(Error::conflict("field_name_in_other_form"));
    }
    if taken.count >= MAX_FIELDS_PER_FORM {
        return Err(Error::conflict("field_limit"));
    }
    Ok(taken.last.map_or(0, |p| p.saturating_add(1)))
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldUpdate {
    /// One of the field's `types`. A date and a date and time are stored
    /// apart: changing between them is refused while the field has values.
    #[serde(rename = "type", default)]
    pub field_type: Option<FieldType>,
    /// Another list, for a choice field; refused while a value isn't on it.
    #[serde(default)]
    pub list: Option<String>,
    /// Replaces the rules. Values already given aren't checked again;
    /// the next edit of each is.
    #[serde(default)]
    pub rules: Option<FieldRules>,
    #[serde(default)]
    pub required: Option<bool>,
    /// None hides the field.
    #[serde(default)]
    pub displays: Option<Vec<FieldDisplay>>,
    #[serde(default)]
    pub visible_to: Option<Vec<String>>,
    #[serde(default)]
    pub audience_default: Option<FieldAudience>,
    #[serde(default)]
    pub audience_choosable: Option<bool>,
    #[serde(default)]
    pub searchable: Option<bool>,
    #[serde(default)]
    pub position: Option<i32>,
    /// The label by language; `null` for a language goes back to the
    /// built-in words, where there are any.
    #[serde(default)]
    pub labels: Option<LabelChanges>,
    /// The help line by language, as `labels`.
    #[serde(default)]
    pub help: Option<LabelChanges>,
}

/// Changes a field. Standard fields may be changed too, and hidden by
/// clearing their displays. The name and whether values are unique stay.
#[utoipa::path(
    patch, path = "/admin/fields/{id}", tag = "admin", operation_id = "updateField", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("id" = Id, Path)),
    request_body = FieldUpdate,
    responses(
        (status = 200, body = AdminField),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`field_values_dont_fit`: some profile's value doesn't fit the new type or list.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: `type` (`unrelated_type`), and the problems of `createField`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn update_field(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(update): Json<FieldUpdate>,
) -> ApiResult<Json<AdminField>> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let current = field_row(&mut *tx, id, true).await?;
    let field_type = update.field_type.unwrap_or(current.field_type);
    check_related(&current, field_type)?;
    let draft = Draft {
        field_type,
        list: update.list.clone().or_else(|| current.list_key.clone()),
        rules: update.rules.clone().or_else(|| current.rules()),
        unique: current.unique_values,
        displays: update
            .displays
            .clone()
            .unwrap_or_else(|| current.displays()),
        visible_to: update
            .visible_to
            .clone()
            .unwrap_or_else(|| current.visible_to.clone()),
    };
    let labels = check_field_update(&state, &update, &draft, &current.name)?;
    let list_changed = draft.list != current.list_key;
    if let Some(list) = &draft.list
        && list_changed
        && !hold_list(&mut tx, list).await?
    {
        return Err(Error::invalid("list", "unknown_list", "No list has that key.").into());
    }
    if update.visible_to.is_some() {
        check_roles(&mut tx, &draft.visible_to).await?;
    }
    check_values_fit(&mut tx, id, &current, &draft, list_changed).await?;
    let searchable = update.searchable.unwrap_or(current.searchable);
    keep_audiences(&mut tx, id, &current, &update).await?;
    let row = store_field(&mut tx, id, &current, &draft, &update, searchable).await?;
    let mut words = Words::new(&state);
    write_labels(&mut tx, &mut words, labels).await?;
    let details = serde_json::to_value(&update).map_err(|e| Error::Internal(e.into()))?;
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "fields.update",
        &format!("{}.{}", row.form, row.name),
        json!({ "id": id, "changes": details }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(row.admin(&words)))
}

fn check_related(current: &DefRow, field_type: FieldType) -> una_core::Result<()> {
    if !current.field_type.related().contains(&field_type) {
        // Alone: the type's other problems would be about a type it can't have.
        return Err(Error::Invalid(vec![FieldError::new(
            "type",
            "unrelated_type",
            format!(
                "A {} field can become only {}.",
                current.field_type.as_str(),
                current
                    .field_type
                    .related()
                    .iter()
                    .map(|t| t.as_str())
                    .collect::<Vec<_>>()
                    .join(" or ")
            ),
        )]));
    }
    Ok(())
}

/// Checks a field's changes; the labels they set.
fn check_field_update(
    state: &AppState,
    update: &FieldUpdate,
    draft: &Draft,
    name: &str,
) -> una_core::Result<Vec<(String, String, Option<String>)>> {
    let mut errors = Vec::new();
    draft.check(&mut errors);
    let label_key = format!("form.fields.{name}");
    let mut labels = Vec::new();
    if let Some(changes) = &update.labels {
        check_labels(
            state,
            "labels",
            &label_key,
            changes,
            MAX_LABEL_CHARS,
            &mut labels,
            &mut errors,
        );
    }
    if let Some(changes) = &update.help {
        check_labels(
            state,
            "help",
            &format!("{label_key}.help"),
            changes,
            MAX_HELP_CHARS,
            &mut labels,
            &mut errors,
        );
    }
    if !errors.is_empty() {
        return Err(Error::Invalid(errors));
    }
    Ok(labels)
}

/// Refuses a change of type or list that a stored value wouldn't fit.
async fn check_values_fit(
    conn: &mut PgConnection,
    id: Id,
    current: &DefRow,
    draft: &Draft,
    list_changed: bool,
) -> una_core::Result<()> {
    let field_type = draft.field_type;
    // Values are never converted: a change they wouldn't fit is refused.
    if !field_type.stored_like(current.field_type) {
        let any = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM profile_field_values WHERE field_id = $1) AS "any!""#,
            id.get(),
        )
        .fetch_one(&mut *conn)
        .await?;
        if any {
            return Err(Error::conflict("field_values_dont_fit"));
        }
    }
    if let Some(list) = &draft.list
        && list_changed
    {
        // A value is on its field's list: a list value can't go while
        // chosen, and a list change checks as this one does. So only the
        // values of the old list missing from the new one can be in the
        // way, each found by `(field_id, t)` without reading the rest.
        let off = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM field_list_values o
                   WHERE o.list_key = $3
                     AND NOT EXISTS (SELECT 1 FROM field_list_values n
                                     WHERE n.list_key = $2 AND n.value = o.value)
                     AND EXISTS (SELECT 1 FROM profile_field_values v
                                 WHERE v.field_id = $1 AND v.t = o.value
                                   AND octet_length(v.t) <= 256)
               ) AS "off!""#,
            id.get(),
            list,
            current.list_key,
        )
        .fetch_one(&mut *conn)
        .await?;
        if off {
            return Err(Error::conflict("field_values_dont_fit"));
        }
    }
    Ok(())
}

async fn keep_audiences(
    conn: &mut PgConnection,
    id: Id,
    current: &DefRow,
    update: &FieldUpdate,
) -> una_core::Result<()> {
    // Owners get to choose: what each value's stored audience says starts
    // to count. Until now every value had the field's default, whatever
    // was stored with it, so that is what it keeps; none shows to anyone
    // it didn't reach a moment ago.
    if update.audience_choosable == Some(true) && !current.audience_choosable {
        let fixed = current.audience();
        sqlx::query!(
            "UPDATE profile_field_values SET audience = ($2::text)::audience
             WHERE field_id = $1 AND audience <> ($2::text)::audience",
            id.get(),
            fixed.as_str(),
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

async fn store_field(
    conn: &mut PgConnection,
    id: Id,
    current: &DefRow,
    draft: &Draft,
    update: &FieldUpdate,
    searchable: bool,
) -> una_core::Result<DefRow> {
    sqlx::query_as!(
        DefRow,
        r#"UPDATE field_defs
           SET type = $2, list_key = $3, rules = $4, required = $5, displays = $6, visible_to = $7,
               audience_default = ($8::text)::audience, audience_choosable = $9, searchable = $10,
               position = $11, updated_at = now()
           WHERE id = $1
           RETURNING id AS "id: Id", form, name, type AS "field_type: FieldType", list_key, rules,
                     required, unique_values, displays, visible_to,
                     audience_default::text AS "audience_default!", audience_choosable, searchable,
                     position, module"#,
        id.get(),
        draft.field_type as FieldType,
        draft.list,
        match &draft.rules {
            Some(rules) => serde_json::to_value(rules).map_err(|e| Error::Internal(e.into()))?,
            None => current.rules.clone(),
        },
        update.required.unwrap_or(current.required),
        &draft.displays(),
        &draft.visible_to,
        update
            .audience_default
            .unwrap_or_else(|| current.audience())
            .as_str(),
        update
            .audience_choosable
            .unwrap_or(current.audience_choosable),
        searchable,
        update.position.unwrap_or(current.position),
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(definition_error)
}

/// Deletes a field the site added. Forms and profiles drop it at once; its
/// values are removed in the background, and its name is free again once
/// they are.
#[utoipa::path(
    delete, path = "/admin/fields/{id}", tag = "admin", operation_id = "deleteField", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`standard_field`: one of UNA's standard fields, which may be hidden instead.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn delete_field(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let current = field_row(&mut *tx, id, true).await?;
    if current.module == STANDARD {
        return Err(Error::conflict("standard_field").into());
    }
    sqlx::query!(
        "UPDATE field_defs SET deleted_at = now(), updated_at = now() WHERE id = $1",
        id.get(),
    )
    .execute(&mut *tx)
    .await?;
    Enqueue::new(&PurgeField { field: id })?
        .send(&mut tx, state.ids())
        .await?;
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "fields.delete",
        &format!("{}.{}", current.form, current.name),
        json!({ "id": id }),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Marks a custom field deleted and queues the purge of its values, in the
/// caller's transaction, as deleting it through the API does: for the
/// importer, whose source no longer has the field. Standard fields aren't
/// deleted. Answers whether it was live.
pub async fn tombstone(
    state: &AppState,
    conn: &mut PgConnection,
    field: Id,
) -> una_core::Result<bool> {
    let done = sqlx::query!(
        "UPDATE field_defs SET deleted_at = now(), updated_at = now()
         WHERE id = $1 AND deleted_at IS NULL AND module <> $2",
        field.get(),
        STANDARD,
    )
    .execute(&mut *conn)
    .await?;
    if done.rows_affected() == 0 {
        return Ok(false);
    }
    Enqueue::new(&PurgeField { field })?
        .send(conn, state.ids())
        .await?;
    Ok(true)
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FieldOrder {
    pub form: FieldForm,
    /// Every field of the form, each once, in the order they are to show.
    pub fields: Vec<Id>,
}

/// Puts a kind of profile's fields in a new order; answers them in it.
#[utoipa::path(
    put, path = "/admin/fields/order", tag = "admin", operation_id = "reorderFields", extensions(("x-una-permission" = json!(["studio.structure"]))),
    request_body = FieldOrder,
    responses(
        (status = 200, body = AdminFields),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: `fields` (`mismatch`) unless it names every field of the form once.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn reorder_fields(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(order): Json<FieldOrder>,
) -> ApiResult<Json<AdminFields>> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    // No field is added meanwhile, which the order would leave out.
    advisory(&mut tx, DEFINITIONS_LOCK).await?;
    let ids = sqlx::query_scalar!(
        "SELECT id FROM field_defs WHERE form = $1 AND deleted_at IS NULL ORDER BY id FOR NO KEY UPDATE",
        order.form.as_str(),
    )
    .fetch_all(&mut *tx)
    .await?;
    let given: Vec<i64> = order.fields.iter().map(|id| id.get()).collect();
    let unique: HashSet<i64> = given.iter().copied().collect();
    if unique.len() != given.len() || unique != ids.iter().copied().collect() {
        return Err(
            Error::invalid("fields", "mismatch", "Name every field of the form once.").into(),
        );
    }
    sqlx::query!(
        "UPDATE field_defs d SET position = (u.n - 1)::integer, updated_at = now()
         FROM UNNEST($1::bigint[]) WITH ORDINALITY AS u(id, n)
         WHERE d.id = u.id AND d.position <> (u.n - 1)::integer",
        &given,
    )
    .execute(&mut *tx)
    .await?;
    let rows = field_rows(&mut *tx, order.form).await?;
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "fields.reorder",
        order.form.as_str(),
        json!({ "fields": order.fields }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(Words::new(&state).fields(rows)))
}

// ---------------------------------------------------------------------
// Deleting a field's values
// ---------------------------------------------------------------------

/// Rows removed per statement.
const PURGE_BATCH: i64 = 5_000;
/// How long one run removes rows before it hands the rest to the next.
const PURGE_BUDGET: std::time::Duration = std::time::Duration::from_mins(1);

/// Removes a deleted field's values and claims in batches, then the
/// definition, and the site's wording of its label where no other field
/// has the name. Running it again, or for a field already gone, does
/// nothing.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct PurgeField {
    field: Id,
}

impl Job for PurgeField {
    const KIND: &'static str = "fields.purge_field";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        if !purge(&state, self.field).await? {
            // The rest in a run of its own, so this one's lease ends.
            let mut conn = state.db().rw().acquire().await?;
            Enqueue::new(&self)?.send(&mut conn, state.ids()).await?;
        }
        Ok(())
    }
}

/// Every deleted field a purge didn't finish, daily, in case its job gave up.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PurgeDeleted;

impl Job for PurgeDeleted {
    const KIND: &'static str = "fields.purge_deleted";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let deleted = sqlx::query_scalar!(
            r#"SELECT id AS "id: Id" FROM field_defs WHERE deleted_at IS NOT NULL ORDER BY id LIMIT 100"#
        )
        .fetch_all(state.db().rw())
        .await?;
        for field in deleted {
            if !purge(&state, field).await? {
                break;
            }
        }
        Ok(())
    }
}

/// Whether the field is gone now.
async fn purge(state: &AppState, field: Id) -> anyhow::Result<bool> {
    let id = field.get();
    let Some(name) = sqlx::query_scalar!(
        "SELECT name FROM field_defs WHERE id = $1 AND deleted_at IS NOT NULL",
        id,
    )
    .fetch_optional(state.db().rw())
    .await?
    else {
        return Ok(true);
    };
    let started = std::time::Instant::now();
    una_kernel::jobs::in_batches(PURGE_BATCH as u64, PURGE_BUDGET, || async {
        let done = sqlx::query!(
            "DELETE FROM profile_field_values WHERE (profile_id, field_id, ord) IN (
                 SELECT profile_id, field_id, ord FROM profile_field_values
                 WHERE field_id = $1 LIMIT $2)",
            id,
            PURGE_BATCH,
        )
        .execute(state.db().rw())
        .await?;
        Ok(done.rows_affected())
    })
    .await?;
    let left = PURGE_BUDGET.saturating_sub(started.elapsed());
    una_kernel::jobs::in_batches(PURGE_BATCH as u64, left, || async {
        let done = sqlx::query!(
            "DELETE FROM field_unique_values WHERE (field_id, digest) IN (
                 SELECT field_id, digest FROM field_unique_values WHERE field_id = $1 LIMIT $2)",
            id,
            PURGE_BATCH,
        )
        .execute(state.db().rw())
        .await?;
        Ok(done.rows_affected())
    })
    .await?;
    let mut tx = state.db().rw().begin().await?;
    // Purges of two fields of one name (one per form, as imported sites
    // may have) one at a time: each checks that the other is gone before
    // removing their shared label, and only the last one finds it so.
    advisory(&mut tx, &format!("fields.name:{name}")).await?;
    // Only once nothing refers to it: a run out of time leaves it for the next.
    let gone = sqlx::query!(
        "DELETE FROM field_defs
         WHERE id = $1 AND deleted_at IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM profile_field_values WHERE field_id = $1)
           AND NOT EXISTS (SELECT 1 FROM field_unique_values WHERE field_id = $1)",
        id,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    if gone {
        let keys = vec![
            format!("form.fields.{name}"),
            format!("form.fields.{name}.help"),
        ];
        // The other kind of profile may have a field of the same name, worded alike.
        sqlx::query!(
            "DELETE FROM i18n_messages
             WHERE key = ANY($1) AND NOT EXISTS (SELECT 1 FROM field_defs WHERE name = $2)",
            &keys,
            name,
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(gone)
}

// ---------------------------------------------------------------------
// Lists
// ---------------------------------------------------------------------

/// A list of choices, as admins see it.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminList {
    pub key: String,
    /// `identity` for the standard lists, `custom` for the site's own.
    pub module: String,
    /// A standard list: its values may change, the list stays.
    pub standard: bool,
    /// `list.<key>`: the list's own name.
    pub label_key: String,
    pub labels: BTreeMap<String, String>,
    /// How many values it has.
    pub size: i64,
    /// The fields that draw from it, as `<form>.<name>`, deleted ones
    /// whose values aren't gone yet included: each holds the list.
    pub used_by: Vec<String>,
    /// Those of `used_by` being deleted, which let go once their values are gone.
    pub being_deleted: Vec<String>,
}

/// The site's lists, with the languages they may be worded in.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminLists {
    /// The languages the site has taken up, its default first: those it
    /// serves and those with a row that is switched off.
    pub locales: Vec<String>,
    /// By key, at most 200.
    pub lists: Vec<AdminList>,
}

/// A list with its values.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminListDetail {
    #[serde(flatten)]
    pub list: AdminList,
    /// In order.
    pub values: Vec<AdminListValue>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminListValue {
    /// What profiles store and clients send; fixed once added.
    pub value: String,
    pub position: i32,
    /// `list.<key>.<value>`.
    pub label_key: String,
    pub labels: BTreeMap<String, String>,
}

struct ListRow {
    key: String,
    module: String,
    size: i64,
    used_by: Vec<String>,
    being_deleted: Vec<String>,
}

impl ListRow {
    fn admin(self, words: &Words<'_>) -> AdminList {
        let label_key = format!("list.{}", self.key);
        AdminList {
            labels: words.labels(&label_key),
            label_key,
            standard: self.module == STANDARD,
            key: self.key,
            module: self.module,
            size: self.size,
            used_by: self.used_by,
            being_deleted: self.being_deleted,
        }
    }
}

async fn list_row(conn: &mut PgConnection, key: &str, lock: bool) -> una_core::Result<ListRow> {
    if lock {
        sqlx::query!("SELECT key FROM field_lists WHERE key = $1 FOR UPDATE", key)
            .fetch_optional(&mut *conn)
            .await?
            .ok_or(Error::not_found("list"))?;
    }
    sqlx::query_as!(
        ListRow,
        r#"SELECT l.key, l.module,
                  (SELECT count(*) FROM field_list_values v WHERE v.list_key = l.key) AS "size!",
                  ARRAY(SELECT d.form || '.' || d.name FROM field_defs d
                        WHERE d.list_key = l.key
                        ORDER BY d.form, d.position, d.id) AS "used_by!",
                  ARRAY(SELECT d.form || '.' || d.name FROM field_defs d
                        WHERE d.list_key = l.key AND d.deleted_at IS NOT NULL
                        ORDER BY d.form, d.position, d.id) AS "being_deleted!"
           FROM field_lists l WHERE l.key = $1"#,
        key,
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::not_found("list"))
}

async fn list_detail(
    conn: &mut PgConnection,
    key: &str,
    words: &Words<'_>,
) -> una_core::Result<AdminListDetail> {
    let list = list_row(conn, key, false).await?;
    let values = sqlx::query!(
        "SELECT value, position FROM field_list_values WHERE list_key = $1 ORDER BY position, value",
        key,
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(AdminListDetail {
        values: values
            .into_iter()
            .map(|v| {
                let label_key = format!("list.{key}.{}", v.value);
                AdminListValue {
                    labels: words.labels(&label_key),
                    label_key,
                    value: v.value,
                    position: v.position,
                }
            })
            .collect(),
        list: list.admin(words),
    })
}

/// Every list, by key, at most 200: how many values each has and which
/// fields draw from it.
#[utoipa::path(
    get, path = "/admin/fields/lists", tag = "admin", operation_id = "listFieldLists", extensions(("x-una-permission" = json!(["studio.structure"]))),
    responses(
        (status = 200, body = AdminLists),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn list_lists(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<AdminLists>> {
    una_admin::require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let rows = sqlx::query_as!(
        ListRow,
        r#"SELECT l.key, l.module,
                  (SELECT count(*) FROM field_list_values v WHERE v.list_key = l.key) AS "size!",
                  ARRAY(SELECT d.form || '.' || d.name FROM field_defs d
                        WHERE d.list_key = l.key
                        ORDER BY d.form, d.position, d.id) AS "used_by!",
                  ARRAY(SELECT d.form || '.' || d.name FROM field_defs d
                        WHERE d.list_key = l.key AND d.deleted_at IS NOT NULL
                        ORDER BY d.form, d.position, d.id) AS "being_deleted!"
           FROM field_lists l ORDER BY l.key LIMIT $1"#,
        MAX_LISTS,
    )
    .fetch_all(state.db().ro())
    .await?;
    let words = Words::new(&state);
    Ok(Json(AdminLists {
        lists: rows.into_iter().map(|r| r.admin(&words)).collect(),
        locales: words.locales,
    }))
}

/// One list with its values in order and their labels.
#[utoipa::path(
    get, path = "/admin/fields/lists/{key}", tag = "admin", operation_id = "getFieldList", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("key" = String, Path)),
    responses(
        (status = 200, body = AdminListDetail),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_list(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(key): Path<String>,
) -> ApiResult<Json<AdminListDetail>> {
    una_admin::require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut conn = state.db().ro().acquire().await?;
    let words = Words::new(&state);
    Ok(Json(list_detail(&mut conn, &key, &words).await?))
}

/// A list's key, as `field_lists` checks it.
pub fn valid_list_key(key: &str) -> bool {
    let mut bytes = key.bytes();
    (1..=64).contains(&key.len())
        && bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A list value, as `field_list_values` checks it.
pub fn valid_value(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewList {
    /// `^[A-Za-z][A-Za-z0-9_]{0,63}$`, fixed once made.
    pub key: String,
    /// The list's name by language.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// Its first values, in order; at most 200.
    #[serde(default)]
    pub values: Vec<NewListValue>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewListValue {
    /// `^[A-Za-z0-9_-]{1,64}$`: what profiles store, fixed once added.
    pub value: String,
    /// Its words by language.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
}

/// Adds a list for choice fields to draw from.
#[utoipa::path(
    post, path = "/admin/fields/lists", tag = "admin", operation_id = "createFieldList", extensions(("x-una-permission" = json!(["studio.structure"]))),
    request_body = NewList,
    responses(
        (status = 201, body = AdminListDetail),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`field_list_taken`: a list has that key. `field_list_limit`: the site has 200 lists.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: `key` (`invalid_key`), `values` (`too_many`), `values[i].value` (`invalid_value`, `duplicate`), and labels as `createField`'s.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn create_list(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(new): Json<NewList>,
) -> ApiResult<(StatusCode, Json<AdminListDetail>)> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let labels = check_new_list(&state, &new)?;
    let mut tx = state.db().rw().begin().await?;
    advisory(&mut tx, LISTS_LOCK).await?;
    let count = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM field_lists"#)
        .fetch_one(&mut *tx)
        .await?;
    if count >= MAX_LISTS {
        return Err(Error::conflict("field_list_limit").into());
    }
    sqlx::query!(
        "INSERT INTO field_lists (key, module) VALUES ($1, $2)",
        new.key,
        CUSTOM,
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "field_list_taken"))?;
    let values: Vec<String> = new.values.iter().map(|v| v.value.clone()).collect();
    sqlx::query!(
        "INSERT INTO field_list_values (list_key, value, position)
         SELECT $1, v, (n - 1)::integer FROM UNNEST($2::text[]) WITH ORDINALITY AS u(v, n)",
        new.key,
        &values,
    )
    .execute(&mut *tx)
    .await?;
    let mut words = Words::new(&state);
    write_labels(&mut tx, &mut words, labels).await?;
    let detail = list_detail(&mut tx, &new.key, &words).await?;
    let details = serde_json::to_value(&new).map_err(|e| Error::Internal(e.into()))?;
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "fields.list_create",
        &new.key,
        details,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(detail)))
}

/// Checks a new list; the labels it sets.
fn check_new_list(
    state: &AppState,
    new: &NewList,
) -> una_core::Result<Vec<(String, String, Option<String>)>> {
    let mut errors = Vec::new();
    if !valid_list_key(&new.key) {
        errors.push(FieldError::new(
            "key",
            "invalid_key",
            "Letters, digits and underscores, starting with a letter; at most 64.",
        ));
    }
    if new.values.len() > MAX_LIST_VALUES as usize {
        errors.push(FieldError::new(
            "values",
            "too_many",
            format!("At most {MAX_LIST_VALUES} values."),
        ));
    }
    let mut labels = Vec::new();
    check_labels(
        state,
        "labels",
        &format!("list.{}", new.key),
        &label_map(Some(&new.labels)),
        MAX_LABEL_CHARS,
        &mut labels,
        &mut errors,
    );
    let mut seen = HashSet::new();
    for (i, value) in new.values.iter().enumerate() {
        if !valid_value(&value.value) {
            errors.push(FieldError::new(
                format!("values[{i}].value"),
                "invalid_value",
                "Letters, digits, `_` and `-`; at most 64.",
            ));
        } else if !seen.insert(value.value.as_str()) {
            errors.push(FieldError::new(
                format!("values[{i}].value"),
                "duplicate",
                "Add each value once.",
            ));
        }
        check_labels(
            state,
            &format!("values[{i}].labels"),
            &format!("list.{}.{}", new.key, value.value),
            &label_map(Some(&value.labels)),
            MAX_LABEL_CHARS,
            &mut labels,
            &mut errors,
        );
    }
    if !errors.is_empty() {
        return Err(Error::Invalid(errors));
    }
    Ok(labels)
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelsUpdate {
    /// Words by language; `null` for a language goes back to the built-in
    /// words, where there are any.
    pub labels: LabelChanges,
}

/// Changes a list's name.
#[utoipa::path(
    patch, path = "/admin/fields/lists/{key}", tag = "admin", operation_id = "updateFieldList", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("key" = String, Path)),
    request_body = LabelsUpdate,
    responses(
        (status = 200, body = AdminListDetail),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: labels as `createField`'s.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn update_list(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Json(update): Json<LabelsUpdate>,
) -> ApiResult<Json<AdminListDetail>> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let label_key = format!("list.{key}");
    relabel(
        &state,
        account,
        ip,
        &key,
        &label_key,
        update,
        "fields.list_update",
    )
    .await
}

/// Writes labels of a list or one of its values; answers the list.
async fn relabel(
    state: &AppState,
    account: Id,
    ip: ClientIp,
    key: &str,
    label_key: &str,
    update: LabelsUpdate,
    action: &str,
) -> ApiResult<Json<AdminListDetail>> {
    let mut errors = Vec::new();
    let mut labels = Vec::new();
    check_labels(
        state,
        "labels",
        label_key,
        &update.labels,
        MAX_LABEL_CHARS,
        &mut labels,
        &mut errors,
    );
    if !errors.is_empty() {
        return Err(Error::Invalid(errors).into());
    }
    let mut tx = state.db().rw().begin().await?;
    list_row(&mut tx, key, true).await?;
    let mut words = Words::new(state);
    write_labels(&mut tx, &mut words, labels).await?;
    let detail = list_detail(&mut tx, key, &words).await?;
    let details = serde_json::to_value(&update).map_err(|e| Error::Internal(e.into()))?;
    una_admin::audit_in(&mut tx, state, account, ip, action, label_key, details).await?;
    tx.commit().await?;
    Ok(Json(detail))
}

/// Deletes a list the site added, with its values. A list a field draws
/// from, deleted or not yet gone, stays.
#[utoipa::path(
    delete, path = "/admin/fields/lists/{key}", tag = "admin", operation_id = "deleteFieldList", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("key" = String, Path)),
    responses(
        (status = 204),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`standard_field_list`: one of UNA's lists. `field_list_in_use`: a field draws from it.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn delete_list(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
) -> ApiResult<StatusCode> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let list = list_row(&mut tx, &key, true).await?;
    if list.module == STANDARD {
        return Err(Error::conflict("standard_field_list").into());
    }
    // A deleted field holds its list until its values are gone.
    let used = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM field_defs WHERE list_key = $1) AS "used!""#,
        key,
    )
    .fetch_one(&mut *tx)
    .await?;
    if used {
        return Err(Error::conflict("field_list_in_use").into());
    }
    let own = format!("list.{key}");
    let values = format!("list.{key}.");
    sqlx::query!(
        "DELETE FROM i18n_messages WHERE key = $1 OR starts_with(key, $2)",
        own,
        values,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM field_lists WHERE key = $1", key)
        .execute(&mut *tx)
        .await?;
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "fields.list_delete",
        &key,
        json!({ "values": list.size }),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Adds a value to the end of a list.
#[utoipa::path(
    post, path = "/admin/fields/lists/{key}/values", tag = "admin", operation_id = "addFieldListValue", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("key" = String, Path)),
    request_body = NewListValue,
    responses(
        (status = 201, body = AdminListDetail),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`field_list_value_taken`: the list has that value. `field_list_value_limit`: it has 200 or more.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: `value` (`invalid_value`), and labels as `createField`'s.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn add_list_value(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Json(new): Json<NewListValue>,
) -> ApiResult<(StatusCode, Json<AdminListDetail>)> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut errors = Vec::new();
    if !valid_value(&new.value) {
        errors.push(FieldError::new(
            "value",
            "invalid_value",
            "Letters, digits, `_` and `-`; at most 64.",
        ));
    }
    let mut labels = Vec::new();
    check_labels(
        &state,
        "labels",
        &format!("list.{key}.{}", new.value),
        &label_map(Some(&new.labels)),
        MAX_LABEL_CHARS,
        &mut labels,
        &mut errors,
    );
    if !errors.is_empty() {
        return Err(Error::Invalid(errors).into());
    }
    let mut tx = state.db().rw().begin().await?;
    let list = list_row(&mut tx, &key, true).await?;
    if list.size >= MAX_LIST_VALUES {
        return Err(Error::conflict("field_list_value_limit").into());
    }
    sqlx::query!(
        "INSERT INTO field_list_values (list_key, value, position)
         SELECT $1, $2, COALESCE(max(position) + 1, 0) FROM field_list_values WHERE list_key = $1",
        key,
        new.value,
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "field_list_value_taken"))?;
    let mut words = Words::new(&state);
    write_labels(&mut tx, &mut words, labels).await?;
    let detail = list_detail(&mut tx, &key, &words).await?;
    let details = serde_json::to_value(&new).map_err(|e| Error::Internal(e.into()))?;
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "fields.list_value_add",
        &format!("{key}.{}", new.value),
        details,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(detail)))
}

/// Changes a value's words.
#[utoipa::path(
    patch, path = "/admin/fields/lists/{key}/values/{value}", tag = "admin", operation_id = "updateFieldListValue", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("key" = String, Path), ("value" = String, Path)),
    request_body = LabelsUpdate,
    responses(
        (status = 200, body = AdminListDetail),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: labels as `createField`'s.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn update_list_value(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((key, value)): Path<(String, String)>,
    Json(update): Json<LabelsUpdate>,
) -> ApiResult<Json<AdminListDetail>> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let known = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM field_list_values WHERE list_key = $1 AND value = $2) AS "known!""#,
        key,
        value,
    )
    .fetch_one(state.db().ro())
    .await?;
    if !known {
        return Err(Error::not_found("list value").into());
    }
    let label_key = format!("list.{key}.{value}");
    relabel(
        &state,
        account,
        ip,
        &key,
        &label_key,
        update,
        "fields.list_value_update",
    )
    .await
}

/// Removes a value from a list. One a profile has chosen, in a field not
/// deleted, stays: change those profiles first.
#[utoipa::path(
    delete, path = "/admin/fields/lists/{key}/values/{value}", tag = "admin", operation_id = "deleteFieldListValue", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("key" = String, Path), ("value" = String, Path)),
    responses(
        (status = 204),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`field_list_value_in_use`: a profile has chosen it.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn delete_list_value(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((key, value)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    // `FOR UPDATE` on the list: a field change pointing a field at it holds
    // it `FOR SHARE`, so that change and this check run one after the other.
    list_row(&mut tx, &key, true).await?;
    let used = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM field_defs d JOIN profile_field_values v ON v.field_id = d.id
               WHERE d.list_key = $1 AND d.deleted_at IS NULL AND v.t = $2
                 AND octet_length(v.t) <= 256
           ) AS "used!""#,
        key,
        value,
    )
    .fetch_one(&mut *tx)
    .await?;
    if used {
        return Err(Error::conflict("field_list_value_in_use").into());
    }
    let removed = sqlx::query!(
        "DELETE FROM field_list_values WHERE list_key = $1 AND value = $2",
        key,
        value,
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if removed == 0 {
        return Err(Error::not_found("list value").into());
    }
    sqlx::query!(
        "DELETE FROM i18n_messages WHERE key = $1",
        format!("list.{key}.{value}"),
    )
    .execute(&mut *tx)
    .await?;
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "fields.list_value_delete",
        &format!("{key}.{value}"),
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ListOrder {
    /// Every value of the list, each once, in the order they are to show.
    pub values: Vec<String>,
}

/// Puts a list's values in a new order.
#[utoipa::path(
    put, path = "/admin/fields/lists/{key}/order", tag = "admin", operation_id = "reorderFieldListValues", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("key" = String, Path)),
    request_body = ListOrder,
    responses(
        (status = 200, body = AdminListDetail),
        (status = 403, description = NEEDS_CHANGE, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: `values` (`mismatch`) unless it names every value of the list once.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn reorder_list_values(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Json(order): Json<ListOrder>,
) -> ApiResult<Json<AdminListDetail>> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    list_row(&mut tx, &key, true).await?;
    let values = sqlx::query_scalar!(
        "SELECT value FROM field_list_values WHERE list_key = $1",
        key,
    )
    .fetch_all(&mut *tx)
    .await?;
    let given: HashSet<&str> = order.values.iter().map(String::as_str).collect();
    if given.len() != order.values.len() || given != values.iter().map(String::as_str).collect() {
        return Err(
            Error::invalid("values", "mismatch", "Name every value of the list once.").into(),
        );
    }
    sqlx::query!(
        "UPDATE field_list_values l SET position = (u.n - 1)::integer
         FROM UNNEST($2::text[]) WITH ORDINALITY AS u(v, n)
         WHERE l.list_key = $1 AND l.value = u.v AND l.position <> (u.n - 1)::integer",
        key,
        &order.values,
    )
    .execute(&mut *tx)
    .await?;
    let words = Words::new(&state);
    let detail = list_detail(&mut tx, &key, &words).await?;
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "fields.list_reorder",
        &key,
        json!({ "values": order.values }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(detail))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_change_only_within_unas_groups() {
        use FieldType as T;
        assert_eq!(T::Select.related(), [T::Select, T::Radio]);
        assert_eq!(T::Radio.related(), [T::Radio, T::Select]);
        assert_eq!(T::Checkboxes.related(), [T::Checkboxes, T::MultiSelect]);
        assert_eq!(T::Datetime.related(), [T::Datetime, T::Date]);
        assert_eq!(T::Text.related(), [T::Text]);
        assert_eq!(T::Boolean.related(), [T::Boolean]);
        assert!(T::Select.stored_like(T::Radio));
        assert!(T::MultiSelect.stored_like(T::Checkboxes));
        assert!(!T::Date.stored_like(T::Datetime));
        assert!(!T::Select.stored_like(T::MultiSelect));
    }

    #[test]
    fn names_keys_and_values_are_bounded() {
        assert!(valid_name("city"));
        assert!(valid_name(&format!("a{}", "b".repeat(31))));
        assert!(!valid_name(&format!("a{}", "b".repeat(32))));
        assert!(!valid_name("City") && !valid_name("1st") && !valid_name("") && !valid_name("a-b"));
        assert!(valid_list_key("Sex") && valid_list_key("bx_organizations_cats"));
        assert!(!valid_list_key("_x") && !valid_list_key("a.b"));
        assert!(valid_value("AF") && valid_value("1") && valid_value("a-b_c"));
        assert!(!valid_value("") && !valid_value("a b") && !valid_value(&"x".repeat(65)));
    }
}
