//! The pages and menu items a site made in UNA's Studio, and counts of what
//! it changed of UNA's own pages, menus and words.
//!
//! # Pages
//!
//! A page the site made is one of `sys_objects_page` with module `custom`:
//! Studio's page builder files every page it creates so, and UNA's and its
//! modules' own pages under `system` or the module. Such a page becomes a
//! una-rs page (`pages`, `page_blocks`), written with the checks and the
//! writes Studio's saves make here (`una_layout::import`):
//!
//! - **Path.** `/` and UNA's `uri`, in lower case with `_` as `-`; a URI
//!   that is still no una-rs path is `invalid_uri`. A path another page
//!   has (a shipped one, or one a site made here) isn't taken: `uri_taken`;
//!   nor is one clients or the server answer themselves
//!   (`una_layout::model::RESERVED_PATHS`): `uri_reserved`.
//! - **Title.** The language key's words in the site's default language
//!   here (else English, else any). Where UNA words it differently in two
//!   of the languages the site has here, the page also gets a key of the
//!   site's own (`custom.una.page_<id>`) with its words in each of them,
//!   and the default language's in any case, which the others fall back
//!   to (`i18n_messages`, written as the importer's), as profile fields'
//!   labels are; a word an admin wrote there is never replaced.
//! - **Layout.** UNA's layout's columns (`sys_pages_layouts`, as UNA
//!   installs them) become una-rs's: a centre with a bar on one side is
//!   `sidebar_left` or `sidebar_right`, a centre with both
//!   `three_columns`, two halves `sidebar_right`, one column `single`. The
//!   top, the centre and the bottom are the main cell, in that order; a
//!   layout UNA doesn't install is `unknown_layout`.
//! - **Who sees it.** `visible_for_levels` as roles, never wider
//!   (`map::level_roles`): a level UNA shut out takes its members' roles
//!   here out, a level with no role here lets no one in, and a page left
//!   with no role is admins'. Narrowed pages are noted
//!   (`visibility_narrowed`).
//! - **Not held.** una-rs pages hold no meta description, keywords, robots
//!   or meta title (`meta_not_held`), no code injected into the head or
//!   footer (`injections_not_imported`), no cover and no submenu of the
//!   page's own (`submenu_not_held`): noted, the page brought without them.
//!
//! # Blocks
//!
//! A page's blocks come with it, by cell and in UNA's order, with their
//! title (words as the page's, the key `custom.una.block_<id>`), the line
//! under it (`description`, in the default language), their icons where
//! they are names (an SVG or a picture is dropped, `icon_dropped`), who
//! sees them (as the page), the screens they and their title, background
//! and padding are hidden on, the parts of their frame their design box
//! has (`designbox_id`; UNA's default box, with all three, is the kind's
//! own frame) and whether they are switched on. By type:
//!
//! - `html`: a text block (`layout.text`), its HTML sanitized as every
//!   `*_html` field is (`una_content::html::sanitize`): scripts, styles,
//!   frames, pictures and attributes outside the allowlist are gone.
//!   Before that, a link to one of UNA's pages under its root
//!   (`{url_root}page/<uri>`, `{url_root}page.php?i=<uri>`) becomes the
//!   path of the page here: the site's page as it is brought, or una-rs's
//!   for UNA's own (`STOCK_PAGES`). Other `{url_root}` links are left as
//!   they are and noted (`url_root_left`); the importer doesn't know UNA's
//!   host, so absolute links to it stay too.
//! - `lang`: a text block with the key's words in the default language
//!   and in each other language here UNA has different words in
//!   (`translations`), sanitized the same way.
//! - `menu`: a menu block (`layout.menu`) of the una-rs menu UNA's menu
//!   object is (`sys_site` the main menu, `sys_footer` the footer, and the
//!   others in `MENUS`); another is `no_menu`.
//! - `service`: the una-rs kind in `SERVICES`, where one shows the same
//!   list (posts by UNA's sort, discussions, groups, people, photos,
//!   videos, files, albums, the hot and the for-you feeds). Any other call,
//!   or one whose kind this server doesn't have, is `no_block_kind`, and
//!   the report names the call (`SiteChanges::unmapped_services`).
//! - `raw`, `custom` and `creative`: never brought, `raw_not_imported`.
//!   UNA runs them through its template engine (template tags, markers,
//!   service macros) and they exist to hold markup a text block can't:
//!   scripts, styles, forms, embeds, layout. Sanitized, what is left would
//!   not be what the site showed, so an admin writes them again.
//! - `image`: `image_not_imported`. A text block here shows no pictures
//!   (the sanitizer keeps none), so there is nothing the file could be
//!   shown in; pictures in `html` blocks go the same way.
//! - `rss`, `bento_grid`, `wiki`: `unsupported_type`; una-rs has no such
//!   block.
//!
//! A block in no cell of its page's layout is `no_cell`; one that a page's
//! save would refuse is `invalid_block`. A page keeps its first 40 blocks
//! (`una_layout::import::MAX_BLOCKS`), in order; the rest are `over_limit`.
//!
//! # Menu items
//!
//! An item the site added is one of `sys_menu_items` with module `custom`
//! (Studio's navigation builder files them so). It joins the una-rs menu
//! its set is (`MENU_SETS`); a set with no menu here is `no_menu`. Its
//! title is a key as a page's (`custom.una.menu_<id>`), its link an
//! address as it is when absolute (`http`, `https`), a UNA page
//! (`page.php?i=…`, `page/…`) the path of the page it was brought as, or
//! of the una-rs page UNA's is (`STOCK_PAGES`: home, about, explore, the
//! modules' homes; logging in and joining are those actions). A link to a
//! page of the site's that wasn't brought is `page_not_brought`, any
//! other `link_not_mapped`. Its icon where it is a name, who sees it
//! (never wider; an item with a condition of its own, `visibility_custom`,
//! is `custom_visibility`), the screens it is hidden on and whether it is
//! on come too. una-rs items have no new-window flag
//! (`new_window_not_held`), and one level of sub-items, of which none is
//! brought (`nested_item`).
//!
//! The items una-rs ships are never changed or moved. UNA orders a
//! site's items among its own, and una-rs has no item for most of those,
//! so the site's items go after the menu's own, in UNA's order
//! (position 1000 on). A menu holds 100 items at most
//! (`una_layout::import::MAX_ITEMS`); a new item past that is `over_limit`.
//!
//! # Re-runs and admins
//!
//! Every run reads every such page and item (there are few). A page or an
//! item has an `import_ids` row with what was written (`written`): a
//! digest of what UNA had, and the page with its blocks (or the item) as
//! it was stored then. While it is still so, a run writes it again only
//! when UNA's changed; one an admin changed here (a save of the page with
//! anything different) is theirs, and one they deleted stays deleted,
//! whatever UNA does (`deleted_in_una_rs`). Both kinds that stand are
//! counted `imported` on every run, the admin's noted
//! `changed_in_una_rs`, and so are the blocks of a page that stands.
//!
//! A save of a menu in Studio gives every item of it a new id. An item
//! whose id is gone is looked for in its menu by what it was written as:
//! the same but for its place, it is taken up under its new id and goes
//! on following UNA, staying where the admin moved it; found by its key
//! (`custom.una.menu_<id>`) but changed, it is the admin's. Not found, it
//! was deleted here.
//!
//! `--full` removes what UNA no longer has, unless an admin changed it
//! here. A page it removes takes the importer's menu items leading to it
//! that are still as written; other links to it, which someone made or
//! changed here, are counted (`links_to_removed_page`).
//!
//! Imported pages and items are no admin's change, so they write no audit
//! rows (`una_admin::audit_in`): the run is recorded in `import_runs` with
//! its report, as every other step's writes are. The layout's triggers
//! tell every server to reload, so a page shows on a running one at once.
//!
//! # Counted only
//!
//! What the site changed of UNA's own, for an admin to do again here
//! (`SiteChanges`): blocks it put on UNA's and its modules' pages (Studio
//! files them as deletable, which no installed block is), installed
//! blocks switched off there, installed items of the menus una-rs has
//! switched off, pages of modules una-rs doesn't have, service blocks with
//! no kind, and the language strings of the site's own (filed under
//! `Custom`, as Studio files what it saves) that nothing brought uses.
//! Moving a block or an item leaves no trace in UNA's database, and nor
//! does an edit of an installed string in Polyglot (UNA keeps no copy of
//! what it installed): those can't be counted. Edited email templates are
//! counted by the notification settings step.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::mysql::MySqlRow;
use sqlx::{PgConnection, Row};
use una_core::{Error, Id};
use una_kernel::SiteSettings;
use una_kernel::digest::hex;
use una_kernel::i18n::I18n;
use una_layout::import::{self as layout, BlockInput, LinkInput, PageDefinition, PageInput};
use una_layout::model::{Action, BlockDesign, Frame, Layout, Screen, Target};

use crate::map::{self, Entity};
use crate::php;
use crate::source::{clip, count_if_installed, int, missing, text};
use crate::{BATCH, Import, Report};

const BLOCK: &str = "page_block";

