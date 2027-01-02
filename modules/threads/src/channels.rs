//! Channels: where a group's threads are. A group's admins make them, and
//! making the first is what turns threads on there.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{Postgres, QueryBuilder};
use una_acl::Acl;
use una_content::{Audience, Contexts, ViewerCtx, ViewerValues, page_to_change};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query, Valid};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::gate::push_readable;
use crate::{ThreadsSettings, follows, permissions};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_channels, create_channel))
        .routes(routes!(get_channel, update_channel))
}

/// Who reads a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "thread_readers", rename_all = "lowercase")]
#[schema(as = ThreadReaders)]
pub enum Readers {
    /// The group's members.
    Members,
    /// Anyone, guests too, while the group is public.
    Everyone,
}

/// Who starts threads in a channel. Whoever may post in the group replies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "thread_starters", rename_all = "lowercase")]
#[schema(as = ThreadStarters)]
pub enum Starters {
    /// Whoever may post in the group.
    Members,
    /// The group's admins.
    Admins,
}

/// What the signed-in viewer may do in a channel.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct ThreadChannelViewer {
    /// Start a thread.
    pub can_start: bool,
    pub can_reply: bool,
    /// Change the channel, as an admin of its group.
    pub can_manage: bool,
    /// Whether they are told of new threads in it.
    pub following: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ThreadChannel {
    pub id: Id,
    /// The group it is in.
    pub context_id: Id,
    /// Its name in addresses, unique in its group.
    pub slug: String,
    pub name: String,
    /// What it is for; empty when nobody said.
    pub purpose: String,
    /// Channels are listed by this, then by when they were made.
    pub position: i32,
    pub readers: Readers,
    pub starters: Starters,
    /// An archived channel is read and written in no more.
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// `null` for guests.
    pub viewer: Option<ThreadChannelViewer>,
}

/// A channel's row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct Channel {
    pub(crate) id: Id,
    pub(crate) context_id: Id,
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) purpose: String,
    pub(crate) position: i32,
    pub(crate) readers: Readers,
    pub(crate) starters: Starters,
    pub(crate) archived_at: Option<DateTime<Utc>>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) updated_at: DateTime<Utc>,
}

const COLUMNS: &str = "ch.id, ch.context_id, ch.slug, ch.name, ch.purpose, ch.position, ch.readers, \
                       ch.starters, ch.archived_at, ch.created_at, ch.updated_at";

/// The channel `id`, if the viewer may read it.
pub(crate) async fn readable(state: &AppState, ctx: &ViewerCtx, id: Id) -> Result<Channel> {
    let mut query = QueryBuilder::new(format!(
        "SELECT {COLUMNS} FROM thread_channels ch WHERE ch.id = "
    ));
    query.push_bind(id.get());
    read(state, ctx, query)
        .await?
        .ok_or(Error::not_found("channel"))
}

/// The channel the message `message` is in, if the viewer may read it. The
/// message itself is another question.
pub(crate) async fn readable_of(
    state: &AppState,
    ctx: &ViewerCtx,
    message: Id,
) -> Result<Option<Channel>> {
    let mut query = QueryBuilder::new(format!(
        "SELECT {COLUMNS} FROM thread_messages m JOIN thread_channels ch ON ch.id = m.channel_id WHERE m.id = "
    ));
    query.push_bind(message.get());
    read(state, ctx, query).await
}

async fn read(
    state: &AppState,
    ctx: &ViewerCtx,
    mut query: QueryBuilder<Postgres>,
) -> Result<Option<Channel>> {
    query.push(" AND ");
    push_readable(
        &mut query,
        &state.ext::<Contexts>(),
        "ch",
        ViewerValues::Bound(ctx),
    );
    Ok(query
        .build_query_as()
        .fetch_optional(state.db().ro())
        .await?)
}

/// The channel the message `id` is in, whoever asks.
pub(crate) async fn of_message(state: &AppState, id: Id) -> Result<Option<Channel>> {
    Ok(sqlx::query_as!(
        Channel,
        r#"SELECT ch.id AS "id: Id", ch.context_id AS "context_id: Id", ch.slug, ch.name, ch.purpose,
                  ch.position, ch.readers AS "readers: Readers", ch.starters AS "starters: Starters",
                  ch.archived_at, ch.created_at, ch.updated_at
           FROM thread_messages m JOIN thread_channels ch ON ch.id = m.channel_id WHERE m.id = $1"#,
        id.get(),
    )
    .fetch_optional(state.db().ro())
    .await?)
}

