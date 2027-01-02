//! What a workspace's invitations and departures do to its groups: who is
//! asked in with groups is put into them, and whoever leaves hands on those
//! they own. For the workspaces module.

use sqlx::PgConnection;
use una_core::{Error, Id, Result};
use una_identity::Viewer;
use una_kernel::AppState;

use crate::members::{acting_role, activate, adjust_count, left};
use crate::model::{JoinPolicy, Role, hold_members};

/// Refuses unless the viewer could invite someone into every one of `groups`
/// (`POST /groups/{id}/invitations`): an open one as a member of it, any
/// other as a moderator or above.
pub async fn may_bring(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    groups: &[Id],
) -> Result<()> {
    for group in groups {
        let acting = acting_role(state, conn, viewer, *group, Role::Member).await?;
        if acting.group.join_policy != JoinPolicy::Open && !acting.role.at_least(Role::Moderator) {
            return Err(Error::forbidden("permission_denied"));
        }
    }
    Ok(())
}

/// The names of those of `groups` that `inviter` may still bring someone
/// into, in the order they were given.
pub async fn names(
    conn: &mut PgConnection,
    groups: &[Id],
    inviter: Id,
) -> Result<Vec<(Id, String)>> {
    let ids: Vec<i64> = groups.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT g.id AS "id: Id", p.display_name FROM groups g
           JOIN profiles p ON p.id = g.id AND p.status = 'active'
           JOIN group_members m ON m.group_id = g.id AND m.profile_id = $2 AND m.status = 'active'
           WHERE g.id = ANY($1) AND (g.join_policy = 'open' OR m.role <> 'member')
           ORDER BY array_position($1, g.id)"#,
        &ids,
        inviter.get(),
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.display_name)).collect())
}

/// Makes `profile` a member of those of `groups` that `inviter` may still
/// bring someone into, and answers in how many it is now. One it is banned
/// from stays closed to it.
pub async fn bring_in(
    conn: &mut PgConnection,
    state: &AppState,
    groups: &[Id],
    inviter: Id,
    profile: Id,
) -> Result<usize> {
    let ids: Vec<i64> = groups.iter().map(|id| id.get()).collect();
    let open = sqlx::query_scalar!(
        r#"SELECT g.id AS "id: Id" FROM groups g
           JOIN profiles p ON p.id = g.id AND p.status = 'active'
           JOIN group_members m ON m.group_id = g.id AND m.profile_id = $2 AND m.status = 'active'
           WHERE g.id = ANY($1) AND (g.join_policy = 'open' OR m.role <> 'member')
             AND NOT EXISTS (SELECT 1 FROM group_members b
                             WHERE b.group_id = g.id AND b.profile_id = $3 AND b.status = 'banned')
           ORDER BY g.id"#,
        &ids,
        inviter.get(),
        profile.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    for group in &open {
        hold_members(conn, *group, &[profile]).await?;
        activate(conn, state, *group, profile, Some(inviter)).await?;
    }
    Ok(open.len())
}

/// How many groups `profile` owns.
pub async fn owned_by(conn: &mut PgConnection, profile: Id) -> Result<i64> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM group_members m JOIN profiles g ON g.id = m.group_id
           WHERE m.profile_id = $1 AND m.role = 'owner' AND g.status <> 'deleted'"#,
        profile.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// Takes `profile` out of every group, in the transaction it leaves its
/// workspace in: its memberships, requests and invitations go and the groups
/// hear of it as of anyone leaving, while a ban on it stays for when it comes
/// back.
///
/// A group it owns goes to who comes next in it: its admins, then its
/// moderators, then its members, the longest in it first, never a guest of the
/// workspace. One with nobody else stays its own: who takes an owner out isn't
/// let in by it.
pub async fn leave_all(conn: &mut PgConnection, state: &AppState, profile: Id) -> Result<()> {
    hand_over(conn, profile).await?;
    let gone = sqlx::query!(
        r#"DELETE FROM group_members
           WHERE profile_id = $1 AND role <> 'owner' AND status <> 'banned'
           RETURNING group_id AS "group: Id", status::text = 'active' AS "active!""#,
        profile.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    for row in gone.iter().filter(|row| row.active) {
        adjust_count(conn, row.group, -1).await?;
        left(state, conn, row.group, profile).await?;
    }
    Ok(())
}

async fn hand_over(conn: &mut PgConnection, profile: Id) -> Result<()> {
    // One owner a group at any moment, so the two rows change one after the
    // other.
    let handed = sqlx::query!(
        r#"WITH next AS MATERIALIZED (
               SELECT mine.group_id, (
                   SELECT m.profile_id FROM group_members m JOIN profiles p ON p.id = m.profile_id
                   WHERE m.group_id = mine.group_id AND m.profile_id <> $1 AND m.status = 'active'
                     AND p.status = 'active' AND p.workspace_role <> 'guest'
                   ORDER BY m.role = 'admin' DESC, m.role = 'moderator' DESC, m.joined_at, m.profile_id
                   LIMIT 1) AS heir
               FROM group_members mine
               WHERE mine.profile_id = $1 AND mine.role = 'owner'
           )
           UPDATE group_members m SET role = 'member', updated_at = now()
           FROM next
           WHERE m.group_id = next.group_id AND m.profile_id = $1 AND next.heir IS NOT NULL
           RETURNING m.group_id, next.heir AS "heir!""#,
        profile.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    let (groups, heirs): (Vec<i64>, Vec<i64>) =
        handed.into_iter().map(|r| (r.group_id, r.heir)).unzip();
    sqlx::query!(
        "UPDATE group_members m SET role = 'owner', updated_at = now()
         FROM UNNEST($1::bigint[], $2::bigint[]) AS h (group_id, heir)
         WHERE m.group_id = h.group_id AND m.profile_id = h.heir",
        &groups,
        &heirs,
    )
    .execute(conn)
    .await?;
    Ok(())
}
