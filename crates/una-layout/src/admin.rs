//! Editing pages and menus, for Studio. A save replaces the whole page or
//! menu in one transaction, after checking every block's parameters
//! against its type, so a page is never left half edited or holding a
//! block that can't render.

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use una_admin::{NEEDS_ADMIN, audit_in, require_admin, require_admin_change};
use una_content::html::sanitize;
use una_core::{Error, FieldError, Id, Result};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::model::{
    BlockDesign, HeaderDesign, Layout, MenuItemEmphasis, MenuKind, Pattern, Platform, Screen,
    Target, check_description, check_header_design, check_icon, check_key, check_roles,
    check_title,
};
use crate::navigation::valid_menu_name;
use crate::{INTRO, IntroParams, Kind, MENU, MenuParams, TEXT, TextParams, kind};

/// Blocks a page holds at most.
pub const MAX_BLOCKS: usize = 40;
/// Items, sub-items included, a menu holds at most.
pub const MAX_ITEMS: usize = 100;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(block_types))
        .routes(routes!(list_pages, create_page))
        .routes(routes!(get_page, update_page, delete_page))
        .routes(routes!(list_sections))
        .routes(routes!(put_section, delete_section))
        .routes(routes!(list_menus))
        .routes(routes!(put_menu, delete_menu))
        .routes(routes!(row_actions))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BlockType {
    pub kind: &'static str,
    pub module: &'static str,
    pub description: &'static str,
    /// The GET path it reads, relative to the API's server (`/api/v1`);
    /// absent for built-in types.
    pub endpoint: Option<&'static str>,
    pub paged: bool,
    /// JSON Schema of its parameters. Parameters named like a page's
    /// `{name}` segments are filled from the path when left out.
    #[schema(value_type = Object)]
    pub params: Value,
}