/// UNA's layouts as it installs them (`sys_pages_layout_columns`): the
/// names of each one's cells, in the order of their `cell_id`.
const LAYOUTS: &[(i64, &[&str])] = &[
    (1, &["left", "center"]),
    (2, &["center", "right"]),
    (3, &["left", "center", "right"]),
    (4, &["left", "right"]),
    (5, &["center"]),
    (6, &["top", "left", "center"]),
    (7, &["top", "center", "right"]),
    (8, &["top", "left", "center", "right"]),
    (9, &["top", "left", "right"]),
    (10, &["top", "left", "right", "bottom"]),
    (11, &["left", "right", "bottom"]),
    (12, &["top", "center", "right", "bottom"]),
    (13, &["top", "left", "center", "bottom"]),
    (14, &["left", "center", "right"]),
    (15, &["top", "left", "center", "right"]),
    (16, &["top", "left", "center", "right", "bottom"]),
    (17, &["top", "left", "center", "bottom"]),
    (18, &["center"]),
    (19, &["center"]),
    (20, &["center"]),
    (21, &["top", "left", "center", "right", "bottom"]),
];

/// UNA's menu objects a menu block shows, and the una-rs menus they are.
const MENUS: &[(&str, &str)] = &[
    ("sys_site", "main"),
    ("sys_footer", "footer"),
    ("sys_add_content", "add"),
    ("sys_tabbar", "tabbar"),
    ("sys_account_settings_submenu", "settings"),
    ("sys_homepage_submenu", "explore"),
    ("sys_account_notifications", "account"),
];

/// UNA's menu sets, and the una-rs menus they are.
const MENU_SETS: &[(&str, &str)] = &[
    ("sys_site", "main"),
    ("sys_footer", "footer"),
    ("sys_add_content_links", "add"),
    ("sys_tabbar", "tabbar"),
    ("sys_account_settings", "settings"),
    ("sys_homepage_submenu", "explore"),
    ("sys_account_notifications", "account"),
];

/// UNA's service blocks that una-rs has a block for showing the same:
/// module, method, kind and its parameters.
const SERVICES: &[(&str, &str, &str, &str)] = &[
    ("bx_posts", "browse_public", "posts.list", "{}"),
    (
        "bx_posts",
        "browse_featured",
        "posts.list",
        r#"{"sort":"featured"}"#,
    ),
    (
        "bx_posts",
        "browse_popular",
        "posts.list",
        r#"{"sort":"popular"}"#,
    ),
    ("bx_posts", "browse_top", "posts.list", r#"{"sort":"top"}"#),
    (
        "bx_posts",
        "browse_updated",
        "posts.list",
        r#"{"sort":"updated"}"#,
    ),
    ("bx_forum", "browse_index", "discussions.list", "{}"),
    ("bx_groups", "browse_recent_profiles", "groups.list", "{}"),
    (
        "bx_persons",
        "browse_recent_profiles",
        "identity.people",
        "{}",
    ),
    ("bx_photos", "browse_public", "photos.list", "{}"),
    ("bx_videos", "browse_public", "videos.list", "{}"),
    ("bx_files", "browse_public", "files.list", "{}"),
    ("bx_albums", "browse_public", "albums.list", "{}"),
    // The "post to timeline" blocks: on a page about no one, onto the viewer's own timeline (`timeline.post`).
    ("bx_timeline", "get_block_post_home", "timeline.post", "{}"),
    (
        "bx_timeline",
        "get_block_post_account",
        "timeline.post",
        "{}",
    ),
    (
        "bx_timeline",
        "get_block_post_profile",
        "timeline.post",
        "{}",
    ),
    ("bx_timeline", "get_block_view_hot", "timeline.hot", "{}"),
    (
        "bx_timeline",
        "get_block_view_feed_and_hot",
        "timeline.for_you",
        "{}",
    ),
];

/// Where a link to one of UNA's own pages leads here.
const STOCK_PAGES: &[(&str, &str)] = &[
    ("home", "/"),
    ("about", "/about"),
    ("contact", "/contact"),
    ("terms", "/terms"),
    ("privacy", "/privacy"),
    ("explore", "/explore"),
    ("dashboard", "/dashboard"),
    ("persons-home", "/people"),
    ("posts-home", "/posts"),
    ("discussions-home", "/discussions"),
    ("groups-home", "/groups"),
    ("events-home", "/events"),
    ("photos-home", "/photos"),
    ("videos-home", "/videos"),
    ("files-home", "/files"),
    ("albums-home", "/albums"),
];

/// UNA's modules una-rs has, whose pages it has its own of.
const MODULES: &[&str] = &[
    "system",
    "bx_persons",
    "bx_organizations",
    "bx_groups",
    "bx_posts",
    "bx_forum",
    "bx_timeline",
    "bx_photos",
    "bx_videos",
    "bx_files",
    "bx_albums",
    "bx_events",
    "bx_messenger",
    "bx_convos",
    "bx_notifications",
    "bx_invites",
    "bx_contact",
];

/// What was written of a page or an item.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Written {
    /// A digest of what UNA had when it was written.
    source: String,
    /// The page with its blocks, or the item, as stored then (without
    /// ids, which a save in Studio gives its blocks anew).
    row: Value,
    /// The words written under its keys, `(locale, key)`.
    #[serde(default)]
    labels: Vec<(String, String)>,
}

/// A title or a label: its words in the default language, and the key of
/// the site's own that holds them in each language, where UNA words it
/// differently in two.
#[derive(Debug, Default)]
struct Label {
    text: String,
    key: Option<String>,
    /// `(locale, message)`.
    messages: Vec<(String, String)>,
}

/// What UNA keys say in the languages the site has here.
struct Words<'a> {
    /// The site's languages here, its default first.
    adopted: &'a [String],
    /// UNA's words of each key, by una-rs locale.
    strings: &'a HashMap<String, BTreeMap<String, String>>,
    i18n: &'a I18n,
}

impl Words<'_> {
    /// The key's words in each language here UNA has them in.
    fn of(&self, key: &str) -> BTreeMap<String, String> {
        let Some(all) = self.strings.get(key) else {
            return BTreeMap::new();
        };
        self.adopted
            .iter()
            .filter_map(|l| {
                let s = all.get(l)?.trim();
                (!s.is_empty()).then(|| (l.clone(), s.to_owned()))
            })
            .collect()
    }

    /// The words shown where only one is: the default language's, else
    /// English, else any language's UNA has.
    fn main(&self, key: &str) -> Option<String> {
        let here = self.of(key);
        self.adopted
            .first()
            .and_then(|d| here.get(d))
            .or_else(|| here.get("en"))
            .or_else(|| here.values().next())
            .cloned()
            .or_else(|| {
                self.strings
                    .get(key)?
                    .values()
                    .map(|s| s.trim())
                    .find(|s| !s.is_empty())
                    .map(str::to_owned)
            })
    }

    /// A title or a label of at most `max` characters from UNA's `una_key`,
    /// with the key `key` where its languages differ.
    fn label(&self, una_key: &str, key: String, max: usize) -> Label {
        let text = self
            .main(una_key)
            .map(|t| clip(&t, max).trim().to_owned())
            .unwrap_or_default();
        let here = self.of(una_key);
        let distinct: BTreeSet<&String> = here.values().collect();
        if text.is_empty() || distinct.len() < 2 {
            return Label {
                text,
                ..Label::default()
            };
        }
        // UNA's words in each language it has them in, and the default
        // language's in any case: the one a language without its own falls
        // back to.
        let messages: Vec<(String, String)> = self
            .adopted
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let words = here.get(l).or((i == 0).then_some(&text))?;
                let message = clip(words, max).trim().to_owned();
                let locale = self.i18n.check_label("label", l, &message, max).ok()?;
                Some((locale, message))
            })
            .collect();
        // The key shows only with the default language's words.
        if !messages
            .iter()
            .any(|(l, _)| Some(l) == self.adopted.first())
        {
            return Label {
                text,
                ..Label::default()
            };
        }
        Label {
            text,
            key: Some(key),
            messages,
        }
    }
}

/// A digest of what a page or an item is made from.
fn digest(value: &impl Serialize) -> anyhow::Result<String> {
    let bytes = serde_json::to_vec(value)?;
    Ok(hex(&Sha256::digest(&bytes)))
}

/// A page as stored, without the ids a save gives its blocks anew.
fn snapshot(page: &PageDefinition) -> anyhow::Result<Value> {
    let mut value = serde_json::to_value(page)?;
    if let Some(object) = value.as_object_mut() {
        object.remove("id");
    }
    if let Some(blocks) = value.get_mut("blocks").and_then(Value::as_array_mut) {
        for block in blocks {
            if let Some(object) = block.as_object_mut() {
                object.remove("id");
            }
        }
    }
    Ok(value)
}

/// UNA's words for each of `keys`, by una-rs locale.
async fn strings(
    import: &Import<'_>,
    keys: &BTreeSet<String>,
) -> anyhow::Result<HashMap<String, BTreeMap<String, String>>> {
    let keys: Vec<&String> = keys.iter().filter(|k| !k.trim().is_empty()).collect();
    let mut found: HashMap<String, BTreeMap<String, String>> = HashMap::new();
    for chunk in keys.chunks(BATCH as usize) {
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let sql = format!(
            "SELECT k.`Key` AS k, l.Name AS lang, s.`String` AS s FROM sys_localization_keys k
             JOIN sys_localization_strings s ON s.IDKey = k.ID
             JOIN sys_localization_languages l ON l.ID = s.IDLanguage
             WHERE k.`Key` IN ({placeholders}) ORDER BY l.ID"
        );
        // Only `?` placeholders are interpolated; the keys are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for key in chunk {
            query = query.bind(key.as_str());
        }
        let rows = match query.fetch_all(&import.source).await {
            Ok(rows) => rows,
            Err(e) if missing(&e) => return Ok(found),
            Err(e) => return Err(e.into()),
        };
        for row in rows {
            found.entry(text(&row, "k")).or_default().insert(
                una_kernel::i18n::normalize(&text(&row, "lang")),
                text(&row, "s"),
            );
        }
    }
    Ok(found)
}

