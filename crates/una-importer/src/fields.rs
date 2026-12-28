//! Profile fields: the inputs of UNA's person and organization forms
//! (`bx_person`, `bx_organization` in `sys_form_inputs`) become field
//! definitions, the pre-lists they draw from become lists, their captions
//! become labels and the profiles' columns become values.
//!
//! - **Which inputs.** UNA's standard fields (gender, birthday and last name;
//!   an organization's category and join approval) map onto the definitions
//!   una-rs seeds for them; they keep their seeded type, list, rules and
//!   `required` (the birthday and category aren't required, as seeded).
//!   Inputs of the site's own (`module = 'custom'`) become custom
//!   definitions of the same name. The profile modules' other inputs (name,
//!   description, pictures, privacy selectors, counters, buttons) are kept
//!   elsewhere or not needed (`system`); headers, buttons and hidden inputs
//!   carry no value (`layout`); locations, files, nested forms, custom
//!   inputs, times and passwords have no una-rs type yet
//!   (`unsupported_type`). Each is counted.
//! - **One name, one field.** A name is one field across both forms, as the
//!   labels (`form.fields.<name>`), search and the admin API need. Where an
//!   organization's input has the name of a person's field (one una-rs has,
//!   or one this source brings), the person's keeps it and the
//!   organization's is imported as `<name>_org`, worded by its own caption;
//!   if that is taken too, it is skipped. The rule depends only on the
//!   source and the definitions, so the first run decides it for good.
//! - **Types.** text, textarea (rich text when it takes HTML), number and
//!   slider (whole numbers), price, datepicker and dateselect (a date),
//!   datetime, checkbox and switcher (yes only: UNA shows nothing for no),
//!   select, radio set, select multiple, checkbox set, double range.
//! - **Displays.** Active in `<form>_add` is sign-up, in `<form>_edit` the
//!   edit form, in `<form>_view` or `<form>_view_full` the profile's
//!   information; the position is the add display's order, else the edit's,
//!   else the views', else its order where it is switched off.
//!   `visible_for_levels` of the view displays limits who sees the field
//!   (`map::levels_to_roles`, where levels 2 and 3 are both `member`);
//!   levels una-rs has no role for leave it to admins, never to everyone. A
//!   role limit binds the field's owner too in una-rs, as UNA's masks do,
//!   so an add or edit display whose mask leaves out ordinary members
//!   (level 3) isn't imported as sign-up or edit: members aren't offered a
//!   field staff fill in. The join approval stays hidden, as una-rs seeds
//!   it: its organizations have no members to approve yet.
//! - **Privacy.** An input with privacy on lets its owner choose
//!   (`audience_choosable`, public by default as UNA's); each owner's choice
//!   in `sys_form_inputs_privacy` maps with `map::privacy`, and what can't be
//!   expressed becomes private and is counted. Otherwise a value is public.
//!   UNA hides a whole profile from viewers its own `allow_view_to` leaves
//!   out, and una-rs's values have an audience of their own, so a profile's
//!   privacy bounds its values: a value its owner may choose for gets the
//!   stricter of the two audiences, and a value of a field whose audience
//!   is fixed and wider than the profile's isn't imported (and one imported
//!   before is removed), counted as `profile_restricted`.
//! - **Rules.** For custom fields, UNA's `length` and `date_range` checkers
//!   become lengths and ages, `required` and `unique` carry over; other
//!   checkers (patterns in PHP's syntax among them) are left out and counted.
//! - **Lists.** `Sex`, `Country` and the organization categories are una-rs's
//!   standard lists; a list of the site's own is made with UNA's key. Only
//!   lists the imported fields draw from are read. Values una-rs can't hold,
//!   or past a list's 200, are counted and left out. The import adds values
//!   to standard and imported lists and never removes or reorders one; it
//!   never touches a list an admin made, and never brings back an imported
//!   list or value an admin deleted.
//! - **Labels.** Captions, info lines and list values in each language una-rs
//!   has, served or switched off (others are counted) become message overrides marked as the
//!   importer's. One an admin wrote is never replaced, one an admin removed
//!   is not written again, and one the same as the built-in catalog's is not
//!   written.
//! - **Values** are read from the data tables by column name (`SELECT *`) and
//!   checked as a profile write checks them (`una_fields::check_value`); one
//!   that fails is counted and left out, never the import. A set is a bitmask
//!   of list values 1 to 63; bits the list has no value for are dropped and
//!   counted. Dates follow the input's `db_pass`: `Date` and `DateTime` are
//!   columns, `DateUtc` a timestamp of UTC's midnight (read exactly), `DateTs`
//!   one of the UNA server's midnight (read as the day nearest it in UTC),
//!   and the date and time ones instants. Every run reads every profile, as
//!   the profiles step does, and writes only values that differ; `--full`
//!   also removes values of imported fields on imported profiles the source
//!   no longer has a value for. A value the source has but that no longer
//!   passes the checks (a birthday's age range as time passes) is skipped
//!   and counted, never removed for it. Values of fields an admin made are
//!   never touched.
//! - **Re-runs and admins.** An imported definition, list, list value or
//!   label has an `import_ids` row with what the importer last wrote of it
//!   (`written`). A definition whose type, list, rules, requirement,
//!   displays, roles or audience differ from that was changed by an admin
//!   and is left as they have it; its values are still imported, checked
//!   against it as it is now. One the admin only reordered keeps the
//!   admin's position while the rest still follows UNA. Labels changed
//!   alone don't count. One an admin deleted stays deleted. A name an
//!   admin's field has is skipped. On `--full` a custom definition whose
//!   input UNA no longer has is deleted (its values purged by the fields
//!   module's job), unless an admin changed it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::mysql::MySqlRow;
use sqlx::{PgConnection, Row, ValueRef};
use una_content::Audience;
use una_core::Id;
use una_fields::{
    Definitions, FieldDef, FieldForm, FieldRules, FieldType, ListValues, MAX_FIELDS_PER_FORM,
    MAX_HELP_CHARS, MAX_LABEL_CHARS, MAX_LIST_VALUES, MAX_LISTS, MAX_TEXT_CHARS, Snapshot,
    StoredCell, StoredValue,
};
use una_identity::{FieldAudience, FieldValue};
use una_kernel::SiteSettings;

use crate::map::{self, Entity, Privacy};
use crate::source::{int, rows_if_installed, text};
use crate::{BATCH, Import};

const FIELD: &str = "field";
const LIST: &str = "field_list";
const LIST_VALUE: &str = "field_list_value";
const VALUE: &str = "field_value";
const LABEL: &str = "field_label";

/// Rows deleted per statement when a field's values are dropped.
const RESET_BATCH: i64 = 5_000;

/// One of UNA's profile forms.
struct Form {
    form: FieldForm,
    object: &'static str,
    /// The module whose inputs are its own, standard or system.
    module: &'static str,
    /// Its inputs that are una-rs's seeded standard fields, by the same name.
    standard: &'static [&'static str],
    /// Standard fields una-rs hides on purpose, whatever UNA shows.
    hidden: &'static [&'static str],
    /// Its profiles with their data row, after a UNA profile id.
    values_sql: &'static str,
}

const FORMS: [Form; 2] = [
    Form {
        form: FieldForm::Person,
        object: "bx_person",
        module: "bx_persons",
        standard: &["gender", "birthday", "last_name"],
        hidden: &[],
        values_sql: "SELECT p.id AS una_profile_id, d.* FROM sys_profiles p JOIN bx_persons_data d ON d.id = p.content_id
                     WHERE p.type = 'bx_persons' AND p.id > ? ORDER BY p.id LIMIT ?",
    },
    Form {
        form: FieldForm::Organization,
        object: "bx_organization",
        module: "bx_organizations",
        standard: &["org_cat", "join_confirmation"],
        // una-rs's organizations have no members to approve yet.
        hidden: &["join_confirmation"],
        values_sql: "SELECT p.id AS una_profile_id, d.* FROM sys_profiles p JOIN bx_organizations_data d ON d.id = p.content_id
                     WHERE p.type = 'bx_organizations' AND p.id > ? ORDER BY p.id LIMIT ?",
    },
];

/// A row of `sys_form_inputs`.
struct Input {
    id: i64,
    form: usize,
    module: String,
    name: String,
    values: String,
    una_type: String,
    caption: String,
    info: String,
    required: bool,
    unique: bool,
    html: bool,
    privacy: bool,
    checker: String,
    checker_params: String,
    db_pass: String,
}

/// Where an input is active, from `sys_form_display_inputs`.
#[derive(Default)]
struct Shown {
    signup: Option<i64>,
    edit: Option<i64>,
    view: Option<i64>,
    /// `visible_for_levels` of the add and edit displays it is active in.
    signup_levels: Option<i64>,
    edit_levels: Option<i64>,
    /// `visible_for_levels` of each view display it is active in.
    view_levels: Vec<i64>,
    /// Its order in a display it is switched off in, for its position.
    inactive: Option<i64>,
}

/// An imported field, for the values and labels.
struct Held {
    input: usize,
    def: i64,
    /// UNA's column, which holds its values.
    column: String,
    /// The una-rs name, which its labels are keyed by.
    name: String,
}

/// `field_defs` as the import compares and records it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Spec {
    field_type: FieldType,
    list: Option<String>,
    rules: FieldRules,
    required: bool,
    unique: bool,
    displays: Vec<String>,
    visible_to: Vec<String>,
    audience_default: FieldAudience,
    audience_choosable: bool,
    position: i32,
}

impl Spec {
    /// The same but for the position, which an admin may change alone.
    fn same_but_position(&self, other: &Self) -> bool {
        Self {
            position: other.position,
            ..self.clone()
        } == *other
    }
}

