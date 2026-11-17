//! Field definitions and lists, read from the database into a snapshot
//! every server keeps in memory and reads again when the database says
//! they changed (`ext:fields.definitions`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use arc_swap::ArcSwap;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use una_core::Id;
use una_db::Db;
use una_identity::{FieldAudience, ProfileKind};
use utoipa::ToSchema;

/// The change the triggers on the definitions' tables send.
pub(crate) const CHANGE_TOPIC: &str = "fields.definitions";

/// Fields one form may have; more are left out, last by position first.
pub const MAX_FIELDS_PER_FORM: i64 = 100;
/// Characters of a text value, and of the words of a rich text one.
pub const MAX_TEXT_CHARS: usize = 2_000;
/// Values one multi-choice field may hold.
pub const MAX_CHOICES: usize = 200;
/// Characters of a pattern a text field's values must match.
pub const MAX_PATTERN_CHARS: usize = 200;
/// What a compiled pattern may take in memory: Rust's `regex` runs in time
/// linear in the input, and this bounds the automaton it builds.
const PATTERN_SIZE_LIMIT: usize = 1 << 20;

/// What kind of value a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "field_type", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    /// One line of plain text.
    Text,
    /// Several lines of plain text.
    Textarea,
    /// Sanitized HTML.
    RichText,
    Number,
    Date,
    Datetime,
    Boolean,
    /// One value of the field's list, from a dropdown.
    Select,
    /// One value of the field's list, from buttons.
    Radio,
    /// Some values of the field's list, from a dropdown.
    MultiSelect,
    /// Some values of the field's list, from checkboxes.
    Checkboxes,
    /// Two numbers, a low and a high end.
    Range,
}

impl FieldType {
    /// As [`una_identity::FieldValue::type_name`] names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Textarea => "textarea",
            Self::RichText => "rich_text",
            Self::Number => "number",
            Self::Date => "date",
            Self::Datetime => "datetime",
            Self::Boolean => "boolean",
            Self::Select => "select",
            Self::Radio => "radio",
            Self::MultiSelect => "multi_select",
            Self::Checkboxes => "checkboxes",
            Self::Range => "range",
        }
    }

    fn is_text(self) -> bool {
        matches!(self, Self::Text | Self::Textarea | Self::RichText)
    }

    pub(crate) fn is_multi(self) -> bool {
        matches!(self, Self::MultiSelect | Self::Checkboxes)
    }

    /// Draws its values from a list.
    pub fn is_choice(self) -> bool {
        matches!(
            self,
            Self::Select | Self::Radio | Self::MultiSelect | Self::Checkboxes
        )
    }

    /// One value per profile that can be compared as it is, so no two
    /// profiles need have the same (`field_defs`' check says the same).
    pub fn can_be_unique(self) -> bool {
        matches!(
            self,
            Self::Text | Self::Number | Self::Date | Self::Select | Self::Radio
        )
    }

    /// The types a field of this type may become, its own first: UNA's
    /// related types (`BxDolStudioFormsField::$aTypesRelated`), the ones
    /// that ask for the same kind of value.
    pub fn related(self) -> Vec<Self> {
        let group: &[Self] = match self {
            Self::Select | Self::Radio => &[Self::Select, Self::Radio],
            Self::MultiSelect | Self::Checkboxes => &[Self::MultiSelect, Self::Checkboxes],
            Self::Date | Self::Datetime => &[Self::Date, Self::Datetime],
            _ => &[],
        };
        std::iter::once(self)
            .chain(group.iter().copied().filter(|t| *t != self))
            .collect()
    }

    /// Whether values of `self` are stored as `other`'s are, so a field
    /// changing between them keeps its values as they are. A date and a
    /// date and time are kept in different columns.
    pub fn stored_like(self, other: Self) -> bool {
        let class = |t: Self| match t {
            Self::Select | Self::Radio => 1,
            Self::MultiSelect | Self::Checkboxes => 2,
            _ => 0,
        };
        self == other || (class(self) != 0 && class(self) == class(other))
    }
}

/// Which profiles a field belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FieldForm {
    Person,
    Organization,
}

impl FieldForm {
    /// Groups are profiles too, without fields of their own yet.
    pub fn of(kind: ProfileKind) -> Option<Self> {
        match kind {
            ProfileKind::Person => Some(Self::Person),
            ProfileKind::Organization => Some(Self::Organization),
            ProfileKind::Group => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Organization => "organization",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "person" => Some(Self::Person),
            "organization" => Some(Self::Organization),
            _ => None,
        }
    }
}

