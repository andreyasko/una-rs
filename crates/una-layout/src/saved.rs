//! A member's own views of a section's list (docs/list-navigation.md,
//! "Views"): what the Display menu changed, kept under a name.
//! Each is a tab of its section for the profile that saved it alone, a
//! link to the section's page with what it sets in the address, so it
//! opens as any changed list does and its link works for anyone who may
//! read the list.
//!
//! What a view sets is only what the page's address may change (the
//! list's `address`), checked when it is saved; a profile keeps at most
//! [`MAX_SAVED_VIEWS`]. Clients keep them as `saved_views` in the change
//! stream, named by the acting profile.

use std::collections::{BTreeMap, HashMap};

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Valid};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

/// The type of a profile's views in the change stream.
pub const SAVED_VIEWS: &str = "saved_views";
/// Views one profile keeps, over every section.
pub const MAX_SAVED_VIEWS: i64 = 50;
const MAX_NAME: usize = 40;
const MAX_PARAMS: usize = 16;
const MAX_VALUE: usize = 64;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_saved_views, create_saved_view))
        .routes(routes!(update_saved_view, delete_saved_view))
}

/// A view a member saved of a section's list.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SavedView {
    pub id: Id,
    /// The section page it was saved on, as its tab links to it:
    /// `/discussions`.
    pub path: String,
    pub name: String,
    /// What the list shows in it: a value for each param the page's address
    /// may change, empty for none. A client opens it at the section's tab
    /// nearest to it, with what differs from that tab in the query, so a
    /// change an admin makes to a tab leaves the view as it was saved.
    pub params: BTreeMap<String, String>,
    /// The tabs the page at `path` shows (`ResolvedPage.submenu`), read from
    /// the layout as it is now: a client shows the view among them. `null`
    /// when that page shows none or is gone.
    pub submenu: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl SavedView {
    fn new(
        state: &AppState,
        id: Id,
        path: String,
        name: String,
        params: BTreeMap<String, String>,
        created_at: DateTime<Utc>,
    ) -> Self {
        let submenu = crate::resolve::list_at(state, &path).and_then(|at| at.submenu);
        Self {
            id,
            path,
            name,
            params,
            submenu,
            created_at,
        }
    }
}

