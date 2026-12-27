//! Tabs added to a profile's page (docs/list-navigation.md, "Tabs on a
//! profile's page"): a person or an organization adds them to its own page,
//! a group's admins to the group's, and everyone who sees the page sees
//! them. Each shows one kind of what is the profile's (`discussions.list`),
//! in an order and from a category, at an address of its own
//! (`/people/12/tabs/7`), after the page's own tabs.
//!
//! Which lists there are is what modules declare: any searchable list that
//! can be asked for one author's or one group's items. A tab only narrows
//! that list, so it never shows a viewer what the list wouldn't.

use std::collections::BTreeMap;

use axum::Extension;
use axum::extract::State;
use axum::http::StatusCode;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use una_content::page_to_change;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::export::{ExportPart, ExportScope, ExportSource};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::http::{ApiResult, ApiRouter, ClientIp, Json, Path, Problem, Valid};
use una_kernel::{AppState, BlockSpec, ProfileType};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::cache::BlockRow;
use crate::resolve::{data_url, get, typed};
use crate::saved::{name_errors, params_errors};

/// Tabs one profile's page may have besides its own.
pub const MAX_PROFILE_TABS: i64 = 10;
/// What a tab may ask of its list besides whose it is, where the list takes
/// it. Not what depends on who looks (`filter=unread`): a tab is the same
/// for everyone.
const PARAMS: &[&str] = &["sort", "category", "when"];

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_profile_tab, order_profile_tabs))
        .routes(routes!(update_profile_tab, delete_profile_tab))
}

/// A tab a profile's owner, or a group's admins, added to its page.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProfileTab {
    pub id: Id,
    pub name: String,
    /// The list it shows, as a page's blocks name it: `discussions.list`.
    pub kind: String,
    /// What the list is asked for besides whose it is: `sort` and
    /// `category`, or an events list's `when`.
    pub params: BTreeMap<String, String>,
    /// Its address: `/people/12/tabs/7`.
    pub path: String,
    /// Where its items are read, a `Page` of them: starts with `/api/v1`;
    /// fetch more by adding `cursor`.
    pub endpoint: String,
    /// The block's params, with whose items they are.
    #[serde(skip)]
    asks: Map<String, Value>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewProfileTab {
    pub name: String,
    /// The list it shows: `posts.list`, `discussions.list`, `photos.list`,
    /// `videos.list`, `files.list`, `albums.list` or `events.list`, where
    /// the site has them.
    pub kind: String,
    /// `sort` and `category`, or an events list's `when`; one with an empty
    /// value is left out.
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ProfileTabChange {
    pub name: Option<String>,
    pub kind: Option<String>,
    /// Replaces what the list is asked for. Left out with a new `kind`, that
    /// list is asked for nothing more.
    pub params: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ProfileTabOrder {
    /// Every tab the page shows of those the profile added, in the order
    /// they are to show.
    #[schema(max_items = 10)]
    pub ids: Vec<Id>,
}

fn checked<T>(input: T, errors: Vec<FieldError>) -> std::result::Result<T, Vec<FieldError>> {
    if errors.is_empty() {
        Ok(input)
    } else {
        Err(errors)
    }
}

impl Validate for NewProfileTab {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut errors = Vec::new();
        name_errors(&self.name, &mut errors);
        params_errors(&self.params, &mut errors);
        checked(self, errors)
    }
}

impl Validate for ProfileTabChange {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut errors = Vec::new();
        if let Some(name) = &self.name {
            name_errors(name, &mut errors);
        }
        if let Some(params) = &self.params {
            params_errors(params, &mut errors);
        }
        checked(self, errors)
    }
}

impl Validate for ProfileTabOrder {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut errors = Vec::new();
        if self.ids.len() as i64 > MAX_PROFILE_TABS {
            errors.push(not_every_tab());
        }
        checked(self, errors)
    }
}

fn not_every_tab() -> FieldError {
    FieldError::new("ids", "not_every_tab", "Name each of the tabs once.")
}

/// The list block `kind`, when a tab may show it: a searchable one of a
/// module that's on, which takes whose items to list.
fn list_of<'a>(state: &'a AppState, kind: &str) -> Option<&'a BlockSpec> {
    let spec = state.blocks().iter().find(|spec| spec.kind == kind)?;
    let schema = spec.schema();
    let fits = spec.searchable
        && state.modules().is_enabled(spec.module())
        && ["author", "context"]
            .iter()
            .all(|name| schema["properties"].get(name).is_some());
    fits.then_some(spec)
}