/// UNA's membership levels; the nine it installs when it has no table of
/// them.
pub(crate) async fn acl_levels(import: &Import<'_>) -> anyhow::Result<Vec<i64>> {
    match sqlx::query("SELECT ID FROM sys_acl_levels")
        .fetch_all(&import.source)
        .await
    {
        Ok(rows) => Ok(rows.iter().map(|r| int(r, "ID")).collect()),
        Err(e) if missing(&e) => Ok((1..=9).collect()),
        Err(e) => Err(e.into()),
    }
}

/// A column a row may not have (an older UNA's): `None` without it.
fn column(row: &MySqlRow, name: &str) -> Option<i64> {
    row.try_column(name).ok().map(|_| {
        // `hidden_on` and its kin are text holding a number.
        let n = int(row, name);
        if n != 0 {
            n
        } else {
            text(row, name).trim().parse().unwrap_or(0)
        }
    })
}

/// Who may see something UNA shows to `visible_for_levels`, never more;
/// `true` when that is narrower than UNA's.
fn roles(row: &MySqlRow, levels: &[i64]) -> (Option<Vec<String>>, bool) {
    match column(row, "visible_for_levels") {
        Some(mask) => map::level_roles(mask, levels),
        None => (None, false),
    }
}

/// The screens a `hidden_on` bitmask names: bit 1 phones, 2 tablets, 4
/// desktops, 8 the mobile app (`BX_DB_HIDDEN_*`).
fn screens(mask: i64) -> Vec<Screen> {
    [
        (1, Screen::Phone),
        (2, Screen::Tablet),
        (4, Screen::Desktop),
        (8, Screen::MobileApp),
    ]
    .into_iter()
    .filter(|(bit, _)| mask & bit != 0)
    .map(|(_, screen)| screen)
    .collect()
}

