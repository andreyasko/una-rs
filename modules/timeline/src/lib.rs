//! Timeline: what people post and repost, gathered into feeds.
//!
//! - An activity records that an item was posted or reposted. Who may see
//!   it is decided by the item's own row through the shared visibility
//!   rule, so edits, group visibility changes and category limits apply to
//!   feeds at once. UNA copied privacy into each event row.
//! - Home feeds are written when an activity happens: it is copied into
//!   the inbox of the actor's followers and the group's members. Accounts
//!   and groups too large for that are read on demand instead, and merged
//!   in. UNA built every home feed on read from a union of up to nine
//!   queries with offset pagination.
//! - Hot scores are recomputed in place. UNA truncated and rebuilt its hot
//!   table, so the feed was empty while the job ran.
//! - Anonymous items never show their author, never appear on the
//!   author's timeline and never reach the author's followers.

mod api;
mod docs;
pub mod events;
mod fanout;
mod feeds;
mod legacy;
mod stream;
mod view;

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_content::{Card, CardSource, Cards, ItemPublished, PicksAdded};
use una_core::{FieldError, Id, IdGenerator, Result};
use una_graph::events::{Blocked, Unfollowed};
use una_groups::events::MemberLeft;
use una_identity::row_actions::{FEED_ROW, RowActions, RowMenuSpec, lists, subjects};
use una_kernel::{
    AppState, BlockSpec, Envelope, FieldHint, FormMethod, FormSpec, ItemListParams, ItemParams,
    Job, ListParams, Manifest, Module, PermissionSpec, Quota, Registrar, SettingsGroup, Widget,
    publish, roles,
};
use una_notify::Note;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

use crate::events::{ActivityCreated, Reposted};

pub use api::MAX_MEDIA;
pub use view::Activity;

pub const KIND: &str = "feed_post";

pub mod permissions {
    pub const POST: &str = "timeline.post";
    pub const REPOST: &str = "timeline.repost";
    /// Stick and promote activities; delete any feed post.
    pub const MODERATE: &str = "timeline.moderate";
}

/// Feed posts as the rules every kind shares see them. Moderators delete
/// other people's; nobody edits them.
pub(crate) const SPEC: una_social::kind::KindSpec = una_social::kind::KindSpec {
    kind: KIND,
    noun: "post",
    plural: "posts",
    create: permissions::POST,
    edit_any: permissions::MODERATE,
    delete_any: permissions::MODERATE,
    spam_kind: "comment",
    review_exempt: una_social::permissions::MODERATE,
    path: "/feed-posts/{id}",
};

pub struct TimelineModule;

