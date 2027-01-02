//! Shared content rows and the one visibility policy every module uses.
//!
//! [`can_view`] states the policy for a single item. [`push_visible`] writes
//! the same rule as a SQL predicate, so feeds and lists filter in the
//! database and pages are never short. A randomized test checks that the
//! two agree.
//!
//! UNA packed privacy, a membership level or a negative context id into one
//! `allow_view_to` string and checked most lists in PHP after the query.
//! Here those are separate typed columns, and list queries never re-check
//! visibility in application code.

pub mod html;

mod cards;
mod contexts;
mod events;
mod gates;
mod visibility;

use std::collections::HashSet;

pub use cards::{CARDS_CHANGED, Card, CardSource, CardSourceInfo, Cards};
pub use contexts::{
    Administers, ContextProvider, Contexts, Membership, PageToChange, page_to_change,
};
pub use events::{ItemPublished, PicksAdded};
pub use gates::{Gate, Gates};
use visibility::ViewerContexts;
pub use visibility::{
    Ties, VIEWER_COLUMNS, VIEWERS_CHANGED, ViewerCtx, ViewerValues, can_view, push_visible,
    push_visible_as, push_visible_by_id, viewer_row,
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, QueryBuilder};
use una_core::{Error, Id, Result};
use una_db::Db;
use una_kernel::{AppState, Manifest, Module, PermissionSpec, Registrar, roles};
use utoipa::ToSchema;

/// What a viewer may see of others' items past the audience rule. Read
/// into [`ViewerCtx`] once per request.
pub mod permissions {
    /// Opened by id, an item waiting for review, rejected, scheduled or
    /// processing, as its audience would see it published. Never in lists.
    pub const VIEW_UNPUBLISHED: &str = "content.view_unpublished";
    /// Sensitive: opened by id under an elevation, an item whose audience
    /// leaves the viewer out (private, friends, `selected`, a group the
    /// viewer isn't in, a draft, past a block). Each read is audited.
    pub const VIEW_PRIVATE: &str = "content.view_private";
    /// Who wrote an anonymous item.
    pub const REVEAL_ANONYMOUS: &str = "content.reveal_anonymous";
    /// Sensitive: whom an item with the audience `selected` is shown to,
    /// under an elevation, each item told audited.
    pub const VIEW_PICKS: &str = "content.view_picks";
    /// Declared by `social`: moderators read what was reported to them,
    /// by id and audited, without an elevation.
    pub const MODERATE_REPORTS: &str = "social.moderate";
}

pub struct ContentModule;

