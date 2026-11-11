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
use una_kernel::http::{ApiResult, ApiRouter, Json, Path, Problem, Query};
use una_kernel::{AppState, FieldHint, FormMethod, FormSpec};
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
    /// Where to submit, under `/api/v1`; replace `{id}` with the edited item.
    pub action: String,
    /// JSON Schema of the request body; referenced types are in `$defs`.
    #[schema(value_type = Object)]
    pub schema: Value,
    /// Fields in display order with their widgets. Fields left out render
    /// from their schema.
    pub fields: &'static [FieldHint],
    /// The viewer holds the permission the endpoint checks first, and for
    /// an edit form may edit the item. The endpoint may still refuse, for
    /// example in a group they can't post to.
    pub allowed: bool,
    /// The edited item's current values, for edit forms asked for with `id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub values: Option<Map<String, Value>>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FormQuery {
    /// The edited item, for forms whose action has `{id}`: fills in the
    /// action and the current values.
    pub id: Option<Id>,
}

/// Parameters of a form block. On a page like `/posts/{id}/edit`, `id`
/// comes from the path.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FormBlock {
    pub name: String,
    pub id: Option<Id>,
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

#[utoipa::path(
    get, path = "/forms/{name}", tag = "layout", operation_id = "getForm", security((), ("session" = []), ("bearer" = [])), params(("name" = String, Path), FormQuery),
    responses((status = 200, body = Form), (status = 404, description = "No such form, or no such item to edit.", body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn get_form(
    State(state): State<AppState>,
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
        .is_none_or(|permission| state.ext::<Acl>().allows(&viewer.roles(), permission));
    let mut action = format!("/api/v1{}", spec.action);
    let mut values = None;
    let id = query
        .id
        .filter(|_| action.contains("{id}"))
        .map(|id| id.get().to_string());
    if let Some(id) = &id {
        action = action.replace("{id}", id);
    }
    // An item's form fills from the item; a form about the viewer's own
    // account (`/me/email`) fills from its source without an id.
    let source = match (spec.source, &id) {
        (Some(source), Some(id)) => Some(source.replace("{id}", id)),
        (Some(source), None) if !source.contains("{id}") && !spec.action.contains("{id}") => {
            Some(source.to_owned())
        }
        _ => None,
    };
    if let Some(source) = source {
        let path = format!("/api/v1{source}");
        let (status, item) = crate::resolve::get(&api, &viewer, &path).await?;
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
        }
    }
    Ok(Json(Form {
        name: spec.name,
        description: spec.description,
        method: spec.method,
        action,
        schema: spec.schema(),
        fields: spec.fields,
        allowed,
        values,
    }))
}

/// The form's fields as the item has them: by name, or by the hint's
/// `from`; `x_id` falls back to `x.id` and `x_ids` to the ids in `x`.
fn prefill(spec: &FormSpec, item: &Value) -> Map<String, Value> {
    let schema = spec.schema();
    let Some(properties) = schema["properties"].as_object() else {
        return Map::new();
    };
    properties
        .keys()
        .filter_map(|field| {
            let from = spec
                .fields
                .iter()
                .find(|hint| hint.field == field)
                .and_then(|hint| hint.from);
            let value = match from {
                Some(key) => item.get(key).cloned(),
                None => item.get(field).cloned().or_else(|| {
                    if let Some(stem) = field.strip_suffix("_id") {
                        item.get(stem)
                            .map(|v| v.get("id").cloned().unwrap_or(Value::Null))
                    } else if let Some(stem) = field.strip_suffix("_ids") {
                        item.get(stem)?
                            .as_array()
                            .map(|list| list.iter().filter_map(|v| v.get("id").cloned()).collect())
                    } else {
                        None
                    }
                }),
            };
            value.map(|v| (field.clone(), v))
        })
        .collect()
}