/// An icon that is a name, as una-rs's are; UNA's SVGs, emoji and
/// pictures aren't.
fn icon(raw: &str) -> Option<String> {
    let name = raw.trim();
    ((1..=40).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
    .then(|| name.to_owned())
}

/// The parts of the frame UNA's design box has (`BxDolPageDesignbox`);
/// `None` for its default box (11), which has them all, as the kind's
/// own frame does.
fn frame(designbox: i64) -> Option<Frame> {
    let has = |without: &[i64]| !without.contains(&designbox);
    let frame = Frame {
        title: has(&[0, 2, 3, 10, 13]),
        bg: has(&[0, 2, 4, 10, 14]),
        padding: has(&[0, 1, 2, 3, 4]),
    };
    let all = Frame {
        title: true,
        bg: true,
        padding: true,
    };
    (frame != all).then_some(frame)
}

/// The una-rs layout for UNA's cells.
fn layout_of(columns: &[&str]) -> Layout {
    let has = |name| columns.contains(&name);
    match (has("center"), has("left"), has("right")) {
        (true, true, true) => Layout::ThreeColumns,
        (true, true, false) => Layout::SidebarLeft,
        (true, false, true) => Layout::SidebarRight,
        (true, false, false) => Layout::Single,
        // Two halves: the first is the main one.
        (false, _, true) => Layout::SidebarRight,
        (false, _, false) => Layout::Single,
    }
}

/// The una-rs cell a UNA cell's blocks go to, and where among the cell's
/// others: the top first, the bottom last.
fn cell_of(layout: Layout, column: &str) -> (&'static str, u8) {
    let rank = match column {
        "top" => 0,
        "bottom" => 2,
        _ => 1,
    };
    let cell = match (layout, column) {
        (Layout::ThreeColumns, "left") => "left",
        (Layout::ThreeColumns, "right") => "right",
        (Layout::SidebarLeft, "left") | (Layout::SidebarRight, "right") => "side",
        _ => "main",
    };
    (cell, rank)
}

/// A page's path here, from UNA's `uri`.
fn page_path(uri: &str) -> Option<String> {
    let uri = uri.trim().to_ascii_lowercase().replace('_', "-");
    let ok = (1..=190).contains(&uri.len())
        && uri
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    ok.then(|| format!("/{uri}"))
}

/// The module and method of a service call as UNA stores one: JSON, or
/// an older PHP-serialized array.
fn service(content: &str) -> Option<(String, String)> {
    let content = content.trim_start();
    if content.starts_with('{') {
        let value: Value = serde_json::from_str(content).ok()?;
        let part = |name: &str| match &value[name] {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        return Some((part("module")?, part("method")?));
    }
    if content.starts_with("a:") {
        let value = php::unserialize(content.as_bytes()).ok()?;
        return Some((
            value.get("module")?.as_str()?,
            value.get("method")?.as_str()?,
        ));
    }
    None
}

/// The `uri` of one of UNA's pages a link names, after UNA's root:
/// `page/<uri>` or `page.php?i=<uri>`.
fn una_page_uri(link: &str) -> Option<String> {
    let path = link.trim_start_matches('/');
    let uri = if let Some(query) = path.strip_prefix("page.php?") {
        form_urlencoded_value(query, "i")
    } else {
        path.strip_prefix("page/")
            .map(|rest| rest.split(['?', '#']).next().unwrap_or_default().to_owned())
    };
    uri.filter(|u| !u.is_empty())
}

/// Where links in the site's text to UNA's pages lead here.
struct Links {
    /// The site's pages by UNA's `uri`: the paths they are or will be at.
    pages: HashMap<String, String>,
    /// The paths of una-rs's pages, for the equivalents of UNA's own.
    here: HashSet<String>,
}

impl Links {
    /// The path here of UNA's page `uri`.
    fn path(&self, uri: &str) -> Option<String> {
        self.pages.get(uri).cloned().or_else(|| {
            STOCK_PAGES
                .iter()
                .find(|(una, path)| *una == uri && self.here.contains(*path))
                .map(|(_, path)| (*path).to_owned())
        })
    }

    /// `html` with each `{url_root}` link to a page that is here made that
    /// page's path, and how many `{url_root}` links are left as they were.
    fn rewrite(&self, html: &str) -> (String, usize) {
        const ROOT: &str = "{url_root}";
        let mut out = String::with_capacity(html.len());
        let mut left = 0;
        let mut rest = html;
        while let Some(at) = rest.find(ROOT) {
            out.push_str(&rest[..at]);
            let after = &rest[at + ROOT.len()..];
            let end = after
                .find(|c: char| matches!(c, '"' | '\'' | '<' | '>') || c.is_whitespace())
                .unwrap_or(after.len());
            let link = &after[..end];
            match una_page_uri(link).and_then(|uri| self.path(&uri)) {
                Some(path) => out.push_str(&path),
                None => {
                    left += 1;
                    out.push_str(ROOT);
                    out.push_str(link);
                }
            }
            rest = &after[end..];
        }
        out.push_str(rest);
        (out, left)
    }
}

/// Why a block isn't brought.
enum Left {
    Reason(&'static str),
    /// A service call una-rs has no kind for: `module:method`.
    Service(String),
}

/// What a block of UNA's becomes, before the page's checks.
struct PlannedBlock {
    /// Where among its cell's blocks: UNA's region, order and id.
    rank: (u8, i64, i64),
    block: BlockInput,
    title: Label,
}

/// What the import plans UNA's pages and blocks with: the server, the
/// site's words, where UNA's links lead now, and its membership levels.
#[derive(Clone, Copy)]
struct Lookup<'a> {
    state: &'a una_kernel::AppState,
    words: &'a Words<'a>,
    links: &'a Links,
    levels: &'a [i64],
}

/// What one of UNA's blocks becomes.
fn plan_block(
    lookup: Lookup<'_>,
    layout: Layout,
    columns: &[&str],
    row: &MySqlRow,
    notes: &mut Vec<&'static str>,
) -> Result<PlannedBlock, Left> {
    let Lookup {
        state,
        words,
        levels,
        ..
    } = lookup;
    let id = int(row, "id");
    // The service a block calls, for the report when there's no kind here.
    let (kind, params, call) = block_kind(lookup, row, notes)?;
    let cell_id = int(row, "cell_id");
    let Some(una_cell) = usize::try_from(cell_id - 1)
        .ok()
        .and_then(|i| columns.get(i))
    else {
        return Err(Left::Reason("no_cell"));
    };
    let (cell, region) = cell_of(layout, una_cell);
    let title = words.label(&text(row, "title"), format!("custom.una.block_{id}"), 200);
    let description_key = text(row, "description");
    let description = words
        .main(&description_key)
        .unwrap_or(description_key)
        .trim()
        .to_owned();
    let description = if description.starts_with('_') && !description.contains(' ') {
        // A key UNA has no words for: it shows nothing.
        String::new()
    } else {
        clip(&description, 300)
    };
    let design = block_design(row);
    let icons = [text(row, "icon"), text(row, "header_icon")];
    if icons
        .iter()
        .any(|i| !i.trim().is_empty() && icon(i).is_none())
    {
        notes.push("icon_dropped");
    }
    let (visible_to, narrowed) = roles(row, levels);
    if narrowed {
        notes.push("visibility_narrowed");
    }
    let block = BlockInput {
        cell: cell.to_owned(),
        kind: kind.to_owned(),
        params,
        title: title.text.clone(),
        title_key: title.key.clone(),
        description,
        description_key: None,
        icon: icon(&icons[0]),
        header_icon: icon(&icons[1]),
        visible_to,
        platforms: None,
        design,
        url_overrides: false,
        enabled: column(row, "active").unwrap_or(1) != 0,
    };
    match layout::check_block(state, layout, &block) {
        Ok(_) => {}
        // A module this server doesn't have.
        Err(errors) if errors.iter().any(|e| e.code == "unknown_kind") => {
            return Err(call.map_or(Left::Reason("invalid_block"), Left::Service));
        }
        Err(_) => return Err(Left::Reason("invalid_block")),
    }
    Ok(PlannedBlock {
        rank: (region, int(row, "order"), id),
        block,
        title,
    })
}

/// The kind a block of UNA's is here and its params, with the service it
/// calls (`module:method`) when it calls one.
fn block_kind(
    lookup: Lookup<'_>,
    row: &MySqlRow,
    notes: &mut Vec<&'static str>,
) -> Result<(&'static str, Value, Option<String>), Left> {
    let links = lookup.links;
    let kind = text(row, "type");
    let content = text(row, "content");
    let mut call = None;
    let (kind, params) = match kind.as_str() {
        "html" => {
            if content.to_ascii_lowercase().contains("<img") {
                notes.push("pictures_dropped");
            }
            let (body, left) = links.rewrite(&content);
            notes.extend(std::iter::repeat_n("url_root_left", left));
            (una_layout::TEXT, json!({ "body_html": body }))
        }
        "lang" => (una_layout::TEXT, lang_params(lookup, &content, notes)?),
        "menu" => match MENUS.iter().find(|(object, _)| *object == content.trim()) {
            Some((_, menu)) => (una_layout::MENU, json!({ "menu": menu })),
            None => return Err(Left::Reason("no_menu")),
        },
        "service" => {
            let Some((module, method)) = service(&content) else {
                return Err(Left::Reason("unreadable_service"));
            };
            call = Some(format!("{module}:{method}"));
            match SERVICES
                .iter()
                .find(|(m, f, _, _)| *m == module && *f == method)
            {
                Some((_, _, kind, params)) => (
                    *kind,
                    serde_json::from_str(params).unwrap_or_else(|_| json!({})),
                ),
                None => return Err(Left::Service(format!("{module}:{method}"))),
            }
        }
        "raw" | "custom" | "creative" => return Err(Left::Reason("raw_not_imported")),
        "image" => return Err(Left::Reason("image_not_imported")),
        _ => return Err(Left::Reason("unsupported_type")),
    };
    Ok((kind, params, call))
}

/// The params of a text block made of a language key: its words in the
/// site's first language, and in the others where they differ.
fn lang_params(
    lookup: Lookup<'_>,
    content: &str,
    notes: &mut Vec<&'static str>,
) -> Result<Value, Left> {
    let Lookup { words, links, .. } = lookup;
    let key = content.trim();
    let Some(body) = words.main(key) else {
        return Err(Left::Reason("no_text"));
    };
    let mut left = 0;
    let mut rewrite = |html: &str| {
        let (html, n) = links.rewrite(html);
        left += n;
        html
    };
    let others: serde_json::Map<String, Value> = words
        .of(key)
        .into_iter()
        .filter(|(locale, text)| Some(locale) != words.adopted.first() && *text != body)
        .map(|(locale, text)| (locale, Value::String(rewrite(&text))))
        .collect();
    let mut params = json!({ "body_html": rewrite(&body) });
    notes.extend(std::iter::repeat_n("url_root_left", left));
    if !others.is_empty() {
        params["translations"] = Value::Object(others);
    }
    Ok(params)
}

fn block_design(row: &MySqlRow) -> BlockDesign {
    let mut design = BlockDesign {
        frame: frame(column(row, "designbox_id").unwrap_or(11)),
        ..BlockDesign::default()
    };
    for (name, list) in [
        ("hidden_on", &mut design.hidden_on),
        ("title_hidden_on", &mut design.title_hidden_on),
        ("bg_hidden_on", &mut design.bg_hidden_on),
        ("padding_hidden_on", &mut design.padding_hidden_on),
    ] {
        *list = screens(column(row, name).unwrap_or(0));
    }
    design
}

/// What one of the site's pages becomes.
struct PlannedPage {
    input: PageInput,
    /// `(locale, key, message)` of the page's and its blocks' titles.
    labels: Vec<(String, String, String)>,
    /// What became of each of UNA's blocks: brought, with what was noted
    /// of it, or left out. Counted when the page is written or turned
    /// away.
    tally: Vec<Result<Vec<&'static str>, Left>>,
    /// What it is made from, for telling whether UNA changed it.
    source: String,
}

/// The page UNA's `row` is, with its blocks; the reason it isn't when it
/// can't be.
fn plan_page(
    lookup: Lookup<'_>,
    report: &mut Report,
    row: &MySqlRow,
    blocks: &[MySqlRow],
) -> Result<PlannedPage, &'static str> {
    let Lookup { words, levels, .. } = lookup;
    let entity = Entity::Page.name();
    let legacy = int(row, "id");
    let Some(uri) = page_path(&text(row, "uri")) else {
        return Err("invalid_uri");
    };
    let Some(columns) = LAYOUTS
        .iter()
        .find(|(id, _)| *id == int(row, "layout_id"))
        .map(|(_, columns)| *columns)
    else {
        return Err("unknown_layout");
    };
    let page_layout = layout_of(columns);
    let title = words.label(
        &text(row, "title"),
        format!("custom.una.page_{legacy}"),
        200,
    );
    let (visible_to, narrowed) = roles(row, levels);
    if narrowed {
        report.note(entity, "visibility_narrowed");
    }
    note_unheld(report, row);
    let mut planned = Vec::new();
    let mut tally = Vec::new();
    for block in blocks {
        let mut notes = Vec::new();
        match plan_block(lookup, page_layout, columns, block, &mut notes) {
            Ok(p) => {
                planned.push((tally.len(), p));
                tally.push(Ok(notes));
            }
            Err(left) => tally.push(Err(left)),
        }
    }
    // By cell in the layout's order, then UNA's region and order.
    let cell_order = |cell: &str| page_layout.cells().iter().position(|c| *c == cell);
    planned.sort_by_key(|(_, p)| (cell_order(&p.block.cell), p.rank));
    // A page holds so many blocks; the rest are left out, the page kept.
    for (at, _) in planned.iter().skip(layout::MAX_BLOCKS) {
        tally[*at] = Err(Left::Reason("over_limit"));
    }
    planned.truncate(layout::MAX_BLOCKS);
    let planned: Vec<PlannedBlock> = planned.into_iter().map(|(_, p)| p).collect();
    let labels = labels_of(&title, &planned);
    let blocks: Vec<BlockInput> = planned.into_iter().map(|p| p.block).collect();
    let source = digest(&json!({
        "uri": uri,
        "layout": page_layout,
        "title": title.text,
        "title_key": title.key,
        "visible_to": visible_to,
        "blocks": blocks,
        "labels": labels,
    }))
    .map_err(|_| "invalid_page")?;
    Ok(PlannedPage {
        tally,
        input: PageInput {
            uri,
            layout: page_layout,
            title: title.text,
            title_key: title.key,
            visible_to,
            section: None,
            submenu: None,
            actions_menu: None,
            icon: None,
            cover_media_id: None,
            design: None,
            blocks,
        },
        labels,
        source,
    })
}

/// Notes what of UNA's page una-rs's doesn't hold.
fn note_unheld(report: &mut Report, row: &MySqlRow) {
    let entity = Entity::Page.name();
    let held = |name: &str| !text(row, name).trim().is_empty();
    if [
        "meta_description",
        "meta_keywords",
        "meta_robots",
        "meta_title",
    ]
    .into_iter()
    .any(held)
    {
        report.note(entity, "meta_not_held");
    }
    if ["inj_head", "inj_footer"].into_iter().any(held) {
        report.note(entity, "injections_not_imported");
    }
    if held("submenu") {
        report.note(entity, "submenu_not_held");
    }
}

/// `(locale, key, message)` of a page's and its blocks' titles.
fn labels_of(title: &Label, planned: &[PlannedBlock]) -> Vec<(String, String, String)> {
    let mut labels: Vec<(String, String, String)> = Vec::new();
    for label in std::iter::once(title).chain(planned.iter().map(|p| &p.title)) {
        if let Some(key) = &label.key {
            labels.extend(
                label
                    .messages
                    .iter()
                    .map(|(l, m)| (l.clone(), key.clone(), m.clone())),
            );
        }
    }
    labels
}

/// How many of a page's planned blocks are here: all of them on a page as
/// it was written, and as many as it has on one an admin changed.
#[derive(Clone, Copy)]
enum Here {
    All,
    Upto(usize),
    /// The page wasn't brought.
    None,
}

/// Counts what became of a page's blocks: brought with the page, taken off
/// it here since (`changed_in_una_rs`), left out with it
/// (`page_not_brought`), or left out for a reason of their own.
fn tally(report: &mut Report, tally: Vec<Result<Vec<&'static str>, Left>>, here: Here) {
    let (mut left, gone) = match here {
        Here::All => (usize::MAX, "changed_in_una_rs"),
        Here::Upto(n) => (n, "changed_in_una_rs"),
        Here::None => (0, "page_not_brought"),
    };
    for outcome in tally {
        report.counts(BLOCK).read += 1;
        match outcome {
            Ok(notes) if left > 0 => {
                left -= 1;
                report.counts(BLOCK).imported += 1;
                for note in notes {
                    report.note(BLOCK, note);
                }
            }
            Ok(_) => report.skip(BLOCK, gone),
            Err(Left::Reason(reason)) => report.skip(BLOCK, reason),
            Err(Left::Service(call)) => {
                report.skip(BLOCK, "no_block_kind");
                *report
                    .site_changes
                    .unmapped_services
                    .entry(call)
                    .or_default() += 1;
            }
        }
    }
}

/// What was recorded of each row of `entity`: its id, and what was
/// written.
async fn records(
    conn: &mut PgConnection,
    entity: Entity,
) -> anyhow::Result<HashMap<i64, (Id, Option<Written>)>> {
    Ok(sqlx::query!(
        "SELECT legacy_id, id, written FROM import_ids WHERE entity = $1",
        entity.name()
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .map(|r| {
        let written = r.written.and_then(|w| serde_json::from_value(w).ok());
        (r.legacy_id, (Id::from_raw(r.id), written))
    })
    .collect())
}

/// Records what a legacy row became, and what was written of it.
async fn remember(
    conn: &mut PgConnection,
    entity: Entity,
    legacy: i64,
    id: Id,
    written: &Written,
) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO import_ids (entity, legacy_id, id, imported_at, written) VALUES ($1, $2, $3, now(), $4)
         ON CONFLICT (entity, legacy_id) DO UPDATE SET id = EXCLUDED.id, imported_at = now(), written = EXCLUDED.written",
        entity.name(),
        legacy,
        id.get(),
        serde_json::to_value(written)?,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Writes the words of `labels` (`(locale, key, message)`) as the
/// importer's, and takes back those written `before` that aren't among
/// them. A word an admin wrote stays theirs, and one someone removed
/// stays removed. Answers what is the importer's now.
async fn write_labels(
    conn: &mut PgConnection,
    labels: &[(String, String, String)],
    before: &[(String, String)],
) -> anyhow::Result<Vec<(String, String)>> {
    let wanted: HashSet<(String, String)> = labels
        .iter()
        .map(|(l, k, _)| (l.clone(), k.clone()))
        .collect();
    let (stale_locales, stale_keys): (Vec<String>, Vec<String>) = before
        .iter()
        .filter(|w| !wanted.contains(*w))
        .cloned()
        .unzip();
    if !stale_keys.is_empty() {
        sqlx::query!(
            "DELETE FROM i18n_messages WHERE source = 'import'
                 AND (locale, key) IN (SELECT * FROM UNNEST($1::text[], $2::text[]))",
            &stale_locales,
            &stale_keys,
        )
        .execute(&mut *conn)
        .await?;
    }
    let keys: Vec<String> = labels
        .iter()
        .map(|(_, k, _)| k.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let existing: HashMap<(String, String), (String, String)> = sqlx::query!(
        "SELECT locale, key, message, source FROM i18n_messages WHERE key = ANY($1)",
        &keys
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| ((r.locale, r.key), (r.message, r.source)))
    .collect();
    let mut ours = Vec::new();
    for (locale, key, message) in labels {
        let at = (locale.clone(), key.clone());
        match existing.get(&at) {
            Some((_, source)) if source == "admin" => continue,
            Some((current, _)) if current == message => {}
            None if before.contains(&at) => continue,
            _ => {
                let written = sqlx::query!(
                    "INSERT INTO i18n_messages (locale, key, message, source) VALUES ($1, $2, $3, 'import')
                 ON CONFLICT (locale, key) DO UPDATE SET message = EXCLUDED.message, updated_at = now()
                 WHERE i18n_messages.source = 'import'",
                    locale,
                    key,
                    message,
                )
                .execute(&mut *conn)
                .await?;
                if written.rows_affected() == 0 {
                    continue;
                }
            }
        }
        ours.push(at);
    }
    Ok(ours)
}

/// Takes back the words the importer wrote under a page's or an item's
/// keys.
async fn remove_labels(conn: &mut PgConnection, labels: &[(String, String)]) -> anyhow::Result<()> {
    write_labels(conn, &[], labels).await.map(|_| ())
}

/// The site's pages from UNA's Studio, with their blocks (see the module's
/// documentation).
pub(crate) async fn pages(import: &mut Import<'_>) -> anyhow::Result<()> {
    let entity = Entity::Page.name();
    let rows =
        match sqlx::query("SELECT * FROM sys_objects_page WHERE module = 'custom' ORDER BY id")
            .fetch_all(&import.source)
            .await
        {
            Ok(rows) => rows,
            // No page builder: nothing is read, and nothing brought before is
            // taken back.
            Err(e) if missing(&e) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
    let levels = acl_levels(import).await?;
    let blocks = page_blocks(import, &rows).await?;
    let keys = page_keys(import, &rows, &blocks);
    let strings = strings(import, &keys).await?;
    import.layout_keys.extend(keys);
    let state = import.state;
    let i18n = state.i18n();
    let adopted = i18n.adopted_locales(&state.settings().get::<SiteSettings>().default_locale);
    let words = Words {
        adopted: &adopted,
        strings: &strings,
        i18n,
    };
    let records = records(&mut *state.db().rw().acquire().await?, Entity::Page).await?;
    let mut uris: HashMap<String, Id> = sqlx::query!(r#"SELECT id AS "id: Id", uri FROM pages"#)
        .fetch_all(state.db().rw())
        .await?
        .into_iter()
        .map(|r| (r.uri, r.id))
        .collect();
    let links = page_links(&rows, &records, &uris);
    let mut seen: HashSet<i64> = HashSet::new();
    for row in &rows {
        let legacy = int(row, "id");
        seen.insert(legacy);
        import.report.counts(entity).read += 1;
        let empty = Vec::new();
        let page_blocks = blocks.get(&text(row, "object")).unwrap_or(&empty);
        let lookup = Lookup {
            state,
            words: &words,
            links: &links,
            levels: &levels,
        };
        let plan = match plan_page(lookup, &mut import.report, row, page_blocks) {
            Ok(plan) => plan,
            Err(reason) => {
                import.report.skip(entity, reason);
                for _ in page_blocks {
                    import.report.counts(BLOCK).read += 1;
                    import.report.skip(BLOCK, "page_not_brought");
                }
                continue;
            }
        };
        write_page(import, &records, &mut uris, row, plan).await?;
    }
    if import.full {
        remove_pages(import, &records, &seen).await?;
    }
    let source = count_if_installed(
        &import.source,
        "SELECT COUNT(*) FROM sys_pages_blocks b JOIN sys_objects_page p ON p.object = b.object
         WHERE p.module = 'custom'",
    )
    .await?;
    // Every page is gone through on every run.
    let brought = import.report.entities.get(BLOCK).map_or(0, |c| c.imported);
    import.report.hold(BLOCK, source, brought as i64);
    Ok(())
}

/// The blocks of UNA's pages, by the page's object.
async fn page_blocks(
    import: &Import<'_>,
    rows: &[MySqlRow],
) -> anyhow::Result<HashMap<String, Vec<MySqlRow>>> {
    let objects: Vec<String> = rows.iter().map(|r| text(r, "object")).collect();
    let mut blocks: HashMap<String, Vec<MySqlRow>> = HashMap::new();
    for chunk in objects.chunks(BATCH as usize) {
        let sql = format!(
            "SELECT * FROM sys_pages_blocks WHERE object IN ({}) ORDER BY id",
            vec!["?"; chunk.len()].join(", ")
        );
        // Only `?` placeholders are interpolated; the names are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for object in chunk {
            query = query.bind(object.as_str());
        }
        match query.fetch_all(&import.source).await {
            Ok(found) => {
                for block in found {
                    blocks
                        .entry(text(&block, "object"))
                        .or_default()
                        .push(block);
                }
            }
            Err(e) if missing(&e) => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(blocks)
}

/// The language keys UNA's pages and blocks name; notes the pages' `uri`s
/// as the site's own.
fn page_keys(
    import: &mut Import<'_>,
    rows: &[MySqlRow],
    blocks: &HashMap<String, Vec<MySqlRow>>,
) -> BTreeSet<String> {
    let mut keys: BTreeSet<String> = BTreeSet::new();
    for row in rows {
        keys.insert(text(row, "title"));
        import
            .custom_page_uris
            .insert(text(row, "uri").trim().to_owned());
    }
    for block in blocks.values().flatten() {
        keys.insert(text(block, "title"));
        keys.insert(text(block, "description"));
        if text(block, "type") == "lang" {
            keys.insert(text(block, "content").trim().to_owned());
        }
    }
    keys
}

/// Where each of the site's pages is, or will be, for links in blocks.
fn page_links(
    rows: &[MySqlRow],
    records: &HashMap<i64, (Id, Option<Written>)>,
    uris: &HashMap<String, Id>,
) -> Links {
    let at: HashMap<Id, &String> = uris.iter().map(|(uri, id)| (*id, uri)).collect();
    let mut links = Links {
        pages: HashMap::new(),
        here: uris.keys().cloned().collect(),
    };
    for row in rows {
        let legacy = int(row, "id");
        let id = records
            .get(&legacy)
            .map_or_else(|| Entity::Page.id(legacy, int(row, "added")), |r| r.0);
        let path = at.get(&id).map(|p| (*p).clone()).or_else(|| {
            page_path(&text(row, "uri"))
                .filter(|p| !uris.contains_key(p) && !layout::reserved_path(p))
        });
        if let Some(path) = path {
            links.pages.insert(text(row, "uri").trim().to_owned(), path);
        }
    }
    links
}

/// Writes a page as planned, unless it is an admin's now or can't be.
async fn write_page(
    import: &mut Import<'_>,
    records: &HashMap<i64, (Id, Option<Written>)>,
    uris: &mut HashMap<String, Id>,
    row: &MySqlRow,
    plan: PlannedPage,
) -> anyhow::Result<()> {
    let entity = Entity::Page.name();
    let legacy = int(row, "id");
    let una_uri = text(row, "uri").trim().to_owned();
    let recorded = records.get(&legacy);
    let id = recorded.map_or_else(|| Entity::Page.id(legacy, int(row, "added")), |r| r.0);
    let mut tx = import.state.db().rw().begin().await?;
    let current = layout::page_definition(&mut tx, id).await?;
    let create = match (recorded, &current) {
        // Deleted here: it stays deleted.
        (Some(_), None) => {
            import.report.skip(entity, "deleted_in_una_rs");
            tally(&mut import.report, plan.tally, Here::None);
            return Ok(());
        }
        (Some((_, written)), Some(page)) => {
            let still = match written {
                Some(written) => snapshot(page)? == written.row,
                None => false,
            };
            import.page_paths.insert(una_uri.clone(), page.uri.clone());
            if !still {
                // An admin's now: it stands, as they left it.
                import.report.counts(entity).imported += 1;
                import.report.note(entity, "changed_in_una_rs");
                let here = Here::Upto(page.blocks.len());
                tally(&mut import.report, plan.tally, here);
                return Ok(());
            }
            if written.as_ref().is_some_and(|w| w.source == plan.source) {
                // As written, and as UNA has it.
                import.report.counts(entity).imported += 1;
                tally(&mut import.report, plan.tally, Here::All);
                return Ok(());
            }
            false
        }
        // A page with the id this one would have, which the importer
        // didn't write.
        (None, Some(_)) => {
            import.report.skip(entity, "id_taken");
            tally(&mut import.report, plan.tally, Here::None);
            return Ok(());
        }
        (None, None) => true,
    };
    if let Some(reason) = save_planned(import, &mut tx, uris, id, &plan, create).await? {
        import.report.skip(entity, reason);
        tally(&mut import.report, plan.tally, Here::None);
        return Ok(());
    }
    let before = recorded
        .and_then(|r| r.1.as_ref())
        .map(|w| w.labels.clone())
        .unwrap_or_default();
    let labels = write_labels(&mut tx, &plan.labels, &before).await?;
    let Some(page) = layout::page_definition(&mut tx, id).await? else {
        anyhow::bail!("page {id} was written and isn't there");
    };
    let written = Written {
        source: plan.source,
        row: snapshot(&page)?,
        labels,
    };
    remember(&mut tx, Entity::Page, legacy, id, &written).await?;
    tx.commit().await?;
    uris.retain(|_, page| *page != id);
    uris.insert(page.uri.clone(), id);
    import.page_paths.insert(una_uri, page.uri);
    import.report.counts(entity).imported += 1;
    tally(&mut import.report, plan.tally, Here::All);
    Ok(())
}

/// Saves the planned page; answers why it isn't saved when it can't be.
async fn save_planned(
    import: &Import<'_>,
    tx: &mut PgConnection,
    uris: &HashMap<String, Id>,
    id: Id,
    plan: &PlannedPage,
    create: bool,
) -> anyhow::Result<Option<&'static str>> {
    let state = import.state;
    if layout::reserved_path(&plan.input.uri) {
        return Ok(Some("uri_reserved"));
    }
    if uris.get(&plan.input.uri).is_some_and(|other| *other != id) {
        return Ok(Some("uri_taken"));
    }
    let Ok(params) = layout::validate_page(state, &plan.input) else {
        return Ok(Some("invalid_page"));
    };
    match layout::save_page(tx, state, id, &plan.input, params, create).await {
        Ok(_) => Ok(None),
        // Taken meanwhile.
        Err(Error::Conflict { .. }) => Ok(Some("uri_taken")),
        Err(e) => Err(e.into()),
    }
}

/// On a full run, the pages the importer wrote that UNA no longer has,
/// while they are as it wrote them.
async fn remove_pages(
    import: &mut Import<'_>,
    records: &HashMap<i64, (Id, Option<Written>)>,
    seen: &HashSet<i64>,
) -> anyhow::Result<()> {
    let entity = Entity::Page.name();
    let state = import.state;
    for (legacy, (id, written)) in records.iter().filter(|(l, _)| !seen.contains(l)) {
        let mut tx = state.db().rw().begin().await?;
        let current = layout::page_definition(&mut tx, *id).await?;
        match (current, written) {
            (Some(page), Some(written)) if snapshot(&page)? == written.row => {
                sqlx::query!("DELETE FROM pages WHERE id = $1 AND NOT system", id.get())
                    .execute(&mut *tx)
                    .await?;
                remove_labels(&mut tx, &written.labels).await?;
                import.report.counts(entity).removed += 1;
                unlink(import, &mut tx, &page.uri).await?;
            }
            // An admin's: theirs from now on.
            (Some(_), _) => import.report.note(entity, "kept_changed_in_una_rs"),
            (None, _) => {}
        }
        import.forget_in(&mut tx, Entity::Page, &[*legacy]).await?;
        tx.commit().await?;
    }
    Ok(())
}

/// Where a UNA menu item's link leads here, or why it leads nowhere.
fn target(import: &Import<'_>, pages: &HashSet<String>, raw: &str) -> Result<Target, &'static str> {
    let link = raw.trim();
    let link = link.strip_prefix("{url_root}").unwrap_or(link);
    let lower = link.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return Ok(Target::Url {
            href: link.to_owned(),
        });
    }
    let Some(uri) = una_page_uri(link) else {
        return Err("link_not_mapped");
    };
    if let Some(path) = import.page_paths.get(&uri) {
        return Ok(Target::Route { path: path.clone() });
    }
    if import.custom_page_uris.contains(&uri) {
        return Err("page_not_brought");
    }
    match uri.as_str() {
        "login" => {
            return Ok(Target::Action {
                action: Action::SignIn,
            });
        }
        "create-account" => {
            return Ok(Target::Action {
                action: Action::SignUp,
            });
        }
        _ => {}
    }
    match STOCK_PAGES.iter().find(|(una, _)| *una == uri) {
        Some((_, path)) if pages.contains(*path) => Ok(Target::Route {
            path: (*path).to_owned(),
        }),
        _ => Err("link_not_mapped"),
    }
}

/// The value of `name` in a query string.
fn form_urlencoded_value(query: &str, name: &str) -> Option<String> {
    query
        .split(['&', '#'])
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.trim().to_owned())
}

/// A menu item as stored, for telling whether someone changed it.
async fn item_row(conn: &mut PgConnection, id: Id) -> anyhow::Result<Option<Value>> {
    Ok(sqlx::query!(
        "SELECT menu, parent_id, position, label, label_key, icon, target, visible_to, platforms, hidden_on, enabled
         FROM menu_items WHERE id = $1",
        id.get()
    )
    .fetch_optional(conn)
    .await?
    .map(|r| {
        item_json(&ItemRow {
            menu: &r.menu,
            parent_id: r.parent_id,
            position: r.position,
            label: &r.label,
            label_key: &r.label_key,
            icon: &r.icon,
            target: &r.target,
            visible_to: &r.visible_to,
            platforms: &r.platforms,
            hidden_on: &r.hidden_on,
            enabled: r.enabled,
        })
    }))
}

/// A menu item's row as it is compared with what was written.
#[derive(Serialize)]
struct ItemRow<'a> {
    menu: &'a str,
    parent_id: Option<i64>,
    position: i32,
    label: &'a str,
    label_key: &'a Option<String>,
    icon: &'a Option<String>,
    target: &'a Value,
    visible_to: &'a Option<Vec<String>>,
    platforms: &'a Option<Vec<String>>,
    hidden_on: &'a [String],
    enabled: bool,
}

fn item_json(row: &ItemRow<'_>) -> Value {
    json!(row)
}

/// Whether two items' rows are the same but for where they stand: an
/// admin who only moved an item left it the importer's.
fn same_but_position(a: &Value, b: &Value) -> bool {
    let without = |v: &Value| {
        let mut v = v.clone();
        if let Some(o) = v.as_object_mut() {
            o.remove("position");
        }
        v
    };
    without(a) == without(b)
}

/// The item a save of its menu in Studio gave a new id, found among the
/// menu's items no record names (`claimed`): one the same as written but
/// for its place, else one with its key of the site's own, which an
/// admin changed.
async fn find_item(
    conn: &mut PgConnection,
    written: &Written,
    claimed: &HashSet<Id>,
) -> anyhow::Result<Option<(Id, Value)>> {
    let Some(menu) = written.row["menu"].as_str() else {
        return Ok(None);
    };
    let rows: Vec<(Id, Value)> = sqlx::query!(
        r#"SELECT id AS "id: Id", menu, parent_id, position, label, label_key, icon, target, visible_to,
                  platforms, hidden_on, enabled
           FROM menu_items WHERE menu = $1 AND parent_id IS NULL ORDER BY position, id"#,
        menu
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .filter(|r| !claimed.contains(&r.id))
    .map(|r| {
        let row = item_json(&ItemRow {
            menu: &r.menu,
            parent_id: r.parent_id,
            position: r.position,
            label: &r.label,
            label_key: &r.label_key,
            icon: &r.icon,
            target: &r.target,
            visible_to: &r.visible_to,
            platforms: &r.platforms,
            hidden_on: &r.hidden_on,
            enabled: r.enabled,
        });
        (r.id, row)
    })
    .collect();
    if let Some(same) = rows
        .iter()
        .find(|(_, row)| same_but_position(row, &written.row))
    {
        return Ok(Some(same.clone()));
    }
    let key = written.row["label_key"].as_str();
    Ok(key.and_then(|key| {
        rows.into_iter()
            .find(|(_, row)| row["label_key"].as_str() == Some(key))
    }))
}

/// Takes away the importer's menu items that lead to `path`, a page a
/// full run removed, where they are still as written; links to it that
/// someone made or changed here are counted (`links_to_removed_page`).
async fn unlink(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    path: &str,
) -> anyhow::Result<()> {
    let target = json!({ "type": "route", "path": path });
    let records = records(conn, Entity::MenuItem).await?;
    let claimed: HashSet<Id> = records.values().map(|r| r.0).collect();
    for (legacy, (id, written)) in records {
        let Some(written) = written.filter(|w| w.row["target"] == target) else {
            continue;
        };
        let (id, row) = match item_row(conn, id).await? {
            Some(row) => (id, Some(row)),
            None => match find_item(conn, &written, &claimed).await? {
                Some((found, row)) => (found, Some(row)),
                None => (id, None),
            },
        };
        match row {
            Some(row) if same_but_position(&row, &written.row) => {
                sqlx::query!("DELETE FROM menu_items WHERE id = $1", id.get())
                    .execute(&mut *conn)
                    .await?;
                remove_labels(conn, &written.labels).await?;
                import.forget_in(conn, Entity::MenuItem, &[legacy]).await?;
                import.report.counts(Entity::MenuItem.name()).removed += 1;
            }
            _ => {}
        }
    }
    let left = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM menu_items WHERE target = $1"#,
        target
    )
    .fetch_one(&mut *conn)
    .await?;
    for _ in 0..left {
        import
            .report
            .note(Entity::Page.name(), "links_to_removed_page");
    }
    Ok(())
}

/// The menu items the site added in UNA's Studio (see the module's
/// documentation). After the pages, whose paths their links take.
pub(crate) async fn menus(import: &mut Import<'_>) -> anyhow::Result<()> {
    let entity = Entity::MenuItem.name();
    let rows = match sqlx::query(
        "SELECT * FROM sys_menu_items WHERE module = 'custom' ORDER BY set_name, `order`, id",
    )
    .fetch_all(&import.source)
    .await
    {
        Ok(rows) => rows,
        Err(e) if missing(&e) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let levels = acl_levels(import).await?;
    let keys: BTreeSet<String> = rows.iter().map(|r| text(r, "title")).collect();
    let strings = strings(import, &keys).await?;
    import.layout_keys.extend(keys);
    let state = import.state;
    let i18n = state.i18n();
    let adopted = i18n.adopted_locales(&state.settings().get::<SiteSettings>().default_locale);
    let words = Words {
        adopted: &adopted,
        strings: &strings,
        i18n,
    };
    let menus: HashSet<String> = sqlx::query_scalar!("SELECT name FROM menus ORDER BY name")
        .fetch_all(state.db().rw())
        .await?
        .into_iter()
        .collect();
    let pages: HashSet<String> = sqlx::query!(r#"SELECT id AS "id: Id", uri FROM pages"#)
        .fetch_all(state.db().rw())
        .await?
        .into_iter()
        .map(|r| r.uri)
        .collect();
    let lookup = ItemLookup {
        words: &words,
        levels: &levels,
        menus: &menus,
        pages: &pages,
    };
    let records = records(&mut *state.db().rw().acquire().await?, Entity::MenuItem).await?;
    // Items records name, which no other item's search may take.
    let mut claimed: HashSet<Id> = records.values().map(|r| r.0).collect();
    let mut seen: HashSet<i64> = HashSet::new();
    // Each set's items in UNA's order: after the menu's own.
    let mut rank: HashMap<String, usize> = HashMap::new();
    for row in &rows {
        let legacy = int(row, "id");
        seen.insert(legacy);
        import.report.counts(entity).read += 1;
        let set = text(row, "set_name");
        let position = {
            let next = rank.entry(set.clone()).or_default();
            *next += 1;
            1000 + *next - 1
        };
        let Some(item) = plan_item(import, &lookup, row, position)? else {
            continue;
        };
        write_item(import, &records, &mut claimed, legacy, item).await?;
    }
    if import.full {
        remove_items(import, &records, &seen).await?;
    }
    Ok(())
}

/// What menu items are planned with: the site's words, UNA's membership
/// levels, and the menus and pages here.
struct ItemLookup<'a> {
    words: &'a Words<'a>,
    levels: &'a [i64],
    menus: &'a HashSet<String>,
    pages: &'a HashSet<String>,
}

/// What one of UNA's menu items becomes.
struct PlannedItem {
    menu: &'static str,
    /// Where in its menu the importer puts it.
    position: usize,
    link: LinkInput,
    labels: Vec<(String, String, String)>,
    source: String,
}

/// The item UNA's `row` is; `None` when it isn't brought.
fn plan_item(
    import: &mut Import<'_>,
    lookup: &ItemLookup<'_>,
    row: &MySqlRow,
    position: usize,
) -> anyhow::Result<Option<PlannedItem>> {
    let entity = Entity::MenuItem.name();
    let legacy = int(row, "id");
    let set = text(row, "set_name");
    let Some((_, menu)) = MENU_SETS
        .iter()
        .find(|(s, _)| *s == set)
        .filter(|(_, menu)| lookup.menus.contains(*menu))
    else {
        import.report.skip(entity, "no_menu");
        return Ok(None);
    };
    if int(row, "parent_id") != 0 {
        import.report.skip(entity, "nested_item");
        return Ok(None);
    }
    if !text(row, "visibility_custom").trim().is_empty() {
        import.report.skip(entity, "custom_visibility");
        return Ok(None);
    }
    let target = match target(import, lookup.pages, &text(row, "link")) {
        Ok(target) => target,
        Err(reason) => {
            import.report.skip(entity, reason);
            return Ok(None);
        }
    };
    let label = lookup.words.label(
        &text(row, "title"),
        format!("custom.una.menu_{legacy}"),
        100,
    );
    if label.text.is_empty() {
        import.report.skip(entity, "no_title");
        return Ok(None);
    }
    let raw_icon = text(row, "icon");
    if !raw_icon.trim().is_empty() && icon(&raw_icon).is_none() {
        import.report.note(entity, "icon_dropped");
    }
    if text(row, "target").trim() == "_blank" {
        import.report.note(entity, "new_window_not_held");
    }
    let (visible_to, narrowed) = roles(row, lookup.levels);
    if narrowed {
        import.report.note(entity, "visibility_narrowed");
    }
    let link = LinkInput {
        label: label.text.clone(),
        label_key: label.key.clone(),
        icon: icon(&raw_icon),
        target,
        visible_to,
        platforms: None,
        hidden_on: screens(column(row, "hidden_on").unwrap_or(0)),
        emphasis: Default::default(),
        enabled: column(row, "active").unwrap_or(1) != 0,
    };
    if layout::check_menu_item(&link).is_err() {
        import.report.skip(entity, "invalid_item");
        return Ok(None);
    }
    let labels: Vec<(String, String, String)> = label
        .key
        .iter()
        .flat_map(|key| {
            label
                .messages
                .iter()
                .map(|(l, m)| (l.clone(), key.clone(), m.clone()))
        })
        .collect();
    let source = digest(&json!({
        "menu": menu,
        "position": position,
        "link": link,
        "labels": labels,
    }))?;
    Ok(Some(PlannedItem {
        menu,
        position,
        link,
        labels,
        source,
    }))
}

/// Writes a menu item as planned, unless it is an admin's now or can't be.
async fn write_item(
    import: &mut Import<'_>,
    records: &HashMap<i64, (Id, Option<Written>)>,
    claimed: &mut HashSet<Id>,
    legacy: i64,
    item: PlannedItem,
) -> anyhow::Result<()> {
    let entity = Entity::MenuItem.name();
    let recorded = records.get(&legacy);
    let mut id = recorded.map_or_else(|| Entity::MenuItem.id(legacy, 0), |r| r.0);
    let mut tx = import.state.db().rw().begin().await?;
    let mut current = item_row(&mut tx, id).await?;
    // A save of the menu in Studio gave every item a new id.
    if let (Some((_, Some(written))), None) = (recorded, &current)
        && let Some((found, row)) = find_item(&mut tx, written, claimed).await?
    {
        id = found;
        current = Some(row);
        claimed.insert(found);
    }
    let found = Found {
        legacy,
        id,
        recorded,
        current: current.as_ref(),
    };
    let Some((mut tx, at)) = place_item(import, tx, &found, &item).await? else {
        return Ok(());
    };
    layout::insert_menu_item(&mut tx, id, item.menu, at, &item.link).await?;
    let before = recorded
        .and_then(|r| r.1.as_ref())
        .map(|w| w.labels.clone())
        .unwrap_or_default();
    let labels = write_labels(&mut tx, &item.labels, &before).await?;
    let Some(mut row) = item_row(&mut tx, id).await? else {
        anyhow::bail!("menu item {id} was written and isn't there");
    };
    // Written where the importer puts it: a place an admin chose is
    // told by differing from it.
    row["position"] = json!(item.position);
    remember(
        &mut tx,
        Entity::MenuItem,
        legacy,
        id,
        &Written {
            source: item.source,
            row,
            labels,
        },
    )
    .await?;
    tx.commit().await?;
    import.report.counts(entity).imported += 1;
    Ok(())
}

/// A menu item of UNA's and what una-rs has of it.
struct Found<'f> {
    legacy: i64,
    /// Its id here, a new one if a save gave it one.
    id: Id,
    recorded: Option<&'f (Id, Option<Written>)>,
    current: Option<&'f Value>,
}

/// Where to write the item, with the transaction to write it in; `None`
/// when it is left as it is.
async fn place_item<'t>(
    import: &mut Import<'_>,
    mut tx: sqlx::Transaction<'t, sqlx::Postgres>,
    found: &Found<'_>,
    item: &PlannedItem,
) -> anyhow::Result<Option<(sqlx::Transaction<'t, sqlx::Postgres>, usize)>> {
    let entity = Entity::MenuItem.name();
    let Found {
        legacy,
        id,
        recorded,
        current,
    } = *found;
    let position = item.position;
    let mut at = position;
    match (recorded, current) {
        (Some(_), None) => {
            import.report.skip(entity, "deleted_in_una_rs");
            return Ok(None);
        }
        (Some((_, written)), Some(row)) => {
            let Some(written) = written.as_ref().filter(|w| same_but_position(&w.row, row)) else {
                // An admin's now: it stands, as they left it.
                // Under its new id, if a save gave it one.
                if let Some((was, Some(written))) = recorded
                    && *was != id
                {
                    remember(&mut tx, Entity::MenuItem, legacy, id, written).await?;
                    tx.commit().await?;
                }
                import.report.counts(entity).imported += 1;
                import.report.note(entity, "changed_in_una_rs");
                return Ok(None);
            };
            // Moved here: it stays where the admin put it.
            if row["position"] != written.row["position"] {
                at = row["position"]
                    .as_i64()
                    .and_then(|p| usize::try_from(p).ok())
                    .unwrap_or(position);
            }
            if written.source == item.source {
                // As written, and as UNA has it; under its new id if
                // a save gave it one.
                if recorded.is_some_and(|r| r.0 != id) {
                    remember(&mut tx, Entity::MenuItem, legacy, id, written).await?;
                    tx.commit().await?;
                }
                import.report.counts(entity).imported += 1;
                return Ok(None);
            }
            sqlx::query!("DELETE FROM menu_items WHERE id = $1", id.get())
                .execute(&mut *tx)
                .await?;
        }
        (None, Some(_)) => {
            import.report.skip(entity, "id_taken");
            return Ok(None);
        }
        (None, None) => {
            let menu = item.menu;
            let held = sqlx::query_scalar!(
                r#"SELECT count(*) AS "n!" FROM menu_items WHERE menu = $1"#,
                menu
            )
            .fetch_one(&mut *tx)
            .await?;
            if usize::try_from(held).unwrap_or(usize::MAX) >= layout::MAX_ITEMS {
                import.report.skip(entity, "over_limit");
                return Ok(None);
            }
        }
    }
    Ok(Some((tx, at)))
}

/// On a full run, the items the importer wrote that UNA no longer has,
/// while they are as it wrote them.
async fn remove_items(
    import: &mut Import<'_>,
    records: &HashMap<i64, (Id, Option<Written>)>,
    seen: &HashSet<i64>,
) -> anyhow::Result<()> {
    let entity = Entity::MenuItem.name();
    let state = import.state;
    let claimed: HashSet<Id> = records.values().map(|r| r.0).collect();
    for (legacy, (id, written)) in records.iter().filter(|(l, _)| !seen.contains(l)) {
        let mut tx = state.db().rw().begin().await?;
        let (id, row) = match (item_row(&mut tx, *id).await?, written) {
            (None, Some(written)) => match find_item(&mut tx, written, &claimed).await? {
                Some((found, row)) => (found, Some(row)),
                None => (*id, None),
            },
            (row, _) => (*id, row),
        };
        match (row, written) {
            (Some(row), Some(written)) if same_but_position(&row, &written.row) => {
                sqlx::query!("DELETE FROM menu_items WHERE id = $1", id.get())
                    .execute(&mut *tx)
                    .await?;
                remove_labels(&mut tx, &written.labels).await?;
                import.report.counts(entity).removed += 1;
            }
            (Some(_), _) => import.report.note(entity, "kept_changed_in_una_rs"),
            (None, _) => {}
        }
        import
            .forget_in(&mut tx, Entity::MenuItem, &[*legacy])
            .await?;
        tx.commit().await?;
    }
    Ok(())
}

/// Runs a query of the source, `None` when the table or a column isn't
/// there (an older UNA, a module the site lacks).
async fn rows(import: &Import<'_>, sql: &'static str) -> anyhow::Result<Option<Vec<MySqlRow>>> {
    match sqlx::query(sql).fetch_all(&import.source).await {
        Ok(rows) => Ok(Some(rows)),
        Err(e) if missing(&e) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Counts what the site changed of UNA's own pages, menus and words, for
/// an admin to do again here (see the module's documentation). After the
/// pages and menus, whose words it leaves out.
pub(crate) async fn site_changes(import: &mut Import<'_>) -> anyhow::Result<()> {
    let ours = |module: &str| MODULES.contains(&module);
    if let Some(pages) = rows(import, "SELECT object, module FROM sys_objects_page").await? {
        let mut modules: HashMap<String, String> = HashMap::new();
        for page in &pages {
            let module = text(page, "module");
            if module != "custom" && !ours(&module) {
                *import
                    .report
                    .site_changes
                    .module_pages
                    .entry(module.clone())
                    .or_default() += 1;
            }
            modules.insert(text(page, "object"), module);
        }
        if let Some(blocks) = rows(
            import,
            "SELECT object, deletable, active FROM sys_pages_blocks",
        )
        .await?
        {
            let changes = &mut import.report.site_changes;
            for block in &blocks {
                // Blocks of the site's pages are brought with them, and
                // those of pages of modules una-rs lacks go with the pages.
                let Some(module) = modules.get(&text(block, "object")) else {
                    continue;
                };
                if !ours(module) {
                    continue;
                }
                if int(block, "deletable") != 0 {
                    changes.stock_page_blocks_added += 1;
                } else if int(block, "active") == 0 {
                    changes.stock_page_blocks_off += 1;
                }
            }
        }
    }
    if let Some(items) = rows(
        import,
        "SELECT set_name, module, active FROM sys_menu_items WHERE module <> 'custom'",
    )
    .await?
    {
        import.report.site_changes.stock_menu_items_off = items
            .iter()
            .filter(|i| MENU_SETS.iter().any(|(set, _)| *set == text(i, "set_name")))
            .filter(|i| int(i, "active") == 0)
            .count() as u64;
    }
    let Some(custom) = rows(
        import,
        "SELECT k.`Key` AS k FROM sys_localization_keys k
         JOIN sys_localization_categories c ON c.ID = k.IDCategory
         WHERE c.Name = 'Custom' AND EXISTS (SELECT 1 FROM sys_localization_strings s WHERE s.IDKey = k.ID)",
    )
    .await?
    else {
        return Ok(());
    };
    // Words something else brings, or counts: the email templates' are
    // the notification settings step's, the profile forms' the fields'.
    let mut used: HashSet<String> = import.layout_keys.clone();
    for (sql, columns) in [
        (
            "SELECT * FROM sys_email_templates",
            &["Subject", "Body"][..],
        ),
        (
            "SELECT * FROM sys_form_inputs",
            &["caption", "caption_system", "info"][..],
        ),
        ("SELECT * FROM sys_form_pre_values", &["LKey", "LKey2"][..]),
    ] {
        for row in rows(import, sql).await?.unwrap_or_default() {
            used.extend(columns.iter().map(|c| text(&row, c)));
        }
    }
    import.report.site_changes.custom_strings = custom
        .iter()
        .map(|r| text(r, "k"))
        .filter(|k| !used.contains(k))
        .count() as u64;
    Ok(())
}
