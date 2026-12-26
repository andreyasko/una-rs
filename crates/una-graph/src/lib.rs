//! The social graph: follows, friendships, blocks and mutes between person
//! and organization profiles. Each relation is a plain table with indexes
//! for both directions, and counters change in the same transaction.
//!
//! Becoming friends makes both profiles follow each other. A block removes
//! every relation between the two profiles, both ways, and stops new ones.
//!
//! A block is one profile's, and changes what both see of each other, may
//! do to each other and are told of each other across the modules; the
//! whole matrix, case by case with the code that enforces it, is in
//! `docs/api-shared.md`, "Blocks". The rules every module follows:
//!
//! - Content and activities: the visibility predicate
//!   (`una_content::push_visible_as`, `can_view`) and the feeds' actor
//!   filter hide each one's from the other, either way.
//! - Acting on the other's profile: [`block_between`] in the write's
//!   transaction and [`refusal`]: `403 blocked` to the one who blocks,
//!   `404 profile` to the one blocked, which isn't told it is.
//! - Lists of profiles leave out those across a block with a `NOT EXISTS`
//!   in their one query, so a page costs what it did.
//! - [`events::Blocked`] and [`events::Unblocked`] go out in the block's
//!   transaction, for what other modules hold (notifications,
//!   conversations, home feeds), and the clients of both are told to check
//!   what they hold (`una_realtime::recheck`).

mod api;
mod dashboard;
pub mod events;
mod export;
mod forget;
pub mod rows;

pub use api::befriend_in;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::{FieldError, Id, Result};
use una_identity::Blocking;
use una_kernel::{Manifest, Module, PermissionSpec, Quota, Registrar, SettingsGroup, roles};

pub const CONNECT: &str = "graph.connect";
/// Can't be blocked: held through the target's roles, those its standing
/// gives it (`member` and the like) and those granted to its account
/// whatever its standing.
pub const BLOCK_EXEMPT: &str = "graph.block_exempt";

pub struct GraphModule;

/// A profile's connections as a client keeps them for its header, in the change stream (docs/sync-design.md,
/// section 2, "Views"): `getConnections`, held as `connections` with the profile's id. The layout module, which comes
/// after the realtime one, installs it with the pages it is a part of.
pub fn connections_view() -> una_realtime::ViewSync {
    una_realtime::ViewSync {
        name: "connections",
        types: &[api::CONNECTIONS],
        paths: api::connection_paths,
        refused: None,
    }
}

/// The graph's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct GraphSettings {
    /// How many profiles the profiles of one account may block, all
    /// together. Blocks over it stay; new ones are refused with `409
    /// block_limit`.
    pub max_blocks: u32,
}

impl Default for GraphSettings {
    fn default() -> Self {
        Self { max_blocks: 1_000 }
    }
}

impl SettingsGroup for GraphSettings {
    const KEY: &'static str = "graph";

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        if (1..=100_000).contains(&self.max_blocks) {
            Ok(())
        } else {
            Err(vec![FieldError::new(
                "max_blocks",
                "out_of_range",
                "Must be 1 to 100000.",
            )])
        }
    }
}

impl Module for GraphModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "graph",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["identity"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_identity::DashboardSources>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_identity::RowActions>();
        r.job::<forget::ForgetProfile>();
        r.sync_type(una_kernel::PayloadSpec::of::<api::Connections>(
            api::CONNECTIONS,
            "A profile's counts and the acting profile's ties to it, as `getConnections` answers them, named by the profile.",
        ));
        r.install(|state: una_kernel::AppState| async move {
            state
                .ext::<una_identity::export::ExportSources>()
                .install(std::sync::Arc::new(export::GraphExport))
        });
        r.on(
            "forget_profile",
            |state: una_kernel::AppState,
             e: una_kernel::Envelope<una_identity::events::ProfileDeleted>| async move {
                forget::queue(&state, e.event.profile_id).await?;
                Ok(())
            },
        );
        r.permission(PermissionSpec {
            key: CONNECT,
            description: "Follow, befriend, block and mute profiles.",
            granted_to: roles::MEMBERS,
            quota: Some(Quota {
                count: 300,
                period_secs: 3_600,
            }),
            sensitive: false,
        });
        r.permission(PermissionSpec {
            key: BLOCK_EXEMPT,
            description: "Can't be blocked, so members can't hide from staff. Read from the roles granted to the profile and to its account, even when it is suspended, and those its standing gives it.",
            granted_to: roles::STAFF,
            quota: None, sensitive: false,
        });
        r.notification(
            una_kernel::NotificationSpec::new::<una_kernel::NoData>(
                "graph.followed",
                "Someone followed the recipient.",
            )
            .group(una_kernel::NotificationGroup::Personal)
            .email(true)
            .push(true),
        );
        r.notification(
            una_kernel::NotificationSpec::new::<una_kernel::NoData>(
                "graph.friend_requested",
                "Someone asked to be the recipient's friend.",
            )
            .group(una_kernel::NotificationGroup::Personal)
            .email(true)
            .push(true),
        );
        r.notification(
            una_kernel::NotificationSpec::new::<una_kernel::NoData>(
                "graph.befriended",
                "Someone accepted the recipient's friend request.",
            )
            .group(una_kernel::NotificationGroup::Personal)
            .email(true)
            .push(true),
        );
        r.settings::<GraphSettings>();
        r.routes(api::routes());
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        dashboard::install(r);
        rows::install(r);
    }
}

