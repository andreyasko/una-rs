//! Search: full-text over content the viewer may see, and profile lookup
//! by name or handle. Documents are written by `una_social::index_text`.

use axum::extract::State;
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_content::{ViewerCtx, push_visible};
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{ImagePath, MaybeViewer, Profile, ProfileKind, ProfileStatus};
use una_kernel::http::{ApiResult, Json, Query};
use una_kernel::{AppState, Manifest, Module, Registrar};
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
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(search_content))
                .routes(routes!(search_profiles)),
        );
    }
}

fn query_text(q: &str) -> Result<String, Error> {
    let q = q.trim();
    if (2..=200).contains(&q.chars().count()) {
        Ok(q.to_owned())
    } else {
        Err(Error::invalid(
            "q",
            "invalid_length",
            "Search for 2 to 200 characters.",
        ))
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ContentQuery {
    /// Words to find. Supports quotes, `or` and `-word`.
    pub q: String,
    /// Only this kind, for example `post` or `discussion`.
    pub kind: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Hit {
    pub content_id: Id,
    pub kind: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Content matching the words that the viewer may see, newest first.
#[utoipa::path(get, path = "/search/content", tag = "search", operation_id = "searchContent", params(ContentQuery), responses((status = 200, body = Page<Hit>)))]
async fn search_content(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ContentQuery>,
) -> ApiResult<Json<Page<Hit>>> {
    let q = query_text(&query.q)?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let mut sql = QueryBuilder::new(
        "SELECT c.id, c.kind FROM content_search s JOIN content c ON c.id = s.content_id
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
    let rows: Vec<(i64, String)> = sql
        .build_query_as()
        .fetch_all(state.db().ro())
        .await
        .map_err(Error::from)?;
    let hits = rows
        .into_iter()
        .map(|(id, kind)| Hit {
            content_id: Id::from_raw(id),
            kind,
        })
        .collect();
    Ok(Json(Page::from_overfetch(
        hits,
        request.limit(),
        |h: &Hit| Cursor(h.content_id),
    )))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProfileQuery {
    /// Part of a display name or the start of a handle.
    pub q: String,
}

/// Up to 20 active people and organizations whose name or handle best
/// match, leaving out profiles blocked either way.
#[utoipa::path(get, path = "/search/profiles", tag = "search", operation_id = "searchProfiles", params(ProfileQuery), responses((status = 200, body = Vec<Profile>)))]
async fn search_profiles(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ProfileQuery>,
) -> ApiResult<Json<Vec<Profile>>> {
    let q = query_text(&query.q)?;
    let pattern = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let acting = viewer.0.as_ref().and_then(|v| v.profile_id).map(Id::get);
    let profiles = sqlx::query_as!(
        Profile,
        r#"SELECT p.id AS "id: Id", p.account_id AS "account_id: Id", p.kind AS "kind: ProfileKind",
                  p.handle::text AS handle, p.display_name, p.about, p.status AS "status: ProfileStatus",
                  p.avatar_media_id AS "avatar: ImagePath", p.cover_media_id AS "cover: ImagePath", p.created_at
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
