//! Reactions, votes, favorites, views and featuring, plus one summary
//! endpoint with an item's counters and the viewer's own interactions.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_acl::Acl;
use una_content::{ViewerCtx, push_visible};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::{MaybeViewer, Profile, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, publish};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::Reacted;
use crate::{SocialSettings, item_to_take_part, permissions, visible_item};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(summary))
        .routes(routes!(reaction_kinds))
        .routes(routes!(audience_roles))
        .routes(routes!(react, unreact))
        .routes(routes!(reacted_people))
        .routes(routes!(vote, unvote))
        .routes(routes!(favorite, unfavorite))
        .routes(routes!(my_favorites))
        .routes(routes!(record_view))
        .routes(routes!(feature, unfeature))
}

/// The acting profile, allowed to react and vote, and the visible item.
async fn interacting(state: &AppState, viewer: &Viewer, id: Id) -> Result<(Id, ViewerCtx)> {
    viewer.require_profile()?;
    state
        .ext::<Acl>()
        .check(&viewer.roles, permissions::REACT)?;
    marking(state, viewer, id).await
}

/// The acting profile, allowed to mark an item for itself, and the visible
/// item: a favorite is private, so it's no part of the reactions a site may
/// switch off.
async fn marking(state: &AppState, viewer: &Viewer, id: Id) -> Result<(Id, ViewerCtx)> {
    let actor = viewer.require_profile()?;
    state
        .ext::<Acl>()
        .check_held(&viewer.roles, permissions::REACT)?;
    let ctx = ViewerCtx::load(state, &MaybeViewer(Some(viewer.clone()))).await?;
    item_to_take_part(state, &ctx, id).await?;
    Ok((actor, ctx))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Stats {
    pub comments: i32,
    pub reactions: i32,
    pub reposts: i32,
    pub views: i64,
    pub favorites: i32,
    pub score: i32,
    pub score_up: i32,
    pub score_down: i32,
    /// Reaction kind to count, only kinds with at least one reaction.
    pub reaction_counts: BTreeMap<String, i32>,
}

#[derive(Debug, Default, Serialize, ToSchema)]
pub struct Mine {
    pub reaction: Option<String>,
    /// 1, -1 or absent.
    pub vote: Option<i16>,
    pub favorite: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Summary {
    pub stats: Stats,
    /// The acting profile's own interactions; absent for guests.
    pub mine: Option<Mine>,
    pub featured: bool,
    /// Reaction kinds this site offers.
    pub available_reactions: Vec<String>,
}

/// The reaction kinds this site offers, in display order; the first is the
/// one a plain tap gives.
#[utoipa::path(get, path = "/reactions", tag = "social", operation_id = "listReactionKinds", security((), ("session" = []), ("bearer" = [])), responses((status = 200, body = Vec<String>)))]
async fn reaction_kinds(State(state): State<AppState>) -> ApiResult<Json<Vec<String>>> {
    Ok(Json(
        state.settings().get::<SocialSettings>().reactions.clone(),
    ))
}

/// A role an item with the audience `selected` may be shown to.
#[derive(Debug, Serialize, ToSchema)]
pub struct AudienceRole {
    pub key: String,
    /// As the site's admins named it.
    pub title: String,
    /// A Lucide icon name, such as `crown`.
    pub icon: Option<String>,
}

/// The roles an author may pick for the audience `selected` (UNA's
/// "Specific membership levels"), in the site's order: every role but
/// those the platform gives by standing (guests, `member`, and the
/// restricted `unconfirmed`, `pending` and `suspended`).
#[utoipa::path(get, path = "/content/audience-roles", tag = "social", operation_id = "listAudienceRoles", responses((status = 200, body = Vec<AudienceRole>)))]
async fn audience_roles(
    State(state): State<AppState>,
    _viewer: Viewer,
) -> ApiResult<Json<Vec<AudienceRole>>> {
    let roles = sqlx::query_as!(
        AudienceRole,
        "SELECT key, title, icon FROM roles WHERE key <> ALL($1) ORDER BY position, created_at, key",
        &una_content::UNPICKABLE_ROLES.map(str::to_owned) as &[String],
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(roles))
}

/// Counters for an item and the viewer's own reaction, vote and favorite.
#[utoipa::path(
    get, path = "/content/{id}/social", tag = "social", operation_id = "getSocialSummary", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, body = Summary), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn summary(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Summary>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    visible_item(&state, &ctx, id).await?;
    let db = state.db().ro();
    let row = sqlx::query!(
        r#"SELECT s.comments, s.reactions, s.reposts, s.views, s.favorites, s.score_up, s.score_down,
                  c.featured_at IS NOT NULL AS "featured!"
           FROM content_stats s JOIN content c ON c.id = s.content_id WHERE s.content_id = $1"#,
        id.get(),
    )
    .fetch_one(db)
    .await?;
    let counts = sqlx::query!(
        "SELECT kind, count FROM reaction_counts WHERE target_id = $1 AND count > 0",
        id.get()
    )
    .fetch_all(db)
    .await?;
    let mine = match ctx.acting {
        None => None,
        Some(actor) => {
            let mine = sqlx::query!(
                r#"SELECT (SELECT kind FROM reactions WHERE target_id = $1 AND profile_id = $2) AS reaction,
                          (SELECT value FROM votes WHERE target_id = $1 AND profile_id = $2) AS vote,
                          EXISTS (SELECT 1 FROM favorites WHERE content_id = $1 AND profile_id = $2) AS "favorite!""#,
                id.get(),
                actor.get(),
            )
            .fetch_one(db)
            .await?;
            Some(Mine {
                reaction: mine.reaction,
                vote: mine.vote,
                favorite: mine.favorite,
            })
        }
    };
    Ok(Json(Summary {
        stats: Stats {
            comments: row.comments,
            reactions: row.reactions,
            reposts: row.reposts,
            views: row.views,
            favorites: row.favorites,
            score: row.score_up - row.score_down,
            score_up: row.score_up,
            score_down: row.score_down,
            reaction_counts: counts.into_iter().map(|c| (c.kind, c.count)).collect(),
        },
        mine,
        featured: row.featured,
        available_reactions: state.settings().get::<SocialSettings>().reactions.clone(),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReactRequest {
    /// One of the site's reaction kinds, for example `like`.
    pub kind: String,
}

/// Locks the counters of `items`, in the order of their ids. Every change
/// of a reaction, a vote or a favorite starts here, before it reads or writes
/// the mark: one that isn't there yet can't be locked itself, so two first
/// ones by a profile would both count, and changes that took an item's
/// counters in different orders would wait for each other. Answers how many
/// of the items are there.
pub(crate) async fn lock_counters(
    conn: &mut sqlx::PgConnection,
    items: &[i64],
) -> sqlx::Result<usize> {
    // Each item's own row first, as deleting the item takes them: a new
    // mark refers to that row, and would ask for it after the counters.
    let held = sqlx::query_scalar!(
        "SELECT s.content_id FROM content c JOIN content_stats s ON s.content_id = c.id
         WHERE c.id = ANY($1) ORDER BY c.id
         FOR KEY SHARE OF c FOR UPDATE OF s",
        items
    )
    .fetch_all(conn)
    .await?;
    Ok(held.len())
}

/// [`lock_counters`] for a mark about to be made on item `id`; `404` when it
/// was deleted for good since it was read, as a comment is with the last
/// answer to the one above it.
async fn lock_marked(conn: &mut sqlx::PgConnection, id: Id) -> Result<()> {
    match lock_counters(conn, &[id.get()]).await? {
        0 => Err(Error::not_found("content")),
        _ => Ok(()),
    }
}

/// Reacts to an item, replacing any earlier reaction by the same profile.
#[utoipa::path(
    put, path = "/content/{id}/reaction", tag = "social", operation_id = "react",
    params(("id" = Id, Path)), request_body = ReactRequest,
    responses((status = 204), (status = 422, description = "`unknown_reaction`.", body = Problem, content_type = "application/problem+json")),
)]
async fn react(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<ReactRequest>,
) -> ApiResult<StatusCode> {
    let (actor, _) = interacting(&state, &viewer, id).await?;
    if !state
        .settings()
        .get::<SocialSettings>()
        .reactions
        .contains(&request.kind)
    {
        return Err(
            Error::invalid("kind", "unknown_reaction", "That reaction isn't available.").into(),
        );
    }
    let mut tx = state.db().rw().begin().await?;
    lock_marked(&mut tx, id).await?;
    let previous = sqlx::query_scalar!(
        "SELECT kind FROM reactions WHERE target_id = $1 AND profile_id = $2",
        id.get(),
        actor.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    if previous.as_deref() == Some(request.kind.as_str()) {
        return Ok(StatusCode::NO_CONTENT);
    }
    sqlx::query!(
        "INSERT INTO reactions (target_id, profile_id, kind) VALUES ($1, $2, $3)
         ON CONFLICT (target_id, profile_id) DO UPDATE SET kind = EXCLUDED.kind, created_at = now()",
        id.get(),
        actor.get(),
        request.kind,
    )
    .execute(&mut *tx)
    .await?;
    if let Some(previous) = &previous {
        count_reaction(&mut tx, id, previous, -1).await?;
    } else {
        sqlx::query!(
            "UPDATE content_stats SET reactions = reactions + 1 WHERE content_id = $1",
            id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    count_reaction(&mut tx, id, &request.kind, 1).await?;
    publish(
        &mut tx,
        state.ids(),
        &Reacted {
            target_id: id,
            profile_id: actor,
            kind: request.kind,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn count_reaction(
    conn: &mut sqlx::PgConnection,
    target: Id,
    kind: &str,
    delta: i32,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO reaction_counts (target_id, kind, count) VALUES ($1, $2, GREATEST($3, 0))
         ON CONFLICT (target_id, kind) DO UPDATE SET count = GREATEST(reaction_counts.count + $3, 0)",
        target.get(),
        kind,
        delta,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Removes the profile's reaction.
#[utoipa::path(delete, path = "/content/{id}/reaction", tag = "social", operation_id = "unreact", params(("id" = Id, Path)), responses((status = 204)))]
async fn unreact(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    lock_counters(&mut tx, &[id.get()]).await?;
    let removed = sqlx::query_scalar!(
        "DELETE FROM reactions WHERE target_id = $1 AND profile_id = $2 RETURNING kind",
        id.get(),
        actor.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(kind) = removed {
        count_reaction(&mut tx, id, &kind, -1).await?;
        sqlx::query!(
            "UPDATE content_stats SET reactions = GREATEST(reactions - 1, 0) WHERE content_id = $1",
            id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PeopleQuery {
    /// Only this reaction kind.
    pub kind: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReactedBy {
    pub profile: Profile,
    pub kind: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PeopleCursor(DateTime<Utc>, Id);

/// Who reacted, newest first. Profiles the viewer can't interact with
/// (blocked either way) are left out.
#[utoipa::path(
    get, path = "/content/{id}/reactions", tag = "social", operation_id = "listReactions", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), PeopleQuery),
    responses((status = 200, body = Page<ReactedBy>)),
)]
async fn reacted_people(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(query): Query<PeopleQuery>,
) -> ApiResult<Json<Page<ReactedBy>>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    visible_item(&state, &ctx, id).await?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<PeopleCursor> = request.after()?;
    let rows = sqlx::query!(
        r#"SELECT r.profile_id AS "profile_id: Id", r.kind, r.created_at FROM reactions r
           WHERE r.target_id = $1 AND ($2::text IS NULL OR r.kind = $2)
             AND (r.created_at, r.profile_id) < (COALESCE($3::timestamptz, 'infinity'), $4)
             AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = r.profile_id AND b.blocked_id = $5)
                                                    OR (b.blocker_id = $5 AND b.blocked_id = r.profile_id))
           ORDER BY r.created_at DESC, r.profile_id DESC LIMIT $6"#,
        id.get(),
        query.kind,
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MAX, |c| c.1.get()),
        ctx.acting.map(Id::get),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let ids: Vec<Id> = rows.iter().map(|r| r.profile_id).collect();
    let profiles: std::collections::HashMap<Id, Profile> =
        una_identity::load_profiles_by_ids(&state, &ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
    let page = Page::from_overfetch(rows, request.limit(), |r| {
        PeopleCursor(r.created_at, r.profile_id)
    });
    Ok(Json(Page {
        items: page
            .items
            .into_iter()
            .filter_map(|r| {
                profiles
                    .get(&r.profile_id)
                    .cloned()
                    .map(|profile| ReactedBy {
                        profile,
                        kind: r.kind,
                        at: r.created_at,
                    })
            })
            .collect(),
        next_cursor: page.next_cursor,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct VoteRequest {
    /// 1 to vote up, -1 to vote down.
    pub value: i16,
}

impl Validate for VoteRequest {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            !matches!(self.value, -1 | 1),
            "value",
            "invalid_vote",
            "Use 1 or -1.",
        );
        checks.finish(self)
    }
}

/// Votes an item up or down, replacing any earlier vote.
#[utoipa::path(put, path = "/content/{id}/vote", tag = "social", operation_id = "vote", params(("id" = Id, Path)), request_body = VoteRequest, responses((status = 204)))]
async fn vote(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Valid(request): Valid<VoteRequest>,
) -> ApiResult<StatusCode> {
    let (actor, _) = interacting(&state, &viewer, id).await?;
    let mut tx = state.db().rw().begin().await?;
    lock_marked(&mut tx, id).await?;
    let previous = sqlx::query_scalar!(
        "SELECT value FROM votes WHERE target_id = $1 AND profile_id = $2",
        id.get(),
        actor.get()
    )
    .fetch_optional(&mut *tx)
    .await?;
    if previous != Some(request.value) {
        sqlx::query!(
            "INSERT INTO votes (target_id, profile_id, value) VALUES ($1, $2, $3)
             ON CONFLICT (target_id, profile_id) DO UPDATE SET value = EXCLUDED.value, created_at = now()",
            id.get(),
            actor.get(),
            request.value,
        )
        .execute(&mut *tx)
        .await?;
        count_votes(&mut tx, id, previous, Some(request.value)).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn count_votes(
    conn: &mut sqlx::PgConnection,
    id: Id,
    old: Option<i16>,
    new: Option<i16>,
) -> Result<()> {
    let delta = |value: i16| i32::from(new == Some(value)) - i32::from(old == Some(value));
    sqlx::query!(
        "UPDATE content_stats SET score_up = GREATEST(score_up + $2, 0), score_down = GREATEST(score_down + $3, 0)
         WHERE content_id = $1",
        id.get(),
        delta(1),
        delta(-1),
    )
    .execute(conn)
    .await?;
    Ok(())
}

#[utoipa::path(delete, path = "/content/{id}/vote", tag = "social", operation_id = "unvote", params(("id" = Id, Path)), responses((status = 204)))]
async fn unvote(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    lock_counters(&mut tx, &[id.get()]).await?;
    let removed = sqlx::query_scalar!(
        "DELETE FROM votes WHERE target_id = $1 AND profile_id = $2 RETURNING value",
        id.get(),
        actor.get()
    )
    .fetch_optional(&mut *tx)
    .await?;
    if removed.is_some() {
        count_votes(&mut tx, id, removed, None).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Saves an item to the profile's favorites.
#[utoipa::path(put, path = "/content/{id}/favorite", tag = "social", operation_id = "favorite", params(("id" = Id, Path)), responses((status = 204)))]
async fn favorite(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let (actor, _) = marking(&state, &viewer, id).await?;
    let mut tx = state.db().rw().begin().await?;
    lock_marked(&mut tx, id).await?;
    let added = sqlx::query!(
        "INSERT INTO favorites (profile_id, content_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        actor.get(),
        id.get()
    )
    .execute(&mut *tx)
    .await?;
    if added.rows_affected() == 1 {
        sqlx::query!(
            "UPDATE content_stats SET favorites = favorites + 1 WHERE content_id = $1",
            id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/content/{id}/favorite", tag = "social", operation_id = "unfavorite", params(("id" = Id, Path)), responses((status = 204)))]
async fn unfavorite(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let actor = viewer.require_profile()?;
    let mut tx = state.db().rw().begin().await?;
    lock_counters(&mut tx, &[id.get()]).await?;
    let removed = sqlx::query!(
        "DELETE FROM favorites WHERE profile_id = $1 AND content_id = $2",
        actor.get(),
        id.get()
    )
    .execute(&mut *tx)
    .await?;
    if removed.rows_affected() == 1 {
        sqlx::query!(
            "UPDATE content_stats SET favorites = GREATEST(favorites - 1, 0) WHERE content_id = $1",
            id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FavoriteItem {
    pub content_id: Id,
    pub kind: String,
    pub favorited_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct FavoriteCursor(DateTime<Utc>, Id);

/// The acting profile's favorites that it can still see, newest first.
#[utoipa::path(get, path = "/me/favorites", tag = "social", operation_id = "listFavorites", params(PageRequest), responses((status = 200, body = Page<FavoriteItem>)))]
async fn my_favorites(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<FavoriteItem>>> {
    let actor = viewer.require_profile()?;
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer))).await?;
    let after: Option<FavoriteCursor> = request.after()?;
    let mut query = QueryBuilder::new(
        "SELECT c.id, c.kind, f.created_at FROM favorites f JOIN content c ON c.id = f.content_id WHERE f.profile_id = ",
    );
    query.push_bind(actor.get()).push(" AND ");
    push_visible(&mut query, "c", &ctx);
    if let Some(FavoriteCursor(at, last)) = after {
        query
            .push(" AND (f.created_at, f.content_id) < (")
            .push_bind(at)
            .push(", ")
            .push_bind(last.get())
            .push(")");
    }
    query
        .push(" ORDER BY f.created_at DESC, f.content_id DESC LIMIT ")
        .push_bind(request.fetch_limit());
    let rows: Vec<(i64, String, DateTime<Utc>)> =
        query.build_query_as().fetch_all(state.db().ro()).await?;
    let items = rows
        .into_iter()
        .map(|(id, kind, at)| FavoriteItem {
            content_id: Id::from_raw(id),
            kind,
            favorited_at: at,
        })
        .collect();
    Ok(Json(Page::from_overfetch(
        items,
        request.limit(),
        |f: &FavoriteItem| FavoriteCursor(f.favorited_at, f.content_id),
    )))
}

/// Counts a view. Each viewer (account, or address for guests) counts once a day.
#[utoipa::path(post, path = "/content/{id}/view", tag = "social", operation_id = "recordView", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)), responses((status = 204)))]
async fn record_view(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    item_to_take_part(&state, &ctx, id).await?;
    let who = viewer
        .account_id()
        .map_or_else(|| format!("ip:{}", ip.key()), |a| format!("account:{a}"));
    let mut tx = state.db().rw().begin().await?;
    let first = sqlx::query!(
        "INSERT INTO view_marks (content_id, viewer, day) VALUES ($1, $2, now()::date) ON CONFLICT DO NOTHING",
        id.get(),
        who,
    )
    .execute(&mut *tx)
    .await?;
    if first.rows_affected() == 1 {
        sqlx::query!(
            "UPDATE content_stats SET views = views + 1 WHERE content_id = $1",
            id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Features an item. Staff only.
#[utoipa::path(put, path = "/content/{id}/featured", tag = "social", operation_id = "feature", params(("id" = Id, Path)), responses((status = 204), (status = 403, body = Problem, content_type = "application/problem+json")))]
async fn feature(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    set_featured(&state, &viewer, id, true).await
}

#[utoipa::path(delete, path = "/content/{id}/featured", tag = "social", operation_id = "unfeature", params(("id" = Id, Path)), responses((status = 204)))]
async fn unfeature(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    set_featured(&state, &viewer, id, false).await
}

async fn set_featured(
    state: &AppState,
    viewer: &Viewer,
    id: Id,
    featured: bool,
) -> ApiResult<StatusCode> {
    state
        .ext::<Acl>()
        .check(&viewer.roles, permissions::FEATURE)?;
    let updated = sqlx::query!(
        "UPDATE content SET featured_at = CASE WHEN $2 THEN COALESCE(featured_at, now()) END
         WHERE id = $1 AND workspace_id = $3 AND state <> 'deleted' AND kind <> 'comment' AND gate IS NULL",
        id.get(),
        featured,
        viewer.workspace_id.get(),
    )
    .execute(state.db().rw())
    .await?;
    if updated.rows_affected() == 0 {
        return Err(Error::not_found("content").into());
    }
    Ok(StatusCode::NO_CONTENT)
}