struct DefRow {
    id: i64,
    form: String,
    name: String,
    module: String,
    spec: Spec,
    live: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// An `import_ids` row: what a legacy row became and what was written.
struct Mapped {
    id: i64,
    written: Option<serde_json::Value>,
}

/// Imports UNA's profile fields, their lists, labels and values. Runs after
/// profiles, whose ids the values need. A site without the fields module
/// is passed over.
pub(crate) async fn fields(import: &mut Import<'_>) -> anyhow::Result<()> {
    let Some(definitions) = import.state.try_ext::<Definitions>() else {
        tracing::warn!("the fields module isn't running; profile fields are not imported");
        return Ok(());
    };
    let inputs = read_inputs(import).await?;
    let shown = read_displays(import).await?;
    let (held, list_labels, resets) = definitions_step(import, &inputs, &shown).await?;
    // Values of a field whose shape changed go in batches, outside the
    // definitions' lock; this run brings them again.
    for field in resets {
        reset(import, field).await?;
    }
    definitions.reload(import.state.db()).await?;
    let snapshot = definitions.current();
    labels(import, &inputs, &held, &list_labels).await?;
    for (index, form) in FORMS.iter().enumerate() {
        let fields: Vec<&Held> = held
            .iter()
            .filter(|h| inputs[h.input].form == index)
            .collect();
        values(import, &snapshot, form, &inputs, &fields).await?;
    }
    Ok(())
}

async fn read_inputs(import: &Import<'_>) -> anyhow::Result<Vec<Input>> {
    let rows = sqlx::query(
        "SELECT id, object, module, name, `values`, type, caption_system, caption, info, required, `unique`,
                html, privacy, checker_func, checker_params, db_pass
         FROM sys_form_inputs WHERE object IN ('bx_person', 'bx_organization') ORDER BY id",
    )
    .fetch_all(&import.source)
    .await?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let object = text(r, "object");
            let form = FORMS.iter().position(|f| f.object == object)?;
            let caption = text(r, "caption");
            Some(Input {
                id: int(r, "id"),
                form,
                module: text(r, "module"),
                name: text(r, "name"),
                values: text(r, "values"),
                una_type: text(r, "type"),
                caption: if caption.is_empty() {
                    text(r, "caption_system")
                } else {
                    caption
                },
                info: text(r, "info"),
                required: int(r, "required") != 0,
                unique: int(r, "unique") != 0,
                html: int(r, "html") != 0,
                privacy: int(r, "privacy") != 0,
                checker: text(r, "checker_func"),
                checker_params: text(r, "checker_params"),
                db_pass: text(r, "db_pass"),
            })
        })
        .collect())
}

async fn read_displays(import: &Import<'_>) -> anyhow::Result<HashMap<(usize, String), Shown>> {
    let rows = sqlx::query(
        "SELECT display_name, input_name, visible_for_levels, active, `order` FROM sys_form_display_inputs
         WHERE display_name IN ('bx_person_add', 'bx_person_edit', 'bx_person_view', 'bx_person_view_full',
                                'bx_organization_add', 'bx_organization_edit', 'bx_organization_view',
                                'bx_organization_view_full')",
    )
    .fetch_all(&import.source)
    .await?;
    let mut shown: HashMap<(usize, String), Shown> = HashMap::new();
    for row in &rows {
        let active = int(row, "active") != 0;
        let display = text(row, "display_name");
        let Some((form, rest)) = FORMS.iter().enumerate().find_map(|(i, f)| {
            display
                .strip_prefix(f.object)
                .and_then(|r| r.strip_prefix('_'))
                .map(|r| (i, r.to_owned()))
        }) else {
            continue;
        };
        let entry = shown.entry((form, text(row, "input_name"))).or_default();
        let order = int(row, "order");
        let levels = int(row, "visible_for_levels");
        if !active {
            if rest == "add" || entry.inactive.is_none() {
                entry.inactive = Some(order);
            }
            continue;
        }
        match rest.as_str() {
            "add" => {
                entry.signup = Some(order);
                entry.signup_levels = Some(levels);
            }
            "edit" => {
                entry.edit = Some(order);
                entry.edit_levels = Some(levels);
            }
            "view" | "view_full" => {
                entry.view = Some(entry.view.map_or(order, |o| o.min(order)));
                entry.view_levels.push(levels);
            }
            _ => {}
        }
    }
    Ok(shown)
}

/// The pre-list an input's `values` names (`#!Key`).
fn list_key(values: &str) -> Option<&str> {
    values.trim().strip_prefix("#!").filter(|k| !k.is_empty())
}

/// UNA's input type as a una-rs type, with whether it holds whole numbers,
/// or why it's skipped.
fn field_type(input: &Input) -> Result<(FieldType, bool), &'static str> {
    Ok(match input.una_type.as_str() {
        "text" => (FieldType::Text, false),
        "textarea" if input.html => (FieldType::RichText, false),
        "textarea" => (FieldType::Textarea, false),
        "number" | "slider" => (FieldType::Number, true),
        "price" => (FieldType::Number, false),
        "datepicker" | "dateselect" => (FieldType::Date, false),
        "datetime" => (FieldType::Datetime, false),
        "checkbox" | "switcher" => (FieldType::Boolean, false),
        "select" => (FieldType::Select, false),
        "radio_set" => (FieldType::Radio, false),
        "select_multiple" => (FieldType::MultiSelect, false),
        "checkbox_set" => (FieldType::Checkboxes, false),
        "doublerange" => (FieldType::Range, true),
        "block_header" | "block_end" | "submit" | "button" | "reset" | "image" | "input_set"
        | "hidden" | "value" | "captcha" => return Err("layout"),
        _ => return Err("unsupported_type"),
    })
}

/// A custom field's rules from UNA's checker; `true` when some of it was
/// left out.
fn rules(input: &Input, field_type: FieldType, integer: bool) -> (FieldRules, bool) {
    let mut rules = FieldRules {
        integer,
        ..FieldRules::default()
    };
    let params = crate::php::unserialize(input.checker_params.as_bytes()).ok();
    let param = |key: &str| {
        params
            .as_ref()
            .and_then(|p| p.get(key))
            .and_then(|v| v.as_i64())
            .and_then(|n| u32::try_from(n).ok())
    };
    let is_text = matches!(
        field_type,
        FieldType::Text | FieldType::Textarea | FieldType::RichText
    );
    let mut dropped = false;
    match input.checker.to_ascii_lowercase().as_str() {
        "" | "avail" => {}
        "length" if is_text => {
            rules.min_length = param("min").filter(|n| *n > 0);
            rules.max_length = param("max").map(|n| n.min(MAX_TEXT_CHARS as u32));
        }
        "date_range" if field_type == FieldType::Date => {
            rules.min_age = param("min");
            rules.max_age = param("max");
        }
        _ => dropped = true,
    }
    if rules.check(field_type).is_err() {
        return (
            FieldRules {
                integer,
                ..FieldRules::default()
            },
            true,
        );
    }
    (rules, dropped)
}

/// Roles that see a field in the information, from the view displays'
/// level masks; `true` when no role matched and it was left to admins.
fn visible_to(levels: &[i64]) -> (Vec<String>, bool) {
    let mut roles = BTreeSet::new();
    if levels.is_empty() {
        return (Vec::new(), false);
    }
    for mask in levels {
        match map::levels_to_roles(*mask) {
            None => return (Vec::new(), false),
            Some(some) => roles.extend(some),
        }
    }
    if roles.is_empty() {
        (vec!["admin".to_owned()], true)
    } else {
        (roles.into_iter().collect(), false)
    }
}

/// Whether a display's level mask lets ordinary members (level 3) in.
fn members_in(levels: Option<i64>) -> bool {
    levels.is_none_or(|mask| {
        map::levels_to_roles(mask).is_none_or(|roles| roles.iter().any(|r| r == "member"))
    })
}

/// The displays an input is imported with; `true` when an add or edit
/// display was left out for being staff's only.
fn displays(shown: Option<&Shown>) -> (Vec<String>, bool) {
    let Some(shown) = shown else {
        return (Vec::new(), false);
    };
    let mut staff_only = false;
    let mut displays = Vec::new();
    for (display, at, levels) in [
        ("signup", shown.signup, shown.signup_levels),
        ("edit", shown.edit, shown.edit_levels),
    ] {
        if at.is_none() {
            continue;
        }
        if members_in(levels) {
            displays.push(display.to_owned());
        } else {
            staff_only = true;
        }
    }
    if shown.view.is_some() {
        displays.push("info".to_owned());
    }
    (displays, staff_only)
}

fn position(shown: Option<&Shown>) -> i32 {
    shown
        .and_then(|s| s.signup.or(s.edit).or(s.view).or(s.inactive))
        .and_then(|o| i32::try_from(o).ok())
        .unwrap_or(1_000)
}

/// An organization field's name where a person's has its own: `<name>_org`,
/// within 32 characters.
fn org_name(name: &str) -> String {
    let stem: String = name.chars().take(28).collect();
    format!("{}_org", stem.trim_end_matches('_'))
}

async fn advisory(conn: &mut PgConnection, key: &str) -> anyhow::Result<()> {
    sqlx::query_scalar!(
        r#"SELECT true AS "locked!" FROM pg_advisory_xact_lock(hashtextextended($1, 0))"#,
        key,
    )
    .fetch_one(conn)
    .await?;
    Ok(())
}

