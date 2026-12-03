//! Search: full-text over content the viewer may see, and profile lookup
//! by name or handle. Documents are written by `una_social::index_text`.
//! A search page takes the words from its URL (`/search?q=…`) into the
//! `search.content` and `search.profiles` blocks. People are found a page
//! at a time too (`GET /search/people`), best match first, for a search
//! page's list of them (docs/web-member-search.md).

use std::collections::HashMap;

use axum::extract::State;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_content::{Card, Cards, ViewerCtx, push_visible};
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{
    FieldAudience, FieldFilter, FilterRequest, ImagePath, ListClass, MaybeViewer, Profile,
    ProfileFields, ProfileKind, ProfileStatus,
};
use una_kernel::http::{ApiResult, Json, Problem, Query};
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
                .routes(routes!(search_profiles))
                .routes(routes!(search_people)),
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
    let rows: Vec<HitRow> = sql.build_query_as().fetch_all(state.db().ro()).await?;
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
            let shown = !r.anonymous || ctx.owns(r.author_id) || ctx.reveal_anonymous;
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
    /// Conditions on the profiles' fields, as `GET /people` takes them, all
    /// of which must hold. Fields of one kind of profile: only profiles of
    /// that kind are found.
    #[serde(default, rename = "where")]
    #[param(style = Form, explode, max_items = 8)]
    pub filters: Vec<String>,
}

