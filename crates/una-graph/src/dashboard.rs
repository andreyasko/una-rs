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
        "graph"
    }

    fn tiles<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
    ) -> BoxFuture<'a, Result<Vec<DashboardTile>>> {
        Box::pin(async move {
            let friends = sqlx::query_scalar!(
                r#"SELECT count(*) AS "count!" FROM friendships WHERE a_id = $1 OR b_id = $1"#,
                profile.get(),
            )
            .fetch_one(state.db().ro())
            .await?;
            let followers = sqlx::query_scalar!(
                r#"SELECT count(*) AS "count!" FROM follows WHERE followee_id = $1"#,
                profile.get(),
            )
            .fetch_one(state.db().ro())
            .await?;
            Ok(vec![
                DashboardTile {
                    key: "friends".into(),
                    title_key: "dashboard.friends".into(),
                    icon: "users-round".into(),
                    path: format!("/profiles/{profile}"),
                    count: friends,
                },
                DashboardTile {
                    key: "followers".into(),
                    title_key: "dashboard.followers".into(),
                    icon: "user-plus".into(),
                    path: format!("/profiles/{profile}"),
                    count: followers,
                },
            ])
        })
    }
}

pub(crate) fn install(r: &mut Registrar<'_>) {
    r.extension(|state: AppState| async move {
        state.ext::<DashboardSources>().install(Arc::new(Tiles));
        Ok(DashboardInstalled)
    });
}