async fn mapped(conn: &mut PgConnection, entity: &str) -> anyhow::Result<HashMap<i64, Mapped>> {
    Ok(sqlx::query!(
        "SELECT legacy_id, id, written FROM import_ids WHERE entity = $1",
        entity
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .map(|r| {
        (
            r.legacy_id,
            Mapped {
                id: r.id,
                written: r.written,
            },
        )
    })
    .collect())
}

/// Records what a legacy row became, and what was written of it.
async fn remember(
    conn: &mut PgConnection,
    entity: &str,
    legacy: i64,
    id: i64,
    written: Option<serde_json::Value>,
) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO import_ids (entity, legacy_id, id, imported_at, written) VALUES ($1, $2, $3, now(), $4)
         ON CONFLICT (entity, legacy_id) DO UPDATE SET id = EXCLUDED.id, imported_at = now(), written = EXCLUDED.written",
        entity,
        legacy,
        id,
        written,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// What an input will become, before the lists it needs are known.
struct Plan {
    input: usize,
    name: String,
    standard: bool,
    field_type: FieldType,
    integer: bool,
    list: Option<String>,
    /// The definition it maps to, by index; `None` for a new one.
    target: Option<usize>,
    written: Option<Spec>,
    known: bool,
}

type Planned = (Vec<Held>, Vec<(String, String)>, Vec<i64>);

/// What becomes of each input, with the lists they draw from, in one
/// transaction holding the definitions' and lists' locks and every
/// definition's row. Answers the fields whose values are imported, the
/// list values' labels, and fields whose values are to go.
async fn definitions_step(
    import: &mut Import<'_>,
    inputs: &[Input],
    shown: &HashMap<(usize, String), Shown>,
) -> anyhow::Result<Planned> {
    let mut tx = import.state.db().rw().begin().await?;
    // As the admin API's: one writer of definitions and lists at a time,
    // and no admin change between reading a definition and writing it.
    advisory(&mut tx, "fields.definitions").await?;
    advisory(&mut tx, "fields.lists").await?;
    let mapped_fields = mapped(&mut tx, FIELD).await?;
    let mut defs = definition_rows(&mut tx).await?;
    let person_names = person_names(&defs, inputs);
    let mut planning = Planning {
        mapped: &mapped_fields,
        defs: &mut defs,
        person_names: &person_names,
    };
    let mut plans = Vec::new();
    for (index, input) in inputs.iter().enumerate() {
        if let Some(plan) = plan_input(import, index, input, &mut planning) {
            plans.push(plan);
        }
    }
    // Placeholders held names; they aren't definitions.
    defs.retain(|d| d.id != 0);

    // Only the lists of fields being imported.
    let wanted: BTreeSet<String> = plans.iter().filter_map(|p| p.list.clone()).collect();
    let (usable, list_labels) = lists(import, &mut tx, &wanted).await?;

    let mut defining = Defining {
        inputs,
        shown,
        usable: &usable,
        defs,
        resets: Vec::new(),
    };
    let mut held = Vec::new();
    for plan in plans {
        if let Some(h) = define_input(import, &mut tx, plan, &mut defining).await? {
            held.push(h);
        }
    }
    let Defining { defs, resets, .. } = defining;
    if import.full {
        forget_gone(import, &mut tx, inputs, &mapped_fields, &defs).await?;
    }
    tx.commit().await?;
    let counts = import.report.counts(FIELD);
    counts.source_total = inputs.len() as i64;
    counts.imported_total = held.len() as i64;
    Ok((held, list_labels, resets))
}

/// Every definition, locked for the transaction.
async fn definition_rows(tx: &mut PgConnection) -> anyhow::Result<Vec<DefRow>> {
    Ok(sqlx::query!(
        r#"SELECT id, form, name, type AS "field_type: FieldType", list_key, rules, required, unique_values,
                  displays, visible_to, audience_default::text AS "audience_default!", audience_choosable,
                  position, module, created_at, updated_at, deleted_at
           FROM field_defs ORDER BY id FOR UPDATE"#
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|r| DefRow {
        id: r.id,
        form: r.form,
        name: r.name,
        module: r.module,
        spec: Spec {
            field_type: r.field_type,
            list: r.list_key,
            rules: serde_json::from_value(r.rules).unwrap_or_default(),
            required: r.required,
            unique: r.unique_values,
            displays: r.displays,
            visible_to: r.visible_to,
            audience_default: FieldAudience::parse(&r.audience_default)
                .unwrap_or(FieldAudience::Private),
            audience_choosable: r.audience_choosable,
            position: r.position,
        },
        live: r.deleted_at.is_none(),
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
    .collect())
}

/// Names persons' fields have or will have: an organization's field of
/// one of them takes `<name>_org`, whatever order UNA's ids are in.
fn person_names(defs: &[DefRow], inputs: &[Input]) -> HashSet<String> {
    let mut person_names: HashSet<String> = defs
        .iter()
        .filter(|d| d.form == FieldForm::Person.as_str())
        .map(|d| d.name.clone())
        .collect();
    for input in inputs
        .iter()
        .filter(|i| FORMS[i.form].form == FieldForm::Person)
    {
        let form = &FORMS[input.form];
        let standard = input.module == form.module && form.standard.contains(&input.name.as_str());
        if (standard || input.module == "custom") && field_type(input).is_ok() {
            person_names.insert(input.name.to_ascii_lowercase());
        }
    }
    person_names
}

/// What planning the inputs reads, and the names it holds.
struct Planning<'a> {
    mapped: &'a HashMap<i64, Mapped>,
    defs: &'a mut Vec<DefRow>,
    person_names: &'a HashSet<String>,
}

/// What becomes of one input, or `None` when it isn't imported.
fn plan_input(
    import: &mut Import<'_>,
    index: usize,
    input: &Input,
    planning: &mut Planning<'_>,
) -> Option<Plan> {
    import.report.counts(FIELD).read += 1;
    let form = &FORMS[input.form];
    let standard = input.module == form.module && form.standard.contains(&input.name.as_str());
    if !standard && input.module != "custom" {
        import.report.skip(FIELD, "system");
        return None;
    }
    let (field_type, integer) = match field_type(input) {
        Ok(t) => t,
        Err(reason) => {
            import.report.skip(FIELD, reason);
            return None;
        }
    };
    let list = if field_type.is_choice() {
        match list_key(&input.values) {
            Some(key) => Some(key.to_owned()),
            None => {
                import.report.skip(FIELD, "no_list");
                return None;
            }
        }
    } else {
        None
    };
    let known = planning.mapped.get(&input.id);
    let (name, target) = plan_name(import, input, standard, known, field_type, planning)?;
    let target_list = match target {
        // A standard field draws from its seeded list.
        Some(at) if standard => planning.defs[at].spec.list.clone(),
        _ => list,
    };
    Some(Plan {
        input: index,
        name,
        standard,
        field_type,
        integer,
        list: target_list,
        target,
        written: known
            .and_then(|k| k.written.clone())
            .and_then(|w| serde_json::from_value(w).ok()),
        known: known.is_some(),
    })
}

/// The name an input's field takes and the definition it maps to, by
/// index; `None` when it can't take one.
fn plan_name(
    import: &mut Import<'_>,
    input: &Input,
    standard: bool,
    known: Option<&Mapped>,
    field_type: FieldType,
    planning: &mut Planning<'_>,
) -> Option<(String, Option<usize>)> {
    let form = &FORMS[input.form];
    let form_name = form.form.as_str();
    let defs = &mut *planning.defs;
    let person_names = planning.person_names;
    let (name, target) = if let Some(known) = known {
        match defs.iter().position(|d| d.id == known.id) {
            Some(at) if defs[at].live => (defs[at].name.clone(), Some(at)),
            _ => {
                import.report.skip(FIELD, "deleted_in_una_rs");
                return None;
            }
        }
    } else if standard {
        match defs
            .iter()
            .position(|d| d.form == form_name && d.name == input.name && d.live)
        {
            Some(at) if defs[at].module == "identity" => (input.name.clone(), Some(at)),
            Some(_) => {
                import.report.skip(FIELD, "name_taken");
                return None;
            }
            None => {
                import.report.skip(FIELD, "standard_missing");
                return None;
            }
        }
    } else {
        let lower = input.name.to_ascii_lowercase();
        if !una_fields::valid_field_name(&lower) {
            import.report.skip(FIELD, "invalid_name");
            return None;
        }
        let name = if form.form == FieldForm::Organization && person_names.contains(&lower) {
            import.report.note(FIELD, "renamed_org");
            org_name(&lower)
        } else {
            lower
        };
        // Taken in this form (a tombstone keeps its name until its values
        // are gone), or in the other: one name is one field.
        if defs.iter().any(|d| d.form == form_name && d.name == name) {
            import.report.skip(FIELD, "name_taken");
            return None;
        }
        if defs.iter().any(|d| d.form != form_name && d.name == name) {
            import.report.skip(FIELD, "name_in_other_form");
            return None;
        }
        // Holds the name for later inputs of this run.
        defs.push(DefRow {
            id: 0,
            form: form_name.to_owned(),
            name: name.clone(),
            module: "custom".to_owned(),
            spec: Spec {
                field_type,
                list: None,
                rules: FieldRules::default(),
                required: false,
                unique: false,
                displays: Vec::new(),
                visible_to: Vec::new(),
                audience_default: FieldAudience::Public,
                audience_choosable: false,
                position: 0,
            },
            live: false,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        });
        (name, None)
    };
    Some((name, target))
}

/// What defining the planned fields reads, and what it gathers.
struct Defining<'a> {
    inputs: &'a [Input],
    shown: &'a HashMap<(usize, String), Shown>,
    usable: &'a HashSet<String>,
    defs: Vec<DefRow>,
    /// Fields whose stored values no longer fit.
    resets: Vec<i64>,
}

/// Writes a planned field's definition, or `None` when it can't have one.
async fn define_input(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    plan: Plan,
    d: &mut Defining<'_>,
) -> anyhow::Result<Option<Held>> {
    let inputs = d.inputs;
    let input = &inputs[plan.input];
    let Some(desired) = desired_spec(import, &plan, input, d) else {
        return Ok(None);
    };
    let written = serde_json::to_value(&desired)?;

    let id = match plan.target {
        None => match create_def(import, tx, &plan, desired, written, d).await? {
            Some(id) => id,
            None => return Ok(None),
        },
        Some(at) => update_def(import, tx, &plan, at, desired, written, d).await?,
    };
    import.report.counts(FIELD).imported += 1;
    Ok(Some(Held {
        input: plan.input,
        def: id,
        column: input.name.clone(),
        name: plan.name,
    }))
}

/// What UNA says the field is, or `None` when it can't be imported.
fn desired_spec(
    import: &mut Import<'_>,
    plan: &Plan,
    input: &Input,
    d: &Defining<'_>,
) -> Option<Spec> {
    let form = &FORMS[input.form];
    if plan.list.as_ref().is_some_and(|l| !d.usable.contains(l)) {
        import.report.skip(FIELD, "no_list");
        return None;
    }
    let place = d.shown.get(&(input.form, input.name.clone()));
    let (visible, narrowed) = visible_to(place.map_or(&[][..], |s| &s.view_levels));
    if narrowed {
        import.report.note(FIELD, "visible_to_admins");
    }
    let (shown_in, staff_only) = displays(place);
    if staff_only {
        import.report.note(FIELD, "staff_only_form");
    }
    // What UNA says the field is.
    let desired = if plan.standard {
        let current = &d.defs[plan.target.unwrap_or_default()].spec;
        Spec {
            displays: if form.hidden.contains(&input.name.as_str()) {
                current.displays.clone()
            } else {
                shown_in
            },
            visible_to: visible,
            audience_choosable: input.privacy,
            position: position(place),
            ..current.clone()
        }
    } else {
        let (rules, dropped) = rules(input, plan.field_type, plan.integer);
        if dropped {
            import.report.note(FIELD, "checker_left_out");
        }
        let unique = input.unique && plan.field_type.can_be_unique();
        if input.unique && !unique {
            import.report.note(FIELD, "unique_left_out");
        }
        Spec {
            field_type: plan.field_type,
            list: plan.list.clone(),
            rules,
            required: input.required,
            unique,
            displays: shown_in,
            visible_to: visible,
            audience_default: FieldAudience::Public,
            audience_choosable: input.privacy,
            position: position(place),
        }
    };
    Some(desired)
}

/// A new definition, or `None` when its form has no room for one.
async fn create_def(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    plan: &Plan,
    desired: Spec,
    written: serde_json::Value,
    d: &mut Defining<'_>,
) -> anyhow::Result<Option<i64>> {
    let inputs = d.inputs;
    let input = &inputs[plan.input];
    let form_name = FORMS[input.form].form.as_str();
    let live = d
        .defs
        .iter()
        .filter(|d| d.form == form_name && d.live)
        .count() as i64;
    if live >= MAX_FIELDS_PER_FORM {
        import.report.skip(FIELD, "field_limit");
        return Ok(None);
    }
    let id = import.state.new_id()?.get();
    let row = sqlx::query!(
                    r#"INSERT INTO field_defs (id, form, name, type, list_key, rules, required, unique_values,
                                              displays, visible_to, audience_default, audience_choosable,
                                              searchable, position, module)
                       VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, ($11::text)::audience, $12, false, $13, 'custom')
                       RETURNING created_at, updated_at"#,
                    id,
                    form_name,
                    plan.name,
                    desired.field_type as FieldType,
                    desired.list,
                    serde_json::to_value(&desired.rules)?,
                    desired.required,
                    desired.unique,
                    &desired.displays,
                    &desired.visible_to,
                    desired.audience_default.as_str(),
                    desired.audience_choosable,
                    desired.position,
                )
                .fetch_one(&mut *tx)
                .await?;
    remember(&mut *tx, FIELD, input.id, id, Some(written)).await?;
    d.defs.push(DefRow {
        id,
        form: form_name.to_owned(),
        name: plan.name.clone(),
        module: "custom".to_owned(),
        spec: desired,
        live: true,
        created_at: row.created_at,
        updated_at: row.updated_at,
    });
    Ok(Some(id))
}

