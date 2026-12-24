//! A section's tabs made from its list's views, for everyone (docs/list-navigation.md, "Tabs for everyone"):
//! an admin saves what a list shows as a tab of its own, changes what a tab shows or what it is called, and
//! takes a tab away. A tab is a page and its submenu's item, as Studio makes them: a new one copies the page of
//! the tab it was made on, with the list's params set; taking one away turns its item off and keeps its page, so
//! a link to it still opens. Each is one transaction with its audit record.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use una_admin::{audit_in, require_admin_change};
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Json, Problem, Query, Valid};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::admin::{BlockInput, LinkInput, PageDefinition, PageInput};
use crate::model::{MenuItemEmphasis, Target};
use crate::resolve::{ListAt, typed};
use crate::saved::{name_errors, params_errors, path_errors, tidy};
use crate::{Kind, kind};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(create_list_tab, update_list_tab, remove_list_tab))
}

/// A new tab for everyone, made from the tab at `path`.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewListTab {
    /// The tab it is made from: its page is copied.
    #[schema(example = "/discussions/popular")]
    pub path: String,
    #[schema(example = "Top this year")]
    pub name: String,
    /// The last part of its path, beside the tab's: `top-this-year` makes
    /// `/discussions/top-this-year`. Lowercase letters, digits and `-`, with a
    /// letter, so it can't be an item's id.
    #[schema(example = "top-this-year")]
    pub slug: String,
    /// What its list shows: a value for each param the page's list lets the
    /// address set, empty for the list's own default.
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

/// A change to the tab at `path`: what it is called, what its list shows, or both.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ListTabChange {
    #[schema(example = "/discussions/popular")]
    pub path: String,
    pub name: Option<String>,
    /// Replaces what its list shows of the params the address may set, as
    /// [`NewListTab::params`]. On a section's first tab this is the list's
    /// default view, its display included.
    pub params: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct TabQuery {
    /// The tab's path: `/discussions/popular`.
    pub path: String,
}

/// A tab as made or changed.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListTab {
    pub page_id: Id,
    pub path: String,
}

fn slug_errors(slug: &str, errors: &mut Vec<FieldError>) {
    let fine = (1..=40).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && slug.bytes().any(|b| b.is_ascii_lowercase())
        && !slug.starts_with('-')
        && !slug.ends_with('-');
    if !fine {
        errors.push(FieldError::new(
            "slug",
            "invalid",
            "1 to 40 lowercase letters, digits and `-`, with a letter, neither starting nor ending with `-`.",
        ));
    }
}

impl Validate for NewListTab {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut errors = Vec::new();
        path_errors(&self.path, &mut errors);
        name_errors(&self.name, &mut errors);
        slug_errors(&self.slug, &mut errors);
        params_errors(&self.params, &mut errors);
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }
}

