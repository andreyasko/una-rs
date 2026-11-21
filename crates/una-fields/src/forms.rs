//! The profile forms with the site's fields in them: each field shown in
//! sign-up or edit becomes a property of `GET /forms/{name}`'s schema named
//! `fields.<name>` (`fields.organization.<name>` for an organization's),
//! with a hint saying its widget, words, choices, audience
//! and that it is sent as an entry of the body's `fields`. Edit forms come
//! with the profile's values and the audiences chosen for them.

use futures::future::BoxFuture;
use serde_json::{Map, Value, json};
use una_acl::{Acl, RoleSet};
use una_identity::{FieldAudience, FieldValue, IdentitySettings, Looker, Relation};
use una_kernel::{
    AppState, AudienceHint, FieldCondition, FieldEntry, FieldHint, FormAdditions, FormChoice,
    FormExtension, FormRequest, Widget,
};

use crate::defs::{
    Definitions, FieldDef, FieldDisplay, FieldForm, FieldType, MAX_TEXT_CHARS, Snapshot,
};
use crate::permissions;
use crate::read;

/// Which of identity's profile forms.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ProfileForm {
    /// `identity.register`: a new account's person profile; also
    /// `identity.external_signup`, the same sign-up through a provider.
    Register,
    /// `identity.new_profile`: another profile, of the kind chosen in it.
    NewProfile,
    /// `identity.profile`: editing one.
    Edit,
}

impl ProfileForm {
    pub(crate) const ALL: [(&'static str, Self); 4] = [
        ("identity.register", Self::Register),
        ("identity.external_signup", Self::Register),
        ("identity.new_profile", Self::NewProfile),
        ("identity.profile", Self::Edit),
    ];
}

impl FormExtension for ProfileForm {
    fn extend<'a>(
        &'a self,
        state: &'a AppState,
        request: FormRequest<'a>,
    ) -> BoxFuture<'a, una_core::Result<FormAdditions>> {
        Box::pin(self.additions(state, request))
    }
}

/// What the body's array of fields is called, as identity's writes take it.
const ENTRIES: &str = "fields";

/// Every audience a field's value may have, in the order choosers list them.
const AUDIENCES: [FieldAudience; 5] = [
    FieldAudience::Public,
    FieldAudience::Members,
    FieldAudience::Followers,
    FieldAudience::Friends,
    FieldAudience::Private,
];

