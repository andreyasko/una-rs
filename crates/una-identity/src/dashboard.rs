//! The member dashboard's tiles, as UNA's account dashboard
//! (`TemplDashboardServices::serviceGetStatBlock`): each module that has
//! something of the viewer's to count (friends, followers, posts, groups ...)
//! installs a [`DashboardSource`], and `GET /me/dashboard` asks each enabled
//! one once. A tile's `key` is UNA's for the same count, so clients built for
//! UNA's block (NEO's `dashboard_stat`) read it as they read UNA's.

use std::sync::{Arc, RwLock};

use axum::extract::State;
use futures::future::BoxFuture;
use serde::Serialize;
use una_core::{Id, Result};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Ext, Json, Problem};
use utoipa::ToSchema;

use crate::viewer::Viewer;

/// One count on the dashboard.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DashboardTile {
    /// UNA's key for it: `friends`, `followers`, `bx_posts`, `bx_groups`, `bx_forum`, `bx_events`.
    pub key: String,
    /// The catalog key of its title.
    pub title_key: String,
    /// A Lucide icon name.
    pub icon: String,
    /// Where it leads.
    pub path: String,
    pub count: i64,
}

/// What a module counts for the viewer's dashboard. One query a tile.
pub trait DashboardSource: Send + Sync + 'static {
    /// The module the tiles belong to; its tiles show only while it's enabled.
    fn module(&self) -> &'static str;
    /// The tiles for the profile the viewer acts as.
    fn tiles<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
    ) -> BoxFuture<'a, Result<Vec<DashboardTile>>>;
}

/// The installed sources, in the order modules registered.
#[derive(Default)]
pub struct DashboardSources(RwLock<Vec<Arc<dyn DashboardSource>>>);

impl DashboardSources {
    pub fn install(&self, source: Arc<dyn DashboardSource>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(source);
    }

    fn all(&self) -> Vec<Arc<dyn DashboardSource>> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The viewer's dashboard: a tile for each count the enabled modules keep.
#[utoipa::path(
    get,
    path = "/me/dashboard",
    tag = "account",
    operation_id = "getMyDashboard",
    responses(
        (status = 200, body = Vec<DashboardTile>),
        (status = 401, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn dashboard(
    State(state): State<AppState>,
    Ext(dashboard_sources): Ext<DashboardSources>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<DashboardTile>>> {
    let Some(profile) = viewer.profile_id else {
        return Ok(Json(Vec::new()));
    };
    let mut tiles = Vec::new();
    for source in dashboard_sources.all() {
        if state.modules().is_enabled(source.module()) {
            tiles.extend(source.tiles(&state, profile).await?);
        }
    }
    Ok(Json(tiles))
}
