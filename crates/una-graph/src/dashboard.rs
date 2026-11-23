//! This module's tiles on the member dashboard (`una_identity::dashboard`).

use std::sync::Arc;

use futures::future::BoxFuture;
use una_core::{Id, Result};
use una_identity::{DashboardSource, DashboardSources, DashboardTile};
use una_kernel::{AppState, Registrar};

struct Tiles;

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
            // The lists' own pages, under the profile's (`/people/{id}/friends`).
            let kind = una_identity::load_profiles_by_ids(state, &[profile])
                .await?
                .first()
                .map_or("person", |p| p.kind.as_str());
            let types = state.profile_types();
            Ok(vec![
                DashboardTile {
                    key: "friends".into(),
                    title_key: "dashboard.friends".into(),
                    icon: "users-round".into(),
                    path: types.section_path(kind, profile, "friends"),
                    count: friends,
                },
                DashboardTile {
                    key: "followers".into(),
                    title_key: "dashboard.followers".into(),
                    icon: "rss".into(),
                    path: types.section_path(kind, profile, "followers"),
                    count: followers,
                },
            ])
        })
    }
}

pub(crate) fn install(r: &mut Registrar<'_>) {
    r.install(|state: AppState| async move {
        state.ext::<DashboardSources>().install(Arc::new(Tiles));
        Ok(())
    });
}
