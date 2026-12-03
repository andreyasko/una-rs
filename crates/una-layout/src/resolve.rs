//! Turning a path into a page whose blocks carry their first page of data,
//! so a client renders it in one round trip.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::Extension;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::IntoResponse;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tower::ServiceExt;
use una_core::{Error, Id, Result};
use una_identity::MaybeViewer;
use una_kernel::http::{ApiResult, ApiRouter, Json, Path, Problem, Query};
use una_kernel::{AppState, BlockSpec};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::cache::{BlockRow, LayoutCache, MenuItemRow};
use crate::model::{
    Action, BlockDesign, BlockHeader, Layout, Pattern, Platform, Target, allows, endpoint_url,
    on_platform,
};
use crate::{Kind, LayoutSettings, MenuParams, kind};

/// Blocks of one page fetched at the same time.
const CONCURRENT_BLOCKS: usize = 8;
/// Largest block response read in-process.
const MAX_BLOCK_BYTES: usize = 2 * 1024 * 1024;
/// Values a path's query string may pass to blocks, and their sizes.
const MAX_QUERY_VALUES: usize = 8;
const MAX_QUERY_NAME: usize = 32;
const MAX_QUERY_VALUE: usize = 200;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(resolve))
        .routes(routes!(menu))
        .routes(routes!(preview))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ResolveQuery {
    /// A path on the site, such as `/posts/123`, maybe with a query string
    /// (`/search?q=rust`) whose values go to the blocks that take them.
    pub path: String,
    #[serde(default)]
    pub platform: Platform,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BlockError {
    pub status: u16,
    /// The problem's `code`, when the endpoint gave one.
    pub code: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ResolvedBlock {
    pub id: Id,
    pub kind: String,
    pub title: String,
    pub title_key: Option<String>,
    /// A line under the title; `description_key` is the catalog's words
    /// for it, shown when this is empty.
    pub description: String,
    pub description_key: Option<String>,
    /// A small icon before the title, on its line (UNA's "Title icon").
    pub icon: Option<String>,
    /// A larger icon in a tile before the title and the description
    /// (UNA's "Header icon").
    pub header_icon: Option<String>,
    /// The path the data came from, starting with `/api/v1` and with its
    /// query; for paged blocks, fetch more by adding `cursor`.
    pub endpoint: Option<String>,
    pub paged: bool,
    /// The endpoint's response body: the block's first page.
    pub data: Option<Value>,
    /// Set instead of `data` when the endpoint failed; the rest of the page
    /// is unaffected.
    pub error: Option<BlockError>,
    /// How it's drawn per screen (Studio's Pages builder).
    pub design: BlockDesign,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Cell {
    pub name: String,
    pub blocks: Vec<ResolvedBlock>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ResolvedPage {
    pub id: Id,
    /// The pattern that matched, such as `/posts/{id}`.
    pub uri: String,
    pub layout: Layout,
    pub title: String,
    pub title_key: Option<String>,
    /// Values of the pattern's `{name}` segments.
    pub params: BTreeMap<String, String>,
    /// The layout's cells in reading order, empty ones included.
    pub cells: Vec<Cell>,
    /// For a guest on the home page, when the splash is on for this
    /// platform: show it instead. The cells are then empty.
    pub splash: Option<crate::Splash>,
    /// The section of a profile's page the path named (`about` for
    /// `/people/12/about`), when the layout has no page of its own for it:
    /// the page is then the profile's, and a client shows the section in
    /// place of its main column's blocks after the profile's.
    pub section: Option<String>,
    /// The menu clients show as tabs above the blocks (`GET /layout/menus/{name}`),
    /// as UNA's page submenus: settings' Email, Password, Sessions, Delete.
    pub submenu: Option<String>,
    /// How the page sits on each screen (`padding`, `gap`); absent: the client's default.
    #[serde(skip_serializing_if = "crate::model::PageDesign::is_default")]
    pub design: crate::model::PageDesign,
    /// A digest of the page as this viewer is answered it (`una_realtime::view_version`): the version a client
    /// holds it at as a `page` in the change stream, which answers the page again only when it is different.
    pub version: String,
}

impl ResolvedPage {
    /// The page as JSON, with its `version`.
    pub(crate) fn versioned(mut self) -> Result<Value> {
        self.version = String::new();
        let mut value = serde_json::to_value(&self).map_err(|e| Error::Internal(e.into()))?;
        let version = una_realtime::view_version(&value);
        value["version"] = Value::String(version);
        Ok(value)
    }
}

/// A requested path without its query string, and the values the query
/// passes to blocks: up to [`MAX_QUERY_VALUES`] with plain lowercase names
/// and short values, the first of each name. Others are ignored.
fn split_query(path: &str) -> (&str, BTreeMap<String, String>) {
    let Some((path, query)) = path.split_once('?') else {
        return (path, BTreeMap::new());
    };
    let plain = |name: &str| {
        name.len() <= MAX_QUERY_NAME
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    let mut values = BTreeMap::new();
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        if values.len() == MAX_QUERY_VALUES {
            break;
        }
        if plain(&name) && value.chars().count() <= MAX_QUERY_VALUE {
            values
                .entry(name.into_owned())
                .or_insert_with(|| value.into_owned());
        }
    }
    (path, values)
}

/// The segments of a requested path, or `None` if it can't name a page.
fn segments(path: &str) -> Option<Vec<&str>> {
    let path = path.strip_prefix('/')?;
    if path.len() > 400 {
        return None;
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    if path.is_empty() {
        return Some(Vec::new());
    }
    let parts: Vec<&str> = path.split('/').collect();
    let fine =
        |p: &&str| !p.is_empty() && *p != "." && *p != ".." && !p.contains(['?', '#', '%', '\\']);
    parts.iter().all(fine).then_some(parts)
}

/// The block that shows a profile itself, which is what stays of a profile's
/// page for a viewer the profile's `visible_to` doesn't reach.
const PROFILE_CARD: &str = "identity.profile";

/// A block as it was filled, and whether a segment of the page's path was
/// among its parameters: the block is then about what the page is about.
struct Shown {
    block: ResolvedBlock,
    from_path: bool,
}

/// Whether the block's endpoint refused the viewer for the profile's
/// `visible_to`.
fn refused(block: &ResolvedBlock) -> bool {
    block
        .error
        .as_ref()
        .is_some_and(|e| e.code.as_deref() == Some("profile_restricted"))
}

/// Whether the block is a profile's card answered as a private profile:
/// `GET /profiles/{id}` says `restricted` only to a viewer the profile's
/// `visible_to` doesn't reach.
fn restricted_card(block: &ResolvedBlock) -> bool {
    block.kind == PROFILE_CARD
        && block
            .data
            .as_ref()
            .is_some_and(|profile| profile["restricted"] == true)
}

/// Fills a page's blocks and places them in its layout's cells. Futures
/// are lazy: at most `CONCURRENT_BLOCKS` of them run at once.
async fn fill_cells(
    state: &AppState,
    api: &ApiRouter,
    filling: &Filling<'_>,
    layout: Layout,
    rows: &[BlockRow],
) -> Result<Vec<Cell>> {
    let pending: Vec<_> = rows.iter().map(|b| fill(state, api, filling, b)).collect();
    let filled: Vec<Result<Option<Shown>>> = futures::stream::iter(pending)
        .buffered(CONCURRENT_BLOCKS)
        .collect()
        .await;
    let mut cells: Vec<Cell> = layout
        .cells()
        .iter()
        .map(|name| Cell {
            name: (*name).to_owned(),
            blocks: Vec::new(),
        })
        .collect();
    place(&mut cells, rows, filled)?;
    Ok(cells)
}

/// Puts the blocks, filled in `rows`' order, into their cells.
///
/// A block about a profile the viewer may not see is left out, wherever it
/// is, rather than shown as a refusal; the profile's card stays, as the
/// private profile it answers. Nothing else on the page changes for it: a
/// member's choice can't take apart a page an admin composed.
///
/// Unless the page is that profile's own, the profile being the one its
/// path names: then it is the card alone, as UNA's private profile page,
/// without the blocks that answer whoever asks (the profile's photos and
/// videos, by their own audiences).
fn place(cells: &mut [Cell], rows: &[BlockRow], filled: Vec<Result<Option<Shown>>>) -> Result<()> {
    let filled: Vec<Option<Shown>> = filled.into_iter().collect::<Result<_>>()?;
    let subject_private = filled
        .iter()
        .flatten()
        .any(|s| s.from_path && (refused(&s.block) || restricted_card(&s.block)));
    for (row, shown) in rows.iter().zip(filled) {
        if let Some(Shown { block, .. }) = shown
            && !refused(&block)
            && (!subject_private || block.kind == PROFILE_CARD)
            && let Some(cell) = cells.iter_mut().find(|c| c.name == row.cell)
        {
            cell.blocks.push(block);
        }
    }
    Ok(())
}

/// A block with the sign-in form, which the guest splash shows.
fn is_sign_in_form(block: &BlockRow) -> bool {
    block.kind == "layout.form"
        && block.params.get("name").and_then(|n| n.as_str()) == Some("identity.login")
}

/// The page for a path, with every block the viewer may see on this
/// platform. Blocks from disabled modules are left out; a block whose data
/// fails carries the error instead.
///
/// A block about a profile whose `visible_to` doesn't reach the viewer
/// (`profile_restricted`) is left out instead, on any page. On that
/// profile's own page, the profile being the one the path names, only its
/// `identity.profile` block is answered, as a private profile.
#[utoipa::path(
    get, path = "/layout/resolve", tag = "layout", operation_id = "resolvePage", security((), ("session" = []), ("bearer" = [])), params(ResolveQuery),
    responses((status = 200, body = ResolvedPage), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn resolve(
    State(state): State<AppState>,
    Extension(api): Extension<ApiRouter>,
    viewer: MaybeViewer,
    Query(query): Query<ResolveQuery>,
) -> ApiResult<axum::response::Response> {
    let (path, asked) = split_query(&query.path);
    let parts = segments(path).ok_or(Error::not_found("page"))?;
    let cache = state.ext::<LayoutCache>();
    // Guests all get the same page: answer them from memory for a while.
    // Not for query strings, which would let anyone fill the memory.
    let ttl = Duration::from_secs(u64::from(
        state.settings().get::<LayoutSettings>().guest_cache_seconds,
    ));
    let guest_key = (viewer.0.is_none() && !ttl.is_zero() && path.len() == query.path.len())
        .then(|| format!("{:?}|{}", query.platform, query.path));
    if let Some(body) = guest_key
        .as_deref()
        .and_then(|key| cache.guest_page(key, ttl))
    {
        return Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response());
    }
    let guest_pages_as_of = cache.guest_pages_as_of();
    let roles = viewer.roles();
    let pages = cache.pages();
    let find = |parts: &[&str]| {
        pages
            .iter()
            .cloned()
            .filter_map(|p| {
                let pattern = Pattern::parse(&p.uri).ok()?;
                let captured = pattern.matches(parts)?;
                Some((pattern.specificity(), p, captured))
            })
            .max_by_key(|(rank, p, _)| (*rank, std::cmp::Reverse(p.id)))
            .map(|(_, p, captured)| (p, captured))
    };
    let (page, params, section) = match find(&parts) {
        Some((page, params)) => (page, params, None),
        None => {
            let (parts, section) = profile_page(&state, path)
                .await?
                .ok_or(Error::not_found("page"))?;
            let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
            let (page, params) = find(&parts).ok_or(Error::not_found("page"))?;
            (page, params, section)
        }
    };
    if !allows(page.visible_to.as_deref(), &roles) {
        return Err(Error::not_found("page").into());
    }

    let splash = splash(&state, &viewer, &page.uri, query.platform);
    let shown = shown_blocks(&cache, page.id, splash.is_some(), &roles, query.platform);
    let filling = Filling {
        viewer: &viewer,
        captured: &params,
        asked: &asked,
        platform: query.platform,
    };
    let cells = fill_cells(&state, &api, &filling, page.layout, &shown).await?;
    let resolved = ResolvedPage {
        id: page.id,
        uri: page.uri,
        layout: page.layout,
        title: page.title,
        title_key: page.title_key,
        params,
        cells,
        splash,
        section,
        submenu: page.submenu,
        design: page.design,
        version: String::new(),
    };
    let body = Bytes::from(
        serde_json::to_vec(&resolved.versioned()?).map_err(|e| Error::Internal(e.into()))?,
    );
    if let Some(key) = guest_key {
        cache.keep_guest_page(key, body.clone(), guest_pages_as_of);
    }
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

/// The splash a guest gets on the home page, if it is shown there.
fn splash(
    state: &AppState,
    viewer: &MaybeViewer,
    uri: &str,
    platform: Platform,
) -> Option<crate::Splash> {
    (viewer.0.is_none() && uri == "/")
        .then(|| state.settings().get::<crate::SplashSettings>())
        .filter(|s| s.shown_on(platform))
        .map(|s| crate::Splash::from((*s).clone()))
        .map(|mut splash| {
            // No link to a sign-up that refuses everyone (`registration_closed`).
            splash.sign_up &= state
                .settings()
                .get::<una_identity::IdentitySettings>()
                .allow_registration;
            splash
        })
}

/// The blocks of a page the viewer may see on this platform.
fn shown_blocks(
    cache: &LayoutCache,
    page: Id,
    splash: bool,
    roles: &una_acl::RoleSet,
    platform: Platform,
) -> Vec<BlockRow> {
    // A guest who gets the splash gets only the home page's sign-in form, which
    // the splash shows, as UNA's splash shows its home page's Sign in block.
    let blocks = if splash {
        cache
            .blocks(page)
            .into_iter()
            .filter(is_sign_in_form)
            .collect()
    } else {
        cache.blocks(page)
    };
    blocks
        .into_iter()
        .filter(|b| {
            allows(b.visible_to.as_deref(), roles) && on_platform(b.platforms.as_deref(), platform)
        })
        .collect()
}

/// The page a path of a profile's names when no page has its pattern:
/// the old `/profiles/{id}` (which clients from before typed addresses,
/// NEO among them, ask for) is the page of the profile's type,
/// `/people/{id}`; a section of a type's page with no page of its own,
/// `/people/{id}/followers`, is that page, with the section. The segments
/// of that page's path, and the section.
async fn profile_page(
    state: &AppState,
    path: &str,
) -> Result<Option<(Vec<String>, Option<String>)>> {
    let types = state.profile_types();
    if let Some(at) = types.read(path) {
        return Ok(at.section.map(|section| {
            (
                vec![at.ty.segment.to_owned(), at.id.to_owned()],
                Some(section.to_owned()),
            )
        }));
    }
    let old = path
        .strip_prefix('/')
        .and_then(|p| p.strip_prefix(una_kernel::profile_type::OLD_SEGMENT))
        .and_then(|p| p.strip_prefix('/'))
        .map(|p| p.strip_suffix('/').unwrap_or(p))
        .filter(|id| !id.is_empty() && id.len() <= 19 && id.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|id| id.parse::<i64>().ok());
    let Some(id) = old else {
        return Ok(None);
    };
    let id = Id::from_raw(id);
    let profile = una_identity::load_profiles_by_ids(state, &[id])
        .await?
        .into_iter()
        .find(|p| p.id == id && p.status != una_identity::ProfileStatus::Deleted);
    Ok(profile
        .and_then(|p| types.of_kind(p.kind.as_str()))
        .map(|ty| (vec![ty.segment.to_owned(), id.to_string()], None)))
}

/// What every block of one page is filled for: who asks, the path's
/// segments, the query's parameters and the platform.
#[derive(Clone, Copy)]
struct Filling<'a> {
    viewer: &'a MaybeViewer,
    captured: &'a BTreeMap<String, String>,
    asked: &'a BTreeMap<String, String>,
    platform: Platform,
}

/// A block with its data, or `None` when its type is gone or its module
/// is disabled. Values of the path's query string (`asked`) come after the
/// path's own, and each is left out when it doesn't fit the block.
async fn fill(
    state: &AppState,
    api: &ApiRouter,
    filling: &Filling<'_>,
    row: &BlockRow,
) -> Result<Option<Shown>> {
    let Filling {
        viewer,
        captured,
        asked,
        platform,
    } = *filling;
    let mut from_path = false;
    let mut block = ResolvedBlock {
        id: row.id,
        kind: row.kind.clone(),
        title: row.title.clone(),
        title_key: row.title_key.clone(),
        description: row.header.description.clone(),
        description_key: row.header.description_key.clone(),
        icon: row.header.icon.clone(),
        header_icon: row.header.header_icon.clone(),
        endpoint: None,
        paged: false,
        data: None,
        error: None,
        design: row.design.clone(),
    };
    let failed = |status: StatusCode, code: &str| BlockError {
        status: status.as_u16(),
        code: Some(code.to_owned()),
    };
    match kind(state, &row.kind) {
        None => return Ok(None),
        Some(Kind::Text) => block.data = Some(text_data(state, &row.params)),
        Some(Kind::Menu) => {
            let menu = serde_json::from_value::<MenuParams>(row.params.clone())
                .map_err(|e| Error::Internal(e.into()))?;
            match load_menu(state, viewer, &menu.menu, platform) {
                Ok(items) => {
                    block.data =
                        Some(serde_json::to_value(items).map_err(|e| Error::Internal(e.into()))?)
                }
                Err(Error::NotFound { .. }) => {
                    block.error = Some(failed(StatusCode::NOT_FOUND, "not_found"))
                }
                Err(e) => return Err(e),
            }
        }
        Some(Kind::Data(spec)) => {
            if !state.modules().is_enabled(spec.module()) {
                return Ok(None);
            }
            block.paged = spec.paged;
            let params = match &row.params {
                Value::Object(map) => map.clone(),
                _ => serde_json::Map::new(),
            };
            let with_path = with_captures(spec, params, captured);
            from_path = !with_path.implicit.is_empty() || !with_path.placeholders.is_empty();
            let mut params = with_path.params;
            // Each value of the query string the block takes, if it fits.
            for (name, value) in asked {
                let one = BTreeMap::from([(name.clone(), value.clone())]);
                let tried = with_captures(spec, params.clone(), &one).params;
                if tried != params && spec.normalize(Value::Object(tried.clone())).is_ok() {
                    params = tried;
                }
            }
            let url = spec
                .normalize(Value::Object(params))
                .ok()
                .and_then(|normalized| match normalized {
                    Value::Object(map) => endpoint_url(spec.endpoint, &map).ok(),
                    _ => None,
                });
            match url {
                // A captured value that doesn't fit the type: no such item.
                None => block.error = Some(failed(StatusCode::NOT_FOUND, "not_found")),
                Some(url) => {
                    let path = format!("/api/v1{url}");
                    let (status, body) = get(state, api, viewer, &path).await?;
                    block.endpoint = Some(path);
                    if status == StatusCode::OK {
                        block.data = Some(body);
                    } else {
                        block.error = Some(BlockError {
                            status: status.as_u16(),
                            code: body["code"].as_str().map(str::to_owned),
                        });
                    }
                }
            }
        }
    }
    Ok(Some(Shown { block, from_path }))
}

/// A block's parameters with values from the page's path.
pub(crate) struct Filled {
    pub(crate) params: serde_json::Map<String, Value>,
    /// Path segments added under their own name.
    pub(crate) implicit: Vec<String>,
    /// Parameters written as `"{segment}"`, with what was written.
    pub(crate) placeholders: Vec<(String, Value)>,
}

/// A parameter written as `"{name}"` takes the path segment `name`, so a
/// profile page can list that profile's photos (`{"author": "{id}"}`); and
/// a block that declares a parameter named like a segment, or like a value
/// of the query string (`q` on `/search?q=rust`), gets it unless it sets
/// the parameter itself. Blocks get no segments they don't
/// declare, so blocks that refuse unknown parameters can sit on any page.
pub(crate) fn with_captures(
    spec: &BlockSpec,
    mut params: serde_json::Map<String, Value>,
    captured: &BTreeMap<String, String>,
) -> Filled {
    let mut placeholders = Vec::new();
    for (key, value) in params.iter_mut() {
        let segment = value
            .as_str()
            .and_then(|s| s.strip_prefix('{')?.strip_suffix('}'))
            .and_then(|name| captured.get(name));
        if let Some(segment) = segment {
            placeholders.push((key.clone(), value.clone()));
            *value = Value::String(segment.clone());
        }
    }
    let schema = spec.schema();
    let mut implicit = Vec::new();
    for (name, segment) in captured {
        if schema["properties"].get(name).is_some() && !params.contains_key(name) {
            params.insert(name.clone(), Value::String(segment.clone()));
            implicit.push(name.clone());
        }
    }
    Filled {
        params,
        implicit,
        placeholders,
    }
}

/// A GET through the API routes in this process, as the same viewer.
pub(crate) async fn get(
    state: &AppState,
    api: &ApiRouter,
    viewer: &MaybeViewer,
    path: &str,
) -> Result<(StatusCode, Value)> {
    let router = api.0.clone();
    let mut request = Request::builder()
        .method(Method::GET)
        .uri(path)
        .body(Body::empty())
        .map_err(|e| Error::Internal(e.into()))?;
    // The viewer is already resolved; the extractor reuses it.
    request.extensions_mut().insert(viewer.clone());
    // For endpoints that make in-process requests themselves (forms).
    request.extensions_mut().insert(api.clone());
    // A page filled for a request that reads the primary (the change stream's check of a page) reads it too.
    if state.reads_primary() {
        request
            .extensions_mut()
            .insert(una_kernel::http::ReadsPrimary);
    }
    let Ok(response) = router.oneshot(request).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), MAX_BLOCK_BYTES)
        .await
        .map_err(|e| Error::Internal(e.into()))?;
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, body))
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MenuLink {
    pub id: Id,
    pub label: String,
    pub label_key: Option<String>,
    pub icon: Option<String>,
    pub target: Target,
    /// Screens the item is hidden on (UNA's "Hidden on"); clients leave it out there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_on: Vec<crate::model::Screen>,
    /// A `copyright` item's owner: the site's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub owner: String,
    /// The `switch_language` action's choices: the locales the site serves,
    /// the site's default language (`site.default_locale`) first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locales: Vec<String>,
    /// Where clients read the count shown on the item, decided by what it
    /// leads to: the notifications page carries the unread notifications,
    /// the messenger the unread conversations, Studio what waits there.
    /// Null for the rest.
    pub count: Option<crate::navigation::ItemCount>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MenuItem {
    #[serde(flatten)]
    pub link: MenuLink,
    pub children: Vec<MenuLink>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Menu {
    pub name: String,
    pub items: Vec<MenuItem>,
}

/// A menu's items the viewer may see, two levels deep. Menus are kept in
/// memory ([`LayoutCache`]), so this reads nothing from the database.
pub(crate) fn load_menu(
    state: &AppState,
    viewer: &MaybeViewer,
    name: &str,
    platform: Platform,
) -> Result<Vec<MenuItem>> {
    let rows = state
        .ext::<LayoutCache>()
        .menu(name)
        .ok_or(Error::not_found("menu"))?;
    let roles = viewer.roles();
    let shown: Vec<MenuItemRow> = rows
        .into_iter()
        .filter(|r| {
            allows(r.visible_to.as_deref(), &roles) && on_platform(r.platforms.as_deref(), platform)
        })
        .collect();
    let site = state.settings().get::<una_kernel::SiteSettings>();
    let locales = state.i18n().locales(&site.default_locale);
    let registration = state
        .settings()
        .get::<una_identity::IdentitySettings>()
        .allow_registration;
    let link = |r: &MenuItemRow| -> Option<MenuLink> {
        let target: Target = serde_json::from_value(r.target.clone()).ok()?;
        let mut link = MenuLink {
            id: r.id,
            label: r.label.clone(),
            label_key: r.label_key.clone(),
            icon: r.icon.clone(),
            target,
            hidden_on: crate::model::screens_from(&r.hidden_on),
            owner: String::new(),
            locales: Vec::new(),
            count: None,
        };
        link.count = crate::navigation::count_of(state, &link.target);
        match &link.target {
            Target::Copyright => link.owner = site.name.clone(),
            Target::Action {
                action: Action::SwitchLanguage,
            } => {
                // As UNA's: nothing to switch between, no switcher.
                if locales.len() < 2 {
                    return None;
                }
                link.locales = locales.clone();
            }
            // Sign-up refuses everyone (`registration_closed`): no way to it.
            Target::Action {
                action: Action::SignUp,
            } if !registration => return None,
            // An action on a list's rows leads nowhere from a menu of links.
            Target::RowAction { .. } => return None,
            _ => {}
        }
        Some(link)
    };
    Ok(shown
        .iter()
        .filter(|r| r.parent_id.is_none())
        .filter_map(|top| {
            Some(MenuItem {
                link: link(top)?,
                children: shown
                    .iter()
                    .filter(|c| c.parent_id == Some(top.id))
                    .filter_map(link)
                    .collect(),
            })
        })
        .collect())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MenuQuery {
    #[serde(default)]
    pub platform: Platform,
}

/// A menu's items the viewer may see on this platform.
#[utoipa::path(
    get, path = "/layout/menus/{name}", tag = "layout", operation_id = "getMenu", security((), ("session" = []), ("bearer" = [])), params(("name" = String, Path), MenuQuery),
    responses((status = 200, body = Menu), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn menu(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(name): Path<String>,
    Query(query): Query<MenuQuery>,
) -> ApiResult<Json<Menu>> {
    let items = load_menu(&state, &viewer, &name, query.platform)?;
    Ok(Json(Menu { name, items }))
}

/// A text block's stored parameters with `{site_title}` replaced by the
/// site's name, escaped for HTML.
fn text_data(state: &AppState, params: &Value) -> Value {
    let site = state.settings().get::<una_kernel::SiteSettings>();
    let name = site.name.as_str();
    let name = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    let fill = |v: &Value| match v {
        Value::String(html) => Value::String(html.replace("{site_title}", &name)),
        other => other.clone(),
    };
    let mut data = params.clone();
    if let Some(body) = data.get("body_html").map(fill) {
        data["body_html"] = body;
    }
    if let Some(Value::Object(translations)) = data.get_mut("translations") {
        for body in translations.values_mut() {
            *body = fill(body);
        }
    }
    data
}

/// A page being edited, to see before saving it.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PagePreviewRequest {
    pub page: crate::admin::PageInput,
    /// A path the page's pattern matches, such as `/posts/123`, whose
    /// segments fill the blocks' parameters. Without one, blocks that need
    /// a segment come back with an error.
    pub path: Option<String>,
    #[serde(default)]
    pub platform: Platform,
    /// See the page as a guest does, not as yourself.
    #[serde(default)]
    pub as_guest: bool,
}

/// A page as it would resolve, without saving it: checked as a save would
/// check it, then filled with each block's data for the viewer asked for.
/// Blocks are numbered from 1 in the order given, so an editor can tell
/// which is which. Disabled blocks and ones hidden from that viewer or
/// platform are left out, as they would be.
#[utoipa::path(
    post, path = "/admin/layout/preview", tag = "layout", operation_id = "previewPage", extensions(("x-una-permission" = json!(["studio.structure"]))),
    request_body = PagePreviewRequest,
    responses(
        (status = 200, body = ResolvedPage),
        (status = 403, description = "`permission_denied` or `two_factor_required`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn preview(
    State(state): State<AppState>,
    Extension(api): Extension<ApiRouter>,
    admin: una_identity::Viewer,
    Json(request): Json<PagePreviewRequest>,
) -> ApiResult<Json<ResolvedPage>> {
    una_admin::require_admin(&state, &admin, una_admin::permissions::STRUCTURE).await?;
    let stored = crate::admin::validate_page(&state, &request.page)?;
    let page = &request.page;
    let pattern = Pattern::parse(&page.uri)
        .map_err(|_| Error::invalid("uri", "invalid_uri", "Not a page path."))?;
    let (path, asked) = match request.path.as_deref().map(split_query) {
        Some((path, asked)) => (Some(path), asked),
        None => (None, BTreeMap::new()),
    };
    let params = match path {
        Some(path) => segments(path)
            .and_then(|parts| pattern.matches(&parts))
            .ok_or_else(|| {
                Error::invalid(
                    "path",
                    "path_mismatch",
                    "The path doesn't match the page's pattern.",
                )
            })?,
        None => BTreeMap::new(),
    };
    let viewer = if request.as_guest {
        MaybeViewer(None)
    } else {
        MaybeViewer(Some(admin))
    };
    let roles = viewer.roles();
    let rows: Vec<BlockRow> = page
        .blocks
        .iter()
        .zip(stored)
        .enumerate()
        .filter(|(_, (b, _))| b.enabled)
        .map(|(i, (b, params))| BlockRow {
            id: Id::from_raw(i as i64 + 1),
            cell: b.cell.clone(),
            kind: b.kind.clone(),
            params,
            title: b.title.clone(),
            title_key: b.title_key.clone(),
            header: BlockHeader {
                description: b.description.clone(),
                description_key: b.description_key.clone(),
                icon: b.icon.clone(),
                header_icon: b.header_icon.clone(),
            }
            .trimmed(),
            visible_to: b.visible_to.clone(),
            platforms: b
                .platforms
                .as_ref()
                .map(|p| p.iter().map(|p| p.as_str().to_owned()).collect()),
            design: b.design.clone().normalized(),
        })
        .filter(|b| {
            allows(b.visible_to.as_deref(), &roles)
                && on_platform(b.platforms.as_deref(), request.platform)
        })
        .collect();
    let filling = Filling {
        viewer: &viewer,
        captured: &params,
        asked: &asked,
        platform: request.platform,
    };
    let cells = fill_cells(&state, &api, &filling, page.layout, &rows).await?;
    Ok(Json(ResolvedPage {
        id: Id::from_raw(0),
        uri: page.uri.clone(),
        layout: page.layout,
        title: page.title.clone(),
        title_key: page.title_key.clone(),
        params,
        cells,
        splash: None,
        section: None,
        submenu: None,
        design: page.design.clone().unwrap_or_default().normalized(),
        version: String::new(),
    }))
}