impl Module for TimelineModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "timeline",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "social", "media", "notify", "realtime"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_content::Cards>();
        r.requires::<una_content::Contexts>();
        r.requires::<una_identity::RowActions>();
        r.requires::<una_realtime::SyncSources>();
        r.requires::<una_social::kind::Specs>();
        r.settings::<TimelineSettings>();
        r.config::<fanout::TimelineConfig>("timeline");
        extensions(r);
        declare_permissions(r);
        subscribers(r);
        legacy_subscribers(r);
        fan_out_subscribers(r);
        blocks(r);
        forms(r);
        r.job::<RankHot>();
        r.cron("timeline.rank_hot", "0 */5 * * * *", RankHot);
        r.job::<TrimInboxes>();
        r.cron("timeline.trim_inboxes", "0 10 4 * * *", TrimInboxes);
        r.notification(
            una_kernel::NotificationSpec::new::<RepostNote>(
                "timeline.reposted",
                "Someone reposted the recipient's item.",
            )
            .group(una_kernel::NotificationGroup::Personal)
            .email(true)
            .push(true),
        );
        r.sync_type(una_kernel::PayloadSpec::of::<view::Activity>(
            "activity",
            "A feed activity, as `getActivity` answers it.",
        ));
        r.routes(
            OpenApiRouter::new()
                .merge(api::routes())
                .merge(feeds::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

fn extensions(r: &mut Registrar<'_>) {
    r.extension(|state: AppState| async move {
        state.ext::<Cards>().install(KIND, Arc::new(FeedPostCards));
        una_social::kind::install_path(&state, &SPEC);
        state.ext::<RowActions>().declare_menu(RowMenuSpec {
            name: FEED_ROW,
            subject: subjects::CONTENT,
            lists: &[lists::FEED],
        });
        state
            .ext::<una_realtime::SyncSources>()
            .install(Arc::new(stream::TimelineSync));
        Ok(ForYou::default())
    });
    r.extension(|state: AppState| async move { Ok(docs::Docs::new(state.config().cache.items())) });
}

fn declare_permissions(r: &mut Registrar<'_>) {
    let permission = |key, description, granted_to, quota| PermissionSpec {
        key,
        description,
        granted_to,
        quota,
        sensitive: false,
    };
    r.permission(permission(
        permissions::POST,
        "Write feed posts.",
        roles::PARTICIPANTS,
        Some(Quota {
            count: 60,
            period_secs: 3_600,
        }),
    ));
    r.permission(permission(
        permissions::REPOST,
        "Repost.",
        roles::MEMBERS,
        Some(Quota {
            count: 100,
            period_secs: 3_600,
        }),
    ));
    r.permission(permission(
        permissions::MODERATE,
        "Stick and promote activities, and delete any feed post.",
        roles::STAFF,
        None,
    ));
}

fn subscribers(r: &mut Registrar<'_>) {
    r.on(
        "record_item",
        |state: AppState, e: Envelope<ItemPublished>| async move {
            let i = e.event;
            let posted = Posted {
                object_id: i.item_id,
                actor_id: i.author_id,
                anonymous: i.anonymous,
                context_id: i.context_id,
            };
            record(&state, e.id, posted).await
        },
    );
    r.on(
        "give_picked",
        |state: AppState, e: Envelope<PicksAdded>| async move {
            fanout::give_picked(&state, e.event.item_id, &e.event.profiles).await
        },
    );
}

fn legacy_subscribers(r: &mut Registrar<'_>) {
    // Posts and discussions announced themselves with their own events
    // before 0.3. These read what an upgrade finds still queued; they go
    // once no site runs an older version.
    r.on(
        "record_post",
        |state: AppState, e: Envelope<legacy::PostPublished>| async move {
            let p = e.event;
            let posted = Posted {
                object_id: p.post_id,
                actor_id: p.author_id,
                anonymous: p.anonymous,
                context_id: p.context_id,
            };
            record(&state, e.id, posted).await
        },
    );
    r.on(
        "record_discussion",
        |state: AppState, e: Envelope<legacy::DiscussionStarted>| async move {
            let d = e.event;
            let posted = Posted {
                object_id: d.discussion_id,
                actor_id: d.author_id,
                anonymous: false,
                context_id: d.context_id,
            };
            record(&state, e.id, posted).await
        },
    );
}

/// What copies, rebuilds and forgets inbox rows, and the repost note.
fn fan_out_subscribers(r: &mut Registrar<'_>) {
    r.on(
        "fan_out",
        |state: AppState, e: Envelope<ActivityCreated>| async move {
            fanout::fan_out(&state, e.event.activity_id).await
        },
    );
    r.on(
        "build_doc",
        |state: AppState, e: Envelope<ActivityCreated>| async move {
            Ok(docs::warm(&state, e.event.activity_id).await?)
        },
    );
    r.on(
        "account_returned",
        |state: AppState, e: Envelope<una_identity::events::AccountReturned>| async move {
            fanout::rebuild(&state, e.event.account_id, e.event.away_since).await
        },
    );
    r.on(
        "unfollowed",
        |state: AppState, e: Envelope<Unfollowed>| async move {
            fanout::forget_actor(&state, e.event.follower_id, e.event.followee_id, true).await
        },
    );
    r.on(
        "blocked",
        |state: AppState, e: Envelope<Blocked>| async move {
            let Blocked {
                blocker_id,
                blocked_id,
            } = e.event;
            fanout::forget_actor(&state, blocker_id, blocked_id, false).await?;
            fanout::forget_actor(&state, blocked_id, blocker_id, false).await
        },
    );
    r.on(
        "member_left",
        |state: AppState, e: Envelope<MemberLeft>| async move {
            fanout::forget_context(&state, e.event.profile_id, e.event.group_id).await
        },
    );
    r.on(
        "notify_repost",
        |state: AppState, e: Envelope<Reposted>| async move {
            let mut conn = state.db().rw().acquire().await?;
            let Some(object) = una_content::load(&mut conn, e.event.object_id).await? else {
                return Ok(());
            };
            drop(conn);
            if object.anonymous {
                return Ok(());
            }
            let note = Note {
                object_id: Some(object.id),
                data: json!({ "activity_id": e.event.activity_id }),
                ..Note::new(
                    object.author_id,
                    "timeline.reposted",
                    e.event.actor_id,
                    format!("timeline.reposted:{}", object.id),
                )
            };
            una_notify::deliver(&state, e.id, note).await
        },
    );
}

fn blocks(r: &mut Registrar<'_>) {
    for (kind, description, endpoint) in [
        ("timeline.home", "The viewer's home feed.", "/feeds/home"),
        (
            "timeline.public",
            "Public posts as they're posted.",
            "/feeds/public",
        ),
        (
            "timeline.hot",
            "Recent posts with the most engagement.",
            "/feeds/hot",
        ),
        (
            "timeline.for_you",
            "Home and hot posts mixed.",
            "/feeds/for-you",
        ),
    ] {
        r.block(BlockSpec::new::<ListParams>(
            kind,
            description,
            endpoint,
            true,
        ));
    }
    r.block(BlockSpec::new::<ItemListParams>(
        "timeline.profile",
        "A profile's or group's timeline.",
        "/profiles/{id}/timeline",
        true,
    ));
    // The composer as a block of its own, as UNA's "post to timeline"
    // beside its timeline: the page's `{id}` says whose page it is.
    r.block(BlockSpec::new::<api::ComposerQuery>(
            "timeline.post",
            "Write a post: on the home page and one's own profile, onto one's timeline; on a group's page, into the group.",
            "/feeds/composer",
            false,
        ));
    r.block(
        BlockSpec::new::<ItemParams>(
            "timeline.feed_post",
            "One feed post, as its activity.",
            "/feed-posts/{id}",
            false,
        )
        .item_of("timeline.for_you"),
    );
}

fn forms(r: &mut Registrar<'_>) {
    r.form(FormSpec::new::<api::NewFeedPost>(
        "timeline.post",
        "Write a short post.",
        FormMethod::Post,
        "/feed-posts",
        Some(permissions::POST),
        const {
            &[
                FieldHint::new("body_html", Widget::RichText),
                FieldHint::new("media_ids", Widget::Media),
                FieldHint::new("audience", Widget::Select),
                FieldHint::new("context_id", Widget::Context).options("/me/groups"),
                FieldHint::new("poll", Widget::Poll),
            ]
        },
    ));
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct TimelineSettings {
    /// Followers or members above which an activity isn't copied into
    /// inboxes but read on demand.
    pub fan_out_limit: u32,
    /// Days home feeds reach back.
    pub inbox_days: u32,
    /// Hours a post can stay in the hot feed.
    pub hot_window_hours: u32,
    /// Reactions, replies and reposts a post needs to be hot.
    pub hot_min_engagement: u32,
    /// How fast hot posts cool down; higher is faster.
    pub hot_gravity: f64,
    /// Pinned activities per timeline.
    pub max_pinned: u32,
}

impl Default for TimelineSettings {
    fn default() -> Self {
        Self {
            fan_out_limit: 10_000,
            inbox_days: 30,
            hot_window_hours: 48,
            hot_min_engagement: 2,
            hot_gravity: 1.5,
            max_pinned: 3,
        }
    }
}

impl SettingsGroup for TimelineSettings {
    const KEY: &'static str = "timeline";
    /// An extensions app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.extensions");

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        let mut check = |ok: bool, field: &'static str, message: &'static str| {
            if !ok {
                errors.push(FieldError::new(field, "out_of_range", message));
            }
        };
        check(
            (100..=1_000_000).contains(&self.fan_out_limit),
            "fan_out_limit",
            "Must be 100 to 1000000.",
        );
        check(
            (1..=365).contains(&self.inbox_days),
            "inbox_days",
            "Must be 1 to 365.",
        );
        check(
            (1..=720).contains(&self.hot_window_hours),
            "hot_window_hours",
            "Must be 1 to 720.",
        );
        check(
            self.hot_min_engagement <= 10_000,
            "hot_min_engagement",
            "Must be 0 to 10000.",
        );
        check(
            (0.5..=5.0).contains(&self.hot_gravity),
            "hot_gravity",
            "Must be 0.5 to 5.",
        );
        check(
            (1..=20).contains(&self.max_pinned),
            "max_pinned",
            "Must be 1 to 20.",
        );
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// An item someone made visible.
pub(crate) struct Posted {
    pub(crate) object_id: Id,
    pub(crate) actor_id: Id,
    pub(crate) anonymous: bool,
    pub(crate) context_id: Option<Id>,
}

/// Records a `posted` activity and queues its fan-out; repeating it for
/// the same item does nothing.
pub(crate) async fn record_posted(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    id: Id,
    posted: &Posted,
) -> Result<bool> {
    // On a timeline: the group's, else the author's unless anonymous.
    let owner = posted
        .context_id
        .or((!posted.anonymous).then_some(posted.actor_id));
    let inserted = sqlx::query!(
        "INSERT INTO activities (id, verb, actor_id, actor_hidden, object_id, owner_id, context_id)
         VALUES ($1, 'posted', $2, $3, $4, $5, $6)
         ON CONFLICT (object_id) WHERE verb = 'posted' DO NOTHING",
        id.get(),
        posted.actor_id.get(),
        posted.anonymous,
        posted.object_id.get(),
        owner.map(Id::get),
        posted.context_id.map(Id::get),
    )
    .execute(&mut *conn)
    .await?;
    if inserted.rows_affected() == 0 {
        return Ok(false);
    }
    publish(conn, ids, &ActivityCreated { activity_id: id }).await?;
    Ok(true)
}

/// The activity takes the event's id, which was made when the item was
/// published: feeds stay in publishing order however late the job runs.
async fn record(state: &AppState, event: Id, posted: Posted) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    record_posted(&mut tx, state.ids(), event, &posted).await?;
    tx.commit().await?;
    Ok(())
}

/// Feeds show a feed post's whole text.
struct FeedPostCards;

impl CardSource for FeedPostCards {
    fn table(&self) -> &'static str {
        "feed_posts"
    }

    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, Result<HashMap<Id, Card>>> {
        Box::pin(async move {
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", body_html, body_text FROM feed_posts WHERE id = ANY($1)"#,
                &raw
            )
            .fetch_all(state.db().rw())
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| {
                    let card = Card {
                        title: None,
                        text: r.body_text,
                        body_html: Some(r.body_html),
                        ..Card::default()
                    };
                    (r.id, card)
                })
                .collect())
        })
    }
}

