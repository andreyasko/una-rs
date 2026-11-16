//! The fields a kind of profile has, for forms and profile pages.

use axum::extract::State;
use serde::{Deserialize, Serialize};
use una_identity::FieldAudience;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Query};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::defs::{Definitions, FieldDisplay, FieldForm, FieldRules, FieldType};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_profile_fields))
        .routes(routes!(crate::read::get_profile_info))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ProfileFieldsQuery {
    /// Which profiles' fields.
    #[param(inline)]
    kind: FieldForm,
}

/// A field profiles of one kind have.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileField {
    /// What writes send it as, in `fields[].field`.
    pub name: String,
    /// The type of its value, which is also the `type` its value is sent with.
    #[serde(rename = "type")]
    pub field_type: FieldType,
    /// The catalog key of its label, `form.fields.<name>`; its help line,
    /// where the catalog has one, is under `<label_key>.help`.
    pub label_key: String,
    /// The form must give a value where it shows the field.
    pub required: bool,
    /// No two profiles may have the same value.
    pub unique: bool,
    /// Where it appears; none: hidden.
    pub displays: Vec<FieldDisplay>,
    /// Who sees a value unless its owner chooses otherwise.
    pub audience_default: FieldAudience,
    /// Whether the owner may choose who sees the value (with
    /// `fields.set_privacy`).
    pub audience_choosable: bool,
    /// Values may be searched for, where their audience allows it.
    pub searchable: bool,
    pub rules: FieldRules,
    /// The list a choice field draws from.
    pub list: Option<String>,
    /// The list's values in order, each worded by the catalog's
    /// `list.<list>.<value>`; none for other fields.
    pub choices: Vec<FieldChoice>,
    /// `identity` for the standard fields, which may be hidden but not
    /// deleted; `custom` for the site's own.
    pub module: String,
}

/// One value a choice field may have.
#[derive(Debug, Serialize, ToSchema)]
pub struct FieldChoice {
    pub value: String,
    pub label_key: String,
}

/// The fields of person or organization profiles, in display order: at
/// most 100. Each says where it appears (sign-up, edit, info, card), so a
/// client draws every form and page from one answer.
#[utoipa::path(
    get,
    path = "/profiles/fields",
    tag = "profiles",
    operation_id = "listProfileFields",
    security((), ("session" = []), ("bearer" = [])),
    params(ProfileFieldsQuery),
    responses((status = 200, body = Vec<ProfileField>)),
)]
pub(crate) async fn list_profile_fields(
    State(state): State<AppState>,
    Query(query): Query<ProfileFieldsQuery>,
) -> ApiResult<Json<Vec<ProfileField>>> {
    let snapshot = state.ext::<Definitions>().current();
    let fields = snapshot
        .fields(query.kind)
        .iter()
        .map(|def| {
            let choices = def
                .list
                .as_deref()
                .and_then(|key| snapshot.list(key).map(|list| (key, list)))
                .map(|(key, list)| {
                    list.ordered
                        .iter()
                        .map(|value| FieldChoice {
                            value: value.clone(),
                            label_key: format!("list.{key}.{value}"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            ProfileField {
                name: def.name.clone(),
                field_type: def.field_type,
                label_key: format!("form.fields.{}", def.name),
                required: def.required,
                unique: def.unique,
                displays: def.displays.clone(),
                audience_default: def.audience_default,
                audience_choosable: def.audience_choosable,
                searchable: def.searchable,
                rules: def.rules.clone(),
                list: def.list.clone(),
                choices,
                module: def.module.clone(),
            }
        })
        .collect();
    Ok(Json(fields))
}