/// What `spec`'s list is asked for: whose items, and `params`.
fn asks(
    spec: &BlockSpec,
    ty: &ProfileType,
    profile: Id,
    params: &BTreeMap<String, String>,
) -> Map<String, Value> {
    let schema = spec.schema();
    let mut asks: Map<String, Value> = params
        .iter()
        .map(|(name, value)| (name.clone(), typed(&schema, name, value)))
        .collect();
    asks.insert(
        ty.list_param().to_owned(),
        Value::String(profile.to_string()),
    );
    asks
}

struct TabRow {
    id: Id,
    name: String,
    kind: String,
    params: Value,
}

impl ProfileTab {
    /// `None` when the site no longer has its list, or the list no longer
    /// takes what the tab asks.
    fn of(state: &AppState, ty: &ProfileType, profile: Id, row: TabRow) -> Option<Self> {
        let spec = list_of(state, &row.kind)?;
        let params: BTreeMap<String, String> = serde_json::from_value(row.params).ok()?;
        let asks = asks(spec, ty, profile, &params);
        let url = data_url(spec, asks.clone(), None)?;
        Some(Self {
            id: row.id,
            name: row.name,
            kind: row.kind,
            params,
            path: ty.tab_path(profile, row.id),
            endpoint: format!("/api/v1{url}"),
            asks,
        })
    }

    /// The tab's list as a block of the page, to fill as the others are.
    pub(crate) fn block(&self) -> BlockRow {
        BlockRow {
            id: self.id,
            cell: String::new(),
            kind: self.kind.clone(),
            params: Value::Object(self.asks.clone()),
            title: String::new(),
            title_key: None,
            header: Default::default(),
            visible_to: None,
            platforms: None,
            design: Default::default(),
            url_overrides: false,
        }
    }
}

/// The tabs `profile` added to its page, in order.
pub(crate) async fn of(state: &AppState, ty: &ProfileType, profile: Id) -> Result<Vec<ProfileTab>> {
    let rows = sqlx::query_as!(
        TabRow,
        r#"SELECT id AS "id: Id", name, kind, params FROM profile_tabs
           WHERE profile_id = $1 ORDER BY position, id LIMIT $2"#,
        profile.get(),
        MAX_PROFILE_TABS,
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| ProfileTab::of(state, ty, profile, row))
        .collect())
}

/// Refuses a list no tab may show and anything it isn't asked for by a tab,
/// a category that isn't there among them. Answers what to store.
async fn check(
    state: &AppState,
    api: &ApiRouter,
    viewer: &Viewer,
    kind: &str,
    params: BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    let Some(spec) = list_of(state, kind) else {
        return Err(Error::invalid(
            "kind",
            "not_a_list",
            "No list of that kind can be a tab.",
        ));
    };
    let params: BTreeMap<_, _> = params.into_iter().filter(|(_, v)| !v.is_empty()).collect();
    let refused = |name: &str| {
        Error::invalid(
            "params",
            "not_in_list",
            format!("That list can't be asked for this `{name}`."),
        )
    };
    let schema = spec.schema();
    for (name, value) in &params {
        let known = PARAMS.contains(&name.as_str()) && schema["properties"].get(name).is_some();
        let one = Map::from_iter([(name.clone(), typed(&schema, name, value))]);
        if !known || spec.normalize(Value::Object(one)).is_err() {
            return Err(refused(name));
        }
    }
    if let Some(category) = params.get("category")
        && !has_category(state, api, viewer, spec, category).await?
    {
        return Err(refused("category"));
    }
    Ok(params)
}

/// Whether `category` is one of those the list's own facet offers the viewer.
async fn has_category(
    state: &AppState,
    api: &ApiRouter,
    viewer: &Viewer,
    list: &BlockSpec,
    category: &str,
) -> Result<bool> {
    let facet = state
        .blocks()
        .iter()
        .find(|spec| spec.facet.is_some_and(|facet| facet.list == list.kind))
        .map(|spec| format!("/api/v1{}", spec.endpoint));
    let Some(path) = facet else {
        return Ok(false);
    };
    let (_, all) = get(state, api, &MaybeViewer(Some(viewer.clone())), &path).await?;
    Ok(all
        .as_array()
        .is_some_and(|all| all.iter().any(|c| c["id"] == category)))
}

/// Refuses a viewer who may not add to the page or change what it says
/// (nobody suspended, `una_identity::check_shows`) before anything is said of
/// what they sent: whether a tab is there isn't theirs to learn. The change
/// asks again who may edit the page in its own transaction, which isn't held
/// while a list's categories are read.
async fn may_change(state: &AppState, viewer: &Viewer, profile: Id) -> Result<()> {
    let (tx, page) = page_to_change(state, viewer, profile).await?;
    tx.rollback().await?;
    // A group's admins are asked already.
    if !page.posted_into {
        una_identity::check_shows(state, viewer, &page.profile)?;
    }
    Ok(())
}