/// Whether either profile blocks the other, without the lock: for reads.
/// A write checks [`block_between`] in its transaction.
pub async fn blocked_either(conn: &mut PgConnection, a: Id, b: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM blocks
                          WHERE (blocker_id = $1 AND blocked_id = $2) OR (blocker_id = $2 AND blocked_id = $1))
           AS "blocked!""#,
        a.get(),
        b.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// The advisory lock key of what blocks one pair of profiles, the same
/// whichever comes first. Every place that keys these locks derives the
/// key here.
fn lock_key(scope: &str, a: i64, b: i64) -> String {
    format!("graph.{scope}:{}:{}", a.min(b), a.max(b))
}

/// Takes the locks of `keys` one after another in the order given, in one
/// round trip.
async fn advisory_locks(conn: &mut PgConnection, keys: &[String]) -> Result<()> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended(k, 0))
         FROM (SELECT k FROM unnest($1::text[]) WITH ORDINALITY AS t(k, n) ORDER BY n) keys",
        keys,
    )
    .execute(conn)
    .await?;
    Ok(())
}

async fn advisory_lock(conn: &mut PgConnection, key: &str) -> Result<()> {
    sqlx::query!("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", key)
        .execute(conn)
        .await?;
    Ok(())
}

/// Locks, until `conn`'s transaction ends, whatever may block `a` and `b`
/// or depend on their not being blocked: a block or an unblock of the two,
/// and every write that checks [`block_between`] first. A check therefore
/// sees a block that is being made either committed or not begun, never
/// in flight, so no follow, message or invitation slips past one that
/// commits meanwhile.
pub async fn lock_pair(conn: &mut PgConnection, a: Id, b: Id) -> Result<()> {
    advisory_lock(conn, &lock_key("pair", a.get(), b.get())).await
}

/// [`lock_pair`] for `profile` and each of `others`, in one order, so two
/// transactions locking overlapping pairs can't wait for each other.
pub async fn lock_pairs(conn: &mut PgConnection, profile: Id, others: &[Id]) -> Result<()> {
    let mut others: Vec<Id> = others.iter().copied().filter(|o| *o != profile).collect();
    others.sort_unstable();
    others.dedup();
    let keys: Vec<String> = others
        .iter()
        .map(|other| lock_key("pair", profile.get(), other.get()))
        .collect();
    advisory_locks(conn, &keys).await
}

/// Locks, until `conn`'s transaction ends, the count of an account's
/// blocks, so two blocks at once can't both pass `graph.max_blocks`.
pub(crate) async fn lock_account_blocks(conn: &mut PgConnection, account: Id) -> Result<()> {
    advisory_lock(
        conn,
        &lock_key("account_blocks", account.get(), account.get()),
    )
    .await
}

/// How `actor` and `other` block each other, by direction, under
/// [`lock_pair`]. Call it inside the transaction of the write it guards,
/// which then holds the lock until it commits.
pub async fn block_between(conn: &mut PgConnection, actor: Id, other: Id) -> Result<Blocking> {
    lock_pair(&mut *conn, actor, other).await?;
    blocking_now(conn, actor, other).await
}