/// Whether `profile` writes in the channel: it may post in the group, and
/// the channel isn't archived.
pub(crate) async fn check_writes(state: &AppState, profile: Id, channel: &Channel) -> Result<()> {
    if channel.archived_at.is_some() {
        return Err(Error::forbidden("channel_archived"));
    }
    state
        .ext::<Contexts>()
        .posting_audience(state, profile, channel.context_id, Audience::Context)
        .await?;
    Ok(())
}

/// Whether `profile` starts threads in the channel, where it writes already
/// ([`check_writes`]).
pub(crate) async fn check_starts(state: &AppState, profile: Id, channel: &Channel) -> Result<()> {
    if channel.starters == Starters::Admins
        && !state
            .ext::<Contexts>()
            .runs(state, profile, channel.context_id)
            .await?
    {
        return Err(Error::forbidden("admins_only"));
    }
    Ok(())
}

/// What the viewer may do in the channels of one group, asked once for all
/// of them.
#[derive(Default)]
struct Standing {
    writes: bool,
    runs: bool,
    follows: Vec<Id>,
}

impl Standing {
    /// `None` for a guest.
    async fn load(state: &AppState, viewer: &MaybeViewer, context: Id) -> Result<Option<Self>> {
        let Some(viewer) = &viewer.0 else {
            return Ok(None);
        };
        let Some(profile) = viewer.profile_id else {
            return Ok(Some(Self::default()));
        };
        let contexts = state.ext::<Contexts>();
        let posts = match contexts
            .posting_audience(state, profile, context, Audience::Context)
            .await
        {
            Ok(_) => true,
            Err(Error::Forbidden { .. } | Error::NotFound { .. }) => false,
            Err(e) => return Err(e),
        };
        // Someone suspended runs nothing while that lasts, whatever their
        // role there.
        let runs =
            viewer.roles.limited().is_none() && contexts.runs(state, profile, context).await?;
        Ok(Some(Self {
            writes: posts && state.ext::<Acl>().allows(&viewer.roles, permissions::POST),
            runs,
            follows: follows::channels_of(state, profile, context).await?,
        }))
    }

    fn in_channel(&self, channel: &Channel) -> ThreadChannelViewer {
        let open = self.writes && channel.archived_at.is_none();
        ThreadChannelViewer {
            can_start: open && (self.runs || channel.starters == Starters::Members),
            can_reply: open,
            can_manage: self.runs,
            following: self.follows.contains(&channel.id),
        }
    }
}

fn shown(channel: Channel, standing: Option<&Standing>) -> ThreadChannel {
    let viewer = standing.map(|s| s.in_channel(&channel));
    ThreadChannel {
        id: channel.id,
        context_id: channel.context_id,
        slug: channel.slug,
        name: channel.name,
        purpose: channel.purpose,
        position: channel.position,
        readers: channel.readers,
        starters: channel.starters,
        archived_at: channel.archived_at,
        created_at: channel.created_at,
        updated_at: channel.updated_at,
        viewer,
    }
}

