//! Declarative `TypeManifest` schema, slot validation, item payload checking,
//! canonical SHA-256 digest computation, and the in-memory `TypeRegistry`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use arc_swap::ArcSwap;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use una_core::{FieldError, Id};
use una_kernel::AppState;
use utoipa::ToSchema;

pub const CHANGE_TOPIC: &str = "types.changed";
pub const MAX_FIELDS: usize = 32;
pub const MAX_CHOICES: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "type_manifest_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum TypeManifestStatus {
    Draft,
    Published,
    Superseded,
    Discarded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TypeFieldKind {
    Text,
    LongText,
    Number,
    Boolean,
    DateTime,
    Select,
    ProfileRef,
}

/// Fixed, pre-indexed column slots on `type_items` (zero runtime DDL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub enum TypeSlot {
    #[serde(rename = "text_slot_1")]
    TextSlot1,
    #[serde(rename = "text_slot_2")]
    TextSlot2,
    #[serde(rename = "text_slot_3")]
    TextSlot3,
    #[serde(rename = "num_slot_1")]
    NumSlot1,
    #[serde(rename = "num_slot_2")]
    NumSlot2,
    #[serde(rename = "time_slot_1")]
    TimeSlot1,
    #[serde(rename = "ref_slot_1")]
    RefSlot1,
}