/// Which of `pairs` have a block between them either way, under the lock
/// [`block_between`] takes of each: two round trips however many they are.
/// The locks are taken in the order [`lock_pairs`] would, whoever comes
/// first in a pair, so transactions whose pairs overlap can't wait for each
/// other.
pub async fn blocked_pairs(
    conn: &mut PgConnection,
    pairs: &[(Id, Id)],
) -> Result<HashSet<(Id, Id)>> {
    if pairs.is_empty() {
        return Ok(HashSet::new());
    }
    let mut ordered: Vec<(i64, i64)> = pairs
        .iter()
        .map(|(a, b)| (a.get().min(b.get()), a.get().max(b.get())))
        .collect();
    ordered.sort_unstable();
    ordered.dedup();
    let keys: Vec<String> = ordered
        .into_iter()
        .map(|(a, b)| lock_key("pair", a, b))
        .collect();
    advisory_locks(&mut *conn, &keys).await?;
    // Read once the locks are held: a block made while they were waited for
    // is seen.
    let (a, b): (Vec<i64>, Vec<i64>) = pairs.iter().map(|(a, b)| (a.get(), b.get())).unzip();
    Ok(sqlx::query!(
        r#"SELECT a AS "a!: Id", b AS "b!: Id" FROM unnest($1::bigint[], $2::bigint[]) AS t(a, b)
           WHERE EXISTS (SELECT 1 FROM blocks WHERE blocker_id = a AND blocked_id = b)
              OR EXISTS (SELECT 1 FROM blocks WHERE blocker_id = b AND blocked_id = a)"#,
        &a,
        &b,
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .map(|r| (r.a, r.b))
    .collect())
}

/// How `actor` and `other` block each other now, without the lock: for
/// reads, and for writes that nothing done across a block would make
/// wrong (a report by the one blocking).
pub async fn blocking_now(conn: &mut PgConnection, actor: Id, other: Id) -> Result<Blocking> {
    let row = sqlx::query!(
        r#"SELECT EXISTS (SELECT 1 FROM blocks WHERE blocker_id = $1 AND blocked_id = $2) AS "blocks!",
                  EXISTS (SELECT 1 FROM blocks WHERE blocker_id = $2 AND blocked_id = $1) AS "blocked_by!""#,
        actor.get(),
        other.get(),
    )
    .fetch_one(conn)
    .await?;
    Ok(Blocking {
        blocks: row.blocks,
        blocked_by: row.blocked_by,
    })
}

/// The problem for acting across a block, as the blocked side must get
/// it: `403 blocked` to the one who blocks, who knows; to the one blocked,
/// `404 profile`, as for a profile that isn't there, so the answer doesn't
/// tell them they are blocked. `None` when there's no block.
pub fn refusal(blocking: Blocking) -> Option<una_core::Error> {
    if blocking.blocks {
        Some(una_core::Error::forbidden("blocked"))
    } else if blocking.blocked_by {
        Some(una_core::Error::not_found("profile"))
    } else {
        None
    }
}

/// Those of `others` that `profile` blocks or is blocked by, in one query.
pub async fn blocked_among(conn: &mut PgConnection, profile: Id, others: &[Id]) -> Result<Vec<Id>> {
    let others: Vec<i64> = others.iter().map(|id| id.get()).collect();
    Ok(sqlx::query_scalar!(
        r#"SELECT blocked_id AS "id!: Id" FROM blocks WHERE blocker_id = $1 AND blocked_id = ANY($2)
           UNION
           SELECT blocker_id FROM blocks WHERE blocked_id = $1 AND blocker_id = ANY($2)"#,
        profile.get(),
        &others,
    )
    .fetch_all(conn)
    .await?)
}

/// Profiles `profile` follows; for fanning out to and filtering feeds.
pub async fn following(conn: &mut PgConnection, profile: Id) -> Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT followee_id AS "id: Id" FROM follows WHERE follower_id = $1"#,
        profile.get()
    )
    .fetch_all(conn)
    .await?)
}

/// Profiles `profile` has muted.
pub async fn muted(conn: &mut PgConnection, profile: Id) -> Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT muted_id AS "id: Id" FROM mutes WHERE muter_id = $1"#,
        profile.get()
    )
    .fetch_all(conn)
    .await?)
}

/// What a change adds to one profile's counts: followers, following and
/// friends.
pub(crate) type Counts = (i32, i32, i32);

/// Changes the counts of the two profiles a connection joins, the lower id
/// first. A follow each way at once, or a follow and a friendship between
/// the same two, change the same two rows; transactions that took them in
/// the order each request named them would each hold one the other waits
/// for.
pub(crate) async fn bump_pair(
    conn: &mut PgConnection,
    one: (Id, Counts),
    other: (Id, Counts),
) -> Result<()> {
    let (first, second) = if one.0 <= other.0 {
        (one, other)
    } else {
        (other, one)
    };
    bump_stats(conn, first.0, first.1).await?;
    bump_stats(conn, second.0, second.1).await
}

async fn bump_stats(
    conn: &mut PgConnection,
    profile: Id,
    (followers, following, friends): Counts,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO profile_stats (profile_id, followers, following, friends)
         VALUES ($1, GREATEST($2, 0), GREATEST($3, 0), GREATEST($4, 0))
         ON CONFLICT (profile_id) DO UPDATE SET
             followers = GREATEST(profile_stats.followers + $2, 0),
             following = GREATEST(profile_stats.following + $3, 0),
             friends = GREATEST(profile_stats.friends + $4, 0)",
        profile.get(),
        followers,
        following,
        friends,
    )
    .execute(conn)
    .await?;
    Ok(())
}
