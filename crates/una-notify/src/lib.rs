//! In-app notifications.
//!
//! Each notification is written when its event happens (UNA computed them
//! on every read by joining subscriptions). Unread ones about the same thing
//! coalesce, a retried delivery never counts twice, blocked profiles never
//! notify each other, and a profile is never told about content it can't
//! see. Every change pushes the unread count over realtime.
//!
//! Each kind goes out on the channels its declaration offers, as the site's
//! defaults and the recipient's choices say ([`prefs`]). A notification's
//! row is written when it goes out on any channel, with the channels it is
//! for; the list and the unread count are of the in-app ones. Email goes
//! out after a hold, gathered per recipient ([`email`]); push at once, to
//! each device of the recipient's account ([`push`]). A kind about no
//! content or profile words its emails and pushes itself, when they're
//! sent, as standing notifications that last until what they're about is
//! seen ([`outgoing`]); its module ends them with [`forget`].

mod about;
mod admin;
mod email;
mod export;
mod forget;
pub mod outgoing;
pub mod prefs;
pub mod push;
mod stream;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub use about::NotificationItem;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use una_content::{ContentState, ViewerCtx};
use una_core::{Id, Page, Result};
use una_graph::events::{Befriended, Blocked, Followed, FriendRequested};
use una_identity::events::ProfileDeleted;
use una_identity::{Profile, Viewer};
use una_kernel::http::{ApiResult, Json, Query};
use una_kernel::{
    AppState, BlockSpec, Channel, Envelope, Job, ListParams, Manifest, Module, NoParams, Registrar,
};
use una_social::events::{CommentCreated, Mentioned, Reacted};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub struct NotifyModule;

impl Module for NotifyModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "notify",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["graph", "social", "realtime"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_content::Cards>();
        r.requires::<una_content::Contexts>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_identity::SessionDevices>();
        r.requires::<una_mail::Branding>();
        r.requires::<una_mail::Composers>();
        r.requires::<una_realtime::SyncSources>();
        r.requires::<una_social::kind::Paths>();
        extensions(r);
        r.job::<email::SendEmails>();
        r.job::<push::send::FanOut>();
        r.job::<push::send::SendPush>();
        r.gauges("notify", email::gauges);
        r.extension(|state: AppState| async move { prefs::AdminDefaults::load(state.db()).await });
        r.on_change(prefs::CHANGE_TOPIC, |state: AppState| async move {
            state.ext::<prefs::AdminDefaults>().reload(state.db()).await
        });
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        r.install(|state: AppState| async move {
            email::Compose::install(&state);
            state
                .ext::<una_identity::export::ExportSources>()
                .install(Arc::new(export::NotificationsExport))?;
            state
                .ext::<una_realtime::SyncSources>()
                .install(Arc::new(stream::NotificationsSync));
            state
                .ext::<una_identity::SessionDevices>()
                .install(Arc::new(push::devices::Devices));
            Ok(())
        });
        graph_subscribers(r);
        social_subscribers(r);
        r.on(
            "forget_profile",
            |state: AppState, e: Envelope<ProfileDeleted>| async move {
                forget::forget_profile(&state, e.event.profile_id).await
            },
        );
        r.job::<PruneDeliveries>();
        r.cron("notify.prune_deliveries", "0 40 3 * * *", PruneDeliveries);
        blocks(r);
        r.routes(
            OpenApiRouter::new()
                .routes(routes!(list))
                .routes(routes!(unread_count))
                .routes(routes!(mark_read))
                .routes(routes!(prefs::get_settings, prefs::update_settings))
                .routes(routes!(admin::list_defaults, admin::update_defaults))
                .routes(routes!(push::devices::register))
                .routes(routes!(push::devices::unregister)),
        );
    }
}

/// The settings, config and extensions the module keeps.
fn extensions(r: &mut Registrar<'_>) {
    r.settings::<email::NotifySettings>();
    r.config::<push::PushConfig>("push");
    r.extension(|state: AppState| async move {
        let config: push::PushConfig = state.config().section("push")?;
        push::Pusher::new(&config, state.config().environment)
    });
    // Discovery states the services from here, so what it states is what
    // registration takes.
    r.extension(|state: AppState| async move {
        let config: push::PushConfig = state.config().section("push")?;
        let mut services = Vec::new();
        for service in &config.providers {
            if !services.contains(service) {
                services.push(*service);
            }
        }
        // A browser subscribes with the VAPID public key.
        let vapid_public_key = if services.contains(&una_kernel::PushService::Webpush) {
            push::webpush::vapid_public_key(&config)?
        } else {
            None
        };
        Ok(una_kernel::PushInfo {
            services,
            vapid_public_key,
        })
    });
    r.extension(|_state: AppState| async { Ok(outgoing::Describers::default()) });
}