impl Validate for ListTabChange {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut errors = Vec::new();
        path_errors(&self.path, &mut errors);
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

/// The list a tab's page shows and the tabs it is one of, or `422` naming `path`.
fn tab_at(state: &AppState, path: &str) -> Result<(ListAt, String)> {
    let at = crate::resolve::list_at(state, path).ok_or_else(|| {
        Error::Invalid(vec![FieldError::new(
            "path",
            "no_list",
            "No list on that page takes its view from the address.",
        )])
    })?;
    let submenu = at.submenu.clone().ok_or_else(|| {
        Error::Invalid(vec![FieldError::new(
            "path",
            "no_tabs",
            "That page shows no tabs.",
        )])
    })?;
    Ok((at, submenu))
}

/// `page` with its list showing `params`: the list's own values of the
/// address's params give way to them, an empty one leaving the list's default.
fn with_view(
    state: &AppState,
    page: PageDefinition,
    address: &[String],
    params: &BTreeMap<String, String>,
) -> Result<PageInput> {
    if let Some(name) = params.keys().find(|k| !address.contains(k)) {
        return Err(Error::Invalid(vec![FieldError::new(
            "params",
            "not_in_address",
            format!("`{name}` isn't something that page's address sets."),
        )]));
    }
    let mut blocks: Vec<BlockInput> = page.blocks.into_iter().map(|b| b.block).collect();
    let list = blocks
        .iter_mut()
        .find(|b| b.enabled && b.url_overrides && matches!(kind(state, &b.kind), Some(Kind::Data(spec)) if !spec.address.is_empty()))
        .ok_or(Error::not_found("page"))?;
    let mut own = list.params.as_object().cloned().unwrap_or_default();
    for name in address {
        own.remove(name);
    }
    let schema = match kind(state, &list.kind) {
        Some(Kind::Data(spec)) => spec.schema(),
        _ => Value::Null,
    };
    for (name, value) in params.iter().filter(|(_, v)| !v.is_empty()) {
        own.insert(name.clone(), typed(&schema, name, value));
    }
    list.params = Value::Object(own);
    Ok(PageInput {
        uri: page.uri,
        layout: page.layout,
        title: page.title,
        title_key: page.title_key,
        visible_to: page.visible_to,
        section: page.section,
        submenu: page.submenu,
        actions_menu: page.actions_menu,
        icon: page.icon,
        cover_media_id: page.cover_media_id,
        design: Some(page.design),
        blocks,
    })
}

/// The submenu's top-level items that link to `path`: only those that are on, when `on`.
async fn items_to(conn: &mut PgConnection, submenu: &str, path: &str, on: bool) -> Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM menu_items
           WHERE menu = $1 AND parent_id IS NULL AND target->>'type' = 'route' AND target->>'path' = $2
             AND (enabled OR NOT $3)"#,
        submenu,
        path,
        on,
    )
    .fetch_all(conn)
    .await?)
}

/// The submenu's first item that is on: where the section opens.
async fn first_item(conn: &mut PgConnection, submenu: &str) -> Result<Option<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM menu_items WHERE menu = $1 AND parent_id IS NULL AND enabled
           ORDER BY position, id LIMIT 1"#,
        submenu,
    )
    .fetch_optional(conn)
    .await?)
}

/// Makes a tab for everyone from the tab at `path`: a page like that tab's,
/// its list showing `params`, at the section's path and `slug`, and the
/// tab's item after the submenu's others.
#[utoipa::path(
    post, path = "/admin/layout/tabs", tag = "layout", operation_id = "createListTab", extensions(("x-una-permission" = json!(["studio.structure"]))),
    request_body = NewListTab,
    responses(
        (status = 201, body = ListTab),
        (status = 409, description = "`uri_taken`: a page has that path.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_list_tab(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(input): Valid<NewListTab>,
) -> ApiResult<(StatusCode, Json<ListTab>)> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let from = tidy(&input.path);
    let (at, submenu) = tab_at(&state, &from)?;
    let root = from.split('/').find(|s| !s.is_empty()).ok_or_else(|| {
        Error::Invalid(vec![FieldError::new(
            "path",
            "no_tabs",
            "That page shows no tabs.",
        )])
    })?;
    let path = format!("/{root}/{}", input.slug);
    let mut tx = state.db().rw().begin().await?;
    let mut page = with_view(
        &state,
        crate::admin::load_page(&mut tx, at.page).await?,
        &at.address,
        &input.params,
    )?;
    page.uri = path.clone();
    // Its page is called what its tab is, not what the page it was made from is.
    page.title = input.name.trim().to_owned();
    page.title_key = None;
    let params = crate::admin::validate_page(&state, &page)?;
    let id = state.new_id()?;
    crate::admin::save_page(&mut tx, &state, id, &page, params, true).await?;
    let position = sqlx::query_scalar!(
        r#"SELECT COALESCE(max(position) + 1, 0) AS "position!" FROM menu_items WHERE menu = $1 AND parent_id IS NULL"#,
        submenu,
    )
    .fetch_one(&mut *tx)
    .await?;
    let link = LinkInput {
        label: input.name.trim().to_owned(),
        label_key: None,
        icon: None,
        target: Target::Route { path: path.clone() },
        visible_to: None,
        platforms: None,
        hidden_on: Vec::new(),
        emphasis: MenuItemEmphasis::default(),
        enabled: true,
    };
    let item = state.new_id()?;
    crate::admin::insert_link(
        &mut tx,
        item,
        &submenu,
        None,
        usize::try_from(position).unwrap_or(0),
        &link,
    )
    .await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "layout.tab_created",
        &path,
        json!({ "page": id, "item": item, "from": from, "params": input.params }),
    )
    .await?;
    tx.commit().await?;
    crate::cache::reload(&state).await?;
    Ok((StatusCode::CREATED, Json(ListTab { page_id: id, path })))
}