impl ProfileForm {
    async fn additions(
        self,
        state: &AppState,
        request: FormRequest<'_>,
    ) -> una_core::Result<FormAdditions> {
        let snapshot = state.ext::<Definitions>().current();
        let mut added = FormAdditions::default();
        match self {
            Self::Register => {
                // What the account may choose once it exists: the roles a
                // sign-up has, not the guest's who fills the form in.
                let settings = state.settings().get::<IdentitySettings>();
                let roles = una_identity::new_account_roles(&settings);
                let choose = state.ext::<Acl>().allows(&roles, permissions::SET_PRIVACY);
                let staff = state.ext::<Acl>().allows(&roles, permissions::VIEW_HIDDEN);
                add_form(
                    &mut added,
                    &snapshot,
                    FieldForm::Person,
                    FieldDisplay::Signup,
                    choose,
                    None,
                    &roles,
                    staff,
                );
            }
            Self::NewProfile => {
                let roles = RoleSet::from_names(request.roles.iter().cloned());
                let choose = state.ext::<Acl>().allows(&roles, permissions::SET_PRIVACY);
                let staff = state.ext::<Acl>().allows(&roles, permissions::VIEW_HIDDEN);
                for (form, kind) in [
                    (FieldForm::Person, "person"),
                    (FieldForm::Organization, "organization"),
                ] {
                    add_form(
                        &mut added,
                        &snapshot,
                        form,
                        FieldDisplay::Signup,
                        choose,
                        Some(kind),
                        &roles,
                        staff,
                    );
                }
            }
            Self::Edit => {
                // Without the profile there is no telling its kind, and the
                // form can't be sent anyway.
                let Some((id, item)) = request.item else {
                    return Ok(added);
                };
                let form = match item.get("kind").and_then(Value::as_str) {
                    Some("person") => FieldForm::Person,
                    Some("organization") => FieldForm::Organization,
                    _ => return Ok(added),
                };
                let roles = RoleSet::from_names(request.roles.iter().cloned());
                let choose = state.ext::<Acl>().allows(&roles, permissions::SET_PRIVACY);
                let staff = state.ext::<Acl>().allows(&roles, permissions::VIEW_HIDDEN);
                add_form(
                    &mut added,
                    &snapshot,
                    form,
                    FieldDisplay::Edit,
                    choose,
                    None,
                    &roles,
                    staff,
                );
                // The owner gets every value of a field open to their roles;
                // staff who may edit any profile only those their relation
                // to its owner reaches, as its information shows them. The
                // rest only under an elevation of the sensitive
                // `fields.view_hidden` open on this session, as
                // getProfileInfo, and recorded before they are sent. What
                // isn't filled in isn't sent back, so it stays as it is.
                let Some(owner) = una_identity::load_profiles_by_ids(state, &[id])
                    .await?
                    .into_iter()
                    .next()
                    .map(|p| p.account_id)
                else {
                    return Ok(added);
                };
                let elevation = match request.session {
                    Some(session) if staff => {
                        una_acl::elevation::open_for(state.db(), session, permissions::VIEW_HIDDEN)
                            .await?
                    }
                    _ => None,
                };
                let looker = Looker {
                    staff: false,
                    ..read::looker(state, request.account, request.acting, &roles)
                };
                let relation = una_identity::relation(state.db().ro(), looker, id, owner).await?;
                let cells = read::stored(state, id).await?;
                let mut past = Vec::new();
                for stored in read::decode(&snapshot, form, &cells) {
                    if !stored.def.shown_in(FieldDisplay::Edit) {
                        continue;
                    }
                    if !read::sees_value(relation, &roles, &stored) {
                        if elevation.is_none()
                            || !read::sees_value(Relation::Staff, &roles, &stored)
                        {
                            continue;
                        }
                        past.push(stored.def.name.clone());
                    }
                    let name = property(stored.def);
                    if stored.def.audience_choosable && choose {
                        added.values.insert(
                            format!("{name}.audience"),
                            Value::String(stored.audience.as_str().to_owned()),
                        );
                    }
                    added.values.insert(name, widget_value(&stored.value));
                }
                if let (Some(elevation), Some(account), Some(session)) =
                    (&elevation, request.account, request.session)
                    && !past.is_empty()
                {
                    let mut conn = state.db().rw().acquire().await?;
                    una_acl::elevation::record_read(
                        &mut conn,
                        state.ids(),
                        una_acl::Reader {
                            account,
                            profile: request.acting,
                            session,
                        },
                        elevation,
                        id.to_string(),
                        una_acl::Subject::profile(id),
                        serde_json::json!({ "read": "profile_fields", "form": "edit", "fields": past }),
                    )
                    .await?;
                }
            }
        }
        Ok(added)
    }
}

/// The property a field is in the form's schema: `fields.<name>` for a
/// person's, `fields.organization.<name>` for an organization's, so a new
/// profile's form, which has both kinds' fields, has one property and hint
/// for each even where both kinds have a field of one name. The entry
/// names the field by its bare name either way, and a write's problems
/// with it are under `fields.<name>`. Names hold no dots, so the two can't
/// meet.
fn property(def: &FieldDef) -> String {
    match def.form {
        FieldForm::Person => format!("{ENTRIES}.{}", def.name),
        FieldForm::Organization => format!("{ENTRIES}.organization.{}", def.name),
    }
}

/// Adds the fields of `form` that `display` shows, each only while the
/// form's `kind` is `when` when it is given.
/// A field limited to roles the form's user doesn't hold is left out,
/// unless they hold `fields.view_hidden` (`staff`).
#[allow(clippy::too_many_arguments)]
fn add_form(
    added: &mut FormAdditions,
    snapshot: &Snapshot,
    form: FieldForm,
    display: FieldDisplay,
    choose_audience: bool,
    when: Option<&str>,
    roles: &RoleSet,
    staff: bool,
) {
    for def in snapshot.fields(form) {
        if !def.shown_in(display) || !(staff || def.open_to(roles)) {
            continue;
        }
        let name = property(def);
        let choices: Vec<FormChoice> = def
            .list
            .as_deref()
            .and_then(|key| snapshot.list(key).map(|list| (key, list)))
            .map(|(key, list)| {
                list.ordered
                    .iter()
                    .map(|value| FormChoice {
                        value: value.clone(),
                        label_key: format!("list.{key}.{value}"),
                    })
                    .collect()
            })
            .unwrap_or_default();
        added
            .properties
            .push((name.clone(), schema_of(def, &choices)));
        if def.required && when.is_none() {
            added.required.push(name.clone());
        }
        let mut hint = FieldHint::named(name, widget_of(def.field_type));
        hint.label_key = Some(format!("form.fields.{}", def.name));
        hint.required = def.required;
        hint.choices = choices;
        hint.audience = (def.audience_choosable && choose_audience).then(|| AudienceHint {
            default: def.audience_default.as_str().to_owned(),
            choices: AUDIENCES.iter().map(|a| a.as_str().to_owned()).collect(),
        });
        hint.entry = Some(FieldEntry {
            list: ENTRIES.to_owned(),
            name: def.name.clone(),
            value_type: def.field_type.as_str().to_owned(),
        });
        hint.when = when.map(|kind| FieldCondition {
            field: "kind".to_owned(),
            equals: kind.to_owned(),
        });
        added.hints.push(hint);
    }
}