/// Where a field appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FieldDisplay {
    /// Signing up, and adding a profile to an account.
    Signup,
    /// Editing a profile.
    Edit,
    /// The profile's information.
    Info,
    /// The profile's card in lists.
    Card,
}

impl FieldDisplay {
    pub const ALL: [Self; 4] = [Self::Signup, Self::Edit, Self::Info, Self::Card];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Signup => "signup",
            Self::Edit => "edit",
            Self::Info => "info",
            Self::Card => "card",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "signup" => Some(Self::Signup),
            "edit" => Some(Self::Edit),
            "info" => Some(Self::Info),
            "card" => Some(Self::Card),
            _ => None,
        }
    }
}

/// Checks on a field's values. Each applies to some types only; rules a
/// type can't have make the definition invalid rather than ignored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FieldRules {
    /// Fewest characters (text, textarea and rich text, counting its words).
    pub min_length: Option<u32>,
    /// Most characters, at most 2,000 (as `min_length`).
    pub max_length: Option<u32>,
    /// A regular expression the whole value must match (text), in Rust's
    /// `regex` syntax, at most 200 characters.
    pub pattern: Option<String>,
    /// Smallest number (number, and both ends of a range).
    pub min: Option<f64>,
    /// Largest number (as `min`).
    pub max: Option<f64>,
    /// Whole numbers only (number and range).
    pub integer: bool,
    /// Youngest age in whole years on the server's today (date).
    pub min_age: Option<u32>,
    /// Oldest age (as `min_age`).
    pub max_age: Option<u32>,
    /// Fewest choices (multi-choice).
    pub min_choices: Option<u32>,
    /// Most choices, at most 200 (multi-choice).
    pub max_choices: Option<u32>,
}

impl FieldRules {
    /// Whether a field of `field_type` can have these rules, and why not:
    /// the check the admin API and the server's snapshot make, for rules
    /// that come from elsewhere (the importer).
    pub fn check(&self, field_type: FieldType) -> Result<(), String> {
        self.compile(field_type).map(|_| ())
    }

    /// Whether `field_type` can have these rules; the compiled pattern if
    /// they have one.
    pub(crate) fn compile(&self, field_type: FieldType) -> Result<Option<Regex>, String> {
        let text = field_type.is_text();
        let numeric = matches!(field_type, FieldType::Number | FieldType::Range);
        let only = |set: bool, allowed: bool, rule: &str| {
            if set && !allowed {
                Err(format!("`{rule}` doesn't apply to {}", field_type.as_str()))
            } else {
                Ok(())
            }
        };
        only(self.min_length.is_some(), text, "min_length")?;
        only(self.max_length.is_some(), text, "max_length")?;
        only(
            self.pattern.is_some(),
            field_type == FieldType::Text,
            "pattern",
        )?;
        only(self.min.is_some(), numeric, "min")?;
        only(self.max.is_some(), numeric, "max")?;
        only(self.integer, numeric, "integer")?;
        only(
            self.min_age.is_some(),
            field_type == FieldType::Date,
            "min_age",
        )?;
        only(
            self.max_age.is_some(),
            field_type == FieldType::Date,
            "max_age",
        )?;
        only(
            self.min_choices.is_some(),
            field_type.is_multi(),
            "min_choices",
        )?;
        only(
            self.max_choices.is_some(),
            field_type.is_multi(),
            "max_choices",
        )?;
        if self.max_length.is_some_and(|n| n as usize > MAX_TEXT_CHARS) {
            return Err(format!("`max_length` is over {MAX_TEXT_CHARS}"));
        }
        if self.max_choices.is_some_and(|n| n as usize > MAX_CHOICES) {
            return Err(format!("`max_choices` is over {MAX_CHOICES}"));
        }
        let ordered = |low: Option<f64>, high: Option<f64>, what: &str| match (low, high) {
            (Some(low), Some(high)) if low > high => {
                Err(format!("`min_{what}` is above `max_{what}`"))
            }
            _ => Ok(()),
        };
        ordered(
            self.min_length.map(f64::from),
            self.max_length.map(f64::from),
            "length",
        )?;
        ordered(
            self.min_age.map(f64::from),
            self.max_age.map(f64::from),
            "age",
        )?;
        ordered(
            self.min_choices.map(f64::from),
            self.max_choices.map(f64::from),
            "choices",
        )?;
        if let (Some(min), Some(max)) = (self.min, self.max)
            && min > max
        {
            return Err("`min` is above `max`".into());
        }
        if [self.min, self.max]
            .into_iter()
            .flatten()
            .any(|n| !n.is_finite())
        {
            return Err("`min` and `max` must be finite".into());
        }
        let Some(pattern) = &self.pattern else {
            return Ok(None);
        };
        if pattern.chars().count() > MAX_PATTERN_CHARS {
            return Err(format!("`pattern` is over {MAX_PATTERN_CHARS} characters"));
        }
        // The pattern on its own first: one that only compiles inside the
        // anchoring group (`[0-9]{5})|(.*`) would close the group and add
        // an alternative outside it, which the anchors don't hold.
        compile_pattern(pattern)?;
        // Anchored, so the rule speaks of the whole value as UNA's `preg`
        // patterns with `^…$` do.
        compile_pattern(&format!("^(?:{pattern})$")).map(Some)
    }
}