fn graph_subscribers(r: &mut Registrar<'_>) {
    r.on(
        "followed",
        |state: AppState, e: Envelope<Followed>| async move {
            let n = Note::new(
                e.event.followee_id,
                "graph.followed",
                e.event.follower_id,
                "graph.followed".into(),
            );
            deliver(&state, e.id, n).await
        },
    );
    r.on(
        "friend_requested",
        |state: AppState, e: Envelope<FriendRequested>| async move {
            let group = format!("graph.friend_requested:{}", e.event.from_id);
            deliver(
                &state,
                e.id,
                Note::new(
                    e.event.to_id,
                    "graph.friend_requested",
                    e.event.from_id,
                    group,
                ),
            )
            .await
        },
    );
    r.on(
        "befriended",
        |state: AppState, e: Envelope<Befriended>| async move {
            let group = format!("graph.befriended:{}", e.event.accepted_by);
            deliver(
                &state,
                e.id,
                Note::new(
                    e.event.requested_by,
                    "graph.befriended",
                    e.event.accepted_by,
                    group,
                ),
            )
            .await
        },
    );
    r.on(
        "blocked",
        |state: AppState, e: Envelope<Blocked>| async move {
            forget_between(&state, e.event.blocker_id, e.event.blocked_id).await
        },
    );
}

fn social_subscribers(r: &mut Registrar<'_>) {
    r.on(
        "commented",
        |state: AppState, e: Envelope<CommentCreated>| async move { commented(&state, e).await },
    );
    r.on(
        "reacted",
        |state: AppState, e: Envelope<Reacted>| async move {
            let Some(author) = author_of(&state, e.event.target_id).await? else {
                return Ok(());
            };
            let note = Note {
                object_id: Some(e.event.target_id),
                data: json!({ "kind": e.event.kind }),
                ..Note::new(
                    author,
                    "social.reacted",
                    e.event.profile_id,
                    format!("social.reacted:{}", e.event.target_id),
                )
            };
            deliver(&state, e.id, note).await
        },
    );
    r.on(
        "mentioned",
        |state: AppState, e: Envelope<Mentioned>| async move {
            let note = Note {
                object_id: Some(e.event.content_id),
                ..Note::new(
                    e.event.profile_id,
                    "social.mentioned",
                    e.event.by_id,
                    format!("social.mentioned:{}", e.event.content_id),
                )
            };
            deliver(&state, e.id, note).await
        },
    );
}

/// The blocks and the sync type the module offers.
fn blocks(r: &mut Registrar<'_>) {
    r.block(BlockSpec::new::<ListParams>(
        "notify.list",
        "The viewer's notifications, newest first.",
        "/notifications",
        true,
    ));
    r.block(BlockSpec::new::<NoParams>(
        "notify.settings",
        "The acting profile's notification settings: each kind and the channels it goes out on.",
        "/me/notification-settings",
        false,
    ));
    r.sync_type(una_kernel::PayloadSpec::of::<Notification>(
        "notification",
        "A notification, as `listNotifications` lists it.",
    ));
}

/// One notification to write. Unread notes with the same `group_key`
/// for a recipient coalesce, when the app shows both or neither of them:
/// one it doesn't show never merges into (and bumps) one it shows.
pub struct Note {
    pub recipient: Id,
    pub kind: &'static str,
    /// Whose doing it is; `None` for the site's own ([`Note::from_site`]).
    pub actor: Option<Id>,
    /// Content the recipient must be able to see, or nothing is sent.
    pub object_id: Option<Id>,
    pub data: Value,
    pub group_key: String,
}

impl Note {
    pub fn new(recipient: Id, kind: &'static str, actor: Id, group_key: String) -> Self {
        Self {
            recipient,
            kind,
            actor: Some(actor),
            object_id: None,
            data: json!({}),
            group_key,
        }
    }

    /// A note of the site's own, which is nobody's doing: a payment that
    /// failed, say.
    pub fn from_site(recipient: Id, kind: &'static str, group_key: String) -> Self {
        Self {
            recipient,
            kind,
            actor: None,
            object_id: None,
            data: json!({}),
            group_key,
        }
    }
}