impl TypeSlot {
    pub fn accepts(self, kind: TypeFieldKind) -> bool {
        match self {
            Self::TextSlot1 | Self::TextSlot2 | Self::TextSlot3 => {
                matches!(kind, TypeFieldKind::Text | TypeFieldKind::Select)
            }
            Self::NumSlot1 | Self::NumSlot2 => matches!(kind, TypeFieldKind::Number),
            Self::TimeSlot1 => matches!(kind, TypeFieldKind::DateTime),
            Self::RefSlot1 => matches!(kind, TypeFieldKind::ProfileRef),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TypeFieldSpec {
    #[schema(example = "location")]
    pub name: String,
    #[schema(example = "Location")]
    pub label_en: String,
    #[schema(example = "Локация")]
    pub label_ru: String,
    pub kind: TypeFieldKind,
    #[serde(default)]
    pub required: bool,
    pub slot: Option<TypeSlot>,
    #[serde(default)]
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TypeManifestInfo {
    pub id: Id,
    pub type_key: String,
    pub version: i32,
    pub status: TypeManifestStatus,
    pub label_en: String,
    pub label_ru: String,
    pub plural_en: String,
    pub plural_ru: String,
    pub description_en: String,
    pub description_ru: String,
    pub icon: String,
    pub fields: Vec<TypeFieldSpec>,
    pub digest: String,
    pub disabled: bool,
    pub created_by: Option<Id>,
    pub published_by: Option<Id>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub published_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PublicTypeInfo {
    pub type_key: String,
    pub version: i32,
    pub label_en: String,
    pub label_ru: String,
    pub plural_en: String,
    pub plural_ru: String,
    pub description_en: String,
    pub description_ru: String,
    pub icon: String,
    pub fields: Vec<TypeFieldSpec>,
}

impl From<&TypeManifestInfo> for PublicTypeInfo {
    fn from(m: &TypeManifestInfo) -> Self {
        Self {
            type_key: m.type_key.clone(),
            version: m.version,
            label_en: m.label_en.clone(),
            label_ru: m.label_ru.clone(),
            plural_en: m.plural_en.clone(),
            plural_ru: m.plural_ru.clone(),
            description_en: m.description_en.clone(),
            description_ru: m.description_ru.clone(),
            icon: m.icon.clone(),
            fields: m.fields.clone(),
        }
    }
}

pub fn valid_key(s: &str, min_len: usize) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= min_len
        && bytes.len() <= 48
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

/// Validates field declarations, unique names, choice lists, and slot compatibility.
pub fn validate_fields(fields: &[TypeFieldSpec]) -> Result<(), Vec<FieldError>> {
    let mut errors = Vec::new();
    if fields.len() > MAX_FIELDS {
        errors.push(FieldError::new(
            "fields",
            "too_many",
            "A type manifest may declare at most 32 fields.",
        ));
    }
    let mut names = HashSet::new();
    let mut slots = HashSet::new();
    for (idx, f) in fields.iter().enumerate() {
        let prefix = format!("fields[{idx}]");
        if !valid_key(&f.name, 1) {
            errors.push(FieldError::new(
                format!("{prefix}.name"),
                "invalid_key",
                "Use lowercase letters, digits and underscores starting with a letter.",
            ));
        } else if !names.insert(f.name.clone()) {
            errors.push(FieldError::new(
                format!("{prefix}.name"),
                "duplicate",
                "Field names within a type manifest must be unique.",
            ));
        }
        if f.label_en.trim().is_empty() || f.label_en.chars().count() > 80 {
            errors.push(FieldError::new(
                format!("{prefix}.label_en"),
                "invalid_length",
                "English label must be 1 to 80 characters.",
            ));
        }
        if f.label_ru.trim().is_empty() || f.label_ru.chars().count() > 80 {
            errors.push(FieldError::new(
                format!("{prefix}.label_ru"),
                "invalid_length",
                "Russian label must be 1 to 80 characters.",
            ));
        }
        if f.kind == TypeFieldKind::Select {
            if f.choices.is_empty() || f.choices.len() > MAX_CHOICES {
                errors.push(FieldError::new(
                    format!("{prefix}.choices"),
                    "invalid_choices",
                    "Select fields require 1 to 50 non-empty choices.",
                ));
            }
        } else if !f.choices.is_empty() {
            errors.push(FieldError::new(
                format!("{prefix}.choices"),
                "unexpected_choices",
                "Only select fields may declare choices.",
            ));
        }
        if let Some(slot) = f.slot {
            if !slot.accepts(f.kind) {
                errors.push(FieldError::new(
                    format!("{prefix}.slot"),
                    "slot_mismatch",
                    "This slot does not match the field's data type.",
                ));
            } else if !slots.insert(slot) {
                errors.push(FieldError::new(
                    format!("{prefix}.slot"),
                    "duplicate_slot",
                    "Each pre-indexed slot may be bound to at most one field.",
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Extracted pre-indexed slot column values for one validated item payload.
#[derive(Debug, Default)]
pub struct ExtractedSlots {
    pub text_slot_1: Option<String>,
    pub text_slot_2: Option<String>,
    pub text_slot_3: Option<String>,
    pub num_slot_1: Option<i64>,
    pub num_slot_2: Option<i64>,
    pub time_slot_1: Option<DateTime<Utc>>,
    pub ref_slot_1: Option<i64>,
    pub normalized_data: Value,
}

/// Validates a JSON payload against a published manifest's fields and extracts
/// pre-indexed slot values. Unknown fields are rejected.
pub fn validate_item_data(
    fields: &[TypeFieldSpec],
    raw: &Value,
) -> Result<ExtractedSlots, Vec<FieldError>> {
    let Some(map) = raw.as_object() else {
        return Err(vec![FieldError::new(
            "data_json",
            "malformed",
            "Item data must be a JSON object.",
        )]);
    };
    let mut errors = Vec::new();
    let known: HashSet<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    for key in map.keys() {
        if !known.contains(key.as_str()) {
            errors.push(FieldError::new(
                format!("data.{key}"),
                "unknown_field",
                "Field is not declared in this type manifest.",
            ));
        }
    }
    let mut out = ExtractedSlots::default();
    let mut normalized = Map::new();
    for field in fields {
        let val = map.get(&field.name);
        if val.is_none() || val == Some(&Value::Null) {
            if field.required {
                errors.push(FieldError::new(
                    format!("data.{}", field.name),
                    "required",
                    "This field is required.",
                ));
            }
            continue;
        }
        let val = val.unwrap_or(&Value::Null);
        match check_field_value(field, val) {
            Ok((clean, slot_val)) => {
                normalized.insert(field.name.clone(), clean);
                if let Some(slot) = field.slot {
                    assign_slot(&mut out, slot, slot_val);
                }
            }
            Err(err) => errors.push(err),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    out.normalized_data = Value::Object(normalized);
    Ok(out)
}

enum SlotValue {
    None,
    Text(String),
    Num(i64),
    Time(DateTime<Utc>),
    Ref(i64),
}

fn assign_slot(out: &mut ExtractedSlots, slot: TypeSlot, value: SlotValue) {
    match (slot, value) {
        (TypeSlot::TextSlot1, SlotValue::Text(s)) => out.text_slot_1 = Some(s),
        (TypeSlot::TextSlot2, SlotValue::Text(s)) => out.text_slot_2 = Some(s),
        (TypeSlot::TextSlot3, SlotValue::Text(s)) => out.text_slot_3 = Some(s),
        (TypeSlot::NumSlot1, SlotValue::Num(n)) => out.num_slot_1 = Some(n),
        (TypeSlot::NumSlot2, SlotValue::Num(n)) => out.num_slot_2 = Some(n),
        (TypeSlot::TimeSlot1, SlotValue::Time(t)) => out.time_slot_1 = Some(t),
        (TypeSlot::RefSlot1, SlotValue::Ref(r)) => out.ref_slot_1 = Some(r),
        _ => {}
    }
}

fn check_field_value(field: &TypeFieldSpec, val: &Value) -> Result<(Value, SlotValue), FieldError> {
    let path = format!("data.{}", field.name);
    match field.kind {
        TypeFieldKind::Text => {
            let s = val
                .as_str()
                .map(str::trim)
                .filter(|s| (!field.required || !s.is_empty()) && s.chars().count() <= 300)
                .ok_or_else(|| {
                    FieldError::new(&path, "invalid_text", "Use up to 300 characters.")
                })?;
            Ok((json!(s), SlotValue::Text(s.to_owned())))
        }
        TypeFieldKind::LongText => {
            let s = val
                .as_str()
                .map(str::trim)
                .filter(|s| (!field.required || !s.is_empty()) && s.chars().count() <= 10_000)
                .ok_or_else(|| {
                    FieldError::new(&path, "invalid_text", "Use up to 10,000 characters.")
                })?;
            Ok((json!(s), SlotValue::None))
        }
        TypeFieldKind::Number => {
            let n = val
                .as_i64()
                .ok_or_else(|| FieldError::new(&path, "invalid_number", "Must be an integer."))?;
            Ok((json!(n), SlotValue::Num(n)))
        }
        TypeFieldKind::Boolean => {
            let b = val
                .as_bool()
                .ok_or_else(|| FieldError::new(&path, "invalid_bool", "Must be true or false."))?;
            Ok((json!(b), SlotValue::None))
        }
        TypeFieldKind::DateTime => {
            let raw = val
                .as_str()
                .ok_or_else(|| FieldError::new(&path, "invalid_datetime", "Use ISO-8601 UTC."))?;
            let dt = DateTime::parse_from_rfc3339(raw)
                .map(|d| d.with_timezone(&Utc))
                .map_err(|_| FieldError::new(&path, "invalid_datetime", "Use ISO-8601 UTC."))?;
            Ok((json!(dt.to_rfc3339()), SlotValue::Time(dt)))
        }
        TypeFieldKind::Select => {
            let s = val
                .as_str()
                .filter(|s| field.choices.iter().any(|c| c == s))
                .ok_or_else(|| {
                    FieldError::new(
                        &path,
                        "invalid_choice",
                        "Choose one of the declared options.",
                    )
                })?;
            Ok((json!(s), SlotValue::Text(s.to_owned())))
        }
        TypeFieldKind::ProfileRef => {
            let id_str = val.as_str().ok_or_else(|| {
                FieldError::new(&path, "invalid_id", "Must be a profile id string.")
            })?;
            let parsed: Id = id_str.parse().map_err(|_| {
                FieldError::new(&path, "invalid_id", "Must be a profile id string.")
            })?;
            Ok((json!(parsed.to_string()), SlotValue::Ref(parsed.get())))
        }
    }
}

pub fn manifest_digest(
    type_key: &str,
    labels: (&str, &str, &str, &str),
    fields: &[TypeFieldSpec],
) -> String {
    let payload = json!({
        "type_key": type_key,
        "label_en": labels.0,
        "label_ru": labels.1,
        "plural_en": labels.2,
        "plural_ru": labels.3,
        "fields": fields,
    });
    let canonical = serde_json::to_string(&canonical_value(&payload)).unwrap_or_default();
    let bytes = Sha256::digest(canonical.as_bytes());
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn canonical_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, Value> =
                map.iter().map(|(k, v)| (k, canonical_value(v))).collect();
            let mut out = Map::new();
            for (k, v) in sorted {
                out.insert(k.clone(), v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical_value).collect()),
        other => other.clone(),
    }
}

/// In-memory snapshot of all currently published `TypeManifest`s.
#[derive(Default)]
pub struct TypeRegistry(ArcSwap<HashMap<String, TypeManifestInfo>>);

impl TypeRegistry {
    pub async fn reload(&self, state: &AppState) -> anyhow::Result<()> {
        let rows = sqlx::query!(
            r#"SELECT id, type_key, version,
                      status AS "status: TypeManifestStatus",
                      label_en, label_ru, plural_en, plural_ru,
                      description_en, description_ru, icon, fields, digest, disabled,
                      created_by, published_by, created_at, updated_at, published_at
               FROM type_manifests
               WHERE status = 'published'"#
        )
        .fetch_all(state.db().rw())
        .await?;
        let mut map = HashMap::with_capacity(rows.len());
        for r in rows {
            let fields: Vec<TypeFieldSpec> = serde_json::from_value(r.fields).unwrap_or_default();
            map.insert(
                r.type_key.clone(),
                TypeManifestInfo {
                    id: Id::from_raw(r.id),
                    type_key: r.type_key,
                    version: r.version,
                    status: r.status,
                    label_en: r.label_en,
                    label_ru: r.label_ru,
                    plural_en: r.plural_en,
                    plural_ru: r.plural_ru,
                    description_en: r.description_en,
                    description_ru: r.description_ru,
                    icon: r.icon,
                    fields,
                    digest: r.digest,
                    disabled: r.disabled,
                    created_by: r.created_by.map(Id::from_raw),
                    published_by: r.published_by.map(Id::from_raw),
                    created_at: r.created_at,
                    updated_at: r.updated_at,
                    published_at: r.published_at,
                },
            );
        }
        self.0.store(Arc::new(map));
        Ok(())
    }

    pub fn get(&self, type_key: &str) -> Option<TypeManifestInfo> {
        self.0.load().get(type_key).cloned()
    }

    pub fn list_enabled(&self) -> Vec<PublicTypeInfo> {
        let snap = self.0.load();
        let mut items: Vec<PublicTypeInfo> = snap
            .values()
            .filter(|m| !m.disabled)
            .map(PublicTypeInfo::from)
            .collect();
        items.sort_by(|a, b| a.type_key.cmp(&b.type_key));
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Digests are stored with their manifests and compared with new ones:
    /// what one is made from can't change, its keys' order included.
    #[test]
    fn a_manifests_digest_is_what_it_was() {
        let fields = [
            TypeFieldSpec {
                name: "location".into(),
                label_en: "Location".into(),
                label_ru: "Локация".into(),
                kind: TypeFieldKind::Text,
                required: true,
                slot: Some(TypeSlot::TextSlot1),
                choices: Vec::new(),
            },
            TypeFieldSpec {
                name: "shift".into(),
                label_en: "Shift".into(),
                label_ru: "Смена".into(),
                kind: TypeFieldKind::Select,
                required: false,
                slot: None,
                choices: vec!["night".into(), "day".into()],
            },
        ];
        let labels = ("Job", "Вакансия", "Jobs", "Вакансии");
        assert_eq!(
            manifest_digest("job_listing", labels, &fields),
            "b3f9a6988d5cbd8ba3c42703ce74a7bb6bc35b923e9a1fefc056dd1df6c88821"
        );
    }
}