fn compile_pattern(pattern: &str) -> Result<Regex, String> {
    RegexBuilder::new(pattern)
        .size_limit(PATTERN_SIZE_LIMIT)
        .dfa_size_limit(PATTERN_SIZE_LIMIT)
        .build()
        .map_err(|e| format!("`pattern` doesn't compile: {e}"))
}

/// One field of a form, as the server checks and stores it.
#[derive(Debug, Clone)]
pub struct FieldDef {
    pub id: Id,
    pub form: FieldForm,
    pub name: String,
    pub field_type: FieldType,
    /// The list of a choice field.
    pub list: Option<String>,
    pub rules: FieldRules,
    pub(crate) pattern: Option<Regex>,
    pub required: bool,
    pub unique: bool,
    pub displays: Vec<FieldDisplay>,
    /// Roles that see it, in info, on cards and in forms (owners too);
    /// none: everyone.
    pub visible_to: Vec<String>,
    pub audience_default: FieldAudience,
    pub audience_choosable: bool,
    pub searchable: bool,
    pub position: i32,
    pub module: String,
}

impl FieldDef {
    pub fn shown_in(&self, display: FieldDisplay) -> bool {
        self.displays.contains(&display)
    }

    /// Whether someone holding `roles` may have the field at all: a field
    /// limited to some roles (`visible_to`) is shown, offered in forms and
    /// written only for holders of one of them, its owner included, as
    /// UNA's level masks bind every viewer. Staff with
    /// `fields.view_hidden` pass whatever their roles; callers say so.
    pub fn open_to(&self, roles: &una_acl::RoleSet) -> bool {
        self.visible_to.is_empty() || self.visible_to.iter().any(|r| roles.contains(r))
    }

    /// The audience a value with `stored` has now. Where its owner may
    /// choose, the one stored with the value; otherwise the field's default
    /// as it is now, whatever was stored when the value was written: a site
    /// that makes a field's audience fixed, or changes a fixed one, decides
    /// for every value it already has.
    pub fn audience_of(&self, stored: FieldAudience) -> FieldAudience {
        if self.audience_choosable {
            stored
        } else {
            self.audience_default
        }
    }

    /// Whether a value with `stored` may be searched for now: the field is
    /// searchable and the value's audience (by [`Self::audience_of`]) lets
    /// anyone signed in see it, so a search can't reveal what its owner or
    /// the site hid; a guest's search matches only the public ones. Search
    /// by field asks the definition each time (`filter`), never what was
    /// stored when the value was written, so a change applies at once.
    pub fn searchable_with(&self, stored: FieldAudience) -> bool {
        self.searchable
            && matches!(
                self.audience_of(stored),
                FieldAudience::Public | FieldAudience::Members
            )
    }
}

/// A list's values, in order and for lookups.
#[derive(Debug, Clone, Default)]
pub struct ListValues {
    pub ordered: Vec<String>,
    set: HashSet<String>,
}

impl ListValues {
    pub fn contains(&self, value: &str) -> bool {
        self.set.contains(value)
    }
}

/// Every form's fields and every list, as read at one moment.
#[derive(Debug, Default)]
pub struct Snapshot {
    /// Each form's fields by position.
    forms: HashMap<FieldForm, Vec<Arc<FieldDef>>>,
    lists: HashMap<String, ListValues>,
}

