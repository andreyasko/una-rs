//! Forms: a mutation endpoint's request body as JSON Schema with widget
//! hints, so clients render it without per-form code. UNA generated SQL
//! from its form definitions; here the schema comes from the same Rust
//! type the endpoint deserializes, so the two can't drift apart.

use axum::Extension;
use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use una_acl::Acl;
use una_core::{Error, Id};
use una_identity::MaybeViewer;
use una_kernel::http::{ApiResult, ApiRouter, Ext, Json, Path, Problem, Query};
use una_kernel::{
    AppState, FieldHint, FormAdditions, FormMethod, FormNotice, FormRequest, FormSpec,
    SettingsGroup,
};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_forms))
        .routes(routes!(get_form))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FormSummary {
    pub name: &'static str,
    pub module: &'static str,
    pub description: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Form {
    pub name: &'static str,
    pub description: &'static str,
    pub method: FormMethod,
    /// Where to submit: a path from the site's origin, starting with
    /// `/api/v1`; replace `{id}` with the edited item.
    pub action: String,
    /// JSON Schema of the request body; referenced types are in `$defs`.
    /// Fields the site defines (profile fields) are properties of their own,
    /// named as their hint's `field`, which say what their `entry` holds.
    #[schema(value_type = Object)]
    pub schema: Value,
    /// Fields in display order with their widgets. Fields left out render
    /// from their schema.
    pub fields: Vec<FieldHint>,
    /// The viewer holds the permission the endpoint checks first, and for
    /// an edit form may edit the item. The endpoint may still refuse, for
    /// example in a group they can't post to.
    pub allowed: bool,
    /// The edited item's current values, for edit forms asked for with `id`.
    /// The audience chosen for a field with an `audience` hint is under
    /// `<field>.audience`.
    #[schema(value_type = Option<Object>)]
    pub values: Option<Map<String, Value>>,
    /// How its fields are labelled: the site's style (Studio's Designer),
    /// or the form's own.
    pub label_style: LabelStyle,
    /// Words drawn under the form, in its block's footer; `null` when it
    /// has none, or the block turned them off.
    pub notice: Option<FormNotice>,
    /// The line to the other form, drawn under this one: sign-in's "Don't
    /// have an account? Sign up"; `null` when it has none, or the other form
    /// is closed (sign-up, while the site doesn't let people register).
    pub switch: Option<FormNotice>,
}

/// How a form labels its fields, as UNA's forms do: above them, or inside
/// them like a placeholder, moving to the top once there is a value
/// (`adaptive`). Clients keep the label above fields that can't hold one
/// inside.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LabelStyle {
    #[default]
    Regular,
    Adaptive,
}

/// Forms' look across the site (UNA's Designer > Settings, and each form
/// display's own label style).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct FormsSettings {
    /// How fields are labelled.
    pub label_style: LabelStyle,
    /// Forms labelled another way, by name (`identity.login`).
    pub label_style_overrides: std::collections::BTreeMap<String, LabelStyle>,
}

/// Forms a site may give a label style of their own.
const MAX_OVERRIDES: usize = 100;

impl SettingsGroup for FormsSettings {
    const KEY: &'static str = "forms";
    /// Designer's, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.appearance");