/// An existing definition, as UNA has it unless an admin changed it.
async fn update_def(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    plan: &Plan,
    at: usize,
    desired: Spec,
    written: serde_json::Value,
    d: &mut Defining<'_>,
) -> anyhow::Result<i64> {
    let inputs = d.inputs;
    let input = &inputs[plan.input];
    let def = &d.defs[at];
    // Changed by an admin since the importer wrote it: theirs
    // stands. Never written by it: changed since it was made.
    let changed = match &plan.written {
        Some(last) => !def.spec.same_but_position(last),
        None => def.updated_at != def.created_at,
    };
    if changed {
        import.report.note(FIELD, "kept_admin_changes");
        if !plan.known {
            remember(&mut *tx, FIELD, input.id, def.id, None).await?;
        }
    } else {
        // Reordered by an admin: their position stays.
        let reordered = plan
            .written
            .as_ref()
            .is_some_and(|last| last.position != def.spec.position);
        let applied = if reordered {
            import.report.note(FIELD, "kept_admin_order");
            Spec {
                position: def.spec.position,
                ..desired.clone()
            }
        } else {
            desired.clone()
        };
        if def.spec != applied {
            let old = &def.spec;
            if !old.field_type.stored_like(applied.field_type)
                || old.list != applied.list
                || old.unique != applied.unique
            {
                d.resets.push(def.id);
            }
            let done = sqlx::query!(
                            "UPDATE field_defs SET type = $2, list_key = $3, rules = $4, required = $5, unique_values = $6,
                                    displays = $7, visible_to = $8, audience_default = ($9::text)::audience,
                                    audience_choosable = $10, position = $11, updated_at = now()
                             WHERE id = $1 AND updated_at = $12",
                            def.id,
                            applied.field_type as FieldType,
                            applied.list,
                            serde_json::to_value(&applied.rules)?,
                            applied.required,
                            applied.unique,
                            &applied.displays,
                            &applied.visible_to,
                            applied.audience_default.as_str(),
                            applied.audience_choosable,
                            applied.position,
                            def.updated_at,
                        )
                        .execute(&mut *tx)
                        .await?;
            anyhow::ensure!(
                done.rows_affected() == 1,
                "field {} changed while the import held it",
                def.id
            );
        }
        if plan.written.as_ref() != Some(&desired) {
            remember(&mut *tx, FIELD, input.id, def.id, Some(written)).await?;
        }
    }
    if plan.standard {
        import.report.note(FIELD, "standard");
    }
    Ok(def.id)
}

/// Inputs UNA no longer has: their custom definitions go, unless an admin
/// changed them; a standard one is only no longer mapped.
async fn forget_gone(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    inputs: &[Input],
    mapped_fields: &HashMap<i64, Mapped>,
    defs: &[DefRow],
) -> anyhow::Result<()> {
    let present: HashSet<i64> = inputs.iter().map(|i| i.id).collect();
    let mut forget = Vec::new();
    for (legacy, known) in mapped_fields {
        if present.contains(legacy) {
            continue;
        }
        forget.push(*legacy);
        let Some(def) = defs.iter().find(|d| d.id == known.id && d.live) else {
            continue;
        };
        if def.module == "identity" {
            continue;
        }
        let last: Option<Spec> = known
            .written
            .clone()
            .and_then(|w| serde_json::from_value(w).ok());
        let changed = match &last {
            Some(last) => !def.spec.same_but_position(last),
            None => def.updated_at != def.created_at,
        };
        if changed {
            import.report.note(FIELD, "kept_admin_changes");
            continue;
        }
        if una_fields::tombstone(import.state, &mut *tx, Id::from_raw(def.id)).await? {
            import.report.counts(FIELD).removed += 1;
        }
    }
    sqlx::query!(
        "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        FIELD,
        &forget
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Lists the fields being imported draw from, in the definitions'
/// transaction. Answers the keys una-rs has a list for and the labels of
/// the values the import may word: `(label key, UNA key)`.
async fn lists(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    wanted: &BTreeSet<String>,
) -> anyhow::Result<(HashSet<String>, Vec<(String, String)>)> {
    let mut usable = HashSet::new();
    let mut labels = Vec::new();
    if wanted.is_empty() {
        return Ok((usable, labels));
    }
    let pre_lists: HashMap<String, i64> = sqlx::query("SELECT id, `key` FROM sys_form_pre_lists")
        .fetch_all(&import.source)
        .await?
        .iter()
        .map(|r| (text(r, "key"), int(r, "id")))
        .collect();
    let keys: Vec<String> = wanted.iter().cloned().collect();
    let ours = mapped(tx, LIST).await?;
    let our_values = mapped(tx, LIST_VALUE).await?;
    let existing: HashMap<String, String> = sqlx::query!(
        "SELECT key, module FROM field_lists WHERE key = ANY($1)",
        &keys
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|r| (r.key, r.module))
    .collect();
    let mut count = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM field_lists"#)
        .fetch_one(&mut *tx)
        .await?;
    let mut values = list_values_of(tx, &keys).await?;

    for key in wanted {
        import.report.counts(LIST).read += 1;
        if !una_fields::valid_list_key(key) {
            import.report.skip(LIST, "invalid_key");
            continue;
        }
        let legacy = pre_lists.get(key).copied();
        let imported = legacy.is_some_and(|l| ours.contains_key(&l));
        match existing.get(key).map(String::as_str) {
            Some("identity") => import.report.note(LIST, "standard"),
            Some(_) if imported => {}
            Some(_) => {
                // An admin's list of that key: fields still draw from it,
                // as it is.
                import.report.skip(LIST, "admin_list");
                usable.insert(key.clone());
                continue;
            }
            None if imported => {
                import.report.skip(LIST, "deleted_in_una_rs");
                continue;
            }
            None => {
                let Some(legacy) = legacy else {
                    import.report.skip(LIST, "no_list");
                    continue;
                };
                if count >= MAX_LISTS {
                    import.report.skip(LIST, "list_limit");
                    continue;
                }
                sqlx::query!(
                    "INSERT INTO field_lists (key, module) VALUES ($1, 'custom')",
                    key
                )
                .execute(&mut *tx)
                .await?;
                remember(tx, LIST, legacy, legacy, None).await?;
                count += 1;
            }
        }
        import.report.counts(LIST).imported += 1;
        usable.insert(key.clone());
        let have = values.entry(key.clone()).or_default();
        list_values(import, tx, key, have, &our_values, &mut labels).await?;
    }
    let counts = import.report.counts(LIST);
    counts.source_total = counts.read as i64;
    counts.imported_total = counts.imported as i64;
    Ok((usable, labels))
}

/// The values the lists `keys` name have, by list.
async fn list_values_of(
    tx: &mut PgConnection,
    keys: &[String],
) -> anyhow::Result<HashMap<String, HashSet<String>>> {
    let mut values: HashMap<String, HashSet<String>> = HashMap::new();
    for row in sqlx::query!(
        "SELECT list_key, value FROM field_list_values WHERE list_key = ANY($1)",
        keys
    )
    .fetch_all(&mut *tx)
    .await?
    {
        values.entry(row.list_key).or_default().insert(row.value);
    }
    Ok(values)
}

/// A list's values, with the labels the import may word.
async fn list_values(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    key: &String,
    have: &mut HashSet<String>,
    our_values: &HashMap<i64, Mapped>,
    labels: &mut Vec<(String, String)>,
) -> anyhow::Result<()> {
    let rows = sqlx::query(
            "SELECT id, Value, LKey, `Order` FROM sys_form_pre_values WHERE `Key` = ? AND Value <> '' ORDER BY `Order`, id",
        )
        .bind(key)
        .fetch_all(&import.source)
        .await?;
    let mut expected: Vec<String> = Vec::new();
    for row in &rows {
        import.report.counts(LIST_VALUE).read += 1;
        let value = text(row, "Value");
        let legacy = int(row, "id");
        if !una_fields::valid_list_value(&value) {
            import.report.skip(LIST_VALUE, "invalid_value");
            continue;
        }
        if !have.contains(&value) {
            if our_values.contains_key(&legacy) {
                import.report.skip(LIST_VALUE, "deleted_in_una_rs");
                continue;
            }
            if have.len() as i64 >= MAX_LIST_VALUES {
                import.report.skip(LIST_VALUE, "list_limit");
                continue;
            }
            sqlx::query!(
                "INSERT INTO field_list_values (list_key, value, position) VALUES ($1, $2, $3)
                     ON CONFLICT DO NOTHING",
                key,
                value,
                i32::try_from(int(row, "Order")).unwrap_or(i32::MAX),
            )
            .execute(&mut *tx)
            .await?;
            remember(tx, LIST_VALUE, legacy, legacy, None).await?;
            have.insert(value.clone());
            import.report.counts(LIST_VALUE).imported += 1;
        }
        let lkey = text(row, "LKey");
        if !lkey.is_empty() {
            labels.push((format!("list.{key}.{value}"), lkey));
        }
        expected.push(value);
    }
    // Those not left out, read back.
    let held = list_values_of(tx, std::slice::from_ref(key)).await?;
    let held = held.get(key);
    let here = expected
        .iter()
        .filter(|v| held.is_some_and(|h| h.contains(*v)))
        .count();
    let counts = import.report.counts(LIST_VALUE);
    counts.source_total = counts.read as i64;
    counts.imported_total += here as i64;
    Ok(())
}

/// Removes a field's values and claims in batches.
async fn reset(import: &mut Import<'_>, field: i64) -> anyhow::Result<()> {
    loop {
        let done = sqlx::query!(
            "DELETE FROM profile_field_values WHERE (profile_id, field_id, ord) IN (
                 SELECT profile_id, field_id, ord FROM profile_field_values WHERE field_id = $1 LIMIT $2)",
            field,
            RESET_BATCH,
        )
        .execute(import.state.db().rw())
        .await?;
        if done.rows_affected() == 0 {
            break;
        }
    }
    loop {
        let done = sqlx::query!(
            "DELETE FROM field_unique_values WHERE (field_id, digest) IN (
                 SELECT field_id, digest FROM field_unique_values WHERE field_id = $1 LIMIT $2)",
            field,
            RESET_BATCH,
        )
        .execute(import.state.db().rw())
        .await?;
        if done.rows_affected() == 0 {
            break;
        }
    }
    import.report.note(FIELD, "values_reset");
    Ok(())
}