impl Snapshot {
    /// A form's fields in display order.
    pub fn fields(&self, form: FieldForm) -> &[Arc<FieldDef>] {
        self.forms.get(&form).map_or(&[], Vec::as_slice)
    }

    pub fn field(&self, form: FieldForm, name: &str) -> Option<&Arc<FieldDef>> {
        self.fields(form).iter().find(|f| f.name == name)
    }

    pub fn list(&self, key: &str) -> Option<&ListValues> {
        self.lists.get(key)
    }
}

/// The snapshot every check and read uses; never touches the database.
pub struct Definitions(ArcSwap<Snapshot>);

impl Definitions {
    pub(crate) async fn load(db: &Db) -> anyhow::Result<Self> {
        let definitions = Self(ArcSwap::from_pointee(Snapshot::default()));
        definitions.reload(db).await?;
        Ok(definitions)
    }

    pub fn current(&self) -> Arc<Snapshot> {
        self.0.load_full()
    }

    /// Reads every definition and list again, from the primary so a change
    /// just announced is there. The change listener calls it; so does the
    /// importer after writing definitions, as it runs without one.
    pub async fn reload(&self, db: &Db) -> anyhow::Result<()> {
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: Id", form AS "form!", name AS "name!", type AS "field_type!: FieldType",
                      list_key, rules AS "rules!", required AS "required!", unique_values AS "unique!",
                      displays AS "displays!", visible_to AS "visible_to!",
                      audience_default::text AS "audience_default!", audience_choosable AS "audience_choosable!",
                      searchable AS "searchable!", position AS "position!", module AS "module!"
               FROM (SELECT *, row_number() OVER (PARTITION BY form ORDER BY position, id) AS n
                     FROM field_defs WHERE deleted_at IS NULL) d
               WHERE n <= $1
               ORDER BY form, position, id"#,
            MAX_FIELDS_PER_FORM,
        )
        .fetch_all(db.rw())
        .await?;
        let values = sqlx::query!(
            "SELECT list_key, value FROM field_list_values ORDER BY list_key, position, value"
        )
        .fetch_all(db.rw())
        .await?;

