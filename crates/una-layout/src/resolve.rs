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
use una_kernel::http::{ApiResult, ApiRouter, Ext, Json, Path, Problem, Query};
use una_kernel::{AppState, BlockSpec};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::cache::{BlockRow, LayoutCache, MenuItemRow, PageRow};
use crate::model::{
    Action, BlockDesign, BlockHeader, DEFAULT_VISIBLE_ACTIONS, HeaderAudience, HeaderDesign,
    Layout, MAX_VISIBLE_ACTIONS, MenuItemEmphasis, PageDesign, Pattern, Platform, Screen,
    SideFallback, TabSize, TabVariant, Target, allows, endpoint_url, on_platform,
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
    /// The block's own title. The discussions list beside its categories is
    /// titled by the one the address chooses, and with no title of its own by
    /// the category it shows, or by "All discussions" (`title_key`).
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
    /// For a block that filters a list (the discussions' categories): the
    /// page its links go to, adding their value to the query. The page it's
    /// on when that shows the list, the list's own page when not.
    pub target: Option<String>,
    /// The params the page's address sets on this block (`sort`,
    /// `category`): what a client may offer to filter and order it by, or a facet.
    /// Empty when the block keeps its own (`url_overrides` off), and never
    /// one the page's path already gives it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub address: Vec<String>,
    /// What the block itself sets of the params in `address` (Popular's
    /// `sort` and `period`): the view the page is, which a changed list is
    /// told apart from and reset to.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub preset: BTreeMap<String, Value>,
    /// The section's views of this list: each tab whose page holds the same
    /// list, with what that list sets of the params in `address`. A list
    /// changed until it is one of them is that view, at its path, and one
    /// searched keeps its words from one to another. (Not
    /// `views`: a held page's version leaves every `views` out, as a count.)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub section_views: Vec<SectionView>,
    /// The page's `?q=` searches this list, together with what `address`
    /// sets. It is no part of a view, so not one of `address`.
    pub searchable: bool,
    /// A segment of the page's path is among the block's parameters: it is
    /// about what the address names. A person's, a group's or an item's own
    /// block that says `true` is what the page is about, and its `404` is
    /// the page's; one an admin set to a certain person or group says
    /// `false`.
    pub from_path: bool,
}

