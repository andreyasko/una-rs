//! The social graph: follows, friendships, blocks and mutes between person
//! and organization profiles. Each relation is a plain table with indexes
//! for both directions, and counters change in the same transaction.
//!
//! Becoming friends makes both profiles follow each other. A block removes
//! every relation between the two profiles, both ways, and stops new ones.

mod api;
mod dashboard;
pub mod events;

use sqlx::PgConnection;
use una_core::{Id, Result};
use una_kernel::{Manifest, Module, PermissionSpec, Quota, Registrar, roles};

pub const CONNECT: &str = "graph.connect";

pub struct GraphModule;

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
        r.permission(PermissionSpec {
            key: CONNECT,
            description: "Follow, befriend, block and mute profiles.",
            granted_to: roles::MEMBERS,
            quota: Some(Quota {
                count: 300,
                period_secs: 3_600,
            }),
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
        r.routes(api::routes());
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        dashboard::install(r);
    }
}

/// Whether either profile blocks the other.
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