/// Renames the tab at `path`, or changes what its list shows.
#[utoipa::path(
    patch, path = "/admin/layout/tabs", tag = "layout", operation_id = "updateListTab", extensions(("x-una-permission" = json!(["studio.structure"]))),
    request_body = ListTabChange,
    responses(
        (status = 200, body = ListTab),
        (status = 404, description = "`not_found`: the page shows no such tab.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_list_tab(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(input): Valid<ListTabChange>,
) -> ApiResult<Json<ListTab>> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    if input.name.is_none() && input.params.is_none() {
        return Err(Error::Invalid(vec![FieldError::new(
            "name",
            "required",
            "Give a name, params or both.",
        )])
        .into());
    }
    let path = tidy(&input.path);
    let (at, submenu) = tab_at(&state, &path)?;
    let mut tx = state.db().rw().begin().await?;
    if let Some(params) = &input.params {
        let page = with_view(
            &state,
            crate::admin::load_page(&mut tx, at.page).await?,
            &at.address,
            params,
        )?;
        let checked = crate::admin::validate_page(&state, &page)?;
        crate::admin::save_page(&mut tx, &state, at.page, &page, checked, false).await?;
    }
    if let Some(name) = &input.name {
        let items = items_to(&mut tx, &submenu, &path, false).await?;
        if items.is_empty() {
            return Err(Error::not_found("tab").into());
        }
        // Without its key: a client shows a key's words before the label.
        sqlx::query!(
            "UPDATE menu_items SET label = $2, label_key = NULL WHERE id = ANY($1)",
            &items.iter().map(|i| i.get()).collect::<Vec<_>>(),
            name.trim(),
        )
        .execute(&mut *tx)
        .await?;
        // Its page is called what its tab is, as when it was made; the first tab's is called what the section is.
        let first = first_item(&mut tx, &submenu).await?;
        if !first.is_some_and(|f| items.contains(&f)) {
            sqlx::query!(
                "UPDATE pages SET title = $2, title_key = NULL WHERE id = $1",
                at.page.get(),
                name.trim(),
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "layout.tab_changed",
        &path,
        json!({ "page": at.page, "name": input.name, "params": input.params }),
    )
    .await?;
    tx.commit().await?;
    crate::cache::reload(&state).await?;
    Ok(Json(ListTab {
        page_id: at.page,
        path,
    }))
}

/// Takes the tab at `path` away: its item is turned off, which Studio's
/// menus can turn on again, and its page stays, so a link to it still opens.
/// A section's first tab stays (`422` naming `path`, `first_tab`).
#[utoipa::path(
    delete, path = "/admin/layout/tabs", tag = "layout", operation_id = "removeListTab", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(TabQuery),
    responses(
        (status = 204),
        (status = 404, description = "`not_found`: the page shows no such tab.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn remove_list_tab(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Query(query): Query<TabQuery>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let path = tidy(&query.path);
    let (at, submenu) = tab_at(&state, &path)?;
    let mut tx = state.db().rw().begin().await?;
    let items = items_to(&mut tx, &submenu, &path, true).await?;
    if items.is_empty() {
        return Err(Error::not_found("tab").into());
    }
    // The first tab is where the section opens: it stays.
    let first = first_item(&mut tx, &submenu).await?;
    if first.is_some_and(|f| items.contains(&f)) {
        return Err(Error::Invalid(vec![FieldError::new(
            "path",
            "first_tab",
            "A section's first tab stays: it is where the section opens.",
        )])
        .into());
    }
    sqlx::query!(
        "UPDATE menu_items SET enabled = false WHERE id = ANY($1)",
        &items.iter().map(|i| i.get()).collect::<Vec<_>>(),
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "layout.tab_removed",
        &path,
        json!({ "page": at.page, "items": items }),
    )
    .await?;
    tx.commit().await?;
    crate::cache::reload(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}