/// The `import_ids` key of a label: its locale and key, hashed.
fn label_id(locale: &str, key: &str) -> i64 {
    let digest = Sha256::digest(format!("{locale}\0{key}").as_bytes());
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    i64::from_be_bytes(bytes) & i64::MAX
}

/// Captions, info lines and list values in the languages una-rs has.
async fn labels(
    import: &mut Import<'_>,
    inputs: &[Input],
    held: &[Held],
    list_labels: &[(String, String)],
) -> anyhow::Result<()> {
    let wanted = wanted_labels(inputs, held, list_labels);
    if wanted.is_empty() {
        return Ok(());
    }
    let strings = una_strings(import, &wanted).await?;
    write_labels(import, &wanted, &strings).await
}

/// (label key, UNA key, most characters), persons' first.
fn wanted_labels(
    inputs: &[Input],
    held: &[Held],
    list_labels: &[(String, String)],
) -> Vec<(String, String, usize)> {
    let mut held: Vec<&Held> = held.iter().collect();
    held.sort_by_key(|h| (inputs[h.input].form, inputs[h.input].id));
    let mut wanted: Vec<(String, String, usize)> = Vec::new();
    for h in held {
        let input = &inputs[h.input];
        if !input.caption.is_empty() {
            wanted.push((
                format!("form.fields.{}", h.name),
                input.caption.clone(),
                MAX_LABEL_CHARS,
            ));
        }
        if !input.info.is_empty() {
            wanted.push((
                format!("form.fields.{}.help", h.name),
                input.info.clone(),
                MAX_HELP_CHARS,
            ));
        }
    }
    wanted.extend(
        list_labels
            .iter()
            .map(|(key, lkey)| (key.clone(), lkey.clone(), MAX_LABEL_CHARS)),
    );
    wanted
}

/// UNA's strings of the labels' keys: (language, string) by key.
async fn una_strings(
    import: &Import<'_>,
    wanted: &[(String, String, usize)],
) -> anyhow::Result<HashMap<String, Vec<(String, String)>>> {
    let una_keys: Vec<String> = wanted
        .iter()
        .map(|w| w.1.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut strings: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for chunk in una_keys.chunks(BATCH as usize) {
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let sql = format!(
            "SELECT k.`Key` AS k, l.Name AS lang, s.`String` AS s FROM sys_localization_keys k
             JOIN sys_localization_strings s ON s.IDKey = k.ID
             JOIN sys_localization_languages l ON l.ID = s.IDLanguage
             WHERE k.`Key` IN ({placeholders}) ORDER BY l.ID"
        );
        // Only `?` placeholders are interpolated; the keys are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for key in chunk {
            query = query.bind(key);
        }
        for row in query.fetch_all(&import.source).await? {
            strings
                .entry(text(&row, "k"))
                .or_default()
                .push((text(&row, "lang"), text(&row, "s")));
        }
    }
    Ok(strings)
}

async fn write_labels(
    import: &mut Import<'_>,
    wanted: &[(String, String, usize)],
    strings: &HashMap<String, Vec<(String, String)>>,
) -> anyhow::Result<()> {
    let state = import.state;
    let i18n = state.i18n();
    // Every language the site has taken up, switched off or not: one
    // being made ready gets its labels too. The languages step, before
    // this one, gave a row to each language UNA serves that una-rs ships
    // a catalog for, so a Russian site's labels are among them.
    let served = i18n.adopted_locales(&state.settings().get::<SiteSettings>().default_locale);
    let keys: Vec<String> = wanted.iter().map(|w| w.0.clone()).collect();
    let mut tx = state.db().rw().begin().await?;
    let ours = mapped(&mut tx, LABEL).await?;
    let existing = existing_labels(&mut tx, &keys).await?;
    // What each label came to: its words, and why it was left out.
    let mut seen: HashMap<(String, String), (String, Option<&'static str>)> = HashMap::new();
    // The labels UNA has that weren't left out.
    let mut expected: Vec<((String, String), String)> = Vec::new();
    for (key, una_key, max_chars) in wanted {
        for (lang, message) in strings.get(una_key).into_iter().flatten() {
            import.report.counts(LABEL).read += 1;
            let locale = una_kernel::i18n::normalize(lang);
            if !served.contains(&locale) {
                import.report.skip(LABEL, "unserved_locale");
                continue;
            }
            let message = message.trim();
            if i18n
                .check_label("label", &locale, message, *max_chars)
                .is_err()
            {
                import.report.skip(LABEL, "invalid_label");
                continue;
            }
            let at = (locale.clone(), key.clone());
            let first = seen.get(&at);
            let left_out = match (first, existing.get(&at)) {
                (Some((words, _)), _) if words != message => Some("shared_label"),
                (Some((_, left_out)), _) => *left_out,
                (None, Some((_, source))) if source == "admin" => Some("admin_label"),
                (None, Some(_)) => None,
                (None, None) if ours.contains_key(&label_id(&locale, key)) => {
                    Some("removed_in_una_rs")
                }
                (None, None) if i18n.builtin_message(&locale, key) == Some(message) => {
                    Some("built_in")
                }
                (None, None) => None,
            };
            let again = first.is_some();
            if !again {
                seen.insert(at.clone(), (message.to_owned(), left_out));
            }
            if let Some(reason) = left_out {
                import.report.skip(LABEL, reason);
                continue;
            }
            let as_is = existing.get(&at).is_some_and(|(held, _)| held == message);
            if !again && !as_is && !write_label(&mut tx, &at, message).await? {
                import.report.skip(LABEL, "admin_label");
                continue;
            }
            if !again && !as_is {
                import.report.counts(LABEL).imported += 1;
            }
            expected.push((at, message.to_owned()));
        }
    }
    let held = existing_labels(&mut tx, &keys).await?;
    let here = expected
        .iter()
        .filter(|(at, message)| held.get(at).is_some_and(|(held, _)| held == message))
        .count();
    tx.commit().await?;
    let read = import.report.counts(LABEL).read;
    import.report.hold(LABEL, read as i64, here as i64);
    Ok(())
}

/// Writes a label and remembers it; false when an admin worded it since.
async fn write_label(
    tx: &mut PgConnection,
    at: &(String, String),
    message: &str,
) -> anyhow::Result<bool> {
    let (locale, key) = at;
    let written = sqlx::query!(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES ($1, $2, $3, 'import')
                 ON CONFLICT (locale, key) DO UPDATE SET message = EXCLUDED.message, updated_at = now()
                 WHERE i18n_messages.source = 'import'",
        locale,
        key,
        message,
    )
    .execute(&mut *tx)
    .await?;
    if written.rows_affected() == 0 {
        return Ok(false);
    }
    let what = serde_json::json!({ "locale": locale, "key": key });
    remember(tx, LABEL, label_id(locale, key), 0, Some(what)).await?;
    Ok(true)
}

/// The site's messages of `keys`: (message, source) by (locale, key).
async fn existing_labels(
    tx: &mut PgConnection,
    keys: &[String],
) -> anyhow::Result<HashMap<(String, String), (String, String)>> {
    Ok(sqlx::query!(
        "SELECT locale, key, message, source FROM i18n_messages WHERE key = ANY($1)",
        keys
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|r| ((r.locale, r.key), (r.message, r.source)))
    .collect())
}

/// A source column's value, whatever MariaDB type it has.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Raw {
    /// No column of that name.
    Missing,
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Date(NaiveDate),
    DateTime(NaiveDateTime),
    /// A type it can't read (a decimal, a time) or a zero date.
    Unknown,
}