/// Up to 20 active people and organizations whose name or handle best
/// match, and whose fields meet `where`, leaving out profiles blocked
/// either way. The words lead the search: `where` narrows what they find
/// and doesn't bound it, so a word that many names hold reads many
/// profiles, filtered or not. The `search.profiles` block takes no `where`.
///
/// Which profiles a viewer finds follows their `visible_to`, as in `GET
/// /people`: a guest only public ones, anyone signed in all but the
/// private ones (and their own), and with `where` only those open to the
/// public, or to members once signed in. `GET /search/people` finds the
/// same a page at a time.
#[utoipa::path(
    get,
    path = "/search/profiles",
    tag = "search",
    operation_id = "searchProfiles",
    security((), ("session" = []), ("bearer" = [])),
    params(ProfileQuery),
    responses(
        (status = 200, body = Vec<una_identity::ProfileRow>),
        (status = 400, description = "A `where` condition that can't be used: `invalid_filter`, `too_many_filters`, `unknown_field`, `field_not_searchable` or `unsupported_operator`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn search_profiles(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ProfileQuery>,
) -> ApiResult<Json<Vec<una_identity::ProfileRow>>> {
    let found = find_profiles(
        &state,
        &viewer,
        query.q.as_deref(),
        &query.filters,
        None,
        MAX_PROFILES,
    )
    .await?;
    let profiles = found.into_iter().map(|(p, _)| p).collect();
    Ok(Json(
        una_identity::profile_rows(
            &state,
            &viewer,
            una_identity::row_actions::lists::SEARCH,
            profiles,
        )
        .await?,
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PeopleQuery {
    /// Part of a display name or the start of a handle. Without it nothing
    /// is found.
    pub q: Option<String>,
    /// Conditions on the profiles' fields, as `GET /search/profiles` takes
    /// them.
    #[serde(default, rename = "where")]
    #[param(style = Form, explode, max_items = 8)]
    pub filters: Vec<String>,
    /// Opaque cursor from a previous page's `next_cursor`.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// People and organizations matching the words, a page at a time: whom `GET
/// /search/profiles` finds, in its order (the profile whose handle is the
/// words first, then by how alike the name is), with no cap but the page's.
/// Each row has the actions the `profile_row` menu offers the viewer, as
/// search's rows do.
#[utoipa::path(
    get,
    path = "/search/people",
    tag = "search",
    operation_id = "searchPeople",
    security((), ("session" = []), ("bearer" = [])),
    params(PeopleQuery),
    responses(
        (status = 200, body = Page<una_identity::ProfileRow>),
        (status = 400, description = "A `where` condition that can't be used: `invalid_filter`, `too_many_filters`, `unknown_field`, `field_not_searchable` or `unsupported_operator`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn search_people(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<PeopleQuery>,
) -> ApiResult<Json<Page<una_identity::ProfileRow>>> {
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Rank> = request.after()?;
    let found = find_profiles(
        &state,
        &viewer,
        query.q.as_deref(),
        &query.filters,
        after,
        request.fetch_limit(),
    )
    .await?;
    let page = Page::from_overfetch(found, request.limit(), |(_, rank)| *rank);
    let profiles = page.items.into_iter().map(|(p, _)| p).collect();
    Ok(Json(Page {
        items: una_identity::profile_rows(
            &state,
            &viewer,
            una_identity::row_actions::lists::SEARCH,
            profiles,
        )
        .await?,
        next_cursor: page.next_cursor,
    }))
}

/// Where a found profile stands in the order: whether its handle is the
/// words, how alike its name is to them (`similarity`, as the database
/// computes it, so the last of a page compares equal to itself), its id.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Rank(bool, f32, Id);

/// A found profile and its place in the order.
struct Found {
    id: Id,
    account_id: Id,
    kind: ProfileKind,
    handle: Option<String>,
    display_name: String,
    about: String,
    status: ProfileStatus,
    avatar: Option<ImagePath>,
    cover: Option<ImagePath>,
    created_at: DateTime<Utc>,
    featured: bool,
    visible_to: FieldAudience,
    restricted: bool,
    contactable_by: FieldAudience,
    exact: bool,
    alike: f32,
}

/// The profiles matching `q` and `filters` that the viewer may find, best
/// first, after `after`, at most `limit`; each by name and picture, as
/// every list shows a profile that isn't public.
async fn find_profiles(
    state: &AppState,
    viewer: &MaybeViewer,
    q: Option<&str>,
    filters: &[String],
    after: Option<Rank>,
    limit: i64,
) -> ApiResult<Vec<(Profile, Rank)>> {
    let roles = viewer.roles();
    // Conditions are checked even without words, so a bad one is answered
    // as such whatever `q` says.
    let filter = state.ext::<ProfileFields>().filter(
        state,
        &FilterRequest {
            conditions: filters,
            kind: None,
            signed_in: viewer.0.is_some(),
            roles: &roles,
        },
    )?;
    let Some(q) = query_text(q)? else {
        return Ok(Vec::new());
    };
    if filter.matches_nothing() {
        return Ok(Vec::new());
    }
    let pattern = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let found = matching(state, viewer, &filter, &pattern, &q, after, limit).await?;
    Ok(found.into_iter().map(Found::into_profile).collect())
}

/// The rows of the profiles `find_profiles` answers.
async fn matching(
    state: &AppState,
    viewer: &MaybeViewer,
    filter: &FieldFilter,
    pattern: &str,
    q: &str,
    after: Option<Rank>,
    limit: i64,
) -> sqlx::Result<Vec<Found>> {
    let acting = viewer.0.as_ref().and_then(|v| v.profile_id).map(Id::get);
    let kind = filter.kind.map(|kind| match kind {
        ProfileKind::Person => "person",
        ProfileKind::Organization => "organization",
        ProfileKind::Group => "group",
    });
    let f = filter;
    // The test of a profile's values is `una_identity`'s, as `GET /people`
    // has it: no condition without an entry its values meet. The order is
    // a key the next page starts after: the handle that is the words, how
    // alike the name is, then the lowest id (`-id` in the key).
    sqlx::query_as!(
        Found,
        r#"SELECT p.id AS "id: Id", p.account_id AS "account_id: Id", p.kind AS "kind: ProfileKind",
                  p.handle::text AS handle, p.display_name, p.about, p.status AS "status: ProfileStatus",
                  p.avatar_media_id AS "avatar: ImagePath", p.cover_media_id AS "cover: ImagePath", p.created_at,
                  p.featured_at IS NOT NULL AS "featured!",
                  p.visible_to AS "visible_to: FieldAudience", false AS "restricted!",
                  p.contactable_by AS "contactable_by: FieldAudience",
                  COALESCE(p.handle::text = lower($2), false) AS "exact!",
                  similarity(p.display_name, $2) AS "alike!"
           FROM profiles p
           WHERE p.status = 'active' AND p.kind <> 'group'
             AND ($5::text IS NULL OR p.kind::text = $5)
             AND (p.visible_to = 'public' OR ($18::int2 >= 1 AND p.visible_to <> 'private')
                  OR $18 = 2 OR p.account_id = $19::int8)
             AND ($20::int4 = 0 OR p.visible_to = 'public'
                  OR ($18 >= 1 AND p.visible_to = 'members') OR $18 = 2)
             AND (p.display_name ILIKE '%' || $1 || '%' OR p.handle::text ILIKE $1 || '%' OR p.display_name % $2)
             AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = p.id AND b.blocked_id = $3)
                                                    OR (b.blocker_id = $3 AND b.blocked_id = p.id))
             AND NOT EXISTS (
                 SELECT 1 FROM UNNEST($14::int8[], $15::int2[], $16::int4[], $17::int4[]) AS q(f, r, s, e)
                 WHERE NOT EXISTS (
                     SELECT 1 FROM profile_field_values v
                     WHERE v.profile_id = p.id AND v.field_id = q.f
                       AND (q.r = 3 OR (q.r >= 1 AND v.audience = 'public') OR (q.r = 2 AND v.audience = 'members'))
                       AND EXISTS (
                           SELECT 1
                           FROM UNNEST(($6::text[])[q.s:q.e], ($7::float8[])[q.s:q.e], ($8::float8[])[q.s:q.e],
                                       ($9::date[])[q.s:q.e], ($10::date[])[q.s:q.e], ($11::timestamptz[])[q.s:q.e],
                                       ($12::timestamptz[])[q.s:q.e], ($13::bool[])[q.s:q.e])
                                AS c(t, nl, nh, dl, dh, sl, sh, b)
                           WHERE (c.t IS NULL OR v.t = c.t)
                             AND (c.nl IS NULL OR v.n >= c.nl) AND (c.nh IS NULL OR v.n <= c.nh)
                             AND (c.dl IS NULL OR v.d >= c.dl) AND (c.dh IS NULL OR v.d <= c.dh)
                             AND (c.sl IS NULL OR v.ts >= c.sl) AND (c.sh IS NULL OR v.ts <= c.sh)
                             AND (c.b IS NULL OR v.b = c.b))))
             AND ($21::bool IS NULL
                  OR (COALESCE(p.handle::text = lower($2), false), similarity(p.display_name, $2), -p.id)
                     < ($21, $22::float4, -$23::int8))
           ORDER BY COALESCE(p.handle::text = lower($2), false) DESC, similarity(p.display_name, $2) DESC, p.id
           LIMIT $4"#,
        pattern,
        q,
        acting,
        limit,
        kind,
        &f.t as &[Option<String>],
        &f.n_lo as &[Option<f64>],
        &f.n_hi as &[Option<f64>],
        &f.d_lo as &[Option<NaiveDate>],
        &f.d_hi as &[Option<NaiveDate>],
        &f.ts_lo as &[Option<DateTime<Utc>>],
        &f.ts_hi as &[Option<DateTime<Utc>>],
        &f.b as &[Option<bool>],
        &f.cond_field,
        &f.cond_reach,
        &f.cond_first,
        &f.cond_last,
        ListClass::of(state, viewer) as i16,
        viewer.account_id().map(Id::get),
        f.conditions,
        after.map(|Rank(exact, _, _)| exact),
        after.map(|Rank(_, alike, _)| alike),
        after.map(|Rank(_, _, id)| id.get()),
    )
    .fetch_all(state.db().ro())
    .await
}

impl Found {
    fn into_profile(self) -> (Profile, Rank) {
        let f = self;
        let rank = Rank(f.exact, f.alike, f.id);
        let profile = Profile {
            id: f.id,
            account_id: f.account_id,
            kind: f.kind,
            handle: f.handle,
            display_name: f.display_name,
            about: f.about,
            status: f.status,
            avatar: f.avatar,
            cover: f.cover,
            created_at: f.created_at,
            featured: f.featured,
            visible_to: f.visible_to,
            restricted: f.restricted,
            contactable_by: f.contactable_by,
        };
        (profile.withheld(), rank)
    }
}