/// The type of the page, which its tabs' addresses and lists go by.
fn type_of<'a>(state: &'a AppState, page: &una_content::PageToChange) -> Result<&'a ProfileType> {
    state
        .profile_types()
        .of_kind(page.profile.kind.as_str())
        .ok_or(Error::not_found("profile"))
}

fn shown(state: &AppState, ty: &ProfileType, profile: Id, row: TabRow) -> Result<ProfileTab> {
    ProfileTab::of(state, ty, profile, row).ok_or(Error::not_found("tab"))
}

/// Adds a tab to a profile's page, for everyone who sees it, after the ones
/// it has: a person's or an organization's by its account, a group's by its
/// admins.
#[utoipa::path(
    post, path = "/profiles/{id}/tabs", tag = "profiles", operation_id = "createProfileTab",
    params(("id" = Id, Path)), request_body = NewProfileTab,
    responses(
        (status = 201, body = ProfileTab),
        (status = 403, description = "`permission_denied`, or `account_suspended`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`profile_tabs_full`: the page has as many as it may.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_profile_tab(
    State(state): State<AppState>,
    Extension(api): Extension<ApiRouter>,
    viewer: Viewer,
    ip: ClientIp,
    Path(profile): Path<Id>,
    Valid(input): Valid<NewProfileTab>,
) -> ApiResult<(StatusCode, Json<ProfileTab>)> {
    may_change(&state, &viewer, profile).await?;
    let params = check(&state, &api, &viewer, &input.kind, input.params).await?;
    let id = state.new_id()?;
    let (mut tx, page) = page_to_change(&state, &viewer, profile).await?;
    let ty = type_of(&state, &page)?;
    // One page's tabs one at a time, so two at once can't pass the cap together.
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtext('layout.profile_tabs'), ($1::bigint % 2147483647)::int)",
        profile.get(),
    )
    .execute(&mut *tx)
    .await?;
    let kept = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM profile_tabs WHERE profile_id = $1"#,
        profile.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if kept >= MAX_PROFILE_TABS {
        return Err(Error::conflict("profile_tabs_full").into());
    }
    let row = sqlx::query_as!(
        TabRow,
        r#"INSERT INTO profile_tabs (id, profile_id, name, kind, params, position)
           SELECT $1, $2, $3, $4, $5, COALESCE(max(position) + 1, 0) FROM profile_tabs WHERE profile_id = $2
           RETURNING id AS "id: Id", name, kind, params"#,
        id.get(),
        profile.get(),
        input.name.trim(),
        input.kind,
        serde_json::to_value(&params).map_err(|e| Error::Internal(e.into()))?,
    )
    .fetch_one(&mut *tx)
    .await?;
    let details = serde_json::json!({ "tab": id, "name": row.name, "kind": row.kind });
    page.audit_in(&mut tx, &state, &viewer, ip.0, "profile.tab_add", details)
        .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(shown(&state, ty, profile, row)?)))
}