fn widget_of(field_type: FieldType) -> Widget {
    match field_type {
        FieldType::Text => Widget::Text,
        FieldType::Textarea => Widget::Textarea,
        FieldType::RichText => Widget::RichText,
        FieldType::Number => Widget::Number,
        FieldType::Date => Widget::Date,
        FieldType::Datetime => Widget::DateTime,
        FieldType::Boolean => Widget::Toggle,
        FieldType::Select => Widget::Select,
        FieldType::Radio => Widget::Radio,
        FieldType::MultiSelect => Widget::MultiSelect,
        FieldType::Checkboxes => Widget::Checkboxes,
        FieldType::Range => Widget::Range,
    }
}

/// The JSON Schema of the value a field's widget holds, with its rules as
/// bounds; `null` clears it.
fn schema_of(def: &FieldDef, choices: &[FormChoice]) -> Value {
    let rules = &def.rules;
    let mut schema = Map::new();
    let mut put = |key: &str, value: Value| {
        schema.insert(key.to_owned(), value);
    };
    let values: Vec<Value> = choices
        .iter()
        .map(|c| Value::String(c.value.clone()))
        .collect();
    let number = |integer: bool| {
        let mut n = Map::new();
        n.insert(
            "type".into(),
            json!(if integer { "integer" } else { "number" }),
        );
        if let Some(min) = rules.min {
            n.insert("minimum".into(), json!(min));
        }
        if let Some(max) = rules.max {
            n.insert("maximum".into(), json!(max));
        }
        Value::Object(n)
    };
    match def.field_type {
        FieldType::Text | FieldType::Textarea => {
            put("type", json!("string"));
            let max = rules
                .max_length
                .map_or(MAX_TEXT_CHARS, |n| (n as usize).min(MAX_TEXT_CHARS));
            put("maxLength", json!(max));
            if let Some(min) = rules.min_length {
                put("minLength", json!(min));
            }
        }
        FieldType::RichText => put("type", json!("string")),
        FieldType::Number => return nullable(number(rules.integer)),
        FieldType::Date => {
            put("type", json!("string"));
            put("format", json!("date"));
        }
        FieldType::Datetime => {
            put("type", json!("string"));
            put("format", json!("date-time"));
        }
        FieldType::Boolean => put("type", json!("boolean")),
        FieldType::Select | FieldType::Radio => {
            put("type", json!("string"));
            put("enum", Value::Array(values));
        }
        FieldType::MultiSelect | FieldType::Checkboxes => {
            put("type", json!("array"));
            put("items", json!({ "type": "string", "enum": values }));
            put("uniqueItems", json!(true));
            if let Some(min) = rules.min_choices {
                put("minItems", json!(min));
            }
            if let Some(max) = rules.max_choices {
                put("maxItems", json!(max));
            }
        }
        FieldType::Range => {
            let end = number(rules.integer);
            put("type", json!("object"));
            put("properties", json!({ "min": end, "max": end }));
            put("required", json!(["min", "max"]));
        }
    }
    nullable(Value::Object(schema))
}

fn nullable(schema: Value) -> Value {
    json!({ "oneOf": [schema, { "type": "null" }] })
}

/// A value as its widget holds it, which is what the entry sends back in
/// its value object.
fn widget_value(value: &FieldValue) -> Value {
    match value {
        FieldValue::Text { value }
        | FieldValue::Textarea { value }
        | FieldValue::Select { value }
        | FieldValue::Radio { value } => json!(value),
        FieldValue::RichText { value_html } => json!(value_html),
        FieldValue::Number { value } => json!(value),
        FieldValue::Date { value } => json!(value),
        FieldValue::Datetime { value } => json!(value),
        FieldValue::Boolean { value } => json!(value),
        FieldValue::MultiSelect { values } | FieldValue::Checkboxes { values } => json!(values),
        FieldValue::Range { min, max } => json!({ "min": min, "max": max }),
    }
}