async fn author_of(state: &AppState, content: Id) -> anyhow::Result<Option<Id>> {
    let mut conn = state.db().rw().acquire().await?;
    Ok(una_content::load(&mut conn, content)
        .await?
        .filter(|c| !c.anonymous)
        .map(|c| c.author_id))
}

async fn commented(state: &AppState, e: Envelope<CommentCreated>) -> anyhow::Result<()> {
    let CommentCreated {
        comment_id,
        target_id,
        parent_id,
        author_id,
    } = e.event;
    let data = json!({ "comment_id": comment_id });
    let target_author = author_of(state, target_id).await?;
    if let Some(recipient) = target_author {
        let note = Note {
            object_id: Some(target_id),
            data: data.clone(),
            ..Note::new(
                recipient,
                "social.comment",
                author_id,
                format!("social.comment:{target_id}"),
            )
        };
        deliver(state, e.id, note).await?;
    }
    if let Some(parent) = parent_id {
        let parent_author = author_of(state, parent).await?;
        if let Some(recipient) = parent_author.filter(|p| Some(*p) != target_author) {
            let note = Note {
                object_id: Some(target_id),
                data,
                ..Note::new(
                    recipient,
                    "social.reply",
                    author_id,
                    format!("social.reply:{parent}"),
                )
            };
            deliver(state, e.id, note).await?;
        }
    }
    Ok(())
}

/// What a recipient would be allowed to see. A notification goes by the
/// item's audience, never by what staff may look at: the view
/// permissions (`content.view_unpublished` and the like) aren't asked, whoever
/// holds them.
async fn recipient_ctx(state: &AppState, profile: Id) -> Result<Option<ViewerCtx>> {
    let Some(account) = sqlx::query_scalar!(
        r#"SELECT account_id AS "id: Id" FROM profiles WHERE id = $1"#,
        profile.get()
    )
    .fetch_optional(state.db().ro())
    .await?
    else {
        return Ok(None);
    };
    let memberships = state
        .ext::<una_content::Contexts>()
        .memberships(state, profile)
        .await?;
    Ok(Some(ViewerCtx {
        signed_in: true,
        acting: Some(profile),
        owned: una_identity::owned_profile_ids(state.db(), account).await?,
        reveal_anonymous: false,
        moderates: memberships
            .iter()
            .filter(|m| m.moderates)
            .map(|m| m.context)
            .collect(),
        contexts: memberships.into_iter().map(|m| m.context).collect(),
        roles: una_identity::profile_roles(state, profile)
            .await?
            .iter()
            .map(str::to_owned)
            .collect(),
        // No reader: nothing past the audience, no elevation, no report.
        ..ViewerCtx::default()
    }))
}

/// Writes a notification for event `event`, at most once per recipient,
/// and pushes the new unread count. For other modules' subscribers.
pub async fn deliver(state: &AppState, event: Id, note: Note) -> anyhow::Result<()> {
    deliver_all(state, event, vec![note]).await
}