/// Orders a page of the For You feed. Sites can install their own.
pub trait FeedRanker: Send + Sync + 'static {
    /// One page from the viewer's home page and the hot page, each newest
    /// or hottest first. Items already shown earlier in the page are
    /// dropped by the caller.
    fn rank(&self, home: Vec<Activity>, hot: Vec<Activity>) -> Vec<Activity>;
}

/// Two home items, then one hot item.
pub struct Interleave;

impl FeedRanker for Interleave {
    fn rank(&self, home: Vec<Activity>, hot: Vec<Activity>) -> Vec<Activity> {
        let mut home = home.into_iter();
        let mut hot = hot.into_iter();
        let mut out = Vec::new();
        loop {
            let a = home.next();
            let b = home.next();
            let c = hot.next();
            if a.is_none() && b.is_none() && c.is_none() {
                return out;
            }
            out.extend([a, b, c].into_iter().flatten());
        }
    }
}

/// The ranker the For You feed uses.
pub struct ForYou(RwLock<Arc<dyn FeedRanker>>);

impl Default for ForYou {
    fn default() -> Self {
        Self(RwLock::new(Arc::new(Interleave)))
    }
}

impl ForYou {
    pub fn install(&self, ranker: Arc<dyn FeedRanker>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = ranker;
    }