pub(crate) fn raw(row: &MySqlRow, column: &str) -> Raw {
    match row.try_get_raw(column) {
        Ok(value) if value.is_null() => return Raw::Null,
        Ok(_) => {}
        Err(_) => return Raw::Missing,
    }
    macro_rules! probe {
        ($($t:ty),*) => {$(
            if let Ok(v) = row.try_get::<$t, _>(column) {
                return Raw::Int(i64::try_from(v).unwrap_or(i64::MAX));
            }
        )*};
    }
    probe!(i64, i32, u32, u64, i16, u16, i8, u8);
    if let Ok(v) = row.try_get::<bool, _>(column) {
        return Raw::Int(i64::from(v));
    }
    if let Ok(v) = row.try_get::<f64, _>(column) {
        return Raw::Float(v);
    }
    if let Ok(v) = row.try_get::<f32, _>(column) {
        return Raw::Float(f64::from(v));
    }
    if let Ok(v) = row.try_get::<NaiveDateTime, _>(column) {
        return Raw::DateTime(v);
    }
    if let Ok(v) = row.try_get::<NaiveDate, _>(column) {
        return Raw::Date(v);
    }
    if let Ok(v) = row.try_get::<String, _>(column) {
        return Raw::Text(v);
    }
    if let Ok(v) = row.try_get::<Vec<u8>, _>(column) {
        return Raw::Text(String::from_utf8_lossy(&v).into_owned());
    }
    Raw::Unknown
}

/// A `DateTs` timestamp, the UNA server's local midnight, as the day nearest
/// it in UTC: right for servers within half a day of UTC.
fn day_near(ts: i64) -> Option<NaiveDate> {
    DateTime::from_timestamp(ts.checked_add(43_200)?, 0).map(|t| t.date_naive())
}

/// A date from a timestamp, as the input's `db_pass` stored it: `DateUtc`
/// is UTC's midnight, read exactly; `DateTs` (and anything else) the
/// server's.
fn day_of(ts: i64, db_pass: &str) -> Option<NaiveDate> {
    if db_pass.eq_ignore_ascii_case("DateUtc") {
        DateTime::from_timestamp(ts, 0).map(|t| t.date_naive())
    } else {
        day_near(ts)
    }
}

/// `low-high`, either end possibly negative.
fn range(text: &str) -> Option<(f64, f64)> {
    let text = text.trim();
    let at = text
        .char_indices()
        .skip(1)
        .find(|(i, c)| *c == '-' && !text[..*i].ends_with(['-', 'e', 'E']))?
        .0;
    Some((
        text[..at].trim().parse().ok()?,
        text[at + 1..].trim().parse().ok()?,
    ))
}

/// A source value as the field's type sends it, `None` when it has none
/// (UNA's empty: `''`, `0`, a zero date), or why it can't be read. Bits of
/// a set the list has no value for are dropped and counted in `dropped`.
fn decode(
    raw: Raw,
    def: &FieldDef,
    snapshot: &Snapshot,
    db_pass: &str,
    dropped: &mut u64,
) -> Result<Option<FieldValue>, &'static str> {
    let as_text = |raw: &Raw| match raw {
        Raw::Text(s) => Some(s.trim().to_owned()),
        Raw::Int(n) => Some(n.to_string()),
        Raw::Float(f) => Some(f.to_string()),
        _ => None,
    };
    let list = def.list.as_deref().and_then(|l| snapshot.list(l));
    Ok(Some(match def.field_type {
        FieldType::Text | FieldType::Textarea | FieldType::RichText => {
            let Some(value) = as_text(&raw).filter(|s| !s.is_empty()) else {
                return Ok(None);
            };
            match def.field_type {
                FieldType::Text => FieldValue::Text { value },
                FieldType::Textarea => FieldValue::Textarea { value },
                _ => FieldValue::RichText { value_html: value },
            }
        }
        FieldType::Number => {
            let Some(value) = number(raw)? else {
                return Ok(None);
            };
            FieldValue::Number { value }
        }
        FieldType::Date => {
            let Some(value) = date(raw, db_pass)? else {
                return Ok(None);
            };
            FieldValue::Date { value }
        }
        FieldType::Datetime => {
            let Some(value) = datetime(raw)? else {
                return Ok(None);
            };
            FieldValue::Datetime { value }
        }
        FieldType::Boolean => {
            let yes = match raw {
                Raw::Int(n) => n != 0,
                Raw::Float(f) => f != 0.0,
                Raw::Text(s) => !s.trim().is_empty() && s.trim() != "0",
                _ => false,
            };
            if !yes {
                return Ok(None);
            }
            FieldValue::Boolean { value: true }
        }
        FieldType::Select | FieldType::Radio => {
            let Some(value) = as_text(&raw).filter(|s| !s.is_empty()) else {
                return Ok(None);
            };
            if value == "0" && !list.is_some_and(|l| l.contains(&value)) {
                return Ok(None);
            }
            if def.field_type == FieldType::Select {
                FieldValue::Select { value }
            } else {
                FieldValue::Radio { value }
            }
        }
        FieldType::MultiSelect | FieldType::Checkboxes => {
            let Some(values) = choices(raw, list, dropped)? else {
                return Ok(None);
            };
            if def.field_type == FieldType::MultiSelect {
                FieldValue::MultiSelect { values }
            } else {
                FieldValue::Checkboxes { values }
            }
        }
        FieldType::Range => {
            let Some(text) = as_text(&raw).filter(|s| !s.is_empty()) else {
                return Ok(None);
            };
            let (min, max) = range(&text).ok_or("invalid_range")?;
            FieldValue::Range { min, max }
        }
    }))
}

fn number(raw: Raw) -> Result<Option<f64>, &'static str> {
    let value = match raw {
        Raw::Int(n) => n as f64,
        Raw::Float(f) => f,
        Raw::Text(s) if s.trim().is_empty() => return Ok(None),
        Raw::Text(s) => s.trim().parse().map_err(|_| "invalid_number")?,
        _ => return Ok(None),
    };
    if value == 0.0 {
        return Ok(None);
    }
    Ok(Some(value))
}