/// [`deliver`] for many notes at once, as a fan-out to followers or staff
/// sends them: the channels every recipient gets a kind on are read in one
/// query per kind, not one per recipient.
pub async fn deliver_all(state: &AppState, event: Id, notes: Vec<Note>) -> anyhow::Result<()> {
    for note in &notes {
        // A kind is declared with what it carries (`Registrar::notification`),
        // which is how the API document describes `data` to clients.
        let Some(spec) = state.notifications().iter().find(|n| n.kind == note.kind) else {
            anyhow::bail!("notification kind `{}` isn't registered", note.kind);
        };
        if let Err(why) = spec.check(&note.data) {
            anyhow::bail!(
                "`{}` notification's data isn't what its kind declares: {why}",
                note.kind
            );
        }
        // A standing kind's rows are deleted when they're done with, which
        // the app's list and its unread count couldn't follow.
        if state.ext::<outgoing::Describers>().has(note.kind)
            && spec.default_for(Channel::InApp).is_some()
        {
            anyhow::bail!(
                "notification kind `{}` has a describer, so it can't be shown in the app",
                note.kind
            );
        }
    }
    let notes = undelivered(state, event, notes).await?;
    let mut recipients: HashMap<&'static str, Vec<Id>> = HashMap::new();
    for note in &notes {
        recipients
            .entry(note.kind)
            .or_default()
            .push(note.recipient);
    }
    let mut channels: HashMap<(&'static str, Id), i16> = HashMap::new();
    for (kind, ids) in recipients {
        for (id, bits) in prefs::resolve(state, kind, &ids).await? {
            channels.insert((kind, id), bits);
        }
    }
    for note in notes {
        let bits = channels
            .get(&(note.kind, note.recipient))
            .copied()
            .unwrap_or(0);
        write(state, event, note, bits).await?;
    }
    Ok(())
}

/// The notes `event` still has to write: not an actor's to itself, and not
/// ones to a recipient it reached before. A job that failed far into a
/// fan-out would otherwise read again what each of those may see, and may
/// never get to the rest; the insert in [`write`] is what keeps a delivery
/// from happening twice. Standing kinds keep no record to go by.
async fn undelivered(
    state: &AppState,
    event: Id,
    mut notes: Vec<Note>,
) -> anyhow::Result<Vec<Note>> {
    let describers = state.ext::<outgoing::Describers>();
    notes.retain(|n| n.actor != Some(n.recipient));
    let recorded: Vec<i64> = notes
        .iter()
        .filter(|n| !describers.has(n.kind))
        .map(|n| n.recipient.get())
        .collect();
    if recorded.is_empty() {
        return Ok(notes);
    }
    let reached: HashSet<Id> = sqlx::query_scalar!(
        r#"SELECT recipient_id AS "id: Id" FROM notification_deliveries
           WHERE event_id = $1 AND recipient_id = ANY($2)"#,
        event.get(),
        &recorded,
    )
    .fetch_all(state.db().rw())
    .await?
    .into_iter()
    .collect();
    notes.retain(|n| describers.has(n.kind) || !reached.contains(&n.recipient));
    Ok(notes)
}

/// Writes one note on `channels`, if the recipient may see what it's about
/// and hasn't been deleted since its channels were read, which in a long
/// fan-out is a while: what erases a profile's notifications may be over,
/// and nothing would take this one.
async fn write(state: &AppState, event: Id, note: Note, channels: i16) -> anyhow::Result<()> {
    if channels == 0 {
        return Ok(());
    }
    if let Some(object) = note.object_id {
        let Some(ctx) = recipient_ctx(state, note.recipient).await? else {
            return Ok(());
        };
        match una_content::visible(state, &ctx, object).await {
            Ok(item) if item.state != ContentState::Deleted => {}
            _ => return Ok(()),
        }
    }
    // A standing row has no delivery record: its `last_event` makes an
    // event that comes again a no-op, and its module chose the recipient.
    let standing = state.ext::<outgoing::Describers>().has(note.kind);
    let mut tx = state.db().rw().begin().await?;
    if !standing {
        let first = sqlx::query!(
            "INSERT INTO notification_deliveries (event_id, recipient_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            event.get(),
            note.recipient.get(),
        )
        .execute(&mut *tx)
        .await?;
        let blocked = match note.actor {
            Some(actor) if first.rows_affected() == 1 => {
                una_graph::block_between(&mut tx, actor, note.recipient)
                    .await?
                    .either()
            }
            _ => false,
        };
        if first.rows_affected() == 0 || blocked {
            tx.commit().await?;
            return Ok(());
        }
    }
    let written = sqlx::query!(
        r#"INSERT INTO notifications (id, recipient_id, kind, actor_id, object_id, data, group_key, last_event, channels)
           SELECT $1, p.id, $3, $4, $5, $6, $7, $8, $9
           FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.id = $2 AND p.status <> 'deleted' AND a.status <> 'deleted'
           ON CONFLICT (recipient_id, group_key, (channels & 1)) WHERE read_at IS NULL DO UPDATE SET
               actors = notifications.actors
                   + CASE WHEN $10 AND EXCLUDED.last_event <= notifications.last_event THEN 0 ELSE 1 END,
               channels = notifications.channels | EXCLUDED.channels,
               actor_id = CASE WHEN EXCLUDED.last_event > notifications.last_event
                               THEN EXCLUDED.actor_id ELSE notifications.actor_id END,
               data = CASE WHEN EXCLUDED.last_event > notifications.last_event
                           THEN EXCLUDED.data ELSE notifications.data END,
               last_event = GREATEST(notifications.last_event, EXCLUDED.last_event),
               updated_at = now()
           RETURNING id AS "id: Id", last_event AS "last_event: Id""#,
        state.new_id()?.get(),
        note.recipient.get(),
        note.kind,
        note.actor.map(Id::get),
        note.object_id.map(Id::get),
        note.data,
        note.group_key,
        event.get(),
        channels,
        standing,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(written) = written else {
        return Ok(());
    };
    let id = written.id;
    if channels & Channel::InApp.bit() != 0 {
        let unread = unread(&mut tx, note.recipient).await?;
        una_realtime::publish(
            &mut tx,
            note.recipient,
            "notification",
            json!({ "id": id, "unread": unread }),
        )
        .await?;
    }
    if channels & Channel::Email.bit() != 0 {
        email::hold(&mut tx, state, note.recipient).await?;
    }
    if channels & Channel::Push.bit() != 0 {
        push::send::queue(&mut tx, state, id, written.last_event, &note).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Deletes the notifications in the app that `blocker` has had of
/// `blocked`'s doing alone (a follow, a comment, a mention), and tells the
/// blocker its count. The one blocked keeps what it was told of the
/// blocker: taking it away would tell it of the block.
///
/// A row that gathered several actors ("bob and 4 others liked your
/// post") stays as it is: the table keeps the latest actor and a count,
/// not who the others were, so the blocked can't be taken out of it and
/// the rest kept. What waits to be emailed or pushed is checked for blocks
/// when it goes out, and standing notifications by their describers,
/// message by message. Run again, it finds nothing.
async fn forget_between(state: &AppState, blocker: Id, blocked: Id) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let gone = sqlx::query!(
        "DELETE FROM notifications
         WHERE recipient_id = $1 AND actor_id = $2 AND actors = 1 AND channels & 1 <> 0",
        blocker.get(),
        blocked.get(),
    )
    .execute(&mut *tx)
    .await?;
    if gone.rows_affected() > 0 {
        let unread = unread(&mut tx, blocker).await?;
        una_realtime::publish(
            &mut tx,
            blocker,
            "notifications_read",
            json!({ "unread": unread }),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Ends `recipient`'s standing notifications under `group_key`: what they
/// were about has been seen, as its module knows (a conversation read to
/// its end). On `conn`, the caller's transaction. They're deleted, so the
/// email and push that waited for them find nothing, and nothing is kept of
/// a notification that was read as it came.
///
/// One a job holds at that moment is passed over rather than waited for,
/// so a reader never waits on a mail job: its describer, asked the next
/// time anything looks at it, calls it done, and it goes then. Answers how
/// many were deleted.
pub async fn forget(conn: &mut sqlx::PgConnection, recipient: Id, group_key: &str) -> Result<u64> {
    let gone = sqlx::query!(
        "DELETE FROM notifications WHERE id IN (
             SELECT id FROM notifications
             WHERE recipient_id = $1 AND group_key = $2 AND read_at IS NULL AND channels & 1 = 0
             FOR UPDATE SKIP LOCKED)",
        recipient.get(),
        group_key,
    )
    .execute(conn)
    .await?;
    Ok(gone.rows_affected())
}

pub(crate) async fn unread(conn: &mut sqlx::PgConnection, recipient: Id) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM notifications
           WHERE recipient_id = $1 AND read_at IS NULL AND channels & 1 <> 0"#,
        recipient.get(),
    )
    .fetch_one(conn)
    .await?)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Notification {
    pub id: Id,
    /// For example `social.comment`, `social.reacted`, `graph.followed`.
    pub kind: String,
    /// The latest actor; null for a notice of the site's own.
    pub actor: Option<Profile>,
    /// How many actors this notification stands for.
    pub actors: i32,
    /// The content (or profile) it's about.
    pub object_id: Option<Id>,
    /// The item it's about, as the reader may see it now, to link the row
    /// to: its kind, its page and its title, and the comment. Null when
    /// it's about no item, or about one the reader may no longer see.
    pub item: Option<NotificationItem>,
    pub data: Value,
    pub read: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    #[serde(default)]
    pub unread_only: bool,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(DateTime<Utc>, Id);

/// The acting profile's notifications in the app, most recently updated first.
#[utoipa::path(get, path = "/notifications", tag = "notifications", operation_id = "listNotifications", params(ListQuery), responses((status = 200, body = Page<Notification>)))]
async fn list(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Page<Notification>>> {
    let recipient = viewer.require_profile()?;
    let request = una_core::PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query!(
        r#"SELECT id AS "id: Id", kind, actor_id AS "actor_id: Id", actors, object_id AS "object_id: Id", data,
                  read_at IS NOT NULL AS "read!", created_at, updated_at
           FROM notifications
           WHERE recipient_id = $1 AND channels & 1 <> 0 AND (NOT $2 OR read_at IS NULL)
             AND ($3::timestamptz IS NULL OR (updated_at, id) < ($3, $4))
           ORDER BY updated_at DESC, id DESC LIMIT $5"#,
        recipient.get(),
        query.unread_only,
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MAX, |c| c.1.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let actor_ids: Vec<Id> = rows.iter().filter_map(|r| r.actor_id).collect();
    let actors: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(&state, &actor_ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let page = Page::from_overfetch(rows, request.limit(), |r| Cursor(r.updated_at, r.id));
    let objects: Vec<(Option<Id>, &Value)> =
        page.items.iter().map(|r| (r.object_id, &r.data)).collect();
    let mut items = about::about(&state, &viewer, &objects).await?.into_iter();
    Ok(Json(page.map(|r| Notification {
        id: r.id,
        kind: r.kind,
        actor: r.actor_id.and_then(|a| actors.get(&a).cloned()),
        actors: r.actors,
        object_id: r.object_id,
        item: items.next().flatten(),
        data: r.data,
        read: r.read,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UnreadCount {
    pub unread: i64,
}

#[utoipa::path(get, path = "/notifications/unread-count", tag = "notifications", operation_id = "getUnreadCount", responses((status = 200, body = UnreadCount)))]
async fn unread_count(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<UnreadCount>> {
    let recipient = viewer.require_profile()?;
    let mut conn = state.db().ro().acquire().await?;
    Ok(Json(UnreadCount {
        unread: unread(&mut conn, recipient).await?,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MarkRead {
    /// Notifications to mark read; all of them when absent.
    pub ids: Option<Vec<Id>>,
}

/// Marks notifications read.
#[utoipa::path(post, path = "/notifications/read", tag = "notifications", operation_id = "markNotificationsRead", request_body = MarkRead, responses((status = 204)))]
async fn mark_read(
    State(state): State<AppState>,
    viewer: Viewer,
    Json(request): Json<MarkRead>,
) -> ApiResult<StatusCode> {
    let recipient = viewer.require_profile()?;
    let ids: Option<Vec<i64>> = request
        .ids
        .map(|ids| ids.into_iter().take(500).map(Id::get).collect());
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "UPDATE notifications SET read_at = now()
         WHERE recipient_id = $1 AND read_at IS NULL AND channels & 1 <> 0
           AND ($2::bigint[] IS NULL OR id = ANY($2))",
        recipient.get(),
        ids.as_deref(),
    )
    .execute(&mut *tx)
    .await?;
    let unread = unread(&mut tx, recipient).await?;
    una_realtime::publish(
        &mut tx,
        recipient,
        "notifications_read",
        json!({ "unread": unread }),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Rows dropped per statement when old notifications are pruned.
const PRUNE_BATCH: i64 = 5_000;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct PruneDeliveries;

impl Job for PruneDeliveries {
    const KIND: &'static str = "notify.prune_deliveries";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let budget = std::time::Duration::from_mins(1);
        una_kernel::jobs::in_batches(PRUNE_BATCH as u64, budget, || async {
            let done = sqlx::query!(
                "DELETE FROM notification_deliveries WHERE (event_id, recipient_id) IN (
                     SELECT event_id, recipient_id FROM notification_deliveries
                     WHERE created_at < now() - interval '30 days' LIMIT $1)",
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        una_kernel::jobs::in_batches(PRUNE_BATCH as u64, budget, || async {
            let done = sqlx::query!(
                "DELETE FROM notifications WHERE id IN (
                     SELECT id FROM notifications WHERE read_at < now() - interval '180 days' LIMIT $1)",
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        una_kernel::jobs::in_batches(PRUNE_BATCH as u64, budget, || async {
            let done = sqlx::query!(
                "DELETE FROM push_deliveries WHERE key IN (
                     SELECT key FROM push_deliveries WHERE sent_at < now() - interval '7 days' LIMIT $1)",
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        // Ones not shown in the app are never read there.
        una_kernel::jobs::in_batches(PRUNE_BATCH as u64, budget, || async {
            let done = sqlx::query!(
                "DELETE FROM notifications WHERE id IN (
                     SELECT id FROM notifications
                     WHERE channels & 1 = 0 AND updated_at < now() - interval '30 days' LIMIT $1)",
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        Ok(())
    }
}