impl Module for ContentModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "content",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["identity", "graph"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        for (key, description) in [
            (
                permissions::VIEW_UNPUBLISHED,
                "Open items waiting for review, rejected or not yet published, as their audience would see them.",
            ),
            (
                permissions::REVEAL_ANONYMOUS,
                "See who wrote anonymous items.",
            ),
        ] {
            r.permission(PermissionSpec {
                key,
                description,
                granted_to: roles::STAFF,
                quota: None,
                sensitive: false,
            });
        }
        // Sensitive: nobody holds them until a site grants them, and a
        // holder opens them with a reason, each read audited.
        for (key, description) in [
            (
                permissions::VIEW_PRIVATE,
                "Open items whose audience leaves you out: private, friends', picked people's, a group's, drafts.",
            ),
            (
                permissions::VIEW_PICKS,
                "See whom items shown to picked people and roles are shown to.",
            ),
        ] {
            r.permission(PermissionSpec {
                key,
                description,
                granted_to: &[],
                quota: None,
                sensitive: true,
            });
        }
        r.extension(|_state: AppState| async { Ok(Contexts::default()) });
        r.extension(|_state: AppState| async { Ok(Gates::default()) });
        r.extension(|state: AppState| async move { Ok(Cards::new(state.config().cache.items())) });
        r.extension(|state: AppState| async move {
            Ok(ViewerContexts(una_kernel::IdCache::new(
                "content.viewers",
                state.config().cache.sessions(),
            )))
        });
        r.on_change_detail(
            VIEWERS_CHANGED,
            |state: AppState, id: Option<String>| async move {
                if let Some(viewers) = state.try_ext::<ViewerContexts>() {
                    viewers.0.changed(id.as_deref());
                }
                Ok(())
            },
        );
        r.on_change_detail(
            CARDS_CHANGED,
            |state: AppState, id: Option<String>| async move {
                if let Some(cards) = state.try_ext::<Cards>() {
                    cards.cache.changed(id.as_deref());
                }
                Ok(())
            },
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "audience", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    Public,
    /// Anyone signed in.
    Members,
    /// The author's followers and friends.
    Followers,
    Friends,
    /// Members of the context it was posted into.
    Context,
    /// Only the author.
    Private,
    /// People the author picked: friends of the author (while they still
    /// are), and holders of picked roles. In a group, only its members
    /// among them. Who was picked is told to the author and staff alone.
    Selected,
}

impl Audience {
    pub const ALL: [Self; 7] = [
        Self::Public,
        Self::Members,
        Self::Followers,
        Self::Friends,
        Self::Context,
        Self::Private,
        Self::Selected,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "content_state", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ContentState {
    Draft,
    /// Waiting for `publish_at`.
    Scheduled,
    /// Waiting for media processing.
    Processing,
    Published,
    /// Hidden by its author.
    Hidden,
    Deleted,
}

impl ContentState {
    pub const ALL: [Self; 6] = [
        Self::Draft,
        Self::Scheduled,
        Self::Processing,
        Self::Published,
        Self::Hidden,
        Self::Deleted,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "moderation_state", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Moderation {
    Approved,
    Pending,
    Rejected,
}

impl Moderation {
    pub const ALL: [Self; 3] = [Self::Approved, Self::Pending, Self::Rejected];
}

/// The columns visibility and shared features need.
#[derive(Debug, Clone)]
pub struct ContentMeta {
    pub id: Id,
    pub kind: String,
    pub author_id: Id,
    /// The author's, which the database keeps.
    pub workspace_id: Id,
    pub anonymous: bool,
    pub context_id: Option<Id>,
    pub audience: Audience,
    pub state: ContentState,
    pub moderation: Moderation,
    pub comments_enabled: bool,
    /// Roles that may see it, on top of its audience; `None` for anyone.
    pub allowed_roles: Option<Vec<String>>,
    /// With audience `selected`, roles whose holders see it; empty
    /// otherwise. The picked profiles are in `content_picks`.
    pub selected_roles: Vec<String>,
    /// Behind a gate ([`Gate`]), which says who may read it in place of its
    /// audience, `private` then.
    pub gate: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

const META_COLUMNS: &str = "c.id, c.kind, c.author_id, c.workspace_id, c.anonymous, c.context_id, c.audience, c.state, \
                            c.moderation, c.comments_enabled, c.allowed_roles, c.selected_roles, c.gate, \
                            c.published_at, c.created_at";

#[derive(sqlx::FromRow)]
struct MetaRow {
    id: i64,
    kind: String,
    author_id: i64,
    workspace_id: i64,
    anonymous: bool,
    context_id: Option<i64>,
    audience: Audience,
    state: ContentState,
    moderation: Moderation,
    comments_enabled: bool,
    allowed_roles: Option<Vec<String>>,
    selected_roles: Vec<String>,
    gate: Option<String>,
    published_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

impl From<MetaRow> for ContentMeta {
    fn from(r: MetaRow) -> Self {
        Self {
            id: Id::from_raw(r.id),
            kind: r.kind,
            author_id: Id::from_raw(r.author_id),
            workspace_id: Id::from_raw(r.workspace_id),
            anonymous: r.anonymous,
            context_id: r.context_id.map(Id::from_raw),
            audience: r.audience,
            state: r.state,
            moderation: r.moderation,
            comments_enabled: r.comments_enabled,
            allowed_roles: r.allowed_roles,
            selected_roles: r.selected_roles,
            gate: r.gate,
            published_at: r.published_at,
            created_at: r.created_at,
        }
    }
}

#[derive(sqlx::FromRow)]
struct CheckedRow {
    #[sqlx(flatten)]
    meta: MetaRow,
    seen: bool,
    unpublished: bool,
    reported: bool,
}

/// An item `viewer` may see, or `NotFound` (never `Forbidden`, which would
/// confirm that something hidden exists). Opened by id, it is seen as
/// lists show it ([`push_visible_by_id`], which asks the gate of one behind
/// a gate) and also:
///
/// - waiting for review, rejected, scheduled or processing, by holders of
///   `content.view_unpublished`, as its audience would see it published;
/// - with an open report on it (or on a comment on it), by moderators
///   (`social.moderate`): the report is the reason, and each read is
///   audited (`report.read`) without an elevation;
/// - whatever its audience, under an open elevation of the sensitive
///   `content.view_private`, each read audited (`elevation.read`) with
///   the elevation's reason.
///
/// The audit row is written before the item is served, on the primary:
/// when it can't be written the item isn't served, and once written it
/// stays even if the rest of the request fails. One query for everyone
/// else, as before.
pub async fn visible(state: &AppState, viewer: &ViewerCtx, id: Id) -> Result<ContentMeta> {
    Ok(opened(state, viewer, id).await?.item)
}

/// An item [`visible`] opens, and whether the viewer may also take part in
/// it ([`visible_to_take_part`]).
#[derive(Debug, Clone)]
pub struct Opened {
    pub item: ContentMeta,
    /// Seen as lists show it: not only opened for reading by
    /// `content.view_unpublished`, report access or an elevation.
    pub take_part: bool,
}

/// [`visible`], also answering whether the viewer may take part in the
/// item, from the same query.
pub async fn opened(state: &AppState, viewer: &ViewerCtx, id: Id) -> Result<Opened> {
    let hidden = || Error::not_found("content");
    let Checked {
        item,
        seen,
        unpublished,
        reported,
    } = check(state, viewer, id).await?.ok_or_else(hidden)?;
    if seen || unpublished {
        return Ok(Opened {
            item,
            take_part: seen,
        });
    }
    // What report access or an elevation opens is read, never taken part in.
    let read = |item| {
        Ok(Opened {
            item,
            take_part: false,
        })
    };
    if item.state == ContentState::Deleted {
        return Err(hidden());
    }
    let Some(reader) = viewer.reader else {
        return Err(hidden());
    };
    let subject = una_acl::Subject::item(item.id, Some(item.author_id));
    let mut conn = state.db().rw().acquire().await?;
    if reported {
        una_acl::Record {
            action: "report.read",
            target: item.id.to_string(),
            details: serde_json::json!({ "kind": item.kind }),
            account: Some(reader.account),
            profile: reader.profile,
            subject,
            ..una_acl::Record::default()
        }
        .write_in(&mut conn, state.ids())
        .await?;
        return read(item);
    }
    if let Some(elevation) = &viewer.private {
        una_acl::elevation::record_read(
            &mut conn,
            state.ids(),
            reader,
            elevation,
            item.id.to_string(),
            subject,
            serde_json::json!({ "kind": item.kind }),
        )
        .await?;
        return read(item);
    }
    Err(hidden())
}

/// An item `viewer` may take part in: react to, vote on, favorite, comment
/// on, answer, subscribe to, repost or report, or count a view of. Only
/// what lists would show them ([`push_visible_by_id`], their own items
/// included): `content.view_unpublished`, report access and an elevation
/// open items for reading, never for taking part, so staff reading a
/// private item can't comment on it or notify its author. `NotFound`
/// otherwise, as [`visible`] answers; nothing is audited, since nothing
/// past the audience is read.
pub async fn visible_to_take_part(
    state: &AppState,
    viewer: &ViewerCtx,
    id: Id,
) -> Result<ContentMeta> {
    let mut query = QueryBuilder::new(format!(
        "SELECT {META_COLUMNS} FROM content c WHERE c.id = "
    ));
    query.push_bind(id.get()).push(" AND ");
    let gates = state.ext::<Gates>();
    push_visible_by_id(&mut query, "c", ViewerValues::Bound(viewer), &gates);
    let row: Option<MetaRow> = query
        .build_query_as()
        .fetch_optional(state.db().ro())
        .await?;
    row.map(ContentMeta::from)
        .ok_or_else(|| Error::not_found("content"))
}

/// An item and how the viewer may see it, as [`visible`] decides.
#[derive(Debug, Clone)]
pub struct Checked {
    pub item: ContentMeta,
    /// As lists show it, or its gate ([`push_visible_by_id`]).
    pub seen: bool,
    /// Unpublished, and seen by `content.view_unpublished`.
    pub unpublished: bool,
    /// With an open report on it or a comment on it, for a moderator.
    pub reported: bool,
}

/// The item `id` with [`Checked`]'s answers, in one query; `None` when
/// there is no such row in the viewer's workspace: nothing opens another's,
/// whatever the viewer holds. Reads nothing else and audits nothing:
/// [`visible`] does.
pub async fn check(state: &AppState, viewer: &ViewerCtx, id: Id) -> Result<Option<Checked>> {
    let gates = state.ext::<Gates>();
    let mut query = QueryBuilder::new(format!("SELECT {META_COLUMNS}, "));
    push_visible_by_id(&mut query, "c", ViewerValues::Bound(viewer), &gates);
    query.push(" AS seen, ");
    if viewer.view_unpublished {
        visibility::push_rule(
            &mut query,
            "c",
            ViewerValues::Bound(viewer),
            visibility::Shown::Unpublished,
            Some(&gates),
        );
    } else {
        query.push("FALSE");
    }
    query.push(" AS unpublished, ");
    if viewer.reports && viewer.reader.is_some() {
        query.push(
            "(EXISTS (SELECT 1 FROM reports r \
                      WHERE r.subject_type = 'content' AND r.target_id = c.id AND r.status = 'open') \
             OR EXISTS (SELECT 1 FROM reports r JOIN comments cm ON cm.id = r.target_id \
                        WHERE r.subject_type = 'content' AND r.status = 'open' AND cm.target_id = c.id))",
        );
    } else {
        query.push("FALSE");
    }
    query.push(" AS reported FROM content c WHERE c.id = ");
    query
        .push_bind(id.get())
        .push(" AND c.workspace_id = ")
        .push_bind(viewer.workspace.map(Id::get));
    // A moderator's answer comes from the primary: a report resolved a
    // moment ago, still open on a lagging standby, opens nothing. Only
    // moderators pay for it.
    let pool = if viewer.reports && viewer.reader.is_some() {
        state.db().rw()
    } else {
        state.db().ro()
    };
    let row: Option<CheckedRow> = query.build_query_as().fetch_optional(pool).await?;
    Ok(row.map(|row| Checked {
        seen: row.seen,
        unpublished: row.unpublished,
        reported: row.reported,
        item: ContentMeta::from(row.meta),
    }))
}

/// Ids among `ids` that `viewer` may see, items behind a gate too.
pub async fn visible_ids(state: &AppState, viewer: &ViewerCtx, ids: &[Id]) -> Result<Vec<Id>> {
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut query = QueryBuilder::new("SELECT c.id FROM content c WHERE c.id = ANY(");
    query.push_bind(ids).push(") AND ");
    let gates = state.ext::<Gates>();
    push_visible_by_id(&mut query, "c", ViewerValues::Bound(viewer), &gates);
    let rows: Vec<i64> = query
        .build_query_scalar()
        .fetch_all(state.db().ro())
        .await?;
    Ok(rows.into_iter().map(Id::from_raw).collect())
}

/// Which of `viewers`, by the profile each acts as, may see the item `id`
/// as lists show it, or its gate ([`push_visible_by_id`]), in one query
/// however many they are: for telling many profiles of one item. Nothing past
/// the audience is looked at, and nothing is audited.
pub async fn seen_by(state: &AppState, id: Id, viewers: &[&ViewerCtx]) -> Result<HashSet<Id>> {
    let rows: Vec<serde_json::Value> = viewers.iter().map(|v| viewer_row(v).into()).collect();
    let mut query = QueryBuilder::new("SELECT v.acting FROM jsonb_to_recordset(");
    query
        .push_bind(serde_json::Value::Array(rows))
        .push(format!(
            ") AS v({VIEWER_COLUMNS}) JOIN content c ON c.id = "
        ))
        .push_bind(id.get())
        .push(" WHERE v.acting IS NOT NULL AND ");
    let gates = state.ext::<Gates>();
    push_visible_by_id(&mut query, "c", ViewerValues::Columns("v"), &gates);
    let seen: Vec<i64> = query
        .build_query_scalar()
        .fetch_all(state.db().ro())
        .await?;
    Ok(seen.into_iter().map(Id::from_raw).collect())
}

/// Ids among `ids` that `viewer`'s audience would show them once
/// published: their own, or shown to them by audience (or gate), roles and
/// blocks whatever the item's state or moderation. A moderator's queue reads the
/// others' bodies only with a record (`moderation.read`).
pub async fn audience_shows(state: &AppState, viewer: &ViewerCtx, ids: &[Id]) -> Result<Vec<Id>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut query = QueryBuilder::new("SELECT c.id FROM content c WHERE c.id = ANY(");
    query.push_bind(ids).push(") AND ");
    visibility::push_rule(
        &mut query,
        "c",
        ViewerValues::Bound(viewer),
        visibility::Shown::Unpublished,
        Some(&state.ext::<Gates>()),
    );
    let rows: Vec<i64> = query
        .build_query_scalar()
        .fetch_all(state.db().ro())
        .await?;
    Ok(rows.into_iter().map(Id::from_raw).collect())
}

/// A row of `content` without visibility checks, for owners and jobs.
pub async fn load(conn: &mut PgConnection, id: Id) -> Result<Option<ContentMeta>> {
    let mut query = QueryBuilder::new(format!(
        "SELECT {META_COLUMNS} FROM content c WHERE c.id = "
    ));
    query.push_bind(id.get());
    let row: Option<MetaRow> = query.build_query_as().fetch_optional(conn).await?;
    Ok(row.map(ContentMeta::from))
}

/// Holds the item's shared row until the transaction ends and answers it as
/// it is now; `404` once it is deleted, as a read of it would answer. An
/// edit takes it before the item's other rows, as a delete, a hide and a
/// takedown do, and decides on what it answers: what it read before its
/// transaction may be gone or hidden since. An item in an album holds the
/// album first, and a comment its own row.
pub async fn hold(conn: &mut PgConnection, id: Id) -> Result<ContentMeta> {
    let mut query = QueryBuilder::new(format!(
        "SELECT {META_COLUMNS} FROM content c WHERE c.id = "
    ));
    // Not `FOR UPDATE`: rows that reference the item (reactions, comments,
    // what the spam check records) are still written meanwhile.
    query
        .push_bind(id.get())
        .push(" AND c.state <> 'deleted' FOR NO KEY UPDATE");
    let row: Option<MetaRow> = query.build_query_as().fetch_optional(conn).await?;
    row.map(ContentMeta::from)
        .ok_or_else(|| Error::not_found("content"))
}

/// Holds the shared rows of items `ids` until the transaction ends, before
/// a statement that changes many: in the order of their ids, whatever order
/// that statement finds them in, so that two such changes, or one and an
/// erasure, never wait for each other in a circle. An album's own row is
/// held before those of what is in it ([`hold`]).
pub async fn hold_all(conn: &mut PgConnection, ids: &[i64]) -> Result<()> {
    sqlx::query_scalar!(
        "SELECT id FROM content WHERE id = ANY($1) ORDER BY id FOR NO KEY UPDATE",
        ids
    )
    .fetch_all(conn)
    .await?;
    Ok(())
}

/// The rows of `content` among `ids` without visibility checks, in one
/// query; ids with no row are left out.
pub async fn load_all(conn: &mut PgConnection, ids: &[Id]) -> Result<Vec<ContentMeta>> {
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut query = QueryBuilder::new(format!(
        "SELECT {META_COLUMNS} FROM content c WHERE c.id = ANY("
    ));
    query.push_bind(ids).push(")");
    let rows: Vec<MetaRow> = query.build_query_as().fetch_all(conn).await?;
    Ok(rows.into_iter().map(ContentMeta::from).collect())
}

#[derive(Debug, Clone)]
pub struct NewContent {
    pub kind: &'static str,
    pub author_id: Id,
    pub anonymous: bool,
    pub context_id: Option<Id>,
    pub audience: Audience,
    pub state: ContentState,
    pub moderation: Moderation,
    pub publish_at: Option<DateTime<Utc>>,
    pub comments_enabled: bool,
}

/// Inserts the shared row and its counters; the module inserts its own row
/// with the same id in the same transaction.
pub async fn insert(conn: &mut PgConnection, id: Id, new: &NewContent) -> Result<()> {
    sqlx::query!(
        "INSERT INTO content (id, kind, author_id, anonymous, context_id, audience, state, moderation,
                              publish_at, published_at, comments_enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, CASE WHEN $7 = 'published'::content_state THEN now() END, $10)",
        id.get(),
        new.kind,
        new.author_id.get(),
        new.anonymous,
        new.context_id.map(Id::get),
        new.audience as Audience,
        new.state as ContentState,
        new.moderation as Moderation,
        new.publish_at,
        new.comments_enabled,
    )
    .execute(&mut *conn)
    .await?;
    insert_stats(conn, id).await
}

async fn insert_stats(conn: &mut PgConnection, id: Id) -> Result<()> {
    sqlx::query!(
        "INSERT INTO content_stats (content_id) VALUES ($1)",
        id.get()
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// A new item behind a gate ([`Gate`]).
#[derive(Debug, Clone)]
pub struct NewGated {
    pub kind: &'static str,
    pub author_id: Id,
    /// The name of the gate that says who may read it.
    pub gate: &'static str,
    pub moderation: Moderation,
}

/// [`insert`] for an item behind a gate, published at once: its audience is
/// `private`, in no context and without comments, as the database holds it
/// to, and it isn't announced ([`announce`]) for feeds to show.
pub async fn insert_gated(conn: &mut PgConnection, id: Id, new: &NewGated) -> Result<()> {
    sqlx::query!(
        "INSERT INTO content (id, kind, author_id, audience, state, moderation, published_at,
                              comments_enabled, gate)
         VALUES ($1, $2, $3, 'private', 'published', $4, now(), FALSE, $5)",
        id.get(),
        new.kind,
        new.author_id.get(),
        new.moderation as Moderation,
        new.gate,
    )
    .execute(&mut *conn)
    .await?;
    insert_stats(conn, id).await
}

/// Limits who may see items to `roles` (on top of their audience), or
/// lifts the limit with `None`. Besides holders of a listed role only the
/// author sees them: lists make no exception for staff, who open one by id
/// only through an open report or an elevation, each read audited
/// ([`visible`]).
pub async fn set_allowed_roles(
    conn: &mut PgConnection,
    ids: &[Id],
    roles: Option<&[String]>,
) -> Result<()> {
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    sqlx::query!(
        "UPDATE content SET allowed_roles = $2 WHERE id = ANY($1) AND allowed_roles IS DISTINCT FROM $2",
        &ids,
        roles as Option<&[String]>,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Moves an item to `state`, stamping `published_at` the first time it's published.
pub async fn set_state(conn: &mut PgConnection, id: Id, state: ContentState) -> Result<()> {
    sqlx::query!(
        "UPDATE content SET state = $2, updated_at = now(),
             published_at = CASE WHEN $2 = 'published'::content_state THEN COALESCE(published_at, now())
                                 ELSE published_at END
         WHERE id = $1",
        id.get(),
        state as ContentState,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Saves an edit to what every kind lets its author change: the audience,
/// with its picks, and whether the item takes comments. `None` for what the
/// edit doesn't ask for, which stays as it is now rather than as the edit
/// read it. Picks are written only with audience `selected`; any other
/// audience takes the item's picks away. Profiles newly picked are
/// announced ([`PicksAdded`]), so they get the item in their home feeds.
pub async fn set_shared(
    conn: &mut PgConnection,
    state: &AppState,
    id: Id,
    audience: Option<(Audience, &Picks)>,
    comments_enabled: Option<bool>,
) -> Result<()> {
    let none = Picks::default();
    let picks = audience.map(|(audience, picks)| match audience {
        Audience::Selected => picks,
        _ => &none,
    });
    sqlx::query!(
        "UPDATE content SET audience = COALESCE($2, audience),
                            selected_roles = COALESCE($3, selected_roles),
                            comments_enabled = COALESCE($4, comments_enabled),
                            updated_at = now()
         WHERE id = $1",
        id.get(),
        audience.map(|(audience, _)| audience) as Option<Audience>,
        picks.map(|picks| picks.roles.as_slice()) as Option<&[String]>,
        comments_enabled,
    )
    .execute(&mut *conn)
    .await?;
    let Some(picks) = picks else {
        return Ok(());
    };
    let added = set_picked_profiles(&mut *conn, id, &picks.profiles).await?;
    if !added.is_empty() {
        let event = PicksAdded {
            item_id: id,
            profiles: added,
        };
        una_kernel::publish(conn, state.ids(), &event).await?;
    }
    Ok(())
}

/// Roles that can't be picked for the audience `selected`: those the
/// platform gives by standing. `guest` is anyone; `member` is everyone in
/// good standing (the audience `members` is the way to reach them);
/// `account` is every account acting as no profile; and `unconfirmed`,
/// `pending` and `suspended` are accounts the platform restricts. Checks
/// on `content` refuse them too.
pub const UNPICKABLE_ROLES: [&str; 8] = [
    una_kernel::roles::GUEST,
    una_kernel::roles::MEMBER,
    una_kernel::roles::ACCOUNT,
    una_kernel::roles::UNCONFIRMED,
    una_kernel::roles::PENDING,
    una_kernel::roles::SUSPENDED,
    una_kernel::roles::WORKSPACE_GUEST,
    una_kernel::roles::WORKSPACE_ADMIN,
];

/// Who an item with audience `selected` is for, as its author picked:
/// profiles, and roles whose holders see it. Empty for other audiences.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picks {
    /// Sorted, without repeats.
    pub profiles: Vec<Id>,
    /// Sorted, without repeats.
    pub roles: Vec<String>,
}

impl Picks {
    pub fn new(mut profiles: Vec<Id>, mut roles: Vec<String>) -> Self {
        profiles.sort_unstable();
        profiles.dedup();
        roles.sort_unstable();
        roles.dedup();
        Self { profiles, roles }
    }

    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty() && self.roles.is_empty()
    }
}

/// Writes the picks of a new item, inserted with audience `selected` in
/// the same transaction. Nothing for no picks.
pub async fn insert_picks(conn: &mut PgConnection, id: Id, picks: &Picks) -> Result<()> {
    if !picks.roles.is_empty() {
        sqlx::query!(
            "UPDATE content SET selected_roles = $2 WHERE id = $1",
            id.get(),
            &picks.roles,
        )
        .execute(&mut *conn)
        .await?;
    }
    if !picks.profiles.is_empty() {
        let profiles: Vec<i64> = picks.profiles.iter().map(|p| p.get()).collect();
        sqlx::query!(
            "INSERT INTO content_picks (content_id, profile_id) SELECT $1, unnest($2::bigint[])
             ON CONFLICT DO NOTHING",
            id.get(),
            &profiles,
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Makes `profiles` the item's picked profiles, writing only the rows
/// that change: a pick that stays isn't touched, so held copies aren't
/// told of a change there wasn't. Answers the profiles it added. For
/// [`set_shared`] and the importer.
pub async fn set_picked_profiles(
    conn: &mut PgConnection,
    id: Id,
    profiles: &[Id],
) -> Result<Vec<Id>> {
    let profiles: Vec<i64> = profiles.iter().map(|p| p.get()).collect();
    sqlx::query!(
        "DELETE FROM content_picks WHERE content_id = $1 AND profile_id <> ALL($2)",
        id.get(),
        &profiles,
    )
    .execute(&mut *conn)
    .await?;
    if profiles.is_empty() {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_scalar!(
        r#"INSERT INTO content_picks (content_id, profile_id) SELECT $1, unnest($2::bigint[])
           ON CONFLICT DO NOTHING RETURNING profile_id AS "id: Id""#,
        id.get(),
        &profiles,
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Gives items `ids` the audience and picks of item `from`: an album's
/// photos and videos have the album's.
pub async fn copy_shared(conn: &mut PgConnection, from: Id, ids: &[Id]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    hold_all(&mut *conn, &ids).await?;
    sqlx::query!(
        "UPDATE content c SET audience = f.audience, selected_roles = f.selected_roles, updated_at = now()
         FROM content f
         WHERE f.id = $1 AND c.id = ANY($2)
           AND (c.audience, c.selected_roles) IS DISTINCT FROM (f.audience, f.selected_roles)",
        from.get(),
        &ids,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM content_picks p WHERE p.content_id = ANY($2)
           AND NOT EXISTS (SELECT 1 FROM content_picks f WHERE f.content_id = $1 AND f.profile_id = p.profile_id)",
        from.get(),
        &ids,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO content_picks (content_id, profile_id)
         SELECT i, f.profile_id FROM content_picks f CROSS JOIN unnest($2::bigint[]) i
         WHERE f.content_id = $1
         ON CONFLICT DO NOTHING",
        from.get(),
        &ids,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The picks of items among `ids` whose audience is `selected`, in one
/// query. For their authors and staff: nobody else is told who was picked.
pub async fn picks_of(db: &Db, ids: &[Id]) -> Result<std::collections::HashMap<Id, Picks>> {
    if ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT c.id AS "id: Id", c.selected_roles,
                  ARRAY(SELECT p.profile_id FROM content_picks p WHERE p.content_id = c.id
                        ORDER BY p.profile_id) AS "profiles!"
           FROM content c WHERE c.id = ANY($1) AND c.audience = 'selected'"#,
        &ids,
    )
    .fetch_all(db.ro())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let picks = Picks {
                profiles: r.profiles.into_iter().map(Id::from_raw).collect(),
                roles: r.selected_roles,
            };
            (r.id, picks)
        })
        .collect())
}

/// Whether `profile` is among the profiles item `id`'s author picked.
pub async fn picked(conn: &mut PgConnection, id: Id, profile: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM content_picks WHERE content_id = $1 AND profile_id = $2) AS "picked!""#,
        id.get(),
        profile.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// Announces a new item ([`ItemPublished`]) if it starts out published and
/// approved. A draft, a scheduled or a held item is announced when it gets
/// there.
pub async fn announce(
    conn: &mut PgConnection,
    state: &AppState,
    id: Id,
    new: &NewContent,
) -> Result<()> {
    if new.state == ContentState::Published && new.moderation == Moderation::Approved {
        let event = ItemPublished::new(new.kind, id, new.author_id, new.anonymous, new.context_id);
        una_kernel::publish(conn, state.ids(), &event).await?;
    }
    Ok(())
}

impl ContentMeta {
    /// Whether an edit that leaves the item in `state` publishes it for the
    /// first time, so it is announced rather than reported as changed.
    /// `held` is whether the edit left it waiting for a moderator.
    pub fn first_published_by(&self, state: ContentState, held: bool) -> bool {
        self.published_at.is_none()
            && state == ContentState::Published
            && self.moderation == Moderation::Approved
            && !held
    }
}
