//! Pages, their blocks and the menus in memory, and guests' resolved pages
//! for a few seconds. Pages and menus change rarely (Studio edits them) and
//! every request needs them; guests all see the same page, so answering
//! them from memory costs nothing and carries nothing personal. Changes to
//! pages, blocks or menus notify every node (a trigger in the database),
//! which reloads.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use axum::body::Bytes;
use una_core::Id;
use una_db::Db;
use una_identity::row_actions::MenuAction;
use una_kernel::AppState;

use crate::model::{
    HeaderDesign, Layout, MenuItemEmphasis, MenuKind, SectionLayout, Target, unpack_section_design,
};

#[derive(Clone)]
pub(crate) struct PageSectionRow {
    pub(crate) title: String,
    pub(crate) title_key: Option<String>,
    pub(crate) icon: Option<String>,
    pub(crate) submenu: Option<String>,
    pub(crate) actions_menu: Option<String>,
    pub(crate) cover_media_id: Option<Id>,
    pub(crate) design: HeaderDesign,
    pub(crate) layout: Option<SectionLayout>,
}

#[derive(Clone)]
pub(crate) struct PageRow {
    pub(crate) id: Id,
    pub(crate) uri: String,
    pub(crate) layout: Layout,
    pub(crate) title: String,
    pub(crate) title_key: Option<String>,
    pub(crate) visible_to: Option<Vec<String>>,
    pub(crate) section: Option<String>,
    pub(crate) submenu: Option<String>,
    pub(crate) actions_menu: Option<String>,
    pub(crate) icon: Option<String>,
    pub(crate) cover_media_id: Option<Id>,
    pub(crate) design: crate::model::PageDesign,
}

#[derive(Clone)]
pub(crate) struct BlockRow {
    pub(crate) id: Id,
    pub(crate) cell: String,
    pub(crate) kind: String,
    pub(crate) params: serde_json::Value,
    pub(crate) title: String,
    pub(crate) title_key: Option<String>,
    pub(crate) header: crate::model::BlockHeader,
    pub(crate) visible_to: Option<Vec<String>>,
    pub(crate) platforms: Option<Vec<String>>,
    pub(crate) design: crate::model::BlockDesign,
    /// The page's query string may replace its own settings.
    pub(crate) url_overrides: bool,
}

/// A menu item as stored, enabled ones only: each viewer's menu is made
/// from these with its roles and platform applied.
#[derive(Clone)]
pub(crate) struct MenuItemRow {
    pub(crate) id: Id,
    pub(crate) parent_id: Option<Id>,
    pub(crate) label: String,
    pub(crate) label_key: Option<String>,
    pub(crate) icon: Option<String>,
    pub(crate) target: serde_json::Value,
    pub(crate) visible_to: Option<Vec<String>>,
    pub(crate) platforms: Option<Vec<String>>,
    pub(crate) hidden_on: Vec<String>,
    pub(crate) emphasis: MenuItemEmphasis,
}

/// Reads the pages, blocks and menus again, and hands the action menus to
/// the lists that use them (`una_identity::row_actions`).
pub(crate) async fn reload(state: &AppState) -> anyhow::Result<()> {
    let cache = state.ext::<LayoutCache>();
    cache.reload(state.db()).await?;
    state
        .ext::<una_identity::RowActions>()
        .configure(cache.action_menus());
    Ok(())
}

/// Guest pages kept at most; past it the oldest half goes.
const MAX_GUEST_PAGES: usize = 2_000;

/// The change that says guests' pages may show what they no longer may
/// see: a trigger on `profiles` sends it when a `visible_to` changes.
pub(crate) const GUEST_PAGES_STALE: &str = "layout.guests";

#[derive(Default)]
pub(crate) struct LayoutCache {
    pages: ArcSwap<Vec<PageRow>>,
    sections: ArcSwap<HashMap<String, PageSectionRow>>,
    blocks: ArcSwap<HashMap<Id, Vec<BlockRow>>>,
    /// Every menu by name, empty ones included, with its enabled items in
    /// order.
    menus: ArcSwap<HashMap<String, Vec<MenuItemRow>>>,
    /// What each menu holds.
    kinds: ArcSwap<HashMap<String, MenuKind>>,
    guests: Mutex<Guests>,
}