fn date(raw: Raw, db_pass: &str) -> Result<Option<NaiveDate>, &'static str> {
    let value = match raw {
        Raw::Date(d) => d,
        Raw::DateTime(t) => t.date(),
        Raw::Int(ts) if ts > 0 => day_of(ts, db_pass).ok_or("invalid_date")?,
        Raw::Text(s) if s.trim().is_empty() || s.starts_with("0000") => return Ok(None),
        Raw::Text(s) => match s.trim().parse::<i64>() {
            Ok(ts) if ts > 0 => day_of(ts, db_pass).ok_or("invalid_date")?,
            Ok(_) => return Ok(None),
            Err(_) => {
                NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| "invalid_date")?
            }
        },
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn datetime(raw: Raw) -> Result<Option<DateTime<Utc>>, &'static str> {
    let value = match raw {
        Raw::DateTime(t) => t.and_utc(),
        Raw::Date(d) => d.and_hms_opt(0, 0, 0).ok_or("invalid_date")?.and_utc(),
        // Every `DateTime*` timestamp is an instant.
        Raw::Int(ts) if ts > 0 => DateTime::from_timestamp(ts, 0).ok_or("invalid_date")?,
        Raw::Text(s) if s.trim().is_empty() || s.starts_with("0000") => return Ok(None),
        Raw::Text(s) => NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S")
            .map_err(|_| "invalid_date")?
            .and_utc(),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

/// The chosen values of a set the list has.
fn choices(
    raw: Raw,
    list: Option<&ListValues>,
    dropped: &mut u64,
) -> Result<Option<Vec<String>>, &'static str> {
    let mask = match &raw {
        Raw::Int(n) => Some(*n),
        Raw::Text(s) => s.trim().parse::<i64>().ok(),
        _ => return Ok(None),
    };
    let chosen: Vec<String> = match (mask, &raw) {
        // `passSet`: value `v` of the list is bit `v - 1`.
        (Some(mask), _) => (0..63)
            .filter(|bit| mask & (1_i64 << bit) != 0)
            .map(|bit| (bit + 1).to_string())
            .collect(),
        (None, Raw::Text(s)) => s
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    if chosen.is_empty() {
        return Ok(None);
    }
    let known = chosen.len();
    let values: Vec<String> = chosen
        .into_iter()
        .filter(|v| list.is_some_and(|l| l.contains(v)))
        .collect();
    *dropped += (known - values.len()) as u64;
    if values.is_empty() {
        return Err("not_a_choice");
    }
    Ok(Some(values))
}

/// One stored cell, as `profile_field_values` has it.
#[derive(Debug, Clone, PartialEq)]
struct Cell {
    t: Option<String>,
    n: Option<f64>,
    d: Option<NaiveDate>,
    ts: Option<DateTime<Utc>>,
    b: Option<bool>,
}

impl From<&StoredCell> for Cell {
    fn from(cell: &StoredCell) -> Self {
        let mut c = Self {
            t: None,
            n: None,
            d: None,
            ts: None,
            b: None,
        };
        match cell {
            StoredCell::Text(t) => c.t = Some(t.clone()),
            StoredCell::Number(n) => c.n = Some(*n),
            StoredCell::Date(d) => c.d = Some(*d),
            StoredCell::Time(t) => c.ts = Some(*t),
            StoredCell::Bool(b) => c.b = Some(*b),
        }
        c
    }
}

struct Want {
    stored: StoredValue,
    audience: FieldAudience,
}

/// An audience as a field value may have it; `context` (a group's) is
/// none.
fn field_audience(audience: Audience) -> Option<FieldAudience> {
    match audience {
        Audience::Public => Some(FieldAudience::Public),
        Audience::Members => Some(FieldAudience::Members),
        Audience::Followers => Some(FieldAudience::Followers),
        Audience::Friends => Some(FieldAudience::Friends),
        Audience::Private => Some(FieldAudience::Private),
        Audience::Context | Audience::Selected => None,
    }
}

/// How few see a value with `audience`: each reaches a subset of the one
/// before it.
fn narrowness(audience: FieldAudience) -> u8 {
    match audience {
        FieldAudience::Public => 0,
        FieldAudience::Members => 1,
        FieldAudience::Followers => 2,
        FieldAudience::Friends => 3,
        FieldAudience::Private => 4,
    }
}

/// UNA's privacy as a value's audience; `None` when it can't be expressed
/// (private, then).
fn una_audience(raw: &str) -> Option<FieldAudience> {
    match map::privacy(raw) {
        Privacy::Known(a) => field_audience(a),
        _ => None,
    }
}

/// The imported fields' values of one form's profiles.
async fn values(
    import: &mut Import<'_>,
    snapshot: &Snapshot,
    form: &Form,
    inputs: &[Input],
    fields: &[&Held],
) -> anyhow::Result<()> {
    // As the server checks them now: an admin's change applies.
    let fields: Vec<(&Held, &Arc<FieldDef>)> = fields
        .iter()
        .filter_map(|h| {
            let def = snapshot
                .fields(form.form)
                .iter()
                .find(|d| d.id.get() == h.def)?;
            Some((*h, def))
        })
        .collect();
    if fields.is_empty() {
        return Ok(());
    }
    let field_ids: Vec<i64> = fields.iter().map(|(_, d)| d.id.get()).collect();
    let private: Vec<i64> = fields
        .iter()
        .filter(|(h, d)| inputs[h.input].privacy && d.audience_choosable)
        .map(|(h, _)| inputs[h.input].id)
        .collect();
    let today = import.state.clock().now().date_naive();
    let mut missing: HashSet<i64> = HashSet::new();
    let mut after = 0_i64;
    loop {
        let rows = sqlx::query(form.values_sql)
            .bind(after)
            .bind(BATCH)
            .fetch_all(&import.source)
            .await;
        // The form's inputs can outlast the module's own tables.
        let rows = rows_if_installed(rows)?;
        let Some(last) = rows.last().map(|r| int(r, "una_profile_id")) else {
            break;
        };
        after = last;
        let chosen = privacy_choices(import, &private, &rows).await?;
        let profiles: Vec<i64> = rows
            .iter()
            .filter_map(|r| import.id(Entity::Profile, int(r, "una_profile_id")))
            .map(Id::get)
            .collect();
        let gone = crate::people::gone(import.state.db().rw(), &profiles).await?;
        let mut reading = Reading {
            snapshot,
            inputs,
            fields: &fields,
            private: &private,
            today,
            chosen,
            gone,
            missing: &mut missing,
        };
        let read = read_values(import, &mut reading, &rows);
        if read.profiles.is_empty() {
            continue;
        }
        let have = stored_values(import, &read.profiles, &field_ids).await?;
        // Pairs to write, in a stable order, and pairs to remove: those the
        // profile's privacy now keeps out, and on a full run those the
        // source has no value for.
        let mut changed: Vec<(i64, i64)> = read
            .wanted
            .iter()
            .filter(|(key, want)| {
                let cells: Vec<Cell> = want.stored.cells.iter().map(Cell::from).collect();
                have.get(*key) != Some(&(cells, want.audience.as_str().to_owned()))
            })
            .map(|(key, _)| *key)
            .collect();
        changed.sort_unstable();
        let mut removed: Vec<(i64, i64)> = have
            .keys()
            .filter(|k| read.restricted.contains(k) || (import.full && !read.present.contains(k)))
            .copied()
            .collect();
        removed.sort_unstable();
        let mut now = have;
        if !changed.is_empty() || !removed.is_empty() {
            write_values(import, &read.wanted, &changed, &removed).await?;
            now = stored_values(import, &read.profiles, &field_ids).await?;
        }
        // Read back: a value nothing accounts for shows in the report.
        let here = read.wanted.keys().filter(|k| now.contains_key(*k)).count();
        let counts = import.report.counts(VALUE);
        counts.source_total = counts.read as i64;
        counts.imported_total += here as i64;
    }
    Ok(())
}

async fn privacy_choices(
    import: &Import<'_>,
    private: &[i64],
    rows: &[MySqlRow],
) -> anyhow::Result<HashMap<(i64, i64), String>> {
    // The owners' choices, for fields that let them choose; the index
    // leads on the input.
    let mut chosen: HashMap<(i64, i64), String> = HashMap::new();
    if !private.is_empty() {
        let authors: Vec<i64> = rows.iter().map(|r| int(r, "una_profile_id")).collect();
        let sql = format!(
            "SELECT input_id, author_id, allow_view_to FROM sys_form_inputs_privacy
                 WHERE input_id IN ({}) AND author_id IN ({})",
            vec!["?"; private.len()].join(", "),
            vec!["?"; authors.len()].join(", "),
        );
        // Only `?` placeholders are interpolated; the ids are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for id in private.iter().chain(&authors) {
            query = query.bind(id);
        }
        for row in query.fetch_all(&import.source).await? {
            chosen.insert(
                (int(&row, "input_id"), int(&row, "author_id")),
                text(&row, "allow_view_to"),
            );
        }
    }
    Ok(chosen)
}

/// What reading a batch of values reads against.
struct Reading<'a> {
    snapshot: &'a Snapshot,
    inputs: &'a [Input],
    fields: &'a [(&'a Held, &'a Arc<FieldDef>)],
    private: &'a [i64],
    today: NaiveDate,
    /// The owners' choices, for fields that let them choose.
    chosen: HashMap<(i64, i64), String>,
    /// The profiles deleted here, whose values went with them.
    gone: HashSet<Id>,
    /// Inputs whose column the source lacks, noted once a run.
    missing: &'a mut HashSet<i64>,
}

/// A batch's values, as read.
#[derive(Default)]
struct Read {
    profiles: Vec<i64>,
    wanted: HashMap<(i64, i64), Want>,
    /// Values the source has, imported or not: a full run keeps those.
    present: HashSet<(i64, i64)>,
    /// Values the profile's privacy keeps from being imported.
    restricted: HashSet<(i64, i64)>,
}

/// The profile a source row is of, and who UNA lets see it.
#[derive(Clone, Copy)]
struct Owner {
    profile: i64,
    legacy: i64,
    audience: FieldAudience,
    /// Deleted here: its values are counted, and none is written.
    gone: bool,
}

fn read_values(import: &mut Import<'_>, reading: &mut Reading<'_>, rows: &[MySqlRow]) -> Read {
    let mut read = Read::default();
    let fields = reading.fields;
    for row in rows {
        let legacy = int(row, "una_profile_id");
        let Some(profile) = import.id(Entity::Profile, legacy) else {
            continue;
        };
        let gone = reading.gone.contains(&profile);
        let profile = profile.get();
        if !gone {
            read.profiles.push(profile);
        }
        // UNA hides the whole profile from those its privacy leaves out.
        let profile_audience = match raw(row, "allow_view_to") {
            Raw::Missing | Raw::Null => FieldAudience::Public,
            other => match other {
                Raw::Text(s) => una_audience(&s).unwrap_or(FieldAudience::Private),
                Raw::Int(n) => una_audience(&n.to_string()).unwrap_or(FieldAudience::Private),
                _ => FieldAudience::Private,
            },
        };
        let owner = Owner {
            profile,
            legacy,
            audience: profile_audience,
            gone,
        };
        for field in fields {
            read_value(import, reading, &mut read, row, field, owner);
        }
    }
    read
}

fn read_value(
    import: &mut Import<'_>,
    reading: &mut Reading<'_>,
    read: &mut Read,
    row: &MySqlRow,
    field: &(&Held, &Arc<FieldDef>),
    owner: Owner,
) {
    let (held, def) = *field;
    let Owner {
        profile,
        legacy,
        audience: profile_audience,
        gone,
    } = owner;
    let input = &reading.inputs[held.input];
    let key = (profile, def.id.get());
    let raw = raw(row, &held.column);
    match raw {
        Raw::Missing => {
            if reading.missing.insert(input.id) {
                import.report.note(VALUE, "no_column");
            }
            return;
        }
        Raw::Unknown => {
            read.present.insert(key);
            import.report.counts(VALUE).read += 1;
            import.report.skip(VALUE, "unreadable");
            return;
        }
        _ => {}
    }
    let mut dropped = 0;
    let value = match decode(raw, def, reading.snapshot, &input.db_pass, &mut dropped) {
        Ok(Some(value)) => value,
        Ok(None) => return,
        Err(reason) => {
            read.present.insert(key);
            import.report.counts(VALUE).read += 1;
            import.report.skip(VALUE, reason);
            return;
        }
    };
    read.present.insert(key);
    import.report.counts(VALUE).read += 1;
    if gone {
        import.report.skip(VALUE, "deleted_in_una_rs");
        return;
    }
    for _ in 0..dropped {
        import.report.note(VALUE, "unknown_choice");
    }
    let stored = match una_fields::check_value(reading.snapshot, def, &value, reading.today) {
        Ok(Some(stored)) => stored,
        Ok(None) => {
            import.report.skip(VALUE, "empty");
            return;
        }
        Err(code) => {
            import.report.skip(VALUE, code);
            return;
        }
    };
    let audience = if def.audience_choosable {
        let own = if reading.private.contains(&input.id) {
            match reading.chosen.get(&(input.id, legacy)) {
                None => def.audience_default,
                Some(raw) => una_audience(raw).unwrap_or_else(|| {
                    import.report.note(VALUE, "privacy_private");
                    FieldAudience::Private
                }),
            }
        } else {
            def.audience_default
        };
        if narrowness(profile_audience) > narrowness(own) {
            import.report.note(VALUE, "profile_privacy");
            profile_audience
        } else {
            own
        }
    } else if narrowness(profile_audience) > narrowness(def.audience_default) {
        // The site fixes the value's audience wider than UNA
        // let anyone see the profile: left out.
        import.report.skip(VALUE, "profile_restricted");
        read.restricted.insert(key);
        return;
    } else {
        def.audience_default
    };
    if read.wanted.insert(key, Want { stored, audience }).is_some() {
        import.report.skip(VALUE, "second_value");
    }
}