/// Every block type pages can use, with its parameters' schema.
#[utoipa::path(
    get, path = "/admin/layout/blocks", tag = "layout", operation_id = "listBlockTypes", extensions(("x-una-permission" = json!(["studio.structure"]))),
    responses((status = 200, body = Vec<BlockType>), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn block_types(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<BlockType>>> {
    require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let builtin = |kind, description, params| BlockType {
        kind,
        module: "layout",
        description,
        endpoint: None,
        paged: false,
        params,
    };
    let mut types = vec![
        builtin(
            TEXT,
            "Text or HTML written in Studio.",
            serde_json::to_value(<TextParams as utoipa::PartialSchema>::schema())
                .unwrap_or_default(),
        ),
        builtin(
            INTRO,
            "A landing's title, slogan and illustration, with a way in for members.",
            serde_json::to_value(<IntroParams as utoipa::PartialSchema>::schema())
                .unwrap_or_default(),
        ),
        builtin(
            MENU,
            "One of the site's menus.",
            serde_json::to_value(<MenuParams as utoipa::PartialSchema>::schema())
                .unwrap_or_default(),
        ),
    ];
    types.extend(state.blocks().iter().map(|b| BlockType {
        kind: b.kind,
        module: b.module(),
        description: b.description,
        endpoint: Some(b.endpoint),
        paged: b.paged,
        params: b.schema(),
    }));
    types.sort_by_key(|t| t.kind);
    Ok(Json(types))
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct BlockInput {
    pub cell: String,
    pub kind: String,
    #[serde(default = "empty")]
    #[schema(value_type = Object)]
    pub params: Value,
    #[serde(default)]
    pub title: String,
    pub title_key: Option<String>,
    /// A line under the title, as plain text; `description_key` names the
    /// catalog's words for it, shown when this is empty.
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub description_key: Option<String>,
    /// A small icon before the title, on its line (UNA's "Title icon"): a
    /// Lucide name such as `user-round-key`.
    #[serde(default)]
    pub icon: Option<String>,
    /// A larger icon in a tile before the title and the description
    /// (UNA's "Header icon").
    #[serde(default)]
    pub header_icon: Option<String>,
    /// Roles that see it; absent for everyone.
    pub visible_to: Option<Vec<String>>,
    /// Absent for every platform.
    pub platforms: Option<Vec<Platform>>,
    /// How it's drawn per screen; absent for the default frame.
    #[serde(default, skip_serializing_if = "BlockDesign::is_default")]
    pub design: BlockDesign,
    /// The page's address may change its settings: a value of the query
    /// string (`?sort=recent`) replaces the block's own, which are then
    /// defaults, and an empty one (`?filter=`) removes it. Values taken
    /// from the path never change. Off: the query only fills settings the
    /// block leaves unset.
    #[serde(default)]
    pub url_overrides: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn empty() -> Value {
    json!({})
}

fn yes() -> bool {
    true
}

/// A page's design as stored: normalized.
fn design_value(design: crate::model::PageDesign) -> serde_json::Value {
    serde_json::to_value(design.normalized()).unwrap_or_else(|_| json!({}))
}

/// A whole page. Blocks are placed in their cell in the order given.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PageInput {
    pub uri: String,
    pub layout: Layout,
    #[serde(default)]
    pub title: String,
    pub title_key: Option<String>,
    /// Roles that may open it; absent for everyone.
    pub visible_to: Option<Vec<String>>,
    /// Section whose header defaults this page inherits (`page_sections.name`).
    #[serde(default)]
    pub section: Option<String>,
    /// Submenu rendered as tabs above the blocks; overrides the section's submenu.
    #[serde(default)]
    pub submenu: Option<String>,
    /// Actions menu rendered on the right side of the header; overrides the section's.
    #[serde(default)]
    pub actions_menu: Option<String>,
    /// Lucide icon shown before the header title; overrides the section's icon.
    #[serde(default)]
    pub icon: Option<String>,
    /// Uploaded image for this page's cover band; overrides the section's cover.
    #[serde(default)]
    pub cover_media_id: Option<Id>,
    /// How it sits on each screen; absent keeps what it has (a new page: the default).
    pub design: Option<crate::model::PageDesign>,
    #[serde(default)]
    pub blocks: Vec<BlockInput>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BlockDefinition {
    pub id: Id,
    #[serde(flatten)]
    pub block: BlockInput,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PageDefinition {
    pub id: Id,
    pub uri: String,
    /// A page every site has (home, about, terms, privacy): it can be
    /// edited but not deleted, and keeps its path.
    pub system: bool,
    pub layout: Layout,
    pub title: String,
    pub title_key: Option<String>,
    pub visible_to: Option<Vec<String>>,
    pub section: Option<String>,
    pub submenu: Option<String>,
    pub actions_menu: Option<String>,
    pub icon: Option<String>,
    pub cover_media_id: Option<Id>,
    pub cover_image: Option<una_identity::ImagePath>,
    pub design: crate::model::PageDesign,
    pub blocks: Vec<BlockDefinition>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PageSummary {
    pub id: Id,
    pub uri: String,
    pub system: bool,
    pub layout: Layout,
    pub title: String,
    pub title_key: Option<String>,
    pub visible_to: Option<Vec<String>>,
    pub section: Option<String>,
    pub submenu: Option<String>,
}

/// Shared header and optional default page layout for all pages belonging to a section.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SectionInput {
    #[serde(default)]
    pub title: String,
    pub title_key: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub submenu: Option<String>,
    #[serde(default)]
    pub actions_menu: Option<String>,
    #[serde(default)]
    pub cover_media_id: Option<Id>,
    #[serde(default)]
    pub design: HeaderDesign,
    /// Optional shared default layout (and guest override) inherited by pages in this section.
    #[serde(default)]
    pub layout: Option<crate::model::SectionLayout>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SectionDefinition {
    pub name: String,
    pub title: String,
    pub title_key: Option<String>,
    pub icon: Option<String>,
    pub submenu: Option<String>,
    pub actions_menu: Option<String>,
    pub cover_media_id: Option<Id>,
    pub cover_image: Option<una_identity::ImagePath>,
    pub design: HeaderDesign,
    pub layout: Option<crate::model::SectionLayout>,
}

/// Checks a page and returns its blocks' stored parameters: normalized by
/// their type, with text sanitized.
pub fn validate_page(state: &AppState, input: &PageInput) -> Result<Vec<Value>> {
    let mut errors = Vec::new();
    let pattern = match Pattern::parse(&input.uri) {
        Ok(p) => Some(p),
        Err(message) => {
            errors.push(FieldError::new("uri", "invalid_uri", message));
            None
        }
    };
    if pattern.is_some() && crate::model::reserved_path(&input.uri) {
        errors.push(FieldError::new(
            "uri",
            "reserved_uri",
            "This path is the server's or the app's own; use another.",
        ));
    }
    check_title("title".into(), &input.title, &mut errors);
    check_key("title_key".into(), input.title_key.as_deref(), &mut errors);
    check_roles(
        "visible_to".into(),
        input.visible_to.as_deref(),
        &mut errors,
    );
    check_icon("icon".into(), input.icon.as_deref(), &mut errors);
    for (field, name) in [
        ("section", input.section.as_deref()),
        ("submenu", input.submenu.as_deref()),
        ("actions_menu", input.actions_menu.as_deref()),
    ] {
        if name.is_some_and(|n| !valid_menu_name(n)) {
            errors.push(FieldError::new(
                field,
                "invalid_name",
                "Use lowercase letters, digits and underscores.",
            ));
        }
    }
    if let Some(design) = &input.design {
        check_header_design("design.header", &design.header, &mut errors);
    }
    if input.blocks.len() > MAX_BLOCKS {
        errors.push(FieldError::new(
            "blocks",
            "too_many",
            format!("Use at most {MAX_BLOCKS} blocks."),
        ));
    }
    let captures: Vec<String> = pattern
        .as_ref()
        .map(|p| p.captures().map(str::to_owned).collect())
        .unwrap_or_default();
    let mut stored = Vec::with_capacity(input.blocks.len());
    for (i, block) in input.blocks.iter().enumerate() {
        stored.push(block_params(
            state,
            input.layout,
            &captures,
            i,
            block,
            &mut errors,
        ));
    }
    if errors.is_empty() {
        Ok(stored)
    } else {
        Err(Error::Invalid(errors))
    }
}

/// Checks a block of a page with `layout` whose `{name}` segments are
/// `captures`, and answers its parameters as stored (normalized by its
/// type, text sanitized); problems go to `errors`, under `blocks[i]`.
fn block_params(
    state: &AppState,
    layout: Layout,
    captures: &[String],
    i: usize,
    block: &BlockInput,
    errors: &mut Vec<FieldError>,
) -> Value {
    let at = |field: &str| format!("blocks[{i}].{field}");
    check_block_fields(layout, block, &at, errors);
    match kind(state, &block.kind) {
        None => {
            errors.push(FieldError::new(
                at("kind"),
                "unknown_kind",
                "No such block type.",
            ));
            Value::Null
        }
        Some(Kind::Text) => text_params(block, &at, errors),
        Some(Kind::Intro) => intro_params(block, &at, errors),
        Some(Kind::Menu) => menu_params(block, &at, errors),
        Some(Kind::Data(spec)) => data_params(spec, captures, block, &at, errors),
    }
}

/// Checks what every block has besides its parameters.
fn check_block_fields(
    layout: Layout,
    block: &BlockInput,
    at: &impl Fn(&str) -> String,
    errors: &mut Vec<FieldError>,
) {
    if !layout.cells().contains(&block.cell.as_str()) {
        errors.push(FieldError::new(
            at("cell"),
            "unknown_cell",
            format!("Use one of: {}.", layout.cells().join(", ")),
        ));
    }
    check_title(at("title"), &block.title, errors);
    check_key(at("title_key"), block.title_key.as_deref(), errors);
    check_description(at("description"), &block.description, errors);
    check_key(
        at("description_key"),
        block.description_key.as_deref(),
        errors,
    );
    check_icon(at("icon"), block.icon.as_deref(), errors);
    check_icon(at("header_icon"), block.header_icon.as_deref(), errors);
    check_roles(at("visible_to"), block.visible_to.as_deref(), errors);
    if let Some(path) = &block.design.more_path
        && let Err(message) = (crate::model::Target::Route { path: path.clone() }).check()
    {
        errors.push(FieldError::new(
            at("design.more_path"),
            "invalid_path",
            message,
        ));
    }
}

fn text_params(
    block: &BlockInput,
    at: &impl Fn(&str) -> String,
    errors: &mut Vec<FieldError>,
) -> Value {
    match serde_json::from_value::<TextParams>(block.params.clone()) {
        Ok(text) if text.translations.len() > crate::MAX_TRANSLATIONS => {
            errors.push(FieldError::new(
                at("params.translations"),
                "too_many",
                format!("At most {} languages.", crate::MAX_TRANSLATIONS),
            ));
            Value::Null
        }
        Ok(text) if !text.translations.keys().all(|l| crate::valid_locale(l)) => {
            errors.push(FieldError::new(
                at("params.translations"),
                "invalid_locale",
                "Name each language by its locale, such as `de` or `pt-BR`.",
            ));
            Value::Null
        }
        Ok(text) => {
            let translations: serde_json::Map<String, Value> = text
                .translations
                .iter()
                .map(|(locale, body)| (locale.clone(), Value::String(sanitize(body).html)))
                .collect();
            let mut stored = json!({ "body_html": sanitize(&text.body_html).html });
            if !translations.is_empty() {
                stored["translations"] = Value::Object(translations);
            }
            stored
        }
        Err(e) => {
            errors.push(FieldError::new(
                at("params"),
                "invalid_params",
                e.to_string(),
            ));
            Value::Null
        }
    }
}

/// Most characters of an intro's title and slogan, as the splash's.
const MAX_INTRO_TITLE: usize = 120;
const MAX_INTRO_SLOGAN: usize = 300;
/// Most characters of an intro's button.
const MAX_INTRO_ACTION: usize = 40;

fn intro_params(
    block: &BlockInput,
    at: &impl Fn(&str) -> String,
    errors: &mut Vec<FieldError>,
) -> Value {
    let intro = match serde_json::from_value::<IntroParams>(block.params.clone()) {
        Ok(intro) => intro,
        Err(e) => {
            errors.push(FieldError::new(
                at("params"),
                "invalid_params",
                e.to_string(),
            ));
            return Value::Null;
        }
    };
    let before = errors.len();
    let mut words = |field: String, title: &str, slogan: &str| {
        if !(1..=MAX_INTRO_TITLE).contains(&title.trim().chars().count()) {
            errors.push(FieldError::new(
                at(&format!("params.{field}title")),
                "invalid_length",
                format!("1 to {MAX_INTRO_TITLE} characters."),
            ));
        }
        if slogan.chars().count() > MAX_INTRO_SLOGAN {
            errors.push(FieldError::new(
                at(&format!("params.{field}slogan")),
                "too_long",
                format!("At most {MAX_INTRO_SLOGAN} characters."),
            ));
        }
    };
    words(String::new(), &intro.title, &intro.slogan);
    for (locale, text) in &intro.translations {
        words(format!("translations.{locale}."), &text.title, &text.slogan);
    }
    intro_action(&intro, at, errors);
    if intro.translations.len() > crate::MAX_TRANSLATIONS {
        errors.push(FieldError::new(
            at("params.translations"),
            "too_many",
            format!("At most {} languages.", crate::MAX_TRANSLATIONS),
        ));
    }
    if !intro.translations.keys().all(|l| crate::valid_locale(l)) {
        errors.push(FieldError::new(
            at("params.translations"),
            "invalid_locale",
            "Name each language by its locale, such as `de` or `pt-BR`.",
        ));
    }
    if errors.len() > before {
        return Value::Null;
    }
    serde_json::to_value(intro).unwrap_or(Value::Null)
}

/// The button: a label in each language, and somewhere to go.
fn intro_action(intro: &IntroParams, at: &impl Fn(&str) -> String, errors: &mut Vec<FieldError>) {
    let mut label = |field: String, text: &str| {
        if !(1..=MAX_INTRO_ACTION).contains(&text.trim().chars().count()) {
            errors.push(FieldError::new(
                at(&format!("params.{field}")),
                "invalid_length",
                format!("1 to {MAX_INTRO_ACTION} characters."),
            ));
        }
    };
    for (locale, text) in &intro.translations {
        if let Some(text) = &text.action {
            label(format!("translations.{locale}.action"), text);
        }
    }
    let Some(action) = &intro.action else { return };
    label("action.label".to_owned(), &action.label);
    let href = action.href.clone();
    let target = if href.starts_with('/') {
        Target::Route { path: href }
    } else {
        Target::Url { href }
    };
    if let Err(message) = target.check() {
        errors.push(FieldError::new(
            at("params.action.href"),
            "invalid_target",
            message,
        ));
    }
}

fn menu_params(
    block: &BlockInput,
    at: &impl Fn(&str) -> String,
    errors: &mut Vec<FieldError>,
) -> Value {
    match serde_json::from_value::<MenuParams>(block.params.clone()) {
        Ok(menu) if valid_menu_name(&menu.menu) => json!({ "menu": menu.menu }),
        Ok(_) => {
            errors.push(FieldError::new(
                at("params"),
                "invalid_params",
                "Name a menu.",
            ));
            Value::Null
        }
        Err(e) => {
            errors.push(FieldError::new(
                at("params"),
                "invalid_params",
                e.to_string(),
            ));
            Value::Null
        }
    }
}

/// A data block's parameters, normalized by its type; `{name}` segments
/// of the path (`captures`) stay as written.
fn data_params(
    spec: &una_kernel::BlockSpec,
    captures: &[String],
    block: &BlockInput,
    at: &impl Fn(&str) -> String,
    errors: &mut Vec<FieldError>,
) -> Value {
    let Value::Object(params) = block.params.clone() else {
        errors.push(FieldError::new(
            at("params"),
            "invalid_params",
            "Use an object.",
        ));
        return Value::Null;
    };
    // Values from the path are only known when the page is
    // opened; check the rest with a stand-in, and keep what was
    // written for the path.
    let stand_ins = captures
        .iter()
        .map(|c| (c.clone(), "1".to_owned()))
        .collect();
    let filled = crate::resolve::with_captures(spec, params, &stand_ins);
    match spec.normalize(Value::Object(filled.params)) {
        Ok(Value::Object(mut normalized)) => {
            normalized.retain(|k, v| !v.is_null() && !filled.implicit.contains(k));
            normalized.extend(filled.placeholders);
            Value::Object(normalized)
        }
        Ok(_) => Value::Object(Map::new()),
        Err(e) => {
            errors.push(FieldError::new(at("params"), "invalid_params", e));
            Value::Null
        }
    }
}

async fn write_blocks(
    conn: &mut PgConnection,
    state: &AppState,
    page: Id,
    input: &PageInput,
    params: Vec<Value>,
) -> Result<()> {
    sqlx::query!("DELETE FROM page_blocks WHERE page_id = $1", page.get())
        .execute(&mut *conn)
        .await?;
    let mut positions: std::collections::HashMap<&str, i32> = Default::default();
    for (block, params) in input.blocks.iter().zip(params) {
        let position = positions.entry(block.cell.as_str()).or_insert(0);
        let platforms: Option<Vec<String>> = block
            .platforms
            .as_ref()
            .map(|p| p.iter().map(|p| p.as_str().to_owned()).collect());
        let design =
            serde_json::to_value(block.design.clone().normalized()).map_err(anyhow::Error::from)?;
        sqlx::query!(
            "INSERT INTO page_blocks (id, page_id, cell, position, kind, params, title, title_key,
                 description, description_key, icon, header_icon, visible_to, platforms, design, enabled,
                 url_overrides)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
            state.new_id()?.get(),
            page.get(),
            block.cell,
            *position,
            block.kind,
            params,
            block.title.trim(),
            block.title_key,
            block.description.trim(),
            block.description_key,
            block.icon,
            block.header_icon,
            block.visible_to.as_deref() as Option<&[String]>,
            platforms.as_deref() as Option<&[String]>,
            design,
            block.enabled,
            block.url_overrides,
        )
        .execute(&mut *conn)
        .await?;
        *position += 1;
    }
    Ok(())
}

pub(crate) async fn load_page(conn: &mut PgConnection, id: Id) -> Result<PageDefinition> {
    let page = sqlx::query!(
        r#"SELECT uri, system, layout AS "layout: Layout", title, title_key, visible_to,
                  section, submenu, actions_menu, icon, cover_media_id AS "cover_media_id: Id", design
           FROM pages WHERE id = $1"#,
        id.get()
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::not_found("page"))?;
    let blocks = sqlx::query!(
        r#"SELECT id AS "id: Id", cell, kind, params, title, title_key, description, description_key,
                  icon, header_icon, visible_to, platforms, design, enabled, url_overrides
           FROM page_blocks WHERE page_id = $1 ORDER BY cell, position"#,
        id.get()
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(PageDefinition {
        id,
        uri: page.uri,
        system: page.system,
        layout: page.layout,
        title: page.title,
        title_key: page.title_key,
        visible_to: page.visible_to,
        section: page.section,
        submenu: page.submenu,
        actions_menu: page.actions_menu,
        icon: page.icon,
        cover_media_id: page.cover_media_id,
        cover_image: page.cover_media_id.map(una_identity::ImagePath),
        design: crate::model::PageDesign::from_stored(page.design),
        blocks: blocks
            .into_iter()
            .map(|b| BlockDefinition {
                id: b.id,
                block: BlockInput {
                    cell: b.cell,
                    kind: b.kind,
                    params: b.params,
                    title: b.title,
                    title_key: b.title_key,
                    description: b.description,
                    description_key: b.description_key,
                    icon: b.icon,
                    header_icon: b.header_icon,
                    visible_to: b.visible_to,
                    platforms: b.platforms.map(|p| {
                        p.iter()
                            .filter_map(|p| serde_json::from_value(Value::String(p.clone())).ok())
                            .collect()
                    }),
                    design: BlockDesign::from_stored(b.design),
                    url_overrides: b.url_overrides,
                    enabled: b.enabled,
                },
            })
            .collect(),
    })
}

/// Checks one block as a page with `layout` and no `{name}` segments
/// would, and answers its parameters as stored: for the importer, which
/// leaves out a block that doesn't pass rather than the whole page.
pub fn check_block(
    state: &AppState,
    layout: Layout,
    block: &BlockInput,
) -> std::result::Result<Value, Vec<FieldError>> {
    let mut errors = Vec::new();
    let params = block_params(state, layout, &[], 0, block, &mut errors);
    if errors.is_empty() {
        Ok(params)
    } else {
        Err(errors)
    }
}

/// Writes a page checked with [`validate_page`] (`params` are what it
/// answered) and replaces its blocks, in the caller's transaction, as
/// Studio's saves do: `create` inserts the page with `id`, otherwise the
/// page `id` is replaced; `false` when there is no such page. Servers
/// reload on the trigger's notification. A path another page has fails as
/// `uri_taken`.
pub async fn save_page(
    conn: &mut PgConnection,
    state: &AppState,
    id: Id,
    input: &PageInput,
    params: Vec<Value>,
    create: bool,
) -> Result<bool> {
    if create {
        sqlx::query!(
            "INSERT INTO pages (id, uri, layout, title, title_key, visible_to, section, submenu, actions_menu, icon, cover_media_id, design)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
            id.get(),
            input.uri,
            input.layout as Layout,
            input.title.trim(),
            input.title_key,
            input.visible_to.as_deref() as Option<&[String]>,
            input.section,
            input.submenu,
            input.actions_menu,
            input.icon,
            input.cover_media_id.map(Id::get),
            design_value(input.design.clone().unwrap_or_default()),
        )
        .execute(&mut *conn)
        .await
        .map_err(|e| Error::taken(e, "uri_taken"))?;
    } else {
        let updated = sqlx::query!(
            "UPDATE pages SET uri = $2, layout = $3, title = $4, title_key = $5, visible_to = $6,
             section = $7, submenu = $8, actions_menu = $9, icon = $10, cover_media_id = $11,
             design = COALESCE($12, design), updated_at = now()
         WHERE id = $1",
            id.get(),
            input.uri,
            input.layout as Layout,
            input.title.trim(),
            input.title_key,
            input.visible_to.as_deref() as Option<&[String]>,
            input.section,
            input.submenu,
            input.actions_menu,
            input.icon,
            input.cover_media_id.map(Id::get),
            input.design.clone().map(design_value),
        )
        .execute(&mut *conn)
        .await
        .map_err(|e| Error::taken(e, "uri_taken"))?;
        if updated.rows_affected() == 0 {
            return Ok(false);
        }
    }
    write_blocks(conn, state, id, input, params).await?;
    Ok(true)
}

/// A page with its blocks as Studio reads it, or `None` when there's no
/// such page: for the importer, to tell whether someone changed a page it
/// wrote.
pub async fn page_definition(conn: &mut PgConnection, id: Id) -> Result<Option<PageDefinition>> {
    match load_page(conn, id).await {
        Ok(page) => Ok(Some(page)),
        Err(Error::NotFound { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

#[utoipa::path(
    get, path = "/admin/layout/pages", tag = "layout", operation_id = "listPages", extensions(("x-una-permission" = json!(["studio.structure"]))),
    responses((status = 200, body = Vec<PageSummary>), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn list_pages(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<PageSummary>>> {
    require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    Ok(Json(
        sqlx::query_as!(
            PageSummary,
            r#"SELECT id AS "id: Id", uri, system, layout AS "layout: Layout", title, title_key,
                      visible_to, section, submenu
               FROM pages ORDER BY uri LIMIT 1000"#
        )
        .fetch_all(state.db().ro())
        .await?,
    ))
}

#[utoipa::path(
    get, path = "/admin/layout/pages/{id}", tag = "layout", operation_id = "getPageDefinition", extensions(("x-una-permission" = json!(["studio.structure"]))), params(("id" = Id, Path)),
    responses((status = 200, body = PageDefinition), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_page(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<PageDefinition>> {
    require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut conn = state.db().ro().acquire().await?;
    Ok(Json(load_page(&mut conn, id).await?))
}

#[utoipa::path(
    post, path = "/admin/layout/pages", tag = "layout", operation_id = "createPage", extensions(("x-una-permission" = json!(["studio.structure"]))), request_body = PageInput,
    responses(
        (status = 201, body = PageDefinition),
        (status = 409, description = "`uri_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_page(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(input): Json<PageInput>,
) -> ApiResult<(StatusCode, Json<PageDefinition>)> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let params = validate_page(&state, &input)?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    check_refs(
        &mut tx,
        input.section.as_deref(),
        input.submenu.as_deref(),
        input.actions_menu.as_deref(),
    )
    .await?;
    sync_cover_media(&mut tx, account, None, input.cover_media_id).await?;
    save_page(&mut tx, &state, id, &input, params, true).await?;
    let page = load_page(&mut tx, id).await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "layout.page_created",
        &input.uri,
        json!({ "id": id }),
    )
    .await?;
    tx.commit().await?;
    // Other nodes hear the trigger's notification; this one reloads now.
    crate::cache::reload(&state).await?;
    Ok((StatusCode::CREATED, Json(page)))
}

/// Replaces a page and all its blocks.
#[utoipa::path(
    put, path = "/admin/layout/pages/{id}", tag = "layout", operation_id = "updatePage", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("id" = Id, Path)), request_body = PageInput,
    responses(
        (status = 200, body = PageDefinition),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_page(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(input): Json<PageInput>,
) -> ApiResult<Json<PageDefinition>> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let params = validate_page(&state, &input)?;
    let mut tx = state.db().rw().begin().await?;
    let current = sqlx::query!(
        r#"SELECT uri, system, cover_media_id AS "cover_media_id: Id" FROM pages WHERE id = $1 FOR UPDATE"#,
        id.get()
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("page"))?;
    if current.system && current.uri != input.uri {
        return Err(Error::conflict("system_page_path").into());
    }
    check_refs(
        &mut tx,
        input.section.as_deref(),
        input.submenu.as_deref(),
        input.actions_menu.as_deref(),
    )
    .await?;
    sync_cover_media(
        &mut tx,
        account,
        current.cover_media_id,
        input.cover_media_id,
    )
    .await?;
    if !save_page(&mut tx, &state, id, &input, params, false).await? {
        return Err(Error::not_found("page").into());
    }
    let page = load_page(&mut tx, id).await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "layout.page_updated",
        &input.uri,
        json!({ "id": id }),
    )
    .await?;
    tx.commit().await?;
    // Other nodes hear the trigger's notification; this one reloads now.
    crate::cache::reload(&state).await?;
    Ok(Json(page))
}

#[utoipa::path(
    delete, path = "/admin/layout/pages/{id}", tag = "layout", operation_id = "deletePage", extensions(("x-una-permission" = json!(["studio.structure"]))), params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "A system page (`system_page`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_page(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let system = sqlx::query_scalar!("SELECT system FROM pages WHERE id = $1", id.get())
        .fetch_optional(state.db().rw())
        .await?;
    if system == Some(true) {
        return Err(Error::conflict("system_page").into());
    }
    let mut tx = state.db().rw().begin().await?;
    let uri = sqlx::query_scalar!(
        "DELETE FROM pages WHERE id = $1 AND NOT system RETURNING uri",
        id.get()
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(uri) = uri {
        audit_in(
            &mut tx,
            &state,
            account,
            ip,
            "layout.page_deleted",
            &uri,
            json!({ "id": id }),
        )
        .await?;
    }
    tx.commit().await?;
    crate::cache::reload(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct LinkInput {
    pub label: String,
    pub label_key: Option<String>,
    pub icon: Option<String>,
    pub target: Target,
    pub visible_to: Option<Vec<String>>,
    pub platforms: Option<Vec<Platform>>,
    /// Screens the item is hidden on (UNA's "Hidden on").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_on: Vec<Screen>,
    /// Presentation priority in page action bars (`default`, `primary`, `icon`, `overflow`).
    #[serde(default)]
    pub emphasis: MenuItemEmphasis,
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct ItemInput {
    #[serde(flatten)]
    pub link: LinkInput,
    /// One level of sub-items.
    #[serde(default)]
    pub children: Vec<LinkInput>,
}

/// A whole menu, in display order.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct MenuInput {
    pub items: Vec<ItemInput>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MenuDefinition {
    pub name: String,
    /// What it holds: links, or actions on the rows of a list. A menu a
    /// list uses for its rows (`GET /admin/layout/row-actions`'s `menus`)
    /// holds actions; every other menu, links.
    pub kind: MenuKind,
    /// For an action menu, what its rows are: `profile` or `group`.
    pub subject: Option<String>,
    pub items: Vec<ItemInput>,
}

fn check_link(at: &str, link: &LinkInput, errors: &mut Vec<FieldError>) {
    if !(1..=100).contains(&link.label.trim().chars().count()) {
        errors.push(FieldError::new(
            format!("{at}.label"),
            "invalid_length",
            "Use 1 to 100 characters.",
        ));
    }
    check_key(format!("{at}.label_key"), link.label_key.as_deref(), errors);
    check_roles(
        format!("{at}.visible_to"),
        link.visible_to.as_deref(),
        errors,
    );
    check_icon(format!("{at}.icon"), link.icon.as_deref(), errors);
    if let Err(message) = link.target.check() {
        errors.push(FieldError::new(
            format!("{at}.target"),
            "invalid_target",
            message,
        ));
    }
}

/// Checks a menu item as a menu's save does: for the importer.
pub fn check_menu_item(link: &LinkInput) -> std::result::Result<(), Vec<FieldError>> {
    let mut errors = Vec::new();
    check_link("item", link, &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Adds a top-level item checked with [`check_menu_item`] to `menu` at
/// `position`, in the caller's transaction: for the importer, which adds
/// a site's own items beside the ones there are and changes none of them.
pub async fn insert_menu_item(
    conn: &mut PgConnection,
    id: Id,
    menu: &str,
    position: usize,
    link: &LinkInput,
) -> Result<()> {
    insert_link(conn, id, menu, None, position, link).await
}

pub(crate) async fn insert_link(
    conn: &mut PgConnection,
    id: Id,
    menu: &str,
    parent: Option<Id>,
    position: usize,
    link: &LinkInput,
) -> Result<()> {
    let platforms: Option<Vec<String>> = link
        .platforms
        .as_ref()
        .map(|p| p.iter().map(|p| p.as_str().to_owned()).collect());
    sqlx::query!(
        "INSERT INTO menu_items (id, menu, parent_id, position, label, label_key, icon, target, visible_to, platforms, hidden_on, emphasis, enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        id.get(),
        menu,
        parent.map(Id::get),
        i32::try_from(position).unwrap_or(i32::MAX),
        link.label.trim(),
        link.label_key,
        link.icon,
        serde_json::to_value(&link.target).map_err(|e| Error::Internal(e.into()))?,
        link.visible_to.as_deref() as Option<&[String]>,
        platforms.as_deref() as Option<&[String]>,
        &screen_names(&link.hidden_on),
        link.emphasis.as_str(),
        link.enabled,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Every menu with all its items, hidden ones included.
#[utoipa::path(
    get, path = "/admin/layout/menus", tag = "layout", operation_id = "listMenus", extensions(("x-una-permission" = json!(["studio.structure"]))),
    responses((status = 200, body = Vec<MenuDefinition>), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn list_menus(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<MenuDefinition>>> {
    require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let menus = sqlx::query!("SELECT name, kind, subject FROM menus ORDER BY name")
        .fetch_all(state.db().ro())
        .await?;
    let rows = sqlx::query_as!(
        MenuRow,
        r#"SELECT id AS "id: Id", menu, parent_id AS "parent_id: Id", label, label_key, icon, target,
                  visible_to, platforms, hidden_on, emphasis, enabled
           FROM menu_items ORDER BY menu, position, id"#
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(
        menus
            .into_iter()
            .map(|menu| (menu.name, MenuKind::from_stored(&menu.kind), menu.subject))
            .map(|(name, kind, subject)| MenuDefinition {
                kind,
                subject,
                items: rows
                    .iter()
                    .filter(|r| r.menu == name && r.parent_id.is_none())
                    .filter_map(|top| {
                        Some(ItemInput {
                            link: link_of(top)?,
                            children: rows
                                .iter()
                                .filter(|c| c.parent_id == Some(top.id))
                                .filter_map(link_of)
                                .collect(),
                        })
                    })
                    .collect(),
                name,
            })
            .collect(),
    ))
}

struct MenuRow {
    id: Id,
    menu: String,
    parent_id: Option<Id>,
    label: String,
    label_key: Option<String>,
    icon: Option<String>,
    target: Value,
    visible_to: Option<Vec<String>>,
    platforms: Option<Vec<String>>,
    hidden_on: Vec<String>,
    emphasis: String,
    enabled: bool,
}

/// Screens as stored, each once.
fn screen_names(screens: &[Screen]) -> Vec<String> {
    let mut names: Vec<String> = screens
        .iter()
        .filter_map(|s| serde_json::to_value(s).ok()?.as_str().map(str::to_owned))
        .collect();
    names.sort();
    names.dedup();
    names
}

fn link_of(r: &MenuRow) -> Option<LinkInput> {
    Some(LinkInput {
        label: r.label.clone(),
        label_key: r.label_key.clone(),
        icon: r.icon.clone(),
        target: serde_json::from_value(r.target.clone()).ok()?,
        visible_to: r.visible_to.clone(),
        platforms: r.platforms.as_ref().map(|p| {
            p.iter()
                .filter_map(|p| serde_json::from_value(Value::String(p.clone())).ok())
                .collect()
        }),
        hidden_on: crate::model::screens_from(&r.hidden_on),
        emphasis: MenuItemEmphasis::from_stored(&r.emphasis),
        enabled: r.enabled,
    })
}

/// Checks an action menu's items: each a row action a module declared for
/// the menu's subject, once, with no sub-items.
fn check_actions(
    rows: &una_identity::RowActions,
    menu: &una_identity::row_actions::RowMenuSpec,
    items: &[ItemInput],
    errors: &mut Vec<FieldError>,
) {
    let mut seen: Vec<&str> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let at = format!("items[{i}]");
        match &item.link.target {
            Target::RowAction { action } => {
                if !rows.spec(action).is_some_and(|a| menu.takes(&a)) {
                    errors.push(FieldError::new(
                        format!("{at}.target"),
                        "unknown_action",
                        "No action of this name acts on these rows.",
                    ));
                } else if seen.contains(&action.as_str()) {
                    errors.push(FieldError::new(
                        format!("{at}.target"),
                        "duplicate_action",
                        "The menu has this action already.",
                    ));
                }
                seen.push(action);
            }
            _ => errors.push(FieldError::new(
                format!("{at}.target"),
                "invalid_target",
                "An action menu holds actions only.",
            )),
        }
        if !item.children.is_empty() {
            errors.push(FieldError::new(
                format!("{at}.children"),
                "too_deep",
                "An action menu's items have no sub-items.",
            ));
        }
    }
}

/// Checks that a menu of links holds no row action.
fn check_no_actions(items: &[ItemInput], errors: &mut Vec<FieldError>) {
    let actions = items.iter().enumerate().flat_map(|(i, item)| {
        std::iter::once((format!("items[{i}]"), &item.link)).chain(
            item.children
                .iter()
                .enumerate()
                .map(move |(j, c)| (format!("items[{i}].children[{j}]"), c)),
        )
    });
    for (at, link) in actions {
        if matches!(link.target, Target::RowAction { .. }) {
            errors.push(FieldError::new(
                format!("{at}.target"),
                "invalid_target",
                "Only a list's row menu holds actions.",
            ));
        }
    }
}

/// Creates or replaces a menu with all its items.
///
/// A menu a list uses for its rows (`GET /admin/layout/row-actions`'s
/// `menus`: `profile_row`, `group_row`) is an action menu: its items are
/// row actions (`row_action`) declared for its subject, each once, without
/// sub-items, and an empty one offers nothing. Every other menu holds
/// links, and no row action.
#[utoipa::path(
    put, path = "/admin/layout/menus/{name}", tag = "layout", operation_id = "putMenu", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("name" = String, Path)), request_body = MenuInput,
    responses((status = 200, body = MenuDefinition), (status = 422, body = Problem, content_type = "application/problem+json")),
)]
async fn put_menu(
    State(state): State<AppState>,
    Ext(rows): Ext<una_identity::RowActions>,
    viewer: Viewer,
    ip: ClientIp,
    Path(name): Path<String>,
    Json(input): Json<MenuInput>,
) -> ApiResult<Json<MenuDefinition>> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut errors = Vec::new();
    if !valid_menu_name(&name) {
        errors.push(FieldError::new(
            "name",
            "invalid_name",
            "Use lowercase letters, digits and underscores.",
        ));
    }
    let count: usize = input.items.iter().map(|i| 1 + i.children.len()).sum();
    if count > MAX_ITEMS {
        errors.push(FieldError::new(
            "items",
            "too_many",
            format!("Use at most {MAX_ITEMS} items."),
        ));
    }
    for (i, item) in input.items.iter().enumerate() {
        check_link(&format!("items[{i}]"), &item.link, &mut errors);
        for (j, child) in item.children.iter().enumerate() {
            check_link(&format!("items[{i}].children[{j}]"), child, &mut errors);
        }
    }
    let row_menu = rows.row_menu(&name);
    match row_menu {
        Some(menu) => check_actions(&rows, &menu, &input.items, &mut errors),
        None => check_no_actions(&input.items, &mut errors),
    }
    if !errors.is_empty() {
        return Err(Error::Invalid(errors).into());
    }
    let (kind, subject) = match row_menu {
        Some(menu) => (MenuKind::Actions, Some(menu.subject)),
        None => (MenuKind::Links, None),
    };
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "INSERT INTO menus (name, kind, subject) VALUES ($1, $2, $3)
         ON CONFLICT (name) DO UPDATE SET kind = EXCLUDED.kind, subject = EXCLUDED.subject, updated_at = now()",
        name,
        kind.as_str(),
        subject,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM menu_items WHERE menu = $1", name)
        .execute(&mut *tx)
        .await?;
    for (i, item) in input.items.iter().enumerate() {
        let id = state.new_id()?;
        insert_link(&mut tx, id, &name, None, i, &item.link).await?;
        for (j, child) in item.children.iter().enumerate() {
            insert_link(&mut tx, state.new_id()?, &name, Some(id), j, child).await?;
        }
    }
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "layout.menu_saved",
        &name,
        json!({ "items": count }),
    )
    .await?;
    tx.commit().await?;
    // Other nodes hear the trigger's notification; this one reloads now.
    crate::cache::reload(&state).await?;
    Ok(Json(MenuDefinition {
        name,
        kind,
        subject: subject.map(str::to_owned),
        items: input.items,
    }))
}

#[utoipa::path(
    delete, path = "/admin/layout/menus/{name}", tag = "layout", operation_id = "deleteMenu", extensions(("x-una-permission" = json!(["studio.structure"]))), params(("name" = String, Path)),
    responses((status = 204), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn delete_menu(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(name): Path<String>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let deleted = sqlx::query!("DELETE FROM menus WHERE name = $1", name)
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() == 1 {
        audit_in(
            &mut tx,
            &state,
            account,
            ip,
            "layout.menu_deleted",
            &name,
            json!({}),
        )
        .await?;
    }
    tx.commit().await?;
    crate::cache::reload(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A row action a module declared, for Studio's navigation builder. Its
/// words are the catalog's: `row_action.<name>` and
/// `row_action.<name>.help`.
#[derive(Debug, Serialize, ToSchema)]
pub struct RowActionInfo {
    pub name: String,
    /// The module that declared it.
    pub module: String,
    /// What it acts on: `profile`, `group` or `content`.
    pub subject: String,
    /// The lists it shows in; empty for every list of its subject.
    pub lists: Vec<String>,
    /// Its states, the one it starts in first: each row shows the words
    /// `row_action.<name>.<state>`.
    pub states: Vec<String>,
    /// Whether its module is enabled: a disabled module's actions show
    /// nowhere.
    pub enabled: bool,
}

/// A menu a list uses for its rows. Its description is the catalog's
/// `row_menu.<name>`.
#[derive(Debug, Serialize, ToSchema)]
pub struct RowMenuInfo {
    pub name: String,
    pub subject: String,
    /// The lists that show it; empty for every list of its subject. It
    /// holds the actions of its subject that show in one of them.
    pub lists: Vec<String>,
}

/// The actions rows can offer and the menus that offer them.
#[derive(Debug, Serialize, ToSchema)]
pub struct RowActionCatalog {
    pub actions: Vec<RowActionInfo>,
    pub menus: Vec<RowMenuInfo>,
}

/// The row actions modules declared, and the menus lists use for their
/// rows, for Studio's navigation builder to choose from.
#[utoipa::path(
    get, path = "/admin/layout/row-actions", tag = "layout", operation_id = "listRowActions", extensions(("x-una-permission" = json!(["studio.structure"]))),
    responses((status = 200, body = RowActionCatalog), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn row_actions(
    State(state): State<AppState>,
    Ext(rows): Ext<una_identity::RowActions>,
    viewer: Viewer,
) -> ApiResult<Json<RowActionCatalog>> {
    require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let owned = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect();
    Ok(Json(RowActionCatalog {
        actions: rows
            .specs()
            .into_iter()
            .map(|(module, a)| RowActionInfo {
                name: a.name.to_owned(),
                module: module.to_owned(),
                subject: a.subject.to_owned(),
                lists: owned(a.lists),
                states: owned(a.states),
                enabled: state.modules().is_enabled(module),
            })
            .collect(),
        menus: rows
            .row_menus()
            .into_iter()
            .map(|m| RowMenuInfo {
                name: m.name.to_owned(),
                subject: m.subject.to_owned(),
                lists: owned(m.lists),
            })
            .collect(),
    }))
}

async fn check_refs(
    conn: &mut PgConnection,
    section: Option<&str>,
    submenu: Option<&str>,
    actions_menu: Option<&str>,
) -> Result<()> {
    let mut errors = Vec::new();
    if let Some(name) = section {
        let ok = sqlx::query_scalar!(
            "SELECT EXISTS(SELECT 1 FROM page_sections WHERE name = $1)",
            name
        )
        .fetch_one(&mut *conn)
        .await?
        .unwrap_or(false);
        if !ok {
            errors.push(FieldError::new(
                "section",
                "not_found",
                "No section has this name.",
            ));
        }
    }
    for (field, name) in [("submenu", submenu), ("actions_menu", actions_menu)] {
        if let Some(name) = name {
            let ok = sqlx::query_scalar!(
                "SELECT EXISTS(SELECT 1 FROM menus WHERE name = $1 AND kind = 'links')",
                name
            )
            .fetch_one(&mut *conn)
            .await?
            .unwrap_or(false);
            if !ok {
                errors.push(FieldError::new(
                    field,
                    "unknown_menu",
                    "No menu of links has this name.",
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Invalid(errors))
    }
}

/// Claims a newly assigned cover upload (removing its expiry) and releases
/// the previous upload if replaced or cleared.
async fn sync_cover_media(
    conn: &mut PgConnection,
    account: Id,
    previous: Option<Id>,
    next: Option<Id>,
) -> Result<()> {
    if previous == next {
        return Ok(());
    }
    if let Some(id) = next {
        let media = sqlx::query!(
            r#"SELECT kind::text AS "kind!", mime FROM media
               WHERE id = $1 AND account_id = $2 AND content_id IS NULL AND state <> 'failed' FOR UPDATE"#,
            id.get(),
            account.get(),
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| {
            Error::invalid(
                "cover_media_id",
                "unknown_media",
                "No such upload of yours.",
            )
        })?;
        if media.kind != "image" || media.mime == "image/svg+xml" {
            return Err(Error::invalid(
                "cover_media_id",
                "not_an_image",
                "Upload a PNG, JPEG, GIF or WebP image.",
            ));
        }
        sqlx::query!("UPDATE media SET expires_at = NULL WHERE id = $1", id.get())
            .execute(&mut *conn)
            .await?;
    }
    if let Some(old) = previous {
        sqlx::query!(
            "UPDATE media SET expires_at = now() + interval '1 hour'
             WHERE id = $1
               AND NOT EXISTS (SELECT 1 FROM pages WHERE cover_media_id = $1)
               AND NOT EXISTS (SELECT 1 FROM page_sections WHERE cover_media_id = $1)
               AND NOT EXISTS (SELECT 1 FROM site_images WHERE media_id = $1)",
            old.get()
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Every page section with its shared header defaults.
#[utoipa::path(
    get, path = "/admin/layout/sections", tag = "layout", operation_id = "listPageSections", extensions(("x-una-permission" = json!(["studio.structure"]))),
    responses((status = 200, body = Vec<SectionDefinition>), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn list_sections(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<SectionDefinition>>> {
    require_admin(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let rows = sqlx::query!(
        r#"SELECT name, title, title_key, icon, submenu, actions_menu,
                  cover_media_id AS "cover_media_id: Id", design
           FROM page_sections ORDER BY name"#
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                let (design, layout) = crate::model::unpack_section_design(r.design);
                SectionDefinition {
                    name: r.name,
                    title: r.title,
                    title_key: r.title_key,
                    icon: r.icon,
                    submenu: r.submenu,
                    actions_menu: r.actions_menu,
                    cover_media_id: r.cover_media_id,
                    cover_image: r.cover_media_id.map(una_identity::ImagePath),
                    design,
                    layout,
                }
            })
            .collect(),
    ))
}

fn validate_section(name: &str, input: &SectionInput) -> Result<()> {
    let mut errors = Vec::new();
    if !valid_menu_name(name) {
        errors.push(FieldError::new(
            "name",
            "invalid_name",
            "Use lowercase letters, digits and underscores.",
        ));
    }
    check_title("title".into(), &input.title, &mut errors);
    check_key("title_key".into(), input.title_key.as_deref(), &mut errors);
    check_icon("icon".into(), input.icon.as_deref(), &mut errors);
    for (field, menu) in [
        ("submenu", input.submenu.as_deref()),
        ("actions_menu", input.actions_menu.as_deref()),
    ] {
        if menu.is_some_and(|n| !valid_menu_name(n)) {
            errors.push(FieldError::new(
                field,
                "invalid_name",
                "Use lowercase letters, digits and underscores.",
            ));
        }
    }
    check_header_design("design", &input.design, &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Invalid(errors))
    }
}

/// Creates or replaces a page section's shared header defaults.
#[utoipa::path(
    put, path = "/admin/layout/sections/{name}", tag = "layout", operation_id = "putPageSection", extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("name" = String, Path)), request_body = SectionInput,
    responses((status = 200, body = SectionDefinition), (status = 422, body = Problem, content_type = "application/problem+json")),
)]
async fn put_section(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(name): Path<String>,
    Json(input): Json<SectionInput>,
) -> ApiResult<Json<SectionDefinition>> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    validate_section(&name, &input)?;
    let design = input.design.normalized();
    let layout = input.layout.map(crate::model::SectionLayout::normalized);
    let design_json = crate::model::pack_section_design(&design, layout.as_ref());
    let mut tx = state.db().rw().begin().await?;
    check_refs(
        &mut tx,
        None,
        input.submenu.as_deref(),
        input.actions_menu.as_deref(),
    )
    .await?;
    let previous = sqlx::query_scalar!(
        r#"SELECT cover_media_id AS "cover_media_id: Id" FROM page_sections WHERE name = $1 FOR UPDATE"#,
        name
    )
    .fetch_optional(&mut *tx)
    .await?
    .flatten();
    sync_cover_media(&mut tx, account, previous, input.cover_media_id).await?;
    sqlx::query!(
        "INSERT INTO page_sections (name, title, title_key, icon, submenu, actions_menu, cover_media_id, design)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (name) DO UPDATE SET
            title = EXCLUDED.title,
            title_key = EXCLUDED.title_key,
            icon = EXCLUDED.icon,
            submenu = EXCLUDED.submenu,
            actions_menu = EXCLUDED.actions_menu,
            cover_media_id = EXCLUDED.cover_media_id,
            design = EXCLUDED.design,
            updated_at = now()",
        name,
        input.title.trim(),
        input.title_key,
        input.icon,
        input.submenu,
        input.actions_menu,
        input.cover_media_id.map(Id::get),
        design_json,
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "layout.section_saved",
        &name,
        json!({}),
    )
    .await?;
    tx.commit().await?;
    crate::cache::reload(&state).await?;
    Ok(Json(SectionDefinition {
        name,
        title: input.title.trim().to_owned(),
        title_key: input.title_key,
        icon: input.icon,
        submenu: input.submenu,
        actions_menu: input.actions_menu,
        cover_media_id: input.cover_media_id,
        cover_image: input.cover_media_id.map(una_identity::ImagePath),
        design,
        layout,
    }))
}

#[utoipa::path(
    delete, path = "/admin/layout/sections/{name}", tag = "layout", operation_id = "deletePageSection", extensions(("x-una-permission" = json!(["studio.structure"]))), params(("name" = String, Path)),
    responses((status = 204), (status = 403, description = NEEDS_ADMIN, body = Problem, content_type = "application/problem+json")),
)]
async fn delete_section(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(name): Path<String>,
) -> ApiResult<StatusCode> {
    let account = require_admin_change(&state, &viewer, una_admin::permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let deleted = sqlx::query!("DELETE FROM page_sections WHERE name = $1", name)
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() == 1 {
        audit_in(
            &mut tx,
            &state,
            account,
            ip,
            "layout.section_deleted",
            &name,
            json!({}),
        )
        .await?;
    }
    tx.commit().await?;
    crate::cache::reload(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}