/// Guests' pages by key, and how many times they were all dropped: a page
/// resolved before a drop isn't kept after it.
#[derive(Default)]
struct Guests {
    pages: HashMap<String, (Instant, Bytes)>,
    dropped: u64,
}

impl LayoutCache {
    async fn load_page_sections(db: &Db) -> anyhow::Result<HashMap<String, PageSectionRow>> {
        let rows = sqlx::query!(
            r#"SELECT name, title, title_key, icon, submenu, actions_menu,
                      cover_media_id AS "cover_media_id: Id", design
               FROM page_sections"#
        )
        .fetch_all(db.rw())
        .await?;
        Ok(rows
            .into_iter()
            .map(|s| {
                let (design, layout) = unpack_section_design(s.design);
                (
                    s.name.clone(),
                    PageSectionRow {
                        title: s.title,
                        title_key: s.title_key,
                        icon: s.icon,
                        submenu: s.submenu,
                        actions_menu: s.actions_menu,
                        cover_media_id: s.cover_media_id,
                        design,
                        layout,
                    },
                )
            })
            .collect())
    }

    pub(crate) async fn reload(&self, db: &Db) -> anyhow::Result<()> {
        let sections = Self::load_page_sections(db).await?;
        let pages = sqlx::query!(
            r#"SELECT id AS "id: Id", uri, layout AS "layout: Layout", title, title_key, visible_to,
                      section, submenu, actions_menu, icon, cover_media_id AS "cover_media_id: Id", design
               FROM pages"#
        )
        .fetch_all(db.rw())
        .await?
        .into_iter()
        .map(|p| PageRow {
            id: p.id,
            uri: p.uri,
            layout: p.layout,
            title: p.title,
            title_key: p.title_key,
            visible_to: p.visible_to,
            section: p.section,
            submenu: p.submenu,
            actions_menu: p.actions_menu,
            icon: p.icon,
            cover_media_id: p.cover_media_id,
            design: crate::model::PageDesign::from_stored(p.design),
        })
        .collect::<Vec<_>>();
        let rows = sqlx::query!(
            r#"SELECT page_id AS "page_id: Id", id AS "id: Id", cell, kind, params, title, title_key,
                      description, description_key, icon, header_icon, visible_to, platforms, design,
                      url_overrides
               FROM page_blocks WHERE enabled ORDER BY page_id, cell, position"#
        )
        .fetch_all(db.rw())
        .await?;
        let mut blocks: HashMap<Id, Vec<BlockRow>> = HashMap::new();
        for r in rows {
            blocks.entry(r.page_id).or_default().push(BlockRow {
                id: r.id,
                cell: r.cell,
                kind: r.kind,
                params: r.params,
                title: r.title,
                title_key: r.title_key,
                header: crate::model::BlockHeader {
                    description: r.description,
                    description_key: r.description_key,
                    icon: r.icon,
                    header_icon: r.header_icon,
                },
                visible_to: r.visible_to,
                platforms: r.platforms,
                design: crate::model::BlockDesign::from_stored(r.design),
                url_overrides: r.url_overrides,
            });
        }
        let named = sqlx::query!("SELECT name, kind FROM menus")
            .fetch_all(db.rw())
            .await?;
        let kinds: HashMap<String, MenuKind> = named
            .iter()
            .map(|m| (m.name.clone(), MenuKind::from_stored(&m.kind)))
            .collect();
        let mut menus: HashMap<String, Vec<MenuItemRow>> =
            named.into_iter().map(|m| (m.name, Vec::new())).collect();
        let items = sqlx::query!(
            r#"SELECT menu, id AS "id: Id", parent_id AS "parent_id: Id", label, label_key, icon, target,
                      visible_to, platforms, hidden_on, emphasis
               FROM menu_items WHERE enabled ORDER BY menu, position, id"#
        )
        .fetch_all(db.rw())
        .await?;
        for r in items {
            menus.entry(r.menu).or_default().push(MenuItemRow {
                id: r.id,
                parent_id: r.parent_id,
                label: r.label,
                label_key: r.label_key,
                icon: r.icon,
                target: r.target,
                visible_to: r.visible_to,
                platforms: r.platforms,
                hidden_on: r.hidden_on,
                emphasis: MenuItemEmphasis::from_stored(&r.emphasis),
            });
        }
        self.pages.store(Arc::new(pages));
        self.sections.store(Arc::new(sections));
        self.blocks.store(Arc::new(blocks));
        self.menus.store(Arc::new(menus));
        self.kinds.store(Arc::new(kinds));
        self.clear_guests();
        Ok(())
    }

