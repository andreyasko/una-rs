//! Forms: a mutation endpoint's request body as JSON Schema with widget
//! hints, so clients render it without per-form code. UNA generated SQL
//! from its form definitions; here the schema comes from the same Rust
//! type the endpoint deserializes, so the two can't drift apart.

use axum::extract::State;
use serde::Serialize;
use serde_json::Value;
use una_acl::Acl;
use una_core::Error;
use una_identity::MaybeViewer;
use una_kernel::http::{ApiResult, Json, Path, Problem};
use una_kernel::{AppState, FieldHint, FormMethod, FormSpec};
use utoipa::ToSchema;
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
    /// The viewer holds the permission the endpoint checks first. The
    /// endpoint may still refuse, for example in a group they can't post to.
    pub allowed: bool,
}

fn enabled(state: &AppState) -> impl Iterator<Item = &FormSpec> {
    state
        .forms()
        .iter()
        .filter(|f| state.modules().is_enabled(f.module()))
}

/// Every form of an enabled module.
#[utoipa::path(get, path = "/forms", tag = "layout", operation_id = "listForms", responses((status = 200, body = Vec<FormSummary>)))]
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
    get, path = "/forms/{name}", tag = "layout", operation_id = "getForm", params(("name" = String, Path)),
    responses((status = 200, body = Form), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_form(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(name): Path<String>,
) -> ApiResult<Json<Form>> {
    let spec = enabled(&state)
        .find(|f| f.name == name)
        .ok_or(Error::not_found("form"))?;
    let allowed = spec
        .permission
        .is_none_or(|permission| state.ext::<Acl>().allows(&viewer.roles(), permission));
    Ok(Json(Form {
        name: spec.name,
        description: spec.description,
        method: spec.method,
        action: format!("/api/v1{}", spec.action),
        schema: spec.schema(),
        fields: spec.fields,
        allowed,
    }))
}
