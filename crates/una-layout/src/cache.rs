//! Pages and their blocks in memory, and guests' resolved pages for a few
//! seconds. Pages change rarely (Studio edits them) and every request needs
//! them; guests all see the same page, so answering them from memory costs
//! nothing and carries nothing personal. Changes to pages, blocks or menus
//! notify every node (a trigger in the database), which reloads.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use axum::body::Bytes;
use una_core::Id;
use una_db::Db;

use crate::model::Layout;

#[derive(Clone)]
pub(crate) struct PageRow {
    pub(crate) id: Id,
    pub(crate) uri: String,
    pub(crate) layout: Layout,
    pub(crate) title: String,
    pub(crate) title_key: Option<String>,
    pub(crate) visible_to: Option<Vec<String>>,
    pub(crate) submenu: Option<String>,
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
}

/// Guest pages kept at most; past it the oldest half goes.
const MAX_GUEST_PAGES: usize = 2_000;

#[derive(Default)]
pub(crate) struct LayoutCache {
    pages: ArcSwap<Vec<PageRow>>,
    blocks: ArcSwap<HashMap<Id, Vec<BlockRow>>>,
    guests: Mutex<HashMap<String, (Instant, Bytes)>>,
}

impl LayoutCache {
    pub(crate) async fn reload(&self, db: &Db) -> anyhow::Result<()> {
        let pages = sqlx::query!(
            r#"SELECT id AS "id: Id", uri, layout AS "layout: Layout", title, title_key, visible_to, submenu, design FROM pages"#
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
            submenu: p.submenu,
            design: crate::model::PageDesign::from_stored(p.design),
        })
        .collect::<Vec<_>>();
        let rows = sqlx::query!(
            r#"SELECT page_id AS "page_id: Id", id AS "id: Id", cell, kind, params, title, title_key,
                      description, description_key, icon, header_icon, visible_to, platforms, design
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
            });
        }
        self.pages.store(Arc::new(pages));
        self.blocks.store(Arc::new(blocks));
        self.clear_guests();
        Ok(())
    }

    pub(crate) fn pages(&self) -> Arc<Vec<PageRow>> {
        self.pages.load_full()
    }

    pub(crate) fn blocks(&self, page: Id) -> Vec<BlockRow> {
        self.blocks.load().get(&page).cloned().unwrap_or_default()
    }

    pub(crate) fn guest_page(&self, key: &str, ttl: Duration) -> Option<Bytes> {
        let guests = self.guests.lock().unwrap_or_else(|e| e.into_inner());
        guests
            .get(key)
            .filter(|(at, _)| at.elapsed() < ttl)
            .map(|(_, body)| body.clone())
    }

    pub(crate) fn keep_guest_page(&self, key: String, body: Bytes) {
        let mut guests = self.guests.lock().unwrap_or_else(|e| e.into_inner());
        if guests.len() >= MAX_GUEST_PAGES {
            let mut ages: Vec<Instant> = guests.values().map(|(at, _)| *at).collect();
            ages.sort_unstable();
            let cutoff = ages[ages.len() / 2];
            guests.retain(|_, (at, _)| *at > cutoff);
        }
        guests.insert(key, (Instant::now(), body));
    }

    pub(crate) fn clear_guests(&self) {
        self.guests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}