    /// The action menus' enabled actions in order, by menu.
    pub(crate) fn action_menus(&self) -> HashMap<String, Vec<MenuAction>> {
        let kinds = self.kinds.load();
        self.menus
            .load()
            .iter()
            .filter(|(name, _)| kinds.get(*name) == Some(&MenuKind::Actions))
            .map(|(name, items)| {
                let actions = items
                    .iter()
                    .filter(|i| i.parent_id.is_none())
                    .filter_map(|i| match serde_json::from_value(i.target.clone()) {
                        Ok(Target::RowAction { action }) => Some(MenuAction {
                            action,
                            visible_to: i.visible_to.clone(),
                        }),
                        _ => None,
                    })
                    .collect();
                (name.clone(), actions)
            })
            .collect()
    }

    pub(crate) fn pages(&self) -> Arc<Vec<PageRow>> {
        self.pages.load_full()
    }

    pub(crate) fn page_section(&self, name: &str) -> Option<PageSectionRow> {
        self.sections.load().get(name).cloned()
    }

    /// The cover a page has: its own, or else its section's.
    pub(crate) fn cover(&self, page: &PageRow) -> Option<Id> {
        page.cover_media_id.or_else(|| {
            self.sections
                .load()
                .get(page.section.as_deref()?)?
                .cover_media_id
        })
    }

    pub(crate) fn blocks(&self, page: Id) -> Vec<BlockRow> {
        self.blocks.load().get(&page).cloned().unwrap_or_default()
    }

    /// A menu's enabled items in order; `None` when there is no such menu.
    pub(crate) fn menu(&self, name: &str) -> Option<Vec<MenuItemRow>> {
        self.menus.load().get(name).cloned()
    }

    pub(crate) fn guest_page(&self, key: &str, ttl: Duration) -> Option<Bytes> {
        let guests = self.guests.lock().unwrap_or_else(|e| e.into_inner());
        guests
            .pages
            .get(key)
            .filter(|(at, _)| at.elapsed() < ttl)
            .map(|(_, body)| body.clone())
    }

    /// What to hand [`LayoutCache::keep_guest_page`] with a page resolved
    /// from here on.
    pub(crate) fn guest_pages_as_of(&self) -> u64 {
        self.guests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dropped
    }

    /// Keeps a guest's page, unless the pages were dropped since `as_of`,
    /// when it was started: it may hold what the drop was about.
    pub(crate) fn keep_guest_page(&self, key: String, body: Bytes, as_of: u64) {
        let mut guests = self.guests.lock().unwrap_or_else(|e| e.into_inner());
        if guests.dropped != as_of {
            return;
        }
        if guests.pages.len() >= MAX_GUEST_PAGES {
            let mut ages: Vec<Instant> = guests.pages.values().map(|(at, _)| *at).collect();
            ages.sort_unstable();
            let cutoff = ages[ages.len() / 2];
            guests.pages.retain(|_, (at, _)| *at > cutoff);
        }
        guests.pages.insert(key, (Instant::now(), body));
    }

    pub(crate) fn clear_guests(&self) {
        let mut guests = self.guests.lock().unwrap_or_else(|e| e.into_inner());
        guests.pages.clear();
        guests.dropped += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page that was being resolved when the guests' pages were dropped
    /// isn't kept: it may show what the drop was for.
    #[test]
    fn a_page_resolved_before_a_drop_is_not_kept() {
        let cache = LayoutCache::default();
        let ttl = Duration::from_mins(1);
        let started = cache.guest_pages_as_of();
        cache.keep_guest_page("a".into(), Bytes::from_static(b"1"), started);
        assert!(cache.guest_page("a", ttl).is_some());

        let racing = cache.guest_pages_as_of();
        cache.clear_guests();
        assert!(cache.guest_page("a", ttl).is_none());
        cache.keep_guest_page("a".into(), Bytes::from_static(b"old"), racing);
        assert!(cache.guest_page("a", ttl).is_none());

        cache.keep_guest_page(
            "a".into(),
            Bytes::from_static(b"new"),
            cache.guest_pages_as_of(),
        );
        assert_eq!(cache.guest_page("a", ttl).as_deref(), Some(&b"new"[..]));
    }
}