/// The channel as the viewer is answered it.
pub(crate) async fn show(
    state: &AppState,
    viewer: &MaybeViewer,
    channel: Channel,
) -> Result<ThreadChannel> {
    let standing = Standing::load(state, viewer, channel.context_id).await?;
    Ok(shown(channel, standing.as_ref()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ThreadChannelQuery {
    /// The group.
    pub context_id: Id,
    /// The archived channels, in place of the others.
    #[serde(default)]
    pub archived: bool,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ChannelCursor(i32, Id);

/// The channels of a group that the viewer may read, in the group's order:
/// all of them for its members, and those open to everyone for anyone else
/// while the group is public.
#[utoipa::path(
    get, path = "/threads/channels", tag = "threads", operation_id = "listThreadChannels", security((), ("session" = []), ("bearer" = [])),
    params(ThreadChannelQuery),
    responses((status = 200, body = Page<ThreadChannel>)),
)]
async fn list_channels(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<ThreadChannelQuery>,
) -> ApiResult<Json<Page<ThreadChannel>>> {
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<ChannelCursor> = request.after()?;
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let mut sql = QueryBuilder::new(format!(
        "SELECT {COLUMNS} FROM thread_channels ch WHERE ch.context_id = "
    ));
    sql.push_bind(query.context_id.get());
    sql.push(if query.archived {
        " AND ch.archived_at IS NOT NULL AND "
    } else {
        " AND ch.archived_at IS NULL AND "
    });
    push_readable(
        &mut sql,
        &state.ext::<Contexts>(),
        "ch",
        ViewerValues::Bound(&ctx),
    );
    if let Some(ChannelCursor(position, id)) = after {
        sql.push(" AND (ch.position, ch.id) > (")
            .push_bind(position)
            .push(", ")
            .push_bind(id.get())
            .push(")");
    }
    sql.push(" ORDER BY ch.position, ch.id LIMIT ")
        .push_bind(request.fetch_limit());
    let rows: Vec<Channel> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let page = Page::from_overfetch(rows, request.limit(), |c| ChannelCursor(c.position, c.id));
    let standing = if page.items.is_empty() {
        None
    } else {
        Standing::load(&state, &viewer, query.context_id).await?
    };
    Ok(Json(page.map(|channel| shown(channel, standing.as_ref()))))
}

/// A channel the viewer may read.
#[utoipa::path(
    get, path = "/threads/channels/{id}", tag = "threads", operation_id = "getThreadChannel", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, body = ThreadChannel), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_channel(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<ThreadChannel>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let channel = readable(&state, &ctx, id).await?;
    Ok(Json(show(&state, &viewer, channel).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewThreadChannel {
    /// The group to make it in.
    pub context_id: Id,
    /// Its name in addresses, unique in the group: 1 to 60 lowercase
    /// letters, digits and dashes.
    pub slug: String,
    /// 1 to 80 characters.
    pub name: String,
    /// What it is for, up to 500 characters.
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub position: i32,
    /// `members` unless given.
    pub readers: Option<Readers>,
    /// `members` unless given.
    pub starters: Option<Starters>,
}

/// Fields to change; omitted ones stay.
#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct ThreadChannelChanges {
    /// 1 to 60 lowercase letters, digits and dashes.
    pub slug: Option<String>,
    /// 1 to 80 characters.
    pub name: Option<String>,
    /// Up to 500 characters.
    pub purpose: Option<String>,
    pub position: Option<i32>,
    pub readers: Option<Readers>,
    pub starters: Option<Starters>,
    /// `true` closes it to new messages and edits; `false` opens it again.
    pub archived: Option<bool>,
}

fn check_slug(checks: &mut Checks, slug: &str) {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    checks.fail_if(
        slug.is_empty()
            || slug.len() > 60
            || !slug.chars().all(plain)
            || slug.starts_with('-')
            || slug.ends_with('-'),
        "slug",
        "invalid_slug",
        "Use 1 to 60 lowercase letters, digits and dashes.",
    );
}

fn check_name(checks: &mut Checks, name: &str) -> String {
    let name = name.trim().to_owned();
    checks.fail_if(
        !(1..=80).contains(&name.chars().count()),
        "name",
        "invalid_length",
        "Use 1 to 80 characters.",
    );
    name
}

fn check_purpose(checks: &mut Checks, purpose: &str) -> String {
    let purpose = purpose.trim().to_owned();
    checks.fail_if(
        purpose.chars().count() > 500,
        "purpose",
        "too_long",
        "Use at most 500 characters.",
    );
    purpose
}

fn check_position(checks: &mut Checks, position: i32) {
    checks.fail_if(
        !(0..=10_000).contains(&position),
        "position",
        "out_of_range",
        "Must be 0 to 10000.",
    );
}

impl Validate for NewThreadChannel {
    type Checked = Self;

    fn validate(mut self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        check_slug(&mut checks, &self.slug);
        self.name = check_name(&mut checks, &self.name);
        self.purpose = check_purpose(&mut checks, &self.purpose);
        check_position(&mut checks, self.position);
        checks.finish(self)
    }
}

impl Validate for ThreadChannelChanges {
    type Checked = Self;

    fn validate(mut self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        if let Some(slug) = &self.slug {
            check_slug(&mut checks, slug);
        }
        self.name = self.name.map(|name| check_name(&mut checks, &name));
        self.purpose = self.purpose.map(|p| check_purpose(&mut checks, &p));
        if let Some(position) = self.position {
            check_position(&mut checks, position);
        }
        checks.finish(self)
    }
}

/// Refuses to open a channel to everyone in a group that isn't public. One
/// open already goes back to the members by itself when its group closes.
async fn check_open(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    context: Id,
    readers: Readers,
) -> Result<()> {
    if readers == Readers::Everyone && !state.ext::<Contexts>().is_open(conn, context).await? {
        return Err(Error::invalid(
            "readers",
            "group_not_public",
            "Only a public group's channels can be open to everyone.",
        ));
    }
    Ok(())
}

/// Makes a channel in a group, as its admin. Staff who manage every group
/// may too, audited.
#[utoipa::path(
    post, path = "/threads/channels", tag = "threads", operation_id = "createThreadChannel",
    request_body = NewThreadChannel,
    responses(
        (status = 201, body = ThreadChannel),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`slug_taken` or `channel_limit`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_channel(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(new): Valid<NewThreadChannel>,
) -> ApiResult<(StatusCode, Json<ThreadChannel>)> {
    let (mut tx, page) = page_to_change(&state, &viewer, new.context_id).await?;
    if !page.posted_into {
        return Err(Error::not_found("group").into());
    }
    let readers = new.readers.unwrap_or(Readers::Members);
    check_open(&mut tx, &state, new.context_id, readers).await?;
    // The group's row, so that two made at once count each other.
    let made = sqlx::query_scalar!(
        r#"SELECT (SELECT count(*) FROM thread_channels WHERE context_id = p.id) AS "n!"
           FROM profiles p WHERE p.id = $1 FOR NO KEY UPDATE"#,
        new.context_id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if made >= i64::from(state.settings().get::<ThreadsSettings>().max_channels) {
        return Err(Error::conflict("channel_limit").into());
    }
    let channel = sqlx::query_as!(
        Channel,
        r#"INSERT INTO thread_channels (id, context_id, slug, name, purpose, position, readers, starters)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
           RETURNING id AS "id: Id", context_id AS "context_id: Id", slug, name, purpose, position,
                     readers AS "readers: Readers", starters AS "starters: Starters", archived_at,
                     created_at, updated_at"#,
        state.new_id()?.get(),
        new.context_id.get(),
        new.slug,
        new.name,
        new.purpose,
        new.position,
        readers as Readers,
        new.starters.unwrap_or(Starters::Members) as Starters,
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "slug_taken"))?;
    page.audit_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        "threads.channel_create",
        json!({ "channel": channel.id, "slug": channel.slug }),
    )
    .await?;
    tx.commit().await?;
    let channel = show(&state, &MaybeViewer(Some(viewer)), channel).await?;
    Ok((StatusCode::CREATED, Json(channel)))
}

/// Changes a channel, as an admin of its group. Staff who manage every
/// group may too, audited.
#[utoipa::path(
    patch, path = "/threads/channels/{id}", tag = "threads", operation_id = "updateThreadChannel",
    params(("id" = Id, Path)), request_body = ThreadChannelChanges,
    responses(
        (status = 200, body = ThreadChannel),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`slug_taken`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_channel(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(changes): Valid<ThreadChannelChanges>,
) -> ApiResult<Json<ThreadChannel>> {
    let context = context_of(&state, id).await?;
    let (mut tx, page) = page_to_change(&state, &viewer, context)
        .await
        // Worded as a channel that isn't there: a secret group isn't given
        // away by which of the two is said.
        .map_err(|e| match e {
            Error::NotFound { .. } => Error::not_found("channel"),
            e => e,
        })?;
    if let Some(readers) = changes.readers {
        check_open(&mut tx, &state, context, readers).await?;
    }
    let channel = sqlx::query_as!(
        Channel,
        r#"UPDATE thread_channels
           SET slug = COALESCE($2, slug), name = COALESCE($3, name), purpose = COALESCE($4, purpose),
               position = COALESCE($5, position), readers = COALESCE($6, readers),
               starters = COALESCE($7, starters),
               archived_at = CASE WHEN $8::boolean IS NULL THEN archived_at
                                  WHEN $8 THEN COALESCE(archived_at, now()) END,
               updated_at = now()
           WHERE id = $1
           RETURNING id AS "id: Id", context_id AS "context_id: Id", slug, name, purpose, position,
                     readers AS "readers: Readers", starters AS "starters: Starters", archived_at,
                     created_at, updated_at"#,
        id.get(),
        changes.slug,
        changes.name,
        changes.purpose,
        changes.position,
        changes.readers as Option<Readers>,
        changes.starters as Option<Starters>,
        changes.archived,
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "slug_taken"))?
    .ok_or(Error::not_found("channel"))?;
    page.audit_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        "threads.channel_edit",
        json!({ "channel": id, "slug": channel.slug }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        show(&state, &MaybeViewer(Some(viewer)), channel).await?,
    ))
}

async fn context_of(state: &AppState, channel: Id) -> Result<Id> {
    sqlx::query_scalar!(
        r#"SELECT context_id AS "id: Id" FROM thread_channels WHERE id = $1"#,
        channel.get(),
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("channel"))
}