/// One of a section's views of a list (`ResolvedBlock::section_views`).
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SectionView {
    /// The tab's path: `/discussions/popular`.
    pub path: String,
    /// What the view's list sets of the params the address may change.
    pub params: BTreeMap<String, Value>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Cell {
    pub name: String,
    pub blocks: Vec<ResolvedBlock>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HeaderBreadcrumb {
    pub label: String,
    pub label_key: Option<String>,
    pub path: Option<String>,
    /// The Lucide name of the place's icon, in an item's way back
    /// (`ResolvedPage.up`): the one its page's header has, or its category's.
    pub icon: Option<String>,
}

/// Resolved page header and cover for this viewer and platform: section
/// defaults merged with any per-page overrides, ready to render in one
/// round trip with zero extra menu fetches.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ResolvedPageHeader {
    pub section: Option<String>,
    pub title: String,
    pub title_key: Option<String>,
    pub title_visible: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub title_hidden_on: Vec<Screen>,
    pub icon: Option<String>,
    pub cover_visible: bool,
    pub cover_image: Option<una_identity::ImagePath>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cover_hidden_on: Vec<Screen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub breadcrumbs: Vec<HeaderBreadcrumb>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<MenuItem>,
    pub tabs_variant: TabVariant,
    pub tabs_size: TabSize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<MenuItem>,
    pub actions_max_visible: u8,
    pub search_scope: Option<String>,
}

/// The tabs on a profile's page that aren't its type's sections.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileTabs {
    /// In the order they show, after the sections'.
    pub items: Vec<crate::profile_tabs::ProfileTab>,
    /// The tab the path named (`/people/12/tabs/7`).
    pub shown: Option<Id>,
    /// What that tab shows, its first page filled: a client draws it where
    /// the page's main column has the profile's timeline.
    pub list: Option<ResolvedBlock>,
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
    /// The section of a profile's or an item's page the path named (`about`
    /// for `/people/12/about`, `attendees` for `/events/12/attendees`), when
    /// the layout has no page of its own for it: the page is then the
    /// profile's or the item's, and a client shows the section in place of
    /// its main column's blocks after the profile's or the item's.
    pub section: Option<String>,
    /// The menu clients show as tabs above the blocks (`GET /layout/menus/{name}`),
    /// as UNA's page submenus: settings' Email, Password, Sessions, Delete.
    pub submenu: Option<String>,
    /// Resolved page header (cover band, title/breadcrumbs, icon, actions and
    /// submenu tabs); `null` for pages without a configured section or header.
    pub header: Option<ResolvedPageHeader>,
    /// How the page sits on each screen (`padding`, `gap`); absent: the client's default.
    #[serde(skip_serializing_if = "crate::model::PageDesign::is_default")]
    pub design: crate::model::PageDesign,
    /// Where an item's page leads back to, nearest last: the section that
    /// holds the list the item is one of and the item's category in it, or
    /// the group it was posted in (docs/list-navigation.md). The item itself
    /// isn't in it: it is the page's own heading. Empty on other pages.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub up: Vec<HeaderBreadcrumb>,
    /// The tabs a profile's page has besides its type's sections, on that
    /// page and its sections' and tabs' addresses; `null` on any other, and
    /// where the profile doesn't let the viewer in.
    pub profile_tabs: Option<ProfileTabs>,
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

/// Effective layout and page design for this viewer: resolves section layout
/// inheritance (when `page_design.inherit_section_layout` is true and the
/// section defines a default layout) and then applies `guest_layout` when the
/// viewer is a guest.
fn effective_layout(
    cache: &LayoutCache,
    section: Option<&str>,
    page_layout: Layout,
    page_design: &PageDesign,
    guest: bool,
) -> (Layout, PageDesign) {
    let section_layout = section
        .and_then(|name| cache.page_section(name))
        .and_then(|s| s.layout);
    let (base_layout, base_width, base_sticky, base_fallback, base_pad, base_gap, base_guest) =
        if page_design.inherit_section_layout
            && let Some(sl) = section_layout.as_ref()
        {
            (
                sl.layout,
                sl.width,
                sl.sticky_columns,
                sl.side_fallback,
                &sl.padding_hidden_on,
                &sl.gap_hidden_on,
                sl.guest_layout.as_ref(),
            )
        } else {
            (
                page_layout,
                page_design.width,
                page_design.sticky_columns,
                page_design.side_fallback,
                &page_design.padding_hidden_on,
                &page_design.gap_hidden_on,
                page_design.guest_layout.as_ref(),
            )
        };
    let (layout, width, sticky_columns, side_fallback, padding_hidden_on, gap_hidden_on) =
        if guest && let Some(gl) = base_guest {
            (
                gl.layout,
                gl.width,
                gl.sticky_columns,
                gl.side_fallback,
                gl.padding_hidden_on.clone(),
                gl.gap_hidden_on.clone(),
            )
        } else {
            (
                base_layout,
                base_width,
                base_sticky,
                base_fallback,
                base_pad.clone(),
                base_gap.clone(),
            )
        };
    (
        layout,
        PageDesign {
            inherit_section_layout: page_design.inherit_section_layout,
            width,
            sticky_columns,
            side_fallback,
            padding_hidden_on,
            gap_hidden_on,
            guest_layout: None,
            header: page_design.header.clone(),
        },
    )
}

/// Fills a page's blocks and places them in its layout's cells. Futures
/// are lazy: at most `CONCURRENT_BLOCKS` of them run at once.
async fn fill_cells(
    state: &AppState,
    api: &ApiRouter,
    filling: &Filling<'_>,
    layout: Layout,
    side_fallback: SideFallback,
    rows: &[BlockRow],
) -> Result<Vec<Cell>> {
    let pending: Vec<_> = rows.iter().map(|b| fill(state, api, filling, b)).collect();
    let filled: Vec<Result<Option<ResolvedBlock>>> = futures::stream::iter(pending)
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
    place(&mut cells, rows, filled, side_fallback)?;
    point_facets(state, &mut cells, filling.path);
    title_lists(state, &mut cells);
    Ok(cells)
}

/// The way back from an item's page (`ResolvedPage::up`): the first block
/// that shows one item of a list (`BlockSpec::item_of`) and answered.
async fn item_up(
    state: &AppState,
    cache: &LayoutCache,
    roles: &una_acl::RoleSet,
    cells: &[Cell],
) -> Result<Vec<HeaderBreadcrumb>> {
    let specs = state.blocks();
    let Some((list, data)) = cells.iter().flat_map(|c| &c.blocks).find_map(|block| {
        let list = specs.iter().find(|s| s.kind == block.kind)?.item_of?;
        let data = block.data.as_ref()?;
        // The list of people has no organizations, whose own is nowhere yet.
        (list != "identity.people" || data["kind"] == "person").then_some((list, data))
    }) else {
        return Ok(Vec::new());
    };
    // An item in a group leads back to the group, whose page lists it. A
    // feed's activity says it of the item it is about.
    let group = data["context_id"]
        .as_str()
        .or_else(|| data["object"]["context_id"].as_str());
    if let Some(group) = group.and_then(|id| id.parse::<i64>().ok()) {
        let group = Id::from_raw(group);
        let found = una_identity::load_profiles_by_ids(state, &[group]).await?;
        return Ok(found
            .into_iter()
            .map(|g| HeaderBreadcrumb {
                label: g.display_name,
                label_key: None,
                path: Some(format!("/groups/{}", g.id)),
                icon: None,
            })
            .collect());
    }
    let Some(home) = list_home(state, cache, roles, list) else {
        return Ok(Vec::new());
    };
    let section = home.section.as_deref().and_then(|s| cache.page_section(s));
    let icon = page_icon(cache, &home, section.as_ref(), &[]);
    let (label, label_key) = match section {
        Some(s) if !s.title.is_empty() || s.title_key.is_some() => (s.title, s.title_key),
        _ => (home.title.clone(), home.title_key.clone()),
    };
    let mut up = vec![HeaderBreadcrumb {
        label,
        label_key,
        path: Some(home.uri.clone()),
        icon,
    }];
    // Its category, when the list has a facet that filters by it.
    let faceted = specs
        .iter()
        .any(|s| s.facet.is_some_and(|f| f.list == list));
    if faceted
        && let (Some(id), Some(name)) = (
            data["category"]["id"].as_str(),
            data["category"]["name"].as_str(),
        )
    {
        up.push(HeaderBreadcrumb {
            label: name.to_owned(),
            label_key: None,
            path: Some(format!("{}?category={id}", home.uri)),
            // One with none set is the folder its list draws for it; a kind whose categories have no icons has none.
            icon: data["category"]
                .get("icon")
                .map(|icon| icon.as_str().unwrap_or("folder").to_owned()),
        });
    }
    Ok(up)
}

/// The page a list lives on: the one at the list's own address (`/posts`)
/// when it shows the list, or else the shortest address of a section's page
/// that shows it in its main column, or any page's (the feed's is in no
/// section); never a profile's or a group's, whose
/// address has a placeholder, nor one the viewer may not open.
fn list_home(
    state: &AppState,
    cache: &LayoutCache,
    roles: &una_acl::RoleSet,
    list: &str,
) -> Option<PageRow> {
    let endpoint = state.blocks().iter().find(|s| s.kind == list)?.endpoint;
    let pages = cache.pages();
    let showing: Vec<&PageRow> = pages
        .iter()
        .filter(|p| !p.uri.contains('{') && allows(p.visible_to.as_deref(), roles))
        .filter(|p| {
            cache
                .blocks(p.id)
                .iter()
                .any(|b| b.kind == list && b.cell == "main")
        })
        .collect();
    showing
        .iter()
        .find(|p| p.uri == endpoint)
        .or_else(|| {
            showing
                .iter()
                .min_by_key(|p| (p.section.is_none(), p.uri.len(), p.id))
        })
        .map(|p| (*p).clone())
}

/// The param a facet's links set.
const FACET_PARAM: &str = "category";

/// Where each facet's links go: this page when it shows the facet's list,
/// wherever on it, the list's own page when not. So the categories work
/// beside the list in any cell, and still lead somewhere without it.
fn point_facets(state: &AppState, cells: &mut [Cell], path: &str) {
    let kinds: Vec<String> = cells
        .iter()
        .flat_map(|c| c.blocks.iter().map(|b| b.kind.clone()))
        .collect();
    for block in cells.iter_mut().flat_map(|c| c.blocks.iter_mut()) {
        let Some(facet) = state
            .blocks()
            .iter()
            .find(|spec| spec.kind == block.kind)
            .and_then(|spec| spec.facet)
        else {
            continue;
        };
        let here = kinds.iter().any(|kind| kind == facet.list);
        block.target = Some(if here { path } else { facet.home }.to_owned());
    }
}

/// Titles each list whose facet asks for it (`Facet::all`) by what the facet
/// has chosen, as its own lit row says it: the category's name, or "All
/// discussions". A title an admin gave the block stands until the address chooses a category.
fn title_lists(state: &AppState, cells: &mut [Cell]) {
    let specs = state.blocks();
    for spec in specs.iter() {
        let Some((facet, all)) = spec.facet.and_then(|f| Some((f, f.all?))) else {
            continue;
        };
        let values = cells
            .iter()
            .flat_map(|c| &c.blocks)
            .find(|b| b.kind == spec.kind)
            .and_then(|b| b.data.clone());
        // With none to choose, clients draw no categories to explain the title.
        let Some(Value::Array(values)) = values.filter(|v| v != &Value::Array(Vec::new())) else {
            continue;
        };
        for block in cells.iter_mut().flat_map(|c| c.blocks.iter_mut()) {
            if block.kind != facet.list || !block.address.iter().any(|n| n == FACET_PARAM) {
                continue;
            }
            let chosen = block.endpoint.as_deref().and_then(|endpoint| {
                let (_, mut query) = split_query(endpoint);
                query.remove(FACET_PARAM)
            });
            let own = !block.title.is_empty() || block.title_key.is_some();
            let preset = block.preset.get(FACET_PARAM).and_then(Value::as_str);
            if own && chosen.as_deref() == preset {
                continue;
            }
            let name = chosen.as_deref().and_then(|id| {
                values
                    .iter()
                    .find(|v| v["id"].as_str() == Some(id))
                    .and_then(|v| v["name"].as_str())
            });
            if let Some(name) = name {
                block.title = name.to_owned();
                block.title_key = None;
            } else if chosen.is_none() {
                block.title = String::new();
                block.title_key = Some(all.to_owned());
            }
        }
    }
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
fn place(
    cells: &mut [Cell],
    rows: &[BlockRow],
    filled: Vec<Result<Option<ResolvedBlock>>>,
    side_fallback: SideFallback,
) -> Result<()> {
    let filled: Vec<Option<ResolvedBlock>> = filled.into_iter().collect::<Result<_>>()?;
    let subject_private = filled
        .iter()
        .flatten()
        .any(|b| b.from_path && (refused(b) || restricted_card(b)));
    let mut above_main = Vec::new();
    let mut below_main = Vec::new();
    for (row, shown) in rows.iter().zip(filled) {
        let Some(block) = shown else {
            continue;
        };
        if refused(&block) || (subject_private && block.kind != PROFILE_CARD) {
            continue;
        }
        if let Some(cell) = cells.iter_mut().find(|c| c.name == row.cell) {
            cell.blocks.push(block);
        } else if let Some(side) = cells.iter_mut().find(|c| c.name == "side") {
            side.blocks.push(block);
        } else if let Some(left) = cells.iter_mut().find(|c| c.name == "left") {
            left.blocks.push(block);
        } else if let Some(right) = cells.iter_mut().find(|c| c.name == "right") {
            right.blocks.push(block);
        } else {
            match side_fallback {
                SideFallback::Above => above_main.push(block),
                SideFallback::Below => below_main.push(block),
                SideFallback::Hide => {}
            }
        }
    }
    if let Some(main) = cells.iter_mut().find(|c| c.name == "main") {
        if !above_main.is_empty() {
            above_main.append(&mut main.blocks);
            main.blocks = above_main;
        }
        main.blocks.extend(below_main);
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
    Ext(cache): Ext<LayoutCache>,
    Extension(api): Extension<ApiRouter>,
    viewer: MaybeViewer,
    Query(query): Query<ResolveQuery>,
) -> ApiResult<axum::response::Response> {
    let (path, asked) = split_query(&query.path);
    let parts = segments(path).ok_or(Error::not_found("page"))?;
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
    let (page, params, part) = page_at(&state, &cache, &viewer, &roles, path, &parts).await?;
    if !allows(page.visible_to.as_deref(), &roles) {
        return Err(Error::not_found("page").into());
    }

    let splash = splash(&state, &viewer, path, query.platform);
    let shown = shown_blocks(&cache, page.id, splash.is_some(), &roles, query.platform);
    let filling = Filling {
        viewer: &viewer,
        path,
        captured: &params,
        asked: &asked,
        platform: query.platform,
    };
    let (layout, design) = effective_layout(
        &cache,
        page.section.as_deref(),
        page.layout,
        &page.design,
        viewer.0.is_none(),
    );
    let mut cells =
        fill_cells(&state, &api, &filling, layout, design.side_fallback, &shown).await?;
    let (submenu, header) = if splash.is_some() {
        (page.submenu, None)
    } else {
        resolve_header(&state, &cache, &viewer, query.platform, &page)
    };
    point_views(&cache, &mut cells, header.as_ref());
    let up = item_up(&state, &cache, &roles, &cells).await?;
    let (section, tab) = match part {
        Some(Part::Section(section)) => (Some(section), None),
        Some(Part::Tab(tab)) => (None, Some(tab)),
        None => (None, None),
    };
    let profile_tabs = profile_tabs(&state, &api, &filling, &page.uri, &cells, tab).await?;
    let resolved = ResolvedPage {
        id: page.id,
        uri: page.uri,
        layout,
        title: page.title,
        title_key: page.title_key,
        params,
        cells,
        splash,
        section,
        submenu,
        header,
        design,
        up,
        profile_tabs,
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

/// The page `path` names, with what its placeholders took. Where the layout
/// has none of its own for a part of an item's or a profile's page, that
/// page, and the part.
async fn page_at(
    state: &AppState,
    cache: &LayoutCache,
    viewer: &MaybeViewer,
    roles: &una_acl::RoleSet,
    path: &str,
    parts: &[&str],
) -> Result<(PageRow, BTreeMap<String, String>, Option<Part>)> {
    let pages = cache.pages();
    let found = find_page(&pages, parts).or_else(|| {
        parts
            .is_empty()
            .then(|| home_page(state, viewer, roles, &pages))
            .flatten()
    });
    if let Some((page, params)) = found {
        return Ok((page, params, None));
    }
    if let Some((page, params, section)) = item_section(state, cache, &pages, parts) {
        return Ok((page, params, Some(Part::Section(section))));
    }
    let (parts, part) = profile_page(state, viewer, path)
        .await?
        .ok_or(Error::not_found("page"))?;
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let (page, params) = find_page(&pages, &parts).ok_or(Error::not_found("page"))?;
    Ok((page, params, part))
}

/// The page whose address matches `parts` most closely, with what its
/// placeholders took.
fn find_page(pages: &[PageRow], parts: &[&str]) -> Option<(PageRow, BTreeMap<String, String>)> {
    pages
        .iter()
        .filter_map(|p| {
            let pattern = Pattern::parse(&p.uri).ok()?;
            let captured = pattern.matches(parts)?;
            Some((pattern.specificity(), p, captured))
        })
        .max_by_key(|(rank, p, _)| (*rank, std::cmp::Reverse(p.id)))
        .map(|(_, p, captured)| (p.clone(), captured))
}

/// Whether [`resolve`] may answer a guest at `path`, without asking the
/// database ([`una_kernel::layout::GuestPages`]): it says yes where only
/// the database knows, an old profile's address.
pub(crate) fn may_have_for_guests(state: &AppState, path: &str) -> bool {
    let Some(parts) = segments(path) else {
        return false;
    };
    let cache = state.ext::<LayoutCache>();
    let viewer = MaybeViewer(None);
    let roles = viewer.roles();
    let pages = cache.pages();
    let of_profile = || {
        let at = state.profile_types().read(path)?;
        find_page(&pages, &[at.ty.segment, at.id]).map(|(page, _)| page)
    };
    let page = find_page(&pages, &parts)
        .or_else(|| home_page(state, &viewer, &roles, &pages).filter(|_| parts.is_empty()))
        .map(|(page, _)| page)
        .or_else(|| item_section(state, &cache, &pages, &parts).map(|(page, ..)| page))
        .or_else(of_profile);
    match page {
        Some(page) => allows(page.visible_to.as_deref(), &roles),
        None => parts.first() == Some(&una_kernel::profile_type::OLD_SEGMENT),
    }
}

/// Whether a page that `roles` may open has this upload as its cover: who may
/// load it at the address [`resolve`] names ([`una_media::PageCovers`]).
pub(crate) fn shows_cover(state: &AppState, media: Id, roles: &una_acl::RoleSet) -> bool {
    let cache = state.ext::<LayoutCache>();
    cache
        .pages()
        .iter()
        .any(|page| cache.cover(page) == Some(media) && allows(page.visible_to.as_deref(), roles))
}

/// The item's page a path of one of its parts names, when the layout has no
/// page of its own for it, and the part: `/events/12/attendees` is
/// `/events/12`, for the event's block says it has attendees.
fn item_section(
    state: &AppState,
    cache: &LayoutCache,
    pages: &[PageRow],
    parts: &[&str],
) -> Option<(PageRow, BTreeMap<String, String>, String)> {
    let (section, item) = parts.split_last()?;
    let (page, params) = find_page(pages, item)?;
    let has = !params.is_empty()
        && cache.blocks(page.id).iter().any(|row| {
            matches!(kind(state, &row.kind), Some(Kind::Data(spec)) if spec.sections.contains(section))
        });
    has.then(|| (page, params, (*section).to_owned()))
}

/// The page `/` shows the viewer when no page has that address itself: the
/// members' home (`navigation`'s `member_home`) for whoever is signed in,
/// or the guests' (`guest_home`), answered at `/` as at its own address. A
/// signed-in viewer a site's own choice of members' home doesn't let in (one
/// for members alone, while their email isn't confirmed) gets the guests'
/// home, not a page that isn't there; the dashboard lets in everyone signed in.
fn home_page(
    state: &AppState,
    viewer: &MaybeViewer,
    roles: &una_acl::RoleSet,
    pages: &[PageRow],
) -> Option<(PageRow, BTreeMap<String, String>)> {
    let navigation = state.settings().get::<crate::NavigationSettings>();
    let homes = match viewer.0 {
        Some(_) => vec![&navigation.member_home, &navigation.guest_home],
        None => vec![&navigation.guest_home],
    };
    homes
        .into_iter()
        .filter_map(|home| find_page(pages, &segments(home)?))
        .find(|(page, _)| allows(page.visible_to.as_deref(), roles))
}

/// The splash a guest gets at `/` before the home page, if it is on for
/// the platform: the stage a site shows first, as UNA's.
fn splash(
    state: &AppState,
    viewer: &MaybeViewer,
    path: &str,
    platform: Platform,
) -> Option<crate::Splash> {
    (viewer.0.is_none() && path == "/")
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
    viewer: &MaybeViewer,
    path: &str,
) -> Result<Option<(Vec<String>, Option<Part>)>> {
    let types = state.profile_types();
    if let Some(at) = types.read(path) {
        let part = match (at.section, at.tab) {
            (Some(section), _) => Part::Section(section.to_owned()),
            (None, Some(tab)) => Part::Tab(tab.parse().map_err(|_| Error::not_found("page"))?),
            (None, None) => return Ok(None),
        };
        return Ok(Some((
            vec![at.ty.segment.to_owned(), at.id.to_owned()],
            Some(part),
        )));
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
        .find(|p| p.id == id && !p.status.over());
    let profile = match profile {
        Some(p) if viewer.place().holds(state.db().ro(), &p).await? => Some(p),
        _ => None,
    };
    Ok(profile
        .and_then(|p| types.of_kind(p.kind.as_str()))
        .map(|ty| (vec![ty.segment.to_owned(), id.to_string()], None)))
}

/// The part of a profile's page its path names.
enum Part {
    /// One of its type's sections.
    Section(String),
    /// A tab the profile added.
    Tab(Id),
}

/// The tabs the profile the page is about added, and the list of the one the
/// path names (`asked`). `None` on a page about no profile, and on one whose
/// own block refused the viewer: what the profile keeps on its page is for
/// those it lets in.
async fn profile_tabs(
    state: &AppState,
    api: &ApiRouter,
    filling: &Filling<'_>,
    uri: &str,
    cells: &[Cell],
    asked: Option<Id>,
) -> Result<Option<ProfileTabs>> {
    let mut pattern = uri.trim_start_matches('/').split('/');
    let ty = pattern
        .next()
        .and_then(|segment| state.profile_types().at_segment(segment));
    let id = pattern
        .next()
        .and_then(|name| name.strip_prefix('{')?.strip_suffix('}'))
        .and_then(|name| filling.captured.get(name));
    let (Some(ty), Some(id)) = (ty, id) else {
        return Ok(None);
    };
    let answered = cells.iter().flat_map(|c| &c.blocks).any(|b| {
        !restricted_card(b)
            && b.data
                .as_ref()
                .is_some_and(|data| data["id"] == id.as_str())
    });
    let Some(profile) = id.parse::<Id>().ok().filter(|_| answered) else {
        return Ok(None);
    };
    let items = crate::profile_tabs::of(state, ty, profile).await?;
    let mut list = None;
    if let Some(tab) = asked {
        let tab = items
            .iter()
            .find(|t| t.id == tab)
            .ok_or(Error::not_found("page"))?;
        list = fill(state, api, filling, &tab.block()).await?;
    }
    Ok(Some(ProfileTabs {
        items,
        shown: asked,
        list,
    }))
}

/// What every block of one page is filled for: who asks, the path's
/// segments, the query's parameters and the platform.
#[derive(Clone, Copy)]
struct Filling<'a> {
    viewer: &'a MaybeViewer,
    /// The requested path, without its query string.
    path: &'a str,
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
) -> Result<Option<ResolvedBlock>> {
    let Filling {
        viewer,
        path: _,
        captured,
        asked,
        platform,
    } = *filling;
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
        target: None,
        address: Vec::new(),
        preset: BTreeMap::new(),
        section_views: Vec::new(),
        searchable: false,
        from_path: false,
    };
    let failed = |status: StatusCode, code: &str| BlockError {
        status: status.as_u16(),
        code: Some(code.to_owned()),
    };
    match kind(state, &row.kind) {
        None => return Ok(None),
        Some(Kind::Text) => block.data = Some(text_data(state, &row.params)),
        Some(Kind::Intro) => block.data = Some(intro_data(state, viewer, &row.params)),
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
            block.from_path = !with_path.implicit.is_empty() || !with_path.placeholders.is_empty();
            if row.url_overrides {
                block.address = address(spec, &with_path);
                block.preset = only(&with_path.params, &block.address);
            }
            block.searchable = row.url_overrides && spec.searchable;
            let words = searched(&block, asked);
            let params = with_query(spec, row.url_overrides, with_path, asked);
            let url = data_url(spec, params, words);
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
    Ok(Some(block))
}

/// Where a data block's data is read: its endpoint with `params` and the
/// `words` it is searched for, or `None` when a value doesn't fit.
pub(crate) fn data_url(
    spec: &BlockSpec,
    params: serde_json::Map<String, Value>,
    words: Option<String>,
) -> Option<String> {
    let Value::Object(mut map) = spec.normalize(Value::Object(params)).ok()? else {
        return None;
    };
    map.extend(words.map(|q| ("q".to_owned(), Value::String(q))));
    endpoint_url(spec.endpoint, &map).ok()
}

/// The words the page's `?q=` searches `block`'s list for. Too few or too
/// many are left out, as every value that doesn't fit is.
fn searched(block: &ResolvedBlock, asked: &BTreeMap<String, String>) -> Option<String> {
    let q = asked.get("q").filter(|_| block.searchable)?;
    una_core::search_words(Some(q)).ok().flatten()
}

/// A block's parameters with the values of the query string it takes,
/// each only if the block still fits with it. A block that lets the URL
/// override it (`url_overrides`) has its own values of the params its kind
/// lets the address set (`BlockSpec::address`) replaced, or removed by an
/// empty one; the rest only have their unset parameters filled. Values
/// taken from the path stay, so `/groups/7/discussions?context=8` still
/// lists group 7's.
fn with_query(
    spec: &BlockSpec,
    url_overrides: bool,
    with_path: Filled,
    asked: &BTreeMap<String, String>,
) -> serde_json::Map<String, Value> {
    let Filled {
        mut params,
        implicit,
        placeholders,
    } = with_path;
    if asked.is_empty() {
        return params;
    }
    let schema = spec.schema();
    let fits = |tried: &serde_json::Map<String, Value>| {
        spec.normalize(Value::Object(tried.clone())).is_ok()
    };
    for (name, value) in asked {
        let from_path = implicit.contains(name) || placeholders.iter().any(|(key, _)| key == name);
        let settable = url_overrides && spec.address.contains(&name.as_str());
        let tried = if settable && !from_path && schema["properties"].get(name).is_some() {
            let mut tried = params.clone();
            if value.is_empty() {
                tried.remove(name);
            } else {
                tried.insert(name.clone(), typed(&schema, name, value));
            }
            tried
        } else {
            let one = BTreeMap::from([(name.clone(), value.clone())]);
            with_captures(spec, params.clone(), &one).params
        };
        if tried != params && fits(&tried) {
            params = tried;
        }
    }
    params
}

/// A param's value as an address writes it: always a word there, and the
/// flag it is where the kind's `schema` wants one.
pub(crate) fn typed(schema: &Value, name: &str, value: &str) -> Value {
    let types = &schema["properties"][name]["type"];
    let flag = types == "boolean"
        || types
            .as_array()
            .is_some_and(|types| types.iter().any(|t| t == "boolean"));
    match value {
        "true" if flag => Value::Bool(true),
        "false" if flag => Value::Bool(false),
        _ => Value::String(value.to_owned()),
    }
}

/// A block's parameters with values from the page's path.
pub(crate) struct Filled {
    pub(crate) params: serde_json::Map<String, Value>,
    /// Path segments added under their own name.
    pub(crate) implicit: Vec<String>,
    /// Parameters written as `"{segment}"`, with what was written.
    pub(crate) placeholders: Vec<(String, Value)>,
}

/// The settings the page's address sets on a block: those its kind lets it
/// set, less those the path gives.
fn address(spec: &BlockSpec, filled: &Filled) -> Vec<String> {
    spec.address
        .iter()
        .filter(|name| {
            !filled.implicit.iter().any(|n| n == *name)
                && !filled.placeholders.iter().any(|(n, _)| n == *name)
        })
        .map(|name| (*name).to_owned())
        .collect()
}

/// The params the address may set on the list of the section page at
/// `path` (its first list whose `url_overrides` is on); none when the path
/// is no such page, or one about something (`/people/{id}`).
pub(crate) fn list_at(state: &AppState, path: &str) -> Option<ListAt> {
    let cache = state.ext::<LayoutCache>();
    let pages = cache.pages();
    let (page, captured) = find_page(&pages, &segments(path)?)?;
    if !captured.is_empty() {
        return None;
    }
    let address = cache.blocks(page.id).iter().find_map(|row| {
        let Some(Kind::Data(spec)) = row.url_overrides.then(|| kind(state, &row.kind)).flatten()
        else {
            return None;
        };
        (!spec.address.is_empty()).then(|| spec.address.iter().map(|n| (*n).to_owned()).collect())
    })?;
    Some(ListAt {
        page: page.id,
        address,
        submenu: effective_submenu(&cache, &page),
    })
}

/// The list a page's address changes ([`list_at`]): what the address may set, and the tabs the page shows.
pub(crate) struct ListAt {
    pub page: Id,
    pub address: Vec<String>,
    pub submenu: Option<String>,
}

/// The submenu a page shows as tabs: its own, else its section's, unless its header hides them.
fn effective_submenu(cache: &LayoutCache, page: &PageRow) -> Option<String> {
    if page.design.header.submenu_disabled {
        return None;
    }
    page.submenu.clone().or_else(|| {
        page.section
            .as_deref()
            .and_then(|s| cache.page_section(s))
            .and_then(|s| s.submenu.clone())
    })
}

/// The values of `params` named in `names`.
fn only(params: &serde_json::Map<String, Value>, names: &[String]) -> BTreeMap<String, Value> {
    names
        .iter()
        .filter_map(|name| Some((name.clone(), params.get(name)?.clone())))
        .collect()
}

/// Fills in each list's `section_views` from the page's tabs: a tab is a view of the
/// list when its page holds a list of the same kind that the address may
/// change or search. Read from the layout in memory, so it costs no query.
fn point_views(cache: &LayoutCache, cells: &mut [Cell], header: Option<&ResolvedPageHeader>) {
    let Some(header) = header else {
        return;
    };
    // Most pages have no such list: they needn't look at their tabs' pages.
    if cells
        .iter()
        .flat_map(|c| &c.blocks)
        .all(|b| b.address.is_empty() && !b.searchable)
    {
        return;
    }
    let pages = cache.pages();
    let tabs: Vec<(&str, Vec<BlockRow>)> = header
        .tabs
        .iter()
        .filter_map(|tab| {
            let Target::Route { path } = &tab.link.target else {
                return None;
            };
            // A tab with a query (Groups' `?show=mine`) is a page's filter, not a view of its own.
            if path.contains('?') {
                return None;
            }
            let (page, _) = find_page(&pages, &segments(path)?)?;
            Some((path.as_str(), cache.blocks(page.id)))
        })
        .collect();
    for block in cells.iter_mut().flat_map(|c| c.blocks.iter_mut()) {
        if block.address.is_empty() && !block.searchable {
            continue;
        }
        block.section_views = tabs
            .iter()
            .filter_map(|(path, rows)| {
                let row = rows
                    .iter()
                    .find(|row| row.kind == block.kind && row.url_overrides)?;
                let params = match &row.params {
                    Value::Object(map) => only(map, &block.address),
                    _ => BTreeMap::new(),
                };
                Some(SectionView {
                    path: (*path).to_owned(),
                    params,
                })
            })
            .collect();
    }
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
    /// Presentation priority in page action bars (`default`, `primary`, `icon`, `overflow`).
    pub emphasis: MenuItemEmphasis,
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
            emphasis: r.emphasis,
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

/// An intro's words with the site's name for `{site_title}`: plain text,
/// which clients escape as they draw it. `signed_in` says to show a member
/// the way to their dashboard where a guest has the sign-in form.
fn intro_data(state: &AppState, viewer: &MaybeViewer, params: &Value) -> Value {
    let site = state.settings().get::<una_kernel::SiteSettings>();
    let fill = |v: &mut Value| {
        if let Value::String(text) = v {
            *text = text.replace("{site_title}", &site.name);
        }
    };
    let mut data = params.clone();
    // A block saved before it could have these says nothing about them.
    for (field, default) in [("picture", "shapes".into()), ("action", Value::Null)] {
        if data.get(field).is_none() {
            data[field] = default;
        }
    }
    for field in ["title", "slogan"] {
        if let Some(v) = data.get_mut(field) {
            fill(v);
        }
    }
    data["signed_in"] = Value::Bool(viewer.0.is_some());
    if let Some(Value::Object(translations)) = data.get_mut("translations") {
        for text in translations.values_mut() {
            for field in ["title", "slogan"] {
                if let Some(v) = text.get_mut(field) {
                    fill(v);
                }
            }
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
    Ext(cache): Ext<LayoutCache>,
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
    let rows = preview_block_rows(page, stored, &roles, request.platform);
    let filling = Filling {
        viewer: &viewer,
        path: path.unwrap_or(&page.uri),
        captured: &params,
        asked: &asked,
        platform: request.platform,
    };
    let stored_design = page.design.clone().unwrap_or_default().normalized();
    let (layout, design) = effective_layout(
        &cache,
        page.section.as_deref(),
        page.layout,
        &stored_design,
        viewer.0.is_none(),
    );
    let mut cells = fill_cells(&state, &api, &filling, layout, design.side_fallback, &rows).await?;
    let preview_row = PageRow {
        id: Id::from_raw(0),
        uri: page.uri.clone(),
        layout,
        title: page.title.clone(),
        title_key: page.title_key.clone(),
        visible_to: page.visible_to.clone(),
        section: page.section.clone(),
        submenu: page.submenu.clone(),
        actions_menu: page.actions_menu.clone(),
        icon: page.icon.clone(),
        cover_media_id: page.cover_media_id,
        design: stored_design,
    };
    let (submenu, header) = resolve_header(&state, &cache, &viewer, request.platform, &preview_row);
    point_views(&cache, &mut cells, header.as_ref());
    let up = item_up(&state, &cache, &roles, &cells).await?;
    Ok(Json(ResolvedPage {
        id: Id::from_raw(0),
        uri: page.uri.clone(),
        layout,
        title: page.title.clone(),
        title_key: page.title_key.clone(),
        params,
        cells,
        splash: None,
        section: None,
        submenu,
        header,
        design,
        up,
        profile_tabs: None,
        version: String::new(),
    }))
}

fn preview_block_rows(
    page: &crate::admin::PageInput,
    stored: Vec<serde_json::Value>,
    roles: &una_acl::RoleSet,
    platform: Platform,
) -> Vec<BlockRow> {
    page.blocks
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
            url_overrides: b.url_overrides,
        })
        .filter(|b| {
            allows(b.visible_to.as_deref(), roles) && on_platform(b.platforms.as_deref(), platform)
        })
        .collect()
}

/// Fallback icon from the `main` site menu matching this page's URI or its
/// section's first submenu route, mirroring UNA/NEO's section icon lookup.
fn main_menu_icon(cache: &LayoutCache, uri: &str, tabs: &[MenuItem]) -> Option<String> {
    let items = cache.menu("main")?;
    let first_tab = tabs.first().and_then(|item| match &item.link.target {
        Target::Route { path } => Some(path.as_str()),
        _ => None,
    });
    items.iter().find_map(|r| {
        let icon = r.icon.as_ref()?;
        let Target::Route { path } = serde_json::from_value(r.target.clone()).ok()? else {
            return None;
        };
        (path == uri || first_tab == Some(path.as_str())).then(|| icon.clone())
    })
}

/// The icon a page's header has: its own, its section's or its main menu item's, unless its header shows none.
fn page_icon(
    cache: &LayoutCache,
    page: &PageRow,
    sec: Option<&crate::cache::PageSectionRow>,
    tabs: &[MenuItem],
) -> Option<String> {
    let shown = page.design.header.icon_show;
    if !shown
        .or_else(|| sec.and_then(|s| s.design.icon_show))
        .unwrap_or(true)
    {
        return None;
    }
    page.icon
        .clone()
        .or_else(|| sec.and_then(|s| s.icon.clone()))
        .or_else(|| main_menu_icon(cache, &page.uri, tabs))
}

/// Effective header design after overlaying per-page fields on section defaults.
fn merge_header_design(ph: &HeaderDesign, sh: Option<&HeaderDesign>) -> HeaderDesign {
    HeaderDesign {
        cover: ph.cover.or_else(|| sh.and_then(|d| d.cover)),
        cover_hidden_on: ph
            .cover_hidden_on
            .clone()
            .or_else(|| sh.and_then(|d| d.cover_hidden_on.clone())),
        title_show: ph.title_show.or_else(|| sh.and_then(|d| d.title_show)),
        title_hidden_on: ph
            .title_hidden_on
            .clone()
            .or_else(|| sh.and_then(|d| d.title_hidden_on.clone())),
        cover_title: ph.cover_title.clone(),
        cover_title_key: ph.cover_title_key.clone(),
        icon_show: ph.icon_show.or_else(|| sh.and_then(|d| d.icon_show)),
        submenu_disabled: ph.submenu_disabled,
        actions_disabled: ph.actions_disabled,
        tabs_variant: ph.tabs_variant.or_else(|| sh.and_then(|d| d.tabs_variant)),
        tabs_size: ph.tabs_size.or_else(|| sh.and_then(|d| d.tabs_size)),
        actions_max_visible: ph
            .actions_max_visible
            .or_else(|| sh.and_then(|d| d.actions_max_visible)),
        search_scope: ph
            .search_scope
            .clone()
            .or_else(|| sh.and_then(|d| d.search_scope.clone())),
        breadcrumbs: ph.breadcrumbs,
    }
}

/// Merges section defaults with per-page header overrides and resolves the
/// submenu tabs and header actions for this viewer and platform.
fn resolve_header(
    state: &AppState,
    cache: &LayoutCache,
    viewer: &MaybeViewer,
    platform: Platform,
    page: &PageRow,
) -> (Option<String>, Option<ResolvedPageHeader>) {
    let sec = page.section.as_deref().and_then(|s| cache.page_section(s));
    let ph = &page.design.header;
    let effective_submenu = effective_submenu(cache, page);
    let configured = sec.is_some()
        || effective_submenu.is_some()
        || page.actions_menu.is_some()
        || page.icon.is_some()
        || page.cover_media_id.is_some()
        || !ph.is_default();
    if !configured {
        return (effective_submenu, None);
    }
    let merged = merge_header_design(ph, sec.as_ref().map(|s| &s.design));
    let signed_in = viewer.0.is_some();
    let cover_aud = merged.cover.unwrap_or(HeaderAudience::Off);
    let cover_visible = cover_aud.matches(signed_in);
    let title_aud = merged.title_show.unwrap_or(if sec.is_some() {
        HeaderAudience::All
    } else {
        cover_aud
    });
    let title_visible = title_aud.matches(signed_in);
    let tabs = effective_submenu
        .as_deref()
        .and_then(|n| load_menu(state, viewer, n, platform).ok())
        .unwrap_or_default();
    let actions = (!merged.actions_disabled)
        .then(|| {
            page.actions_menu
                .as_deref()
                .or_else(|| sec.as_ref().and_then(|s| s.actions_menu.as_deref()))
        })
        .flatten()
        .and_then(|n| load_menu(state, viewer, n, platform).ok())
        .unwrap_or_default();
    if !cover_visible
        && !title_visible
        && tabs.is_empty()
        && actions.is_empty()
        && merged.search_scope.is_none()
    {
        return (effective_submenu, None);
    }
    let icon = page_icon(cache, page, sec.as_ref(), &tabs);
    let (title, title_key, breadcrumbs) = header_title_and_crumbs(page, sec.as_ref(), ph, &tabs);
    let cover_image = cache.cover(page).map(una_identity::ImagePath);
    let header = ResolvedPageHeader {
        section: page.section.clone(),
        title,
        title_key,
        title_visible,
        title_hidden_on: merged.title_hidden_on.unwrap_or_default(),
        icon,
        cover_visible,
        cover_image,
        cover_hidden_on: merged.cover_hidden_on.unwrap_or_default(),
        breadcrumbs,
        tabs,
        tabs_variant: merged.tabs_variant.unwrap_or_default(),
        tabs_size: merged.tabs_size.unwrap_or_default(),
        actions,
        actions_max_visible: merged
            .actions_max_visible
            .unwrap_or(DEFAULT_VISIBLE_ACTIONS)
            .min(MAX_VISIBLE_ACTIONS),
        search_scope: merged.search_scope,
    };
    (effective_submenu, Some(header))
}

fn header_title_and_crumbs(
    page: &PageRow,
    sec: Option<&crate::cache::PageSectionRow>,
    ph: &HeaderDesign,
    tabs: &[MenuItem],
) -> (String, Option<String>, Vec<HeaderBreadcrumb>) {
    if ph.cover_title.is_some() || ph.cover_title_key.is_some() {
        return (
            ph.cover_title.clone().unwrap_or_default(),
            ph.cover_title_key.clone(),
            Vec::new(),
        );
    }
    let sec_named = sec.filter(|s| !s.title.is_empty() || s.title_key.is_some());
    if ph.breadcrumbs
        && let Some(s) = sec_named
    {
        let root_path = tabs.first().and_then(|item| match &item.link.target {
            Target::Route { path } => Some(path.clone()),
            _ => None,
        });
        let crumbs = vec![
            HeaderBreadcrumb {
                label: s.title.clone(),
                label_key: s.title_key.clone(),
                path: root_path,
                icon: None,
            },
            HeaderBreadcrumb {
                label: page.title.clone(),
                label_key: page.title_key.clone(),
                path: None,
                icon: None,
            },
        ];
        return (page.title.clone(), page.title_key.clone(), crumbs);
    }
    if let Some(s) = sec_named
        && !tabs.is_empty()
    {
        return (s.title.clone(), s.title_key.clone(), Vec::new());
    }
    if !page.title.is_empty() || page.title_key.is_some() {
        (page.title.clone(), page.title_key.clone(), Vec::new())
    } else if let Some(s) = sec_named {
        (s.title.clone(), s.title_key.clone(), Vec::new())
    } else {
        (String::new(), None, Vec::new())
    }
}
