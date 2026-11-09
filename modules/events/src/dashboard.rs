//! This module's tiles on the member dashboard (`una_identity::dashboard`).

use std::sync::Arc;

use futures::future::BoxFuture;
use una_core::{Id, Result};
use una_identity::{DashboardSource, DashboardSources, DashboardTile};
use una_kernel::{AppState, Registrar};

struct Tiles;

/// Marks the tiles installed (an extension per module).
pub(crate) struct DashboardInstalled;

impl DashboardSource for Tiles {
    fn module(&self) -> &'static str {
        "events"
    }

    fn tiles<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
    ) -> BoxFuture<'a, Result<Vec<DashboardTile>>> {
        Box::pin(async move {
            let count = sqlx::query_scalar!(
                r#"SELECT count(*) AS "count!" FROM event_attendees WHERE profile_id = $1 AND status = 'going'"#,
                profile.get(),
            )
            .fetch_one(state.db().ro())
            .await?;
            Ok(vec![DashboardTile {
                key: "bx_events".into(),
                title_key: "dashboard.events".into(),
                icon: "calendar".into(),
                path: "/events".into(),
                count,
            }])
        })
    }
}

pub(crate) fn install(r: &mut Registrar<'_>) {
    r.extension(|state: AppState| async move {
        state.ext::<DashboardSources>().install(Arc::new(Tiles));
        Ok(DashboardInstalled)
    });
}
