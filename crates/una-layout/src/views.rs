//! Pages in the change stream (docs/sync-design.md, section 2, "Views"): a
//! client keeps the layout page of an item, a profile or a group as
//! `GET /layout/resolve` answered it, and holds it as a `page` named by
//! what it is about. Checking it resolves that page again, as the viewer,
//! for the web: the same answer the client would get, its `version` the
//! one the answer carries. A page whose item or profile is gone, or which
//! the viewer may no longer see (the page's own block refuses them), is a
//! tombstone.

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde_json::Value;
use una_core::{Id, Result};
use una_kernel::AppState;
use una_realtime::{SyncSources, ViewSync};

/// The type of a page in the stream.
pub const PAGE: &str = "page";

/// Where each id's page is: an item's (its kind's page, `/posts/{id}`) or a profile's (its type's, `/people/{id}`, a
/// group's `/groups/{id}`), resolved for the web.
fn paths<'a>(
    state: &'a AppState,
    _profile: Id,
    ids: &'a [Id],
) -> BoxFuture<'a, Result<HashMap<Id, String>>> {
    Box::pin(async move {
        let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
        let items = sqlx::query!(
            r#"SELECT id AS "id: Id", kind FROM content WHERE id = ANY($1)"#,
            &raw,
        )
        .fetch_all(state.db().rw())
        .await?;
        let mut found: HashMap<Id, String> = HashMap::new();
        let routes = state.ext::<una_social::kind::Paths>();
        for item in items {
            if let Some(path) = routes.item(&item.kind, item.id) {
                found.insert(item.id, path);
            }
        }
        let rest: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|id| !found.contains_key(id))
            .collect();
        if !rest.is_empty() {
            let types = state.profile_types();
            for p in una_identity::load_profiles_by_ids(state, &rest).await? {
                if p.status == una_identity::ProfileStatus::Deleted {
                    continue;
                }
                if let Some(ty) = types.of_kind(p.kind.as_str()) {
                    found.insert(p.id, ty.path(p.id));
                }
            }
        }
        Ok(found
            .into_iter()
            .map(|(id, path)| {
                let query: String = form_urlencoded::Serializer::new(String::new())
                    .append_pair("platform", "web")
                    .append_pair("path", &path)
                    .finish();
                (id, format!("/api/v1/layout/resolve?{query}"))
            })
            .collect())
    })
}

/// Whether the page about `id` refuses the viewer all the same: a block whose endpoint is that item's, profile's or
/// group's own (`/api/v1/feed-posts/{id}`, `/api/v1/profiles/{id}`) answered it `403`, `404` or `410`.
fn refused(id: Id, page: &Value) -> bool {
    let own = format!("/{id}");
    page["cells"].as_array().into_iter().flatten().any(|cell| {
        cell["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|block| {
                let endpoint = block["endpoint"].as_str().unwrap_or_default();
                let path = endpoint.split('?').next().unwrap_or_default();
                path.ends_with(&own)
                    && matches!(block["error"]["status"].as_u64(), Some(403 | 404 | 410))
            })
    })
}

/// Where the site runs the realtime module: a site without it has no change stream.
pub(crate) fn install(state: &AppState) {
    let Some(sources) = state.try_ext::<SyncSources>() else {
        return;
    };
    sources.install(Arc::new(ViewSync {
        name: "pages",
        types: &[PAGE],
        paths,
        refused: Some(refused),
    }));
    // A profile's header shows its connections, which the graph module declares.
    sources.install(Arc::new(una_graph::connections_view()));
    // A member's own views of the sections' lists, named by the profile.
    sources.install(Arc::new(ViewSync {
        name: "saved_views",
        types: &[crate::saved::SAVED_VIEWS],
        paths: crate::saved::paths,
        refused: None,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_whose_own_block_refuses_the_viewer_is_gone() {
        let id = Id::from_raw(12);
        let page = |endpoint: &str, status: u64| {
            serde_json::json!({ "cells": [{ "blocks": [
                { "endpoint": "/api/v1/content/12/comments?limit=20", "error": { "status": 404 } },
                { "endpoint": endpoint, "error": { "status": status } },
            ]}]})
        };
        assert!(refused(id, &page("/api/v1/feed-posts/12", 404)));
        assert!(refused(id, &page("/api/v1/groups/12", 403)));
        assert!(
            !refused(id, &page("/api/v1/feed-posts/12", 500)),
            "a server's trouble isn't a refusal"
        );
        assert!(
            !refused(id, &page("/api/v1/feed-posts/123", 404)),
            "another item"
        );
        assert!(!refused(
            id,
            &serde_json::json!({ "cells": [{ "blocks": [{ "endpoint": "/api/v1/profiles/12", "data": {} }] }] })
        ));
    }
}