/// Renames a tab of a profile's page, or changes what it shows.
#[utoipa::path(
    patch, path = "/profiles/{id}/tabs/{tab}", tag = "profiles", operation_id = "updateProfileTab",
    params(("id" = Id, Path), ("tab" = Id, Path)), request_body = ProfileTabChange,
    responses(
        (status = 200, body = ProfileTab),
        (status = 403, description = "`permission_denied`, or `account_suspended`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_profile_tab(
    State(state): State<AppState>,
    Extension(api): Extension<ApiRouter>,
    viewer: Viewer,
    ip: ClientIp,
    Path((profile, tab)): Path<(Id, Id)>,
    Valid(input): Valid<ProfileTabChange>,
) -> ApiResult<Json<ProfileTab>> {
    may_change(&state, &viewer, profile).await?;
    let kind = sqlx::query_scalar!(
        "SELECT kind FROM profile_tabs WHERE id = $1 AND profile_id = $2",
        tab.get(),
        profile.get(),
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("tab"))?;
    let params = match (input.params, &input.kind) {
        (None, None) => None,
        (params, new) => {
            let kind = new.as_ref().unwrap_or(&kind);
            Some(check(&state, &api, &viewer, kind, params.unwrap_or_default()).await?)
        }
    };
    let params = match params {
        Some(params) => Some(serde_json::to_value(params).map_err(|e| Error::Internal(e.into()))?),
        None => None,
    };
    let (mut tx, page) = page_to_change(&state, &viewer, profile).await?;
    let ty = type_of(&state, &page)?;
    let row = sqlx::query_as!(
        TabRow,
        r#"UPDATE profile_tabs SET name = COALESCE($3, name), kind = COALESCE($4, kind),
                                   params = COALESCE($5, params), updated_at = now()
           WHERE id = $1 AND profile_id = $2
           RETURNING id AS "id: Id", name, kind, params"#,
        tab.get(),
        profile.get(),
        input.name.as_deref().map(str::trim),
        input.kind,
        params,
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("tab"))?;
    let details = serde_json::json!({ "tab": tab, "name": row.name, "kind": row.kind });
    page.audit_in(&mut tx, &state, &viewer, ip.0, "profile.tab_edit", details)
        .await?;
    tx.commit().await?;
    Ok(Json(shown(&state, ty, profile, row)?))
}

/// Takes a tab off a profile's page; what it showed stays where it is.
#[utoipa::path(
    delete, path = "/profiles/{id}/tabs/{tab}", tag = "profiles", operation_id = "deleteProfileTab",
    params(("id" = Id, Path), ("tab" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_profile_tab(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((profile, tab)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let (mut tx, page) = page_to_change(&state, &viewer, profile).await?;
    let name = sqlx::query_scalar!(
        "DELETE FROM profile_tabs WHERE id = $1 AND profile_id = $2 RETURNING name",
        tab.get(),
        profile.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("tab"))?;
    let details = serde_json::json!({ "tab": tab, "name": name });
    page.audit_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        "profile.tab_remove",
        details,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Puts the tabs a profile added in another order. The page's own tabs stay
/// before them.
#[utoipa::path(
    put, path = "/profiles/{id}/tabs", tag = "profiles", operation_id = "orderProfileTabs",
    params(("id" = Id, Path)), request_body = ProfileTabOrder,
    responses(
        (status = 204),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`not_every_tab`: a tab is missing, named twice or not the profile's.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn order_profile_tabs(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(profile): Path<Id>,
    Valid(input): Valid<ProfileTabOrder>,
) -> ApiResult<StatusCode> {
    let (mut tx, page) = page_to_change(&state, &viewer, profile).await?;
    let ty = type_of(&state, &page)?;
    let held = sqlx::query_as!(
        TabRow,
        r#"SELECT id AS "id: Id", name, kind, params FROM profile_tabs
           WHERE profile_id = $1 ORDER BY position, id FOR UPDATE"#,
        profile.get(),
    )
    .fetch_all(&mut *tx)
    .await?;
    // One whose list is gone is shown nowhere, so nobody can name it: it
    // goes after the others.
    let (mut shown, mut hidden) = (Vec::new(), Vec::new());
    for row in held {
        let id = row.id.get();
        match ProfileTab::of(&state, ty, profile, row) {
            Some(_) => shown.push(id),
            None => hidden.push(id),
        }
    }
    let mut ids: Vec<i64> = input.ids.iter().map(|id| id.get()).collect();
    let mut named = ids.clone();
    named.sort_unstable();
    shown.sort_unstable();
    if named != shown {
        return Err(Error::Invalid(vec![not_every_tab()]).into());
    }
    ids.append(&mut hidden);
    sqlx::query!(
        "UPDATE profile_tabs t SET position = o.place::int, updated_at = now()
         FROM unnest($2::bigint[]) WITH ORDINALITY AS o(id, place)
         WHERE t.id = o.id AND t.profile_id = $1",
        profile.get(),
        &ids,
    )
    .execute(&mut *tx)
    .await?;
    let details = serde_json::json!({ "tabs": input.ids });
    page.audit_in(&mut tx, &state, &viewer, ip.0, "profile.tab_order", details)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `views.json` in a member's export: the tabs its profiles added to their
/// pages, and the views of the sections' lists they saved for themselves.
pub(crate) struct ViewsExport;

impl ExportSource for ViewsExport {
    fn name(&self) -> &'static str {
        "views"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let ids = scope.profile_ids();
            let tabs = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', profile_id::text, 'name', name, 'shows', kind, 'params', params,
                       'created_at', created_at, 'updated_at', updated_at
                   ) ORDER BY profile_id, position, id), '[]') AS "rows!"
                   FROM profile_tabs WHERE profile_id = ANY($1)"#,
                &ids,
            )
            .fetch_one(state.db().rw())
            .await?;
            let saved = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', profile_id::text, 'page', path, 'name', name, 'params', params,
                       'created_at', created_at, 'updated_at', updated_at
                   ) ORDER BY id), '[]') AS "rows!"
                   FROM layout_saved_views WHERE profile_id = ANY($1)"#,
                &ids,
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "profile_tabs": tabs, "saved_views": saved }),
                ..ExportPart::default()
            })
        })
    }
}

/// A deleted profile's tabs go with it: their names are its owner's words,
/// and nothing shows them again. (Its saved views go in `saved::forget`.)
pub(crate) async fn forget(
    state: AppState,
    e: una_kernel::Envelope<una_identity::events::ProfileDeleted>,
) -> anyhow::Result<()> {
    let id = e.event.profile_id.get();
    sqlx::query!("DELETE FROM profile_tabs WHERE profile_id = $1", id)
        .execute(state.db().rw())
        .await?;
    Ok(())
}
