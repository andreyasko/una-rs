use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::{Error, Id, Result};
use una_identity::{ImagePath, Place};
use una_kernel::AppState;
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "group_visibility", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    /// Anyone sees the group and its public posts.
    Public,
    /// Anyone sees the group; only members see its posts.
    Closed,
    /// Only members and invitees know it exists.
    Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "group_join_policy", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum JoinPolicy {
    Open,
    /// Requests wait for a moderator.
    Approval,
    /// Only by invitation.
    Invite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "group_post_policy", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum PostPolicy {
    Members,
    Admins,
}

/// Ordered from most to least powerful.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, sqlx::Type, ToSchema,
)]
#[sqlx(type_name = "group_role", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Admin,
    Moderator,
    Member,
}

impl Role {
    /// `self` outranks `other` (lower in the enum is weaker).
    pub fn outranks(self, other: Self) -> bool {
        self < other
    }

    pub fn at_least(self, needed: Self) -> bool {
        self <= needed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "membership_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
#[schema(as = MemberStatus)]
pub enum Status {
    Active,
    /// Asked to join; waiting for a moderator.
    Pending,
    /// Invited; joins by accepting.
    Invited,
    Banned,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Membership {
    pub(crate) role: Role,
    pub(crate) status: Status,
}

impl Membership {
    pub(crate) fn active_role(self) -> Option<Role> {
        (self.status == Status::Active).then_some(self.role)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct GroupRow {
    pub(crate) id: Id,
    pub(crate) handle: Option<String>,
    pub(crate) display_name: String,
    pub(crate) about: String,
    pub(crate) avatar: Option<ImagePath>,
    pub(crate) cover: Option<ImagePath>,
    pub(crate) cover_width: Option<i32>,
    pub(crate) cover_height: Option<i32>,
    pub(crate) visibility: Visibility,
    pub(crate) join_policy: JoinPolicy,
    pub(crate) post_policy: PostPolicy,
    pub(crate) member_count: i32,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) featured: bool,
}

/// The active group `id` of `place`; one of another workspace isn't there,
/// nor is one a guest of it isn't in.
pub(crate) async fn load_group(
    conn: &mut PgConnection,
    place: Place,
    id: Id,
) -> Result<Option<GroupRow>> {
    Ok(sqlx::query_as!(
        GroupRow,
        r#"SELECT g.id AS "id: Id", p.handle::text AS handle, p.display_name, p.about,
                  p.avatar_media_id AS "avatar: ImagePath", p.cover_media_id AS "cover: ImagePath",
                  m.width AS "cover_width?", m.height AS "cover_height?",
                  g.visibility AS "visibility: Visibility", g.join_policy AS "join_policy: JoinPolicy",
                  g.post_policy AS "post_policy: PostPolicy", g.member_count, g.created_at, p.featured_at IS NOT NULL AS "featured!"
           FROM groups g JOIN profiles p ON p.id = g.id LEFT JOIN media m ON m.id = p.cover_media_id
           WHERE g.id = $1 AND p.workspace_id = $2 AND p.status = 'active'
             AND ($3::bigint IS NULL OR workspace_guest_sees($3, g.id))"#,
        id.get(),
        place.workspace.get(),
        place.guest.map(Id::get),
    )
    .fetch_optional(conn)
    .await?)
}

/// Active groups among `ids`, in the order given.
pub(crate) async fn load_groups(conn: &mut PgConnection, ids: &[Id]) -> Result<Vec<GroupRow>> {
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut rows = sqlx::query_as!(
        GroupRow,
        r#"SELECT g.id AS "id: Id", p.handle::text AS handle, p.display_name, p.about,
                  p.avatar_media_id AS "avatar: ImagePath", p.cover_media_id AS "cover: ImagePath",
                  m.width AS "cover_width?", m.height AS "cover_height?",
                  g.visibility AS "visibility: Visibility", g.join_policy AS "join_policy: JoinPolicy",
                  g.post_policy AS "post_policy: PostPolicy", g.member_count, g.created_at, p.featured_at IS NOT NULL AS "featured!"
           FROM groups g JOIN profiles p ON p.id = g.id LEFT JOIN media m ON m.id = p.cover_media_id
           WHERE g.id = ANY($1) AND p.status = 'active'"#,
        &raw,
    )
    .fetch_all(conn)
    .await?;
    rows.sort_by_key(|r| ids.iter().position(|id| *id == r.id));
    Ok(rows)
}

pub(crate) async fn membership(
    conn: &mut PgConnection,
    group: Id,
    profile: Id,
) -> Result<Option<Membership>> {
    Ok(sqlx::query_as!(
        Membership,
        r#"SELECT role AS "role: Role", status AS "status: Status" FROM group_members WHERE group_id = $1 AND profile_id = $2"#,
        group.get(),
        profile.get(),
    )
    .fetch_optional(conn)
    .await?)
}

/// Lets one transaction at a time change what each of `profiles` is in the
/// group, or act there on another, until it ends. A row lock can't hold
/// someone who isn't in it yet, whom two invitations at once would both
/// add; and two members who act on each other would each hold their own row
/// and wait for the other's. So this comes first of all such a change
/// locks, and whoever waits for it holds nothing.
pub(crate) async fn hold_members(
    conn: &mut PgConnection,
    group: Id,
    profiles: &[Id],
) -> Result<()> {
    let profiles: Vec<i64> = profiles.iter().map(|p| p.get()).collect();
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(k)
         FROM (SELECT DISTINCT hashtextextended('groups.member:' || $1::bigint || ':' || id, 0) AS k
               FROM unnest($2::bigint[]) AS profile (id) ORDER BY k) keys",
        group.get(),
        &profiles,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// [`membership`], locked until the transaction ends: `FOR UPDATE` for a
/// row about to change, `FOR SHARE` for one a change depends on.
pub(crate) async fn locked_membership(
    conn: &mut PgConnection,
    group: Id,
    profile: Id,
    lock: Lock,
) -> Result<Option<Membership>> {
    Ok(match lock {
        Lock::Update => {
            sqlx::query_as!(
                Membership,
                r#"SELECT role AS "role: Role", status AS "status: Status" FROM group_members
               WHERE group_id = $1 AND profile_id = $2 FOR UPDATE"#,
                group.get(),
                profile.get(),
            )
            .fetch_optional(conn)
            .await?
        }
        Lock::Share => {
            sqlx::query_as!(
                Membership,
                r#"SELECT role AS "role: Role", status AS "status: Status" FROM group_members
               WHERE group_id = $1 AND profile_id = $2 FOR SHARE"#,
                group.get(),
                profile.get(),
            )
            .fetch_optional(conn)
            .await?
        }
    })
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Lock {
    Update,
    Share,
}

/// Who is looking at a group.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Looker {
    pub(crate) place: Place,
    pub(crate) profile: Option<Id>,
    pub(crate) staff: bool,
}

/// The group if `looker` may know it exists, with their membership.
/// Secret groups are invisible to everyone but members, invitees and staff,
/// and every group to those of another workspace, staff included.
pub(crate) async fn visible_group(
    state: &AppState,
    looker: Looker,
    id: Id,
) -> Result<(GroupRow, Option<Membership>)> {
    let mut conn = state.db().rw().acquire().await?;
    let group = load_group(&mut conn, looker.place, id)
        .await?
        .ok_or(Error::not_found("group"))?;
    let membership = match looker.profile {
        Some(profile) => membership(&mut conn, id, profile).await?,
        None => None,
    };
    let insider = membership.is_some_and(|m| matches!(m.status, Status::Active | Status::Invited));
    if group.visibility == Visibility::Secret && !insider && !looker.staff {
        return Err(Error::not_found("group"));
    }
    Ok((group, membership))
}
