//! Search: full-text over content the viewer may see, and profile lookup
//! by name or handle. Documents are written by `una_social::index_text`.
//! A search page takes the words from its URL (`/search?q=…`) into the
//! `search.content` and `search.profiles` blocks.

use std::collections::HashMap;

use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_content::{Card, Cards, ViewerCtx, push_visible};
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{ImagePath, MaybeViewer, Profile, ProfileKind, ProfileStatus};
use una_kernel::http::{ApiResult, Json, Query};
use una_kernel::{AppState, BlockSpec, Manifest, Module, Registrar};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

const MAX_PROFILES: i64 = 20;

pub struct SearchModule;

impl Module for SearchModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "search",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.block(BlockSpec::new::<ContentBlock>(
            "search.content",
            "Content matching the words, newest first.",
            "/search/content",
            true,
        ));
        r.block(BlockSpec::new::<ProfilesBlock>(
            "search.profiles",
            "People and organizations whose name or handle match the words.",
            "/search/profiles",
            false,
        ));
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(search_content))
                .routes(routes!(search_profiles)),
        );
    }
}

/// The words to find, or `None` when there are none: no words find
/// nothing, so a search page without them shows empty lists.
fn query_text(q: Option<&str>) -> Result<Option<String>, Error> {
    let q = q.unwrap_or_default().trim();
    if q.is_empty() {
        Ok(None)
    } else if (2..=200).contains(&q.chars().count()) {
        Ok(Some(q.to_owned()))
    } else {
        Err(Error::invalid(
            "q",
            "invalid_length",
            "Search for 2 to 200 characters.",
        ))
    }
}

/// Parameters of the content search block. A page passes its URL's `q`.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ContentBlock {
    pub q: Option<String>,
    pub kind: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the profile search block. A page passes its URL's `q`.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfilesBlock {
    pub q: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ContentQuery {
    /// Words to find. Supports quotes, `or` and `-word`. Without words
    /// nothing is found.
    pub q: Option<String>,
    /// Only this kind, for example `post` or `discussion`.
    pub kind: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// A found item, as a feed shows it.
#[derive(Debug, Serialize, ToSchema)]
pub struct Hit {
    pub id: Id,
    /// `post`, `discussion`, `feed_post`, …
    pub kind: String,
    /// Absent for anonymous items, except to their author and staff.
    pub author: Option<Profile>,
    pub card: Card,
    pub published_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Content matching the words that the viewer may see, newest first, with
/// each item's card and author.
#[utoipa::path(get, path = "/search/content", tag = "search", operation_id = "searchContent", security((), ("session" = []), ("bearer" = [])), params(ContentQuery), responses((status = 200, body = Page<Hit>)))]
async fn search_content(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ContentQuery>,
) -> ApiResult<Json<Page<Hit>>> {
    let q = query_text(query.q.as_deref())?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    let Some(q) = q else {
        return Ok(Json(Page {
            items: Vec::new(),
            next_cursor: None,
        }));
    };
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let mut sql = QueryBuilder::new(
        "SELECT c.id, c.kind, c.author_id, c.anonymous, c.published_at
         FROM content_search s JOIN content c ON c.id = s.content_id
         WHERE s.document @@ websearch_to_tsquery('simple', ",
    );
    sql.push_bind(q).push(") AND c.kind <> 'comment' AND ");
    push_visible(&mut sql, "c", &ctx);
    if let Some(kind) = query.kind {
        sql.push(" AND c.kind = ").push_bind(kind);
    }
    if let Some(Cursor(last)) = after {
        sql.push(" AND c.id < ").push_bind(last.get());
    }
    sql.push(" ORDER BY c.id DESC LIMIT ")
        .push_bind(request.fetch_limit());
    let rows: Vec<HitRow> = sql
        .build_query_as()
        .fetch_all(state.db().ro())
        .await
        .map_err(Error::from)?;
    let hits = hits(&state, &ctx, rows).await?;
    Ok(Json(Page::from_overfetch(
        hits,
        request.limit(),
        |h: &Hit| Cursor(h.id),
    )))
}

#[derive(sqlx::FromRow)]
struct HitRow {
    id: Id,
    kind: String,
    author_id: Id,
    anonymous: bool,
    published_at: Option<DateTime<Utc>>,
}

/// Hits for `rows`, in order: cards one query per kind and authors one
/// query, both kept in memory.
async fn hits(state: &AppState, ctx: &ViewerCtx, rows: Vec<HitRow>) -> una_core::Result<Vec<Hit>> {
    let items: Vec<(Id, String)> = rows.iter().map(|r| (r.id, r.kind.clone())).collect();
    let mut authors: Vec<Id> = rows.iter().map(|r| r.author_id).collect();
    authors.sort_unstable();
    authors.dedup();
    let sources = state.ext::<Cards>();
    let (mut cards, profiles) = futures::try_join!(
        sources.load(state, &items),
        una_identity::load_profiles_by_ids(state, &authors),
    )?;
    let profiles: HashMap<Id, Profile> = profiles.into_iter().map(|p| (p.id, p)).collect();
    Ok(rows
        .into_iter()
        .map(|r| {
            let shown = !r.anonymous || ctx.owns(r.author_id) || ctx.staff;
            Hit {
                id: r.id,
                author: shown.then(|| profiles.get(&r.author_id).cloned()).flatten(),
                card: cards.remove(&r.id).unwrap_or_default(),
                published_at: r.published_at,
                kind: r.kind,
            }
        })
        .collect())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProfileQuery {
    /// Part of a display name or the start of a handle. Without it nothing
    /// is found.
    pub q: Option<String>,
}

/// Up to 20 active people and organizations whose name or handle best
/// match, leaving out profiles blocked either way.
#[utoipa::path(get, path = "/search/profiles", tag = "search", operation_id = "searchProfiles", security((), ("session" = []), ("bearer" = [])), params(ProfileQuery), responses((status = 200, body = Vec<Profile>)))]
async fn search_profiles(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ProfileQuery>,
) -> ApiResult<Json<Vec<Profile>>> {
    let Some(q) = query_text(query.q.as_deref())? else {
        return Ok(Json(Vec::new()));
    };
    let pattern = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let acting = viewer.0.as_ref().and_then(|v| v.profile_id).map(Id::get);
    let profiles = sqlx::query_as!(
        Profile,
        r#"SELECT p.id AS "id: Id", p.account_id AS "account_id: Id", p.kind AS "kind: ProfileKind",
                  p.handle::text AS handle, p.display_name, p.about, p.status AS "status: ProfileStatus",
                  p.avatar_media_id AS "avatar: ImagePath", p.cover_media_id AS "cover: ImagePath", p.created_at,
                  p.featured_at IS NOT NULL AS "featured!"
           FROM profiles p
           WHERE p.status = 'active' AND p.kind <> 'group'
             AND (p.display_name ILIKE '%' || $1 || '%' OR p.handle::text ILIKE $1 || '%' OR p.display_name % $2)
             AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = p.id AND b.blocked_id = $3)
                                                    OR (b.blocker_id = $3 AND b.blocked_id = p.id))
           ORDER BY (p.handle::text = lower($2)) DESC, similarity(p.display_name, $2) DESC, p.id
           LIMIT $4"#,
        pattern,
        q,
        acting,
        MAX_PROFILES,
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    Ok(Json(profiles))
}