    pub(crate) fn ranker(&self) -> Arc<dyn FeedRanker> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Posts scored per statement.
const RANK_BATCH: i64 = 5_000;

/// Recomputes hot scores for recent posts in place, and drops posts that
/// cooled down or left the window. A batch at a time: a busy site's whole
/// window takes longer than one statement may. Each commits by itself, so the
/// feed mixes scores of two runs until the last is done. It has no time
/// budget (`una_kernel::jobs::in_batches`): every run starts from the oldest
/// post, and one that stopped early would never reach the newest.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct RankHot;

impl Job for RankHot {
    const KIND: &'static str = "timeline.rank_hot";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let settings = state.settings().get::<TimelineSettings>();
        let since =
            state.clock().now() - chrono::Duration::hours(i64::from(settings.hot_window_hours));
        let oldest = Id::min_at(since.timestamp_millis()).get();
        let db = state.db().rw();
        // Every batch is scored as of one moment, so posts rank by what they
        // got and not by when their batch was reached.
        let started = sqlx::query_scalar!(r#"SELECT clock_timestamp() AS "t!""#)
            .fetch_one(db)
            .await?;
        sqlx::query!("DELETE FROM hot_scores WHERE activity_id < $1", oldest)
            .execute(db)
            .await?;
        let mut from = oldest;
        loop {
            let batch = sqlx::query!(
                r#"SELECT count(*) AS "read!", max(id) AS last FROM (
                       SELECT id FROM activities WHERE verb = 'posted' AND id >= $1 ORDER BY id LIMIT $2
                   ) batch"#,
                from,
                RANK_BATCH,
            )
            .fetch_one(db)
            .await?;
            let Some(last) = batch.last else {
                return Ok(());
            };
            // By its range and not joined to the batch's rows, which have no
            // index: just after an import, before Postgres has counted the
            // tables, that compared each post with every other.
            sqlx::query!(
                "INSERT INTO hot_scores (activity_id, score, computed_at)
                 SELECT a.id,
                        (s.reactions + 2 * s.comments + 3 * s.reposts)::float8
                            / power(GREATEST(EXTRACT(EPOCH FROM ($5 - a.created_at))::float8 / 3600, 0) + 2, $4),
                        clock_timestamp()
                 FROM activities a
                 JOIN content c ON c.id = a.object_id
                 JOIN content_stats s ON s.content_id = c.id
                 WHERE a.verb = 'posted' AND a.id BETWEEN $1 AND $2
                   AND c.state = 'published' AND c.moderation = 'approved'
                   AND s.reactions + s.comments + s.reposts >= $3
                 ORDER BY a.id
                 ON CONFLICT (activity_id) DO UPDATE SET score = EXCLUDED.score, computed_at = EXCLUDED.computed_at",
                from,
                last,
                i32::try_from(settings.hot_min_engagement).unwrap_or(i32::MAX),
                settings.hot_gravity,
                started,
            )
            .execute(db)
            .await?;
            // What this batch passed over that had a score before.
            sqlx::query!(
                "DELETE FROM hot_scores WHERE activity_id BETWEEN $1 AND $2 AND computed_at < $3",
                from,
                last,
                started,
            )
            .execute(db)
            .await?;
            if batch.read < RANK_BATCH {
                return Ok(());
            }
            from = last + 1;
        }
    }
}

/// Inbox rows dropped per statement, and how long one trim keeps going.
const TRIM_BATCH: i64 = 5_000;
const TRIM_BUDGET: std::time::Duration = std::time::Duration::from_mins(2);

/// Drops inbox rows older than home feeds reach, a batch at a time.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct TrimInboxes;

impl Job for TrimInboxes {
    const KIND: &'static str = "timeline.trim_inboxes";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let horizon = feeds::horizon(&state);
        una_kernel::jobs::in_batches(TRIM_BATCH as u64, TRIM_BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM feed_inbox WHERE (profile_id, activity_id) IN (
                     SELECT profile_id, activity_id FROM feed_inbox WHERE activity_id < $1 LIMIT $2)",
                horizon.get(),
                TRIM_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        Ok(())
    }
}

/// What a `timeline.reposted` notification carries.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RepostNote {
    /// The repost's activity.
    pub activity_id: una_core::Id,
}