/// The acting profile's views, every section's, in the order it saved
/// them: at most [`MAX_SAVED_VIEWS`].
#[derive(Debug, Serialize, ToSchema)]
pub struct SavedViews {
    pub items: Vec<SavedView>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewSavedView {
    /// The section page whose list it changes: `/discussions`.
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SavedViewChange {
    pub name: Option<String>,
    /// Replaces what the view sets.
    pub params: Option<BTreeMap<String, String>>,
}

pub(crate) fn name_errors(name: &str, errors: &mut Vec<FieldError>) {
    let n = name.trim().chars().count();
    if n == 0 || n > MAX_NAME {
        errors.push(FieldError::new(
            "name",
            "length",
            format!("A name of 1 to {MAX_NAME} characters."),
        ));
    }
}

/// The shape of what a view sets; which names its list takes is checked
/// against the page (`list_at`).
pub(crate) fn params_errors(params: &BTreeMap<String, String>, errors: &mut Vec<FieldError>) {
    let fine = |s: &str| {
        s.len() <= MAX_VALUE
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    if params.len() > MAX_PARAMS
        || !params
            .iter()
            .all(|(k, v)| !k.is_empty() && fine(k) && fine(v))
    {
        errors.push(FieldError::new(
            "params",
            "invalid",
            format!("At most {MAX_PARAMS} params, each a name and a value of letters, digits, `_` and `-`."),
        ));
    }
}

pub(crate) fn path_errors(path: &str, errors: &mut Vec<FieldError>) {
    if !path.starts_with('/') || path.len() > 200 || path.contains(['?', '#']) {
        errors.push(FieldError::new(
            "path",
            "invalid",
            "A page's path, without a query.",
        ));
    }
}

impl Validate for NewSavedView {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut errors = Vec::new();
        name_errors(&self.name, &mut errors);
        path_errors(&self.path, &mut errors);
        params_errors(&self.params, &mut errors);
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }
}

impl Validate for SavedViewChange {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut errors = Vec::new();
        if let Some(name) = &self.name {
            name_errors(name, &mut errors);
        }
        if let Some(params) = &self.params {
            params_errors(params, &mut errors);
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }
}

/// Refuses a name `path`'s list doesn't let the address set.
pub(crate) fn check_names(
    state: &AppState,
    path: &str,
    params: &BTreeMap<String, String>,
) -> Result<()> {
    let Some(crate::resolve::ListAt { address, .. }) = crate::resolve::list_at(state, path) else {
        return Err(Error::Invalid(vec![FieldError::new(
            "path",
            "no_list",
            "No list on that page takes its view from the address.",
        )]));
    };
    if let Some(name) = params.keys().find(|k| !address.contains(k)) {
        return Err(Error::Invalid(vec![FieldError::new(
            "params",
            "not_in_address",
            format!("`{name}` isn't something that page's address sets."),
        )]));
    }
    Ok(())
}

/// A path as its tab links to it: no trailing `/` but the root's.
pub(crate) fn tidy(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn to_params(value: serde_json::Value) -> BTreeMap<String, String> {
    serde_json::from_value(value).unwrap_or_default()
}

/// The acting profile's views, every section's.
#[utoipa::path(
    get, path = "/me/saved-views", tag = "layout", operation_id = "listSavedViews",
    responses((status = 200, body = SavedViews)),
)]
async fn list_saved_views(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<SavedViews>> {
    let Some(profile) = viewer.profile_id else {
        return Ok(Json(SavedViews { items: Vec::new() }));
    };
    let rows = sqlx::query!(
        r#"SELECT id AS "id: Id", path, name, params, created_at FROM layout_saved_views
           WHERE profile_id = $1 ORDER BY id LIMIT $2"#,
        profile.get(),
        MAX_SAVED_VIEWS,
    )
    .fetch_all(state.db().ro())
    .await?;
    let items = rows
        .into_iter()
        .map(|r| {
            SavedView::new(
                &state,
                r.id,
                r.path,
                r.name,
                to_params(r.params),
                r.created_at,
            )
        })
        .collect();
    Ok(Json(SavedViews { items }))
}

/// Saves a view of a section's list for the acting profile.
#[utoipa::path(
    post, path = "/me/saved-views", tag = "layout", operation_id = "createSavedView",
    request_body = NewSavedView,
    responses(
        (status = 201, body = SavedView),
        (status = 403, description = "`permission_denied`: the viewer's roles may not save views (`layout.save_views`).", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`saved_views_full`: the profile keeps as many as it may.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_saved_view(
    State(state): State<AppState>,
    Ext(acl): Ext<una_acl::Acl>,
    viewer: Viewer,
    Valid(input): Valid<NewSavedView>,
) -> ApiResult<(StatusCode, Json<SavedView>)> {
    let profile = viewer.require_profile()?;
    acl.check(&viewer.roles, crate::permissions::SAVE_VIEWS)?;
    let path = tidy(&input.path);
    check_names(&state, &path, &input.params)?;
    let params = serde_json::to_value(&input.params).map_err(|e| Error::Internal(e.into()))?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    // One profile's saves one at a time, so two at once can't pass the cap together.
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtext('layout.saved_views'), ($1::bigint % 2147483647)::int)",
        profile.get(),
    )
    .execute(&mut *tx)
    .await?;
    let kept = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM layout_saved_views WHERE profile_id = $1"#,
        profile.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if kept >= MAX_SAVED_VIEWS {
        return Err(Error::conflict("saved_views_full").into());
    }
    let created_at = sqlx::query_scalar!(
        "INSERT INTO layout_saved_views (id, profile_id, path, name, params) VALUES ($1, $2, $3, $4, $5)
         RETURNING created_at",
        id.get(),
        profile.get(),
        path,
        input.name.trim(),
        params,
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(SavedView::new(
            &state,
            id,
            path,
            input.name.trim().to_owned(),
            input.params,
            created_at,
        )),
    ))
}

/// Renames one of the acting profile's views, or changes what it sets.
#[utoipa::path(
    patch, path = "/me/saved-views/{id}", tag = "layout", operation_id = "updateSavedView",
    params(("id" = Id, Path)), request_body = SavedViewChange,
    responses((status = 200, body = SavedView), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn update_saved_view(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Valid(input): Valid<SavedViewChange>,
) -> ApiResult<Json<SavedView>> {
    let profile = viewer.require_profile()?;
    let path = sqlx::query_scalar!(
        "SELECT path FROM layout_saved_views WHERE id = $1 AND profile_id = $2",
        id.get(),
        profile.get(),
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("saved_view"))?;
    if let Some(params) = &input.params {
        check_names(&state, &path, params)?;
    }
    let params = match &input.params {
        Some(p) => Some(serde_json::to_value(p).map_err(|e| Error::Internal(e.into()))?),
        None => None,
    };
    let row = sqlx::query!(
        r#"UPDATE layout_saved_views SET name = COALESCE($3, name), params = COALESCE($4, params), updated_at = now()
           WHERE id = $1 AND profile_id = $2
           RETURNING path, name, params, created_at"#,
        id.get(),
        profile.get(),
        input.name.as_deref().map(str::trim),
        params,
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("saved_view"))?;
    Ok(Json(SavedView::new(
        &state,
        id,
        row.path,
        row.name,
        to_params(row.params),
        row.created_at,
    )))
}

/// Deletes one of the acting profile's views.
#[utoipa::path(
    delete, path = "/me/saved-views/{id}", tag = "layout", operation_id = "deleteSavedView",
    params(("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn delete_saved_view(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    let gone = sqlx::query!(
        "DELETE FROM layout_saved_views WHERE id = $1 AND profile_id = $2",
        id.get(),
        profile.get(),
    )
    .execute(state.db().rw())
    .await?
    .rows_affected();
    if gone == 0 {
        return Err(Error::not_found("saved_view").into());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Where a profile's views are, for the change stream: its own, named by
/// it, and nothing for any other id.
pub(crate) fn paths<'a>(
    _state: &'a AppState,
    profile: Id,
    ids: &'a [Id],
) -> BoxFuture<'a, Result<HashMap<Id, String>>> {
    Box::pin(async move {
        Ok(ids
            .iter()
            .filter(|id| **id == profile)
            .map(|id| (*id, "/api/v1/me/saved-views".to_owned()))
            .collect())
    })
}

/// Drops a deleted profile's views, which only it saw: at most a few dozen,
/// as many as one may save.
pub(crate) async fn forget(state: &AppState, profile: Id) -> anyhow::Result<()> {
    sqlx::query!(
        "DELETE FROM layout_saved_views WHERE profile_id = $1",
        profile.get(),
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}