        let mut lists: HashMap<String, ListValues> = HashMap::new();
        for row in values {
            let list = lists.entry(row.list_key).or_default();
            list.set.insert(row.value.clone());
            list.ordered.push(row.value);
        }
        let mut forms: HashMap<FieldForm, Vec<Arc<FieldDef>>> = HashMap::new();
        for row in rows {
            let decoded = serde_json::from_value::<FieldRules>(row.rules)
                .map_err(|e| format!("its rules don't decode: {e}"))
                .and_then(|rules| {
                    let pattern = rules.compile(row.field_type)?;
                    Ok((rules, pattern))
                });
            // A field the server can't check is left out, so no value is
            // taken for it unchecked; the admin sees why in the log.
            let (rules, pattern) = match decoded {
                Ok(decoded) => decoded,
                Err(error) => {
                    tracing::error!(form = %row.form, field = %row.name, %error, "profile field left out");
                    continue;
                }
            };
            let (Some(form), Some(audience_default)) = (
                FieldForm::parse(&row.form),
                FieldAudience::parse(&row.audience_default),
            ) else {
                tracing::error!(
                    form = %row.form,
                    field = %row.name,
                    "profile field left out: unknown form or audience"
                );
                continue;
            };
            forms.entry(form).or_default().push(Arc::new(FieldDef {
                id: row.id,
                form,
                name: row.name,
                field_type: row.field_type,
                list: row.list_key,
                rules,
                pattern,
                required: row.required,
                unique: row.unique,
                displays: row
                    .displays
                    .iter()
                    .filter_map(|d| FieldDisplay::parse(d))
                    .collect(),
                visible_to: row.visible_to,
                audience_default,
                audience_choosable: row.audience_choosable,
                searchable: row.searchable,
                position: row.position,
                module: row.module,
            }));
        }
        self.0.store(Arc::new(Snapshot { forms, lists }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a value's stored audience counts for, and whether it may be
    /// searched for, follow the definition as it is now.
    #[test]
    fn the_definition_decides_a_values_audience_unless_its_owner_may_choose() {
        use FieldAudience as A;
        let def = |choosable: bool, default: A, searchable: bool| FieldDef {
            id: Id::from_raw(1),
            form: FieldForm::Person,
            name: "city".into(),
            field_type: FieldType::Text,
            list: None,
            rules: FieldRules::default(),
            pattern: None,
            required: false,
            unique: false,
            displays: Vec::new(),
            visible_to: Vec::new(),
            audience_default: default,
            audience_choosable: choosable,
            searchable,
            position: 0,
            module: "custom".into(),
        };
        let chosen = def(true, A::Public, true);
        assert_eq!(chosen.audience_of(A::Friends), A::Friends);
        assert!(!chosen.searchable_with(A::Friends));
        assert!(chosen.searchable_with(A::Members));
        let fixed = def(false, A::Private, true);
        assert_eq!(fixed.audience_of(A::Public), A::Private);
        assert!(
            !fixed.searchable_with(A::Public),
            "stored public, private now"
        );
        let opened = def(false, A::Public, true);
        assert!(
            opened.searchable_with(A::Private),
            "stored private, public now"
        );
        assert!(!def(false, A::Public, false).searchable_with(A::Public));
    }

    fn rules(json: serde_json::Value) -> Result<FieldRules, String> {
        serde_json::from_value(json).map_err(|e| e.to_string())
    }

    #[test]
    fn rules_that_dont_decode_or_dont_fit_the_type_are_refused() {
        assert!(rules(serde_json::json!({ "max_lenght": 3 })).is_err());
        assert!(rules(serde_json::json!({ "min": "1" })).is_err());
        let min_age = rules(serde_json::json!({ "min_age": 18 })).unwrap();
        assert!(min_age.compile(FieldType::Date).is_ok());
        assert!(min_age.compile(FieldType::Text).is_err());
        let too_long = rules(serde_json::json!({ "max_length": 2001 })).unwrap();
        assert!(too_long.compile(FieldType::Text).is_err());
        let backwards = rules(serde_json::json!({ "min": 5, "max": 1 })).unwrap();
        assert!(backwards.compile(FieldType::Number).is_err());
        let ages = rules(serde_json::json!({ "min_age": 30, "max_age": 20 })).unwrap();
        assert!(ages.compile(FieldType::Date).is_err());
        let choices = rules(serde_json::json!({ "max_choices": 201 })).unwrap();
        assert!(choices.compile(FieldType::Checkboxes).is_err());
    }

    #[test]
    fn patterns_are_anchored_bounded_and_must_compile() {
        let zip = rules(serde_json::json!({ "pattern": "[0-9]{5}" })).unwrap();
        let regex = zip.compile(FieldType::Text).unwrap().unwrap();
        assert!(regex.is_match("12345"));
        assert!(!regex.is_match("x12345"), "the whole value must match");
        assert!(!regex.is_match("123456"));
        let broken = rules(serde_json::json!({ "pattern": "([a-z]" })).unwrap();
        assert!(broken.compile(FieldType::Text).is_err());
        let long = rules(serde_json::json!({ "pattern": "a".repeat(201) })).unwrap();
        assert!(long.compile(FieldType::Text).is_err());
        // Small to write, huge once compiled: refused by the size limit.
        let huge = rules(serde_json::json!({ "pattern": "(\\w{100}){100}" })).unwrap();
        assert!(huge.compile(FieldType::Text).is_err());
        assert!(zip.compile(FieldType::Textarea).is_err());
    }

    /// A pattern that closes the anchoring group itself would add an
    /// unanchored alternative that matches anything: refused, as is any
    /// pattern that doesn't compile on its own.
    #[test]
    fn patterns_cant_break_out_of_their_anchors() {
        for escape in ["[0-9]{5})|(.*", "a)|(?:.*", ")|(", "x)|.*|(y", "abc\\"] {
            let rules = rules(serde_json::json!({ "pattern": escape })).unwrap();
            assert!(
                rules.compile(FieldType::Text).is_err(),
                "{escape} was accepted"
            );
        }
        // Groups and alternatives of its own stay inside the anchors.
        let either = rules(serde_json::json!({ "pattern": "(ab)|(cd)" })).unwrap();
        let regex = either.compile(FieldType::Text).unwrap().unwrap();
        assert!(regex.is_match("ab") && regex.is_match("cd"));
        assert!(!regex.is_match("abx") && !regex.is_match("xcd"));
    }
}