    fn validate(&self) -> std::result::Result<(), Vec<una_core::FieldError>> {
        let mut errors = Vec::new();
        if self.label_style_overrides.len() > MAX_OVERRIDES {
            errors.push(una_core::FieldError::new(
                "label_style_overrides",
                "too_many",
                format!("At most {MAX_OVERRIDES} forms."),
            ));
        }
        // Names as forms are registered: `<module>.<name>`.
        let named = |name: &str| {
            name.len() <= 100
                && name.split_once('.').is_some_and(|(module, rest)| {
                    !module.is_empty()
                        && !rest.is_empty()
                        && name.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.'
                        })
                })
        };
        if let Some(name) = self.label_style_overrides.keys().find(|n| !named(n)) {
            errors.push(una_core::FieldError::new(
                format!("label_style_overrides.{name}"),
                "invalid_name",
                "Name a form, such as `identity.login`.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

impl FormsSettings {
    /// The style `form` is labelled with.
    pub fn label_style_of(&self, form: &str) -> LabelStyle {
        self.label_style_overrides
            .get(form)
            .copied()
            .unwrap_or(self.label_style)
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FormQuery {
    /// The edited item, for forms whose action has `{id}`: fills in the
    /// action and the current values.
    pub id: Option<Id>,
    /// `false` leaves out the form's notice (a block that doesn't draw it).
    pub notice: Option<bool>,
}

/// Parameters of a form block. On a page like `/posts/{id}/edit`, `id`
/// comes from the path.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FormBlock {
    pub name: String,
    pub id: Option<Id>,
    /// Off: the block leaves out the words under the form (the terms
    /// signing in agrees to). Absent: shown.
    pub notice: Option<bool>,
}

fn enabled(state: &AppState) -> impl Iterator<Item = &FormSpec> {
    state
        .forms()
        .iter()
        .filter(|f| state.modules().is_enabled(f.module()))
}

/// Every form of an enabled module.
#[utoipa::path(get, path = "/forms", tag = "layout", operation_id = "listForms", security((), ("session" = []), ("bearer" = [])), responses((status = 200, body = Vec<FormSummary>)))]
async fn list_forms(State(state): State<AppState>) -> ApiResult<Json<Vec<FormSummary>>> {
    let mut forms: Vec<FormSummary> = enabled(&state)
        .map(|f| FormSummary {
            name: f.name,
            module: f.module(),
            description: f.description,
        })
        .collect();
    forms.sort_by_key(|f| f.name);
    Ok(Json(forms))
}

/// Where a form's values come from: an item's form fills from the item; a
/// form about the viewer's own account (`/me/email`) fills from its source
/// without an id.
fn filled_from(spec: &FormSpec, id: Option<&str>) -> Option<String> {
    match (spec.source, id) {
        (Some(source), Some(id)) => Some(source.replace("{id}", id)),
        (Some(source), None) if !source.contains("{id}") && !spec.action.contains("{id}") => {
            Some(source.to_owned())
        }
        _ => None,
    }
}

#[utoipa::path(
    get, path = "/forms/{name}", tag = "layout", operation_id = "getForm", security((), ("session" = []), ("bearer" = [])), params(("name" = String, Path), FormQuery),
    responses((status = 200, body = Form), (status = 404, description = "No such form, or no such item to edit.", body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn get_form(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Extension(api): Extension<ApiRouter>,
    viewer: MaybeViewer,
    Path(name): Path<String>,
    Query(query): Query<FormQuery>,
) -> ApiResult<Json<Form>> {
    let spec = enabled(&state)
        .find(|f| f.name == name)
        .ok_or(Error::not_found("form"))?;
    let mut allowed = spec
        .permission
        .is_none_or(|permission| acl.allows(&viewer.roles(), permission));
    let mut action = format!("/api/v1{}", spec.action);
    let mut values = None;
    let mut edited = None;
    let id = query
        .id
        .filter(|_| action.contains("{id}"))
        .map(|id| id.get().to_string());
    if let Some(id) = &id {
        action = action.replace("{id}", id);
    }
    if let Some(source) = filled_from(spec, id.as_deref()) {
        let path = format!("/api/v1{source}");
        let (status, item) = crate::resolve::get(&state, &api, &viewer, &path).await?;
        match status {
            StatusCode::OK => {}
            // A form about the viewer's own account, asked for by a guest.
            StatusCode::UNAUTHORIZED if id.is_none() => allowed = false,
            // Whether it exists is for the item's own endpoint to say.
            StatusCode::NOT_FOUND | StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED => {
                return Err(Error::not_found("item").into());
            }
            status => {
                return Err(Error::Internal(anyhow::anyhow!(
                    "form {name}: {path} answered {status}"
                ))
                .into());
            }
        }
        // Items carry what the viewer may do with them (absent for guests).
        if let Some(may) = item.get("viewer") {
            allowed &= may["can_edit"].as_bool() == Some(true);
        }
        if status == StatusCode::OK {
            values = Some(prefill(spec, &item));
            edited = Some(item);
        }
    }
    let mut schema = spec.schema();
    let mut fields = spec.fields.to_vec();
    if let Some(item) = &edited {
        leave_out(
            &mut schema,
            &mut fields,
            values.as_mut(),
            spec.left_out(item),
        );
    }
    // Fields other modules add (a site's profile fields), with the edited
    // item's values of them when the viewer may edit it.
    let roles: Vec<String> = viewer.roles().iter().map(str::to_owned).collect();
    let item = match (query.id.filter(|_| id.is_some()), &edited) {
        (Some(id), Some(item)) if allowed => Some((id, item)),
        _ => None,
    };
    for (module, extension) in spec.extensions() {
        if !state.modules().is_enabled(module) {
            continue;
        }
        let request = FormRequest {
            form: spec.name,
            roles: &roles,
            account: viewer.account_id(),
            acting: viewer.0.as_ref().and_then(|v| v.profile_id),
            session: viewer.0.as_ref().map(|v| v.session_id),
            item,
        };
        let added = extension.extend(&state, request).await?;
        add(&mut schema, &mut fields, values.as_mut(), added);
    }
    Ok(Json(Form {
        name: spec.name,
        description: spec.description,
        method: spec.method,
        action,
        schema,
        fields,
        allowed,
        values,
        label_style: state
            .settings()
            .get::<FormsSettings>()
            .label_style_of(spec.name),
        notice: spec.notice.filter(|_| query.notice != Some(false)),
        switch: spec.switch_for(&state),
    }))
}

/// Takes fields the item has no say in out of the form.
fn leave_out(
    schema: &mut Value,
    fields: &mut Vec<FieldHint>,
    values: Option<&mut Map<String, Value>>,
    names: &[&str],
) {
    fields.retain(|hint| !names.contains(&hint.field.as_ref()));
    if let Some(properties) = schema["properties"].as_object_mut() {
        properties.retain(|name, _| !names.contains(&name.as_str()));
    }
    if let Some(values) = values {
        values.retain(|name, _| !names.contains(&name.as_str()));
    }
}

/// Puts what a module adds into the form: its properties (keywords merged
/// into one the form has) and required ones into the schema, its hints
/// after the form's own, its values with the item's.
fn add(
    schema: &mut Value,
    fields: &mut Vec<FieldHint>,
    values: Option<&mut Map<String, Value>>,
    added: FormAdditions,
) {
    if let Value::Object(root) = schema {
        let properties = root
            .entry("properties")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(properties) = properties {
            for (name, property) in added.properties {
                // A property the form has already gets the added keywords
                // (a length a setting decides) and keeps its own.
                match (properties.get_mut(&name), property) {
                    (Some(Value::Object(own)), Value::Object(more)) => own.extend(more),
                    (_, property) => {
                        properties.insert(name, property);
                    }
                }
            }
        }
        if !added.required.is_empty() {
            let required = root
                .entry("required")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(required) = required {
                required.extend(added.required.into_iter().map(Value::String));
            }
        }
    }
    fields.extend(added.hints);
    if let Some(values) = values {
        values.extend(added.values);
    }
}

/// The form's fields as the item has them, and the group it is in
/// (`context_id`), which no edit changes but its choices depend on.
fn prefill(spec: &FormSpec, item: &Value) -> Map<String, Value> {
    let schema = spec.schema();
    let Some(properties) = schema["properties"].as_object() else {
        return Map::new();
    };
    let context = "context_id".to_owned();
    properties
        .keys()
        .chain((!properties.contains_key(&context)).then_some(&context))
        .filter_map(|field| {
            let from = spec
                .fields
                .iter()
                .find(|hint| hint.field == field.as_str())
                .and_then(|hint| hint.from);
            let value = match from {
                Some(key) => item.get(key).cloned(),
                None => held(item, field),
            };
            value.map(|v| (field.clone(), v))
        })
        .collect()
}

/// A field's value in the item: under its name; `x_id` from `x.id` and
/// `x_media_id` from `x.id` too (a cover); `x_ids` from the ids in `x`; and
/// who an item is for (`selected_roles`, `selected_profiles`) from its
/// `selected`, which only its author and staff are told.
fn held(item: &Value, field: &str) -> Option<Value> {
    if let Some(value) = item.get(field) {
        return Some(value.clone());
    }
    if let Some(picked) = field.strip_prefix("selected_") {
        return item.get("selected")?.get(picked).map(ids_of);
    }
    if let Some(stem) = field.strip_suffix("_id") {
        return item
            .get(stem)
            .or_else(|| item.get(stem.strip_suffix("_media")?))
            .map(|v| v.get("id").cloned().unwrap_or(Value::Null));
    }
    item.get(field.strip_suffix("_ids")?).map(ids_of)
}

/// The ids of a list's items, or the items themselves where they are plain
/// values (roles).
fn ids_of(list: &Value) -> Value {
    list.as_array()
        .map(|list| {
            list.iter()
                .filter_map(|v| {
                    if v.is_object() {
                        v.get("id").cloned()
                    } else {
                        Some(v.clone())
                    }
                })
                .collect()
        })
        .unwrap_or(Value::Null)
}