async fn stored_values(
    import: &Import<'_>,
    profiles: &[i64],
    field_ids: &[i64],
) -> anyhow::Result<HashMap<(i64, i64), (Vec<Cell>, String)>> {
    let mut have: HashMap<(i64, i64), (Vec<Cell>, String)> = HashMap::new();
    for row in sqlx::query!(
        r#"SELECT profile_id, field_id, t, n, d, ts, b, audience::text AS "audience!"
               FROM profile_field_values WHERE profile_id = ANY($1) AND field_id = ANY($2)
               ORDER BY profile_id, field_id, ord"#,
        profiles,
        field_ids,
    )
    .fetch_all(import.state.db().rw())
    .await?
    {
        let entry = have
            .entry((row.profile_id, row.field_id))
            .or_insert_with(|| (Vec::new(), row.audience.clone()));
        entry.0.push(Cell {
            t: row.t,
            n: row.n,
            d: row.d,
            ts: row.ts,
            b: row.b,
        });
    }
    Ok(have)
}

async fn write_values(
    import: &mut Import<'_>,
    wanted: &HashMap<(i64, i64), Want>,
    changed: &[(i64, i64)],
    removed: &[(i64, i64)],
) -> anyhow::Result<()> {
    let gone: Vec<(i64, i64)> = changed.iter().chain(removed).copied().collect();
    let gone_profiles: Vec<i64> = gone.iter().map(|g| g.0).collect();
    let gone_fields: Vec<i64> = gone.iter().map(|g| g.1).collect();
    let mut tx = import.state.db().rw().begin().await?;
    sqlx::query!(
        "DELETE FROM profile_field_values v USING UNNEST($1::bigint[], $2::bigint[]) AS u(p, f)
             WHERE v.profile_id = u.p AND v.field_id = u.f",
        &gone_profiles,
        &gone_fields,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM field_unique_values v USING UNNEST($1::bigint[], $2::bigint[]) AS u(p, f)
             WHERE v.profile_id = u.p AND v.field_id = u.f",
        &gone_profiles,
        &gone_fields,
    )
    .execute(&mut *tx)
    .await?;
    let claimed = claim_unique(&mut tx, wanted, changed).await?;
    insert_values(import, &mut tx, wanted, changed, &claimed).await?;
    tx.commit().await?;
    import.report.counts(VALUE).removed += removed.len() as u64;
    Ok(())
}

async fn claim_unique(
    tx: &mut PgConnection,
    wanted: &HashMap<(i64, i64), Want>,
    changed: &[(i64, i64)],
) -> anyhow::Result<HashSet<(i64, i64)>> {
    // Values no two profiles may share, claimed in (field, digest)
    // order as profile writes do: one another profile holds is left out.
    let mut claims: Vec<(i64, Vec<u8>, i64)> = changed
        .iter()
        .filter_map(|key| {
            wanted[key]
                .stored
                .unique
                .clone()
                .map(|digest| (key.1, digest, key.0))
        })
        .collect();
    claims.sort_unstable();
    let claimed: HashSet<(i64, i64)> = if claims.is_empty() {
        HashSet::new()
    } else {
        let claim_field: Vec<i64> = claims.iter().map(|c| c.0).collect();
        let claim_digest: Vec<Vec<u8>> = claims.iter().map(|c| c.1.clone()).collect();
        let claim_profile: Vec<i64> = claims.iter().map(|c| c.2).collect();
        sqlx::query!(
                "INSERT INTO field_unique_values (field_id, digest, profile_id)
                 SELECT f, d, p FROM UNNEST($1::bigint[], $2::bytea[], $3::bigint[]) WITH ORDINALITY AS u(f, d, p, i)
                 ORDER BY i
                 ON CONFLICT DO NOTHING
                 RETURNING profile_id, field_id",
                &claim_field,
                &claim_digest,
                &claim_profile,
            )
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|r| (r.profile_id, r.field_id))
            .collect()
    };
    Ok(claimed)
}

async fn insert_values(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    wanted: &HashMap<(i64, i64), Want>,
    changed: &[(i64, i64)],
    claimed: &HashSet<(i64, i64)>,
) -> anyhow::Result<()> {
    let (mut p, mut f, mut o) = (Vec::new(), Vec::new(), Vec::new());
    let (mut t, mut n, mut d, mut ts, mut b, mut a) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    for key in changed {
        let want = &wanted[key];
        if want.stored.unique.is_some() && !claimed.contains(key) {
            import.report.skip(VALUE, "taken");
            continue;
        }
        for (ord, cell) in want.stored.cells.iter().enumerate() {
            let cell = Cell::from(cell);
            p.push(key.0);
            f.push(key.1);
            o.push(i16::try_from(ord).unwrap_or(i16::MAX));
            t.push(cell.t);
            n.push(cell.n);
            d.push(cell.d);
            ts.push(cell.ts);
            b.push(cell.b);
            a.push(want.audience.as_str().to_owned());
        }
        import.report.counts(VALUE).imported += 1;
    }
    if !p.is_empty() {
        sqlx::query!(
                "INSERT INTO profile_field_values (profile_id, field_id, ord, t, n, d, ts, b, audience)
                 SELECT p, f, o, t, n, d, ts, b, a::audience
                 FROM UNNEST($1::bigint[], $2::bigint[], $3::smallint[], $4::text[], $5::float8[], $6::date[],
                             $7::timestamptz[], $8::bool[], $9::text[])
                      AS u(p, f, o, t, n, d, ts, b, a)",
                &p,
                &f,
                &o,
                &t as &[Option<String>],
                &n as &[Option<f64>],
                &d as &[Option<NaiveDate>],
                &ts as &[Option<DateTime<Utc>>],
                &b as &[Option<bool>],
                &a,
            )
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_read_by_how_una_stored_them() {
        // Midnight of 1 June 2015 in UTC, UTC+3 and UTC-5.
        let day = NaiveDate::from_ymd_opt(2015, 6, 1);
        assert_eq!(day_of(1_433_116_800, "DateTs"), day);
        assert_eq!(day_of(1_433_116_800 - 3 * 3_600, "DateTs"), day);
        assert_eq!(day_of(1_433_116_800 + 5 * 3_600, "DateTs"), day);
        // UTC's midnight, exactly; a second before is the day before.
        assert_eq!(day_of(1_433_116_800, "DateUtc"), day);
        assert_eq!(
            day_of(1_433_116_799, "DateUtc"),
            NaiveDate::from_ymd_opt(2015, 5, 31)
        );
    }

    #[test]
    fn ranges_take_negative_ends() {
        assert_eq!(range("18-30"), Some((18.0, 30.0)));
        assert_eq!(range("-5-10"), Some((-5.0, 10.0)));
        assert_eq!(range("-10--5"), Some((-10.0, -5.0)));
        assert_eq!(range("1e-3-2"), Some((0.001, 2.0)));
        assert_eq!(range("12"), None);
    }

    #[test]
    fn view_levels_become_roles_and_never_everyone_by_mistake() {
        assert_eq!(visible_to(&[]), (Vec::new(), false));
        assert_eq!(visible_to(&[2_147_483_647]), (Vec::new(), false));
        assert_eq!(
            visible_to(&[192]),
            (vec!["admin".to_owned(), "moderator".to_owned()], false)
        );
        // Only levels una-rs has no role for: admins, not everyone.
        assert_eq!(visible_to(&[1 << 20]), (vec!["admin".to_owned()], true));
        assert!(members_in(None) && members_in(Some(2_147_483_647)));
        assert!(!members_in(Some(192)));
    }

    #[test]
    fn organization_names_beside_persons() {
        assert_eq!(org_name("motto"), "motto_org");
        let long = "a".repeat(32);
        assert_eq!(org_name(&long), format!("{}_org", "a".repeat(28)));
        assert!(una_fields::valid_field_name(&org_name(&long)));
    }

    #[test]
    fn list_references_and_types() {
        assert_eq!(list_key("#!Sex"), Some("Sex"));
        assert_eq!(list_key("a:0:{}"), None);
        let input = |t: &str, html: bool| Input {
            id: 1,
            form: 0,
            module: "custom".into(),
            name: "x".into(),
            values: String::new(),
            una_type: t.into(),
            caption: String::new(),
            info: String::new(),
            required: false,
            unique: false,
            html,
            privacy: false,
            checker: "length".into(),
            checker_params: r#"a:2:{s:3:"min";i:2;s:3:"max";i:5000;}"#.into(),
            db_pass: String::new(),
        };
        assert_eq!(
            field_type(&input("textarea", true)),
            Ok((FieldType::RichText, false))
        );
        assert_eq!(
            field_type(&input("location", false)),
            Err("unsupported_type")
        );
        assert_eq!(field_type(&input("block_header", false)), Err("layout"));
        let (rules, dropped) = rules(&input("text", false), FieldType::Text, false);
        assert!(!dropped);
        assert_eq!((rules.min_length, rules.max_length), (Some(2), Some(2_000)));
    }
}
