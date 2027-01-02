//! Creating, viewing, editing and finding groups.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use una_acl::Acl;
use una_content::{ViewerCtx, push_visible};
use una_core::validate::Checks;
use una_core::{
    Error, FieldError, Id, Page, PageRequest, Result, Validate, escape_like, search_words,
};
use una_identity::row_actions::{GROUP_ROW, RowSubject, lists};
use una_identity::{ImagePath, MaybeViewer, Viewer, validate_display_name, validate_handle};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, Enqueue, publish};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::{GroupCreated, GroupDeleted};
use crate::model::{
    GroupRow, JoinPolicy, Looker, Membership, PostPolicy, Role, Status, Visibility, load_group,
    visible_group,
};
use crate::{GroupsSettings, permissions};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(discover, create_group))
        .routes(routes!(get_group, update_group, delete_group))
        .routes(routes!(my_groups))
        .routes(routes!(group_content))
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ViewerMembership {
    pub status: Status,
    pub role: Role,
    /// Whether the profile may post into the group (as the server checks it).
    pub can_post: bool,
    /// Whether the profile may change the group's details and policies.
    pub can_edit: bool,
    /// Whether the profile may answer requests to join, list who asked,
    /// was invited or is banned, remove and ban members whose role is
    /// below its own, and, when it may invite, make invite links:
    /// moderators and above.
    pub can_moderate: bool,
    /// Whether the profile may invite people: any member of an open
    /// group, moderators and above of any other, whose role on the site
    /// allows it.
    pub can_invite: bool,
    /// Whether the profile may delete the group and give its ownership to
    /// another member: its owner.
    pub can_delete: bool,
}

impl ViewerMembership {
    fn new(
        membership: Membership,
        post_policy: PostPolicy,
        join_policy: JoinPolicy,
        rights: Rights,
    ) -> Self {
        let role = membership.active_role();
        let runs = role.filter(|_| rights.runs);
        let moderates = runs.is_some_and(|r| r.at_least(Role::Moderator));
        Self {
            status: membership.status,
            role: membership.role,
            can_post: role
                .is_some_and(|r| post_policy == PostPolicy::Members || r.at_least(Role::Admin)),
            can_edit: runs.is_some_and(|r| r.at_least(Role::Admin)),
            can_moderate: moderates,
            can_invite: rights.may_invite
                && (moderates || (role.is_some() && join_policy == JoinPolicy::Open)),
            can_delete: role == Some(Role::Owner),
        }
    }
}

/// An uploaded cover's own size, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct CoverSize {
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Group {
    /// Also the group's profile id.
    pub id: Id,
    pub handle: Option<String>,
    pub display_name: String,
    pub about: String,
    /// Square picture, if set (`setProfileAvatar`, by the group's admins).
    pub avatar: Option<ImagePath>,
    /// Wide banner, if set (`setProfileCover`).
    pub cover: Option<ImagePath>,
    /// How large the cover was uploaded. `null` without one, and while there
    /// is no picture to show: the upload is still being processed, or
    /// couldn't be.
    pub cover_size: Option<CoverSize>,
    pub visibility: Visibility,
    pub join_policy: JoinPolicy,
    pub post_policy: PostPolicy,
    pub member_count: i32,
    pub created_at: DateTime<Utc>,
    /// Featured by staff, for showcases such as Explore.
    pub featured: bool,
    /// The acting profile's membership, if any.
    pub viewer: Option<ViewerMembership>,
    /// What the group's row offers the viewer in the groups list (the
    /// `group_row` menu), in its order; none for guests and elsewhere.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<una_identity::RowAction>,
}

/// What the viewer's roles on the site leave of their role in a group.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Rights {
    /// They may invite into groups.
    may_invite: bool,
    /// They may use the role they have there ([`check_runs`]).
    pub(crate) runs: bool,
}

/// A group as its viewer sees it, with [`rights`]' answer.
pub(crate) fn to_group(row: GroupRow, membership: Option<Membership>, rights: Rights) -> Group {
    let viewer =
        membership.map(|m| ViewerMembership::new(m, row.post_policy, row.join_policy, rights));
    Group {
        id: row.id,
        handle: row.handle,
        display_name: row.display_name,
        about: row.about,
        avatar: row.avatar,
        cover: row.cover,
        cover_size: row
            .cover_width
            .zip(row.cover_height)
            .map(|(width, height)| CoverSize { width, height }),
        visibility: row.visibility,
        join_policy: row.join_policy,
        post_policy: row.post_policy,
        member_count: row.member_count,
        created_at: row.created_at,
        featured: row.featured,
        viewer,
        actions: Vec::new(),
    }
}

pub(crate) fn rights(state: &AppState, viewer: Option<&Viewer>) -> Rights {
    let acl = state.ext::<Acl>();
    viewer.map_or_else(Rights::default, |v| Rights {
        may_invite: acl.allows(&v.roles, permissions::INVITE),
        runs: acl.may_change_own(&v.roles, permissions::CREATE),
    })
}

/// Refuses someone suspended, unconfirmed or waiting for approval the use
/// of their role in a group while that lasts, unless they could make a
/// group now. The group stays theirs to give away or delete.
pub(crate) fn check_runs(state: &AppState, viewer: &Viewer) -> Result<()> {
    state
        .ext::<Acl>()
        .check_change_own(&viewer.roles, permissions::CREATE)
}

pub(crate) fn looker(state: &AppState, viewer: &MaybeViewer) -> Looker {
    Looker {
        place: viewer.place(),
        profile: viewer.0.as_ref().and_then(|v| v.profile_id),
        staff: viewer
            .0
            .as_ref()
            .is_some_and(|v| state.ext::<Acl>().allows(&v.roles, permissions::MANAGE_ANY)),
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewGroup {
    pub display_name: String,
    pub handle: Option<String>,
    #[serde(default)]
    pub about: String,
    /// Its picture: an image the account uploaded and hasn't attached to
    /// anything else. `setProfileAvatar` changes it later.
    pub avatar_media_id: Option<Id>,
    /// Its wide banner, an upload as the picture is. `setProfileCover`
    /// changes it later.
    pub cover_media_id: Option<Id>,
    #[serde(default = "public")]
    #[schema(default = "public")]
    pub visibility: Visibility,
    #[serde(default = "open")]
    #[schema(default = "open")]
    pub join_policy: JoinPolicy,
    #[serde(default = "members")]
    #[schema(default = "members")]
    pub post_policy: PostPolicy,
}

fn public() -> Visibility {
    Visibility::Public
}

fn open() -> JoinPolicy {
    JoinPolicy::Open
}

fn members() -> PostPolicy {
    PostPolicy::Members
}

fn validate_about(about: &str) -> std::result::Result<String, FieldError> {
    let about = about.trim();
    if about.chars().count() <= 5_000 {
        Ok(about.to_owned())
    } else {
        Err(FieldError::new(
            "about",
            "too_long",
            "Use at most 5000 characters.",
        ))
    }
}

fn handle_conflict(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::Database(db)
            if db.is_unique_violation() && db.constraint() == Some("profiles_handle_key") =>
        {
            Error::conflict("handle_taken")
        }
        _ => e.into(),
    }
}

/// A field's check, its failure kept with the rest.
fn field<T>(checks: &mut Checks, checked: std::result::Result<T, FieldError>) -> Option<T> {
    checks.take(checked.map_err(|e| vec![e]))
}

/// A new group that has passed its own rules, its text normalized.
pub struct CheckedGroup {
    input: NewGroup,
    name: String,
    handle: Option<String>,
    about: String,
}

impl Validate for NewGroup {
    type Checked = CheckedGroup;

    fn validate(self) -> std::result::Result<CheckedGroup, Vec<FieldError>> {
        let mut checks = Checks::default();
        let name = field(&mut checks, validate_display_name(&self.display_name));
        let handle = self
            .handle
            .as_deref()
            .and_then(|h| field(&mut checks, validate_handle(h)));
        let about = field(&mut checks, validate_about(&self.about));
        let (name, about) = checks.finish_taken(name.zip(about))?;
        Ok(CheckedGroup {
            input: self,
            name,
            handle,
            about,
        })
    }
}

/// Creates a group owned by the acting profile.
#[utoipa::path(
    post, path = "/groups", tag = "groups", operation_id = "createGroup", request_body = NewGroup,
    responses(
        (status = 201, body = Group),
        (status = 409, description = "`handle_taken` or `group_limit`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`invalid_input`: `avatar_media_id` and `cover_media_id` with `unknown_media` or `not_an_image`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_group(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Valid(CheckedGroup {
        input,
        name,
        handle,
        about,
    }): Valid<NewGroup>,
) -> ApiResult<(StatusCode, Json<Group>)> {
    let owner = viewer.require_profile()?;
    acl.check(&viewer.roles, permissions::CREATE)?;
    let limit = state
        .settings()
        .get::<GroupsSettings>()
        .max_owned_per_profile;
    let mut tx = state.db().rw().begin().await?;
    let owned = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM group_members WHERE profile_id = $1 AND role = 'owner'"#,
        owner.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if owned >= i64::from(limit) {
        return Err(Error::conflict("group_limit").into());
    }
    for (field, picture) in [
        ("avatar_media_id", input.avatar_media_id),
        ("cover_media_id", input.cover_media_id),
    ] {
        if let Some(media) = picture {
            una_media::claim_picture(&mut tx, viewer.account_id, media, field).await?;
        }
    }
    let id = state.new_id()?;
    sqlx::query!(
        "INSERT INTO profiles (id, account_id, kind, handle, display_name, about, avatar_media_id, cover_media_id,
                               workspace_id)
         VALUES ($1, $2, 'group', $3::text, $4, $5, $6, $7, $8)",
        id.get(),
        viewer.account_id.get(),
        handle,
        name,
        about,
        input.avatar_media_id.map(Id::get),
        input.cover_media_id.map(Id::get),
        viewer.workspace_id.get(),
    )
    .execute(&mut *tx)
    .await
    .map_err(handle_conflict)?;
    // After the row that refers to the account, whose lock erasing the
    // account takes before its counts.
    acl.consume_in(
        &mut tx,
        viewer.account_id,
        &viewer.roles,
        permissions::CREATE,
    )
    .await?;
    sqlx::query!(
        "INSERT INTO groups (id, visibility, join_policy, post_policy, member_count) VALUES ($1, $2, $3, $4, 1)",
        id.get(),
        input.visibility as Visibility,
        input.join_policy as JoinPolicy,
        input.post_policy as PostPolicy,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO group_members (group_id, profile_id, role, status, joined_at) VALUES ($1, $2, 'owner', 'active', now())",
        id.get(),
        owner.get(),
    )
    .execute(&mut *tx)
    .await?;
    publish(
        &mut tx,
        state.ids(),
        &GroupCreated {
            group_id: id,
            owner_id: owner,
        },
    )
    .await?;
    let row = load_group(&mut tx, viewer.place(), id)
        .await?
        .ok_or(Error::not_found("group"))?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(to_group(
            row,
            Some(Membership {
                role: Role::Owner,
                status: Status::Active,
            }),
            rights(&state, Some(&viewer)),
        )),
    ))
}

/// A group. Secret groups exist only for their members and invitees.
#[utoipa::path(
    get, path = "/groups/{id}", tag = "groups", operation_id = "getGroup", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path)),
    responses((status = 200, body = Group), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_group(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Group>> {
    let (row, membership) = visible_group(&state, looker(&state, &viewer), id).await?;
    let rights = rights(&state, viewer.0.as_ref());
    Ok(Json(to_group(row, membership, rights)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GroupChanges {
    pub display_name: Option<String>,
    /// `null` takes the group's handle away; it is then found by its name.
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>)]
    pub handle: Option<Option<String>>,
    pub about: Option<String>,
    pub visibility: Option<Visibility>,
    pub join_policy: Option<JoinPolicy>,
    pub post_policy: Option<PostPolicy>,
}

/// Changes that have passed their own rules, their text normalized.
pub struct CheckedChanges {
    changes: GroupChanges,
    name: Option<String>,
    /// `Some(None)` clears it.
    handle: Option<Option<String>>,
    about: Option<String>,
}

impl Validate for GroupChanges {
    type Checked = CheckedChanges;

    fn validate(self) -> std::result::Result<CheckedChanges, Vec<FieldError>> {
        let mut checks = Checks::default();
        let name = self
            .display_name
            .as_deref()
            .and_then(|n| field(&mut checks, validate_display_name(n)));
        let handle = match &self.handle {
            None => None,
            Some(None) => Some(None),
            // A form's emptied field: the same ask as `null`.
            Some(Some(h)) if h.trim().is_empty() => Some(None),
            Some(Some(h)) => field(&mut checks, validate_handle(h)).map(Some),
        };
        let about = self
            .about
            .as_deref()
            .and_then(|a| field(&mut checks, validate_about(a)));
        checks.finish(CheckedChanges {
            changes: self,
            name,
            handle,
            about,
        })
    }
}

/// Holds the items of `group` that its members alone are to see, before the
/// group's own row, as an edit of one of them takes the two
/// (`groups_content_audience`). In the order every change to many takes
/// them: an album before what is in it, and then by id. Not the deleted ones,
/// which nobody is shown and nothing brings back: a reply's row goes with the
/// comment above it, in that one's turn.
async fn hold_open_items(conn: &mut sqlx::PgConnection, group: Id) -> Result<()> {
    sqlx::query_scalar!(
        "SELECT id FROM content
         WHERE context_id = $1 AND audience NOT IN ('context', 'selected') AND state <> 'deleted'
         ORDER BY kind <> 'album', id FOR NO KEY UPDATE",
        group.get()
    )
    .fetch_all(conn)
    .await?;
    Ok(())
}

/// Edits a group: its admins, or staff. Making a group closed or secret
/// limits its existing content to members.
#[utoipa::path(
    patch, path = "/groups/{id}", tag = "groups", operation_id = "updateGroup",
    params(("id" = Id, Path)), request_body = GroupChanges,
    responses((status = 200, body = Group), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn update_group(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(CheckedChanges {
        changes,
        name,
        handle,
        about,
    }): Valid<GroupChanges>,
) -> ApiResult<Json<Group>> {
    let maybe = MaybeViewer(Some(viewer.clone()));
    let looker = looker(&state, &maybe);
    let (row, membership) = visible_group(&state, looker, id).await?;
    let admin = membership
        .and_then(|m| m.active_role())
        .is_some_and(|r| r.at_least(Role::Admin));
    if !(admin || looker.staff) {
        return Err(Error::forbidden("permission_denied").into());
    }
    let runs = check_runs(&state, &viewer);
    // Staff whose own role is out of use act as staff, audited.
    let admin = admin && runs.is_ok();
    if !looker.staff {
        runs?;
    }
    let visibility = changes.visibility.unwrap_or(row.visibility);

    let mut tx = state.db().rw().begin().await?;
    if !admin {
        crate::members::audit_staff_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            id,
            crate::members::StaffAction::on_group("edit").with(serde_json::json!({
                "display_name": changes.display_name.is_some(),
                "handle": changes.handle.is_some(),
                "about": changes.about.is_some(),
                "visibility": changes.visibility,
                "join_policy": changes.join_policy,
                "post_policy": changes.post_policy,
            })),
        )
        .await?;
    }
    if visibility != Visibility::Public {
        hold_open_items(&mut tx, id).await?;
    }
    sqlx::query!(
        "UPDATE profiles SET display_name = COALESCE($2, display_name),
                             handle = CASE WHEN $5 THEN $3::text::citext ELSE handle END,
                             about = COALESCE($4, about), updated_at = now()
         WHERE id = $1",
        id.get(),
        name,
        handle.clone().flatten(),
        about,
        handle.is_some(),
    )
    .execute(&mut *tx)
    .await
    .map_err(handle_conflict)?;
    sqlx::query!(
        "UPDATE groups SET visibility = $2, join_policy = $3, post_policy = $4 WHERE id = $1",
        id.get(),
        visibility as Visibility,
        changes.join_policy.unwrap_or(row.join_policy) as JoinPolicy,
        changes.post_policy.unwrap_or(row.post_policy) as PostPolicy,
    )
    .execute(&mut *tx)
    .await?;
    if visibility != Visibility::Public {
        // Picked members stay picked: that is narrower than all of them.
        sqlx::query!(
            "UPDATE content SET audience = 'context'
             WHERE context_id = $1 AND audience NOT IN ('context', 'selected') AND state <> 'deleted'",
            id.get(),
        )
        .execute(&mut *tx)
        .await?;
    }
    let row = load_group(&mut tx, viewer.place(), id)
        .await?
        .ok_or(Error::not_found("group"))?;
    tx.commit().await?;
    let rights = rights(&state, Some(&viewer));
    Ok(Json(to_group(row, membership, rights)))
}

/// Deletes a group with everything posted in it: its owner, or staff. The
/// group is gone at once; what was posted in it is removed in the
/// background.
#[utoipa::path(delete, path = "/groups/{id}", tag = "groups", operation_id = "deleteGroup", params(("id" = Id, Path)), responses((status = 204), (status = 403, body = Problem, content_type = "application/problem+json")))]
async fn delete_group(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let maybe = MaybeViewer(Some(viewer.clone()));
    let looker = looker(&state, &maybe);
    let (_, membership) = visible_group(&state, looker, id).await?;
    let owner = membership.and_then(|m| m.active_role()) == Some(Role::Owner);
    if !(owner || looker.staff) {
        return Err(Error::forbidden("permission_denied").into());
    }
    let mut tx = state.db().rw().begin().await?;
    if !owner {
        crate::members::audit_staff_in(
            &mut tx,
            &state,
            &viewer,
            ip.0,
            id,
            crate::members::StaffAction::on_group("delete"),
        )
        .await?;
    }
    delete_in(&mut tx, &state, id).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes group `id` in the caller's transaction: gone at once, what was
/// posted in it removed in the background. Whoever calls it decided it may
/// be and audits it.
pub(crate) async fn delete_in(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    id: Id,
) -> Result<()> {
    sqlx::query!(
        "UPDATE profiles SET status = 'deleted' WHERE id = $1 AND kind = 'group'",
        id.get()
    )
    .execute(&mut *conn)
    .await?;
    Enqueue::new(&crate::DeleteGroup {
        group_id: id,
        waited: 0,
    })?
    .send(&mut *conn, state.ids())
    .await?;
    publish(&mut *conn, state.ids(), &GroupDeleted { group_id: id }).await?;
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct DiscoverCursor(i32, Id);

/// Which groups to list.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GroupListQuery {
    /// Only featured groups.
    #[serde(default)]
    pub featured: bool,
    /// Only groups whose name holds these words or whose handle starts
    /// with them: 2 to 200 characters (`invalid_length` otherwise).
    pub q: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the group list block.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = GroupListBlock)]
pub struct GroupListBlock {
    pub featured: Option<bool>,
    pub limit: Option<u32>,
}

/// Public and closed groups, largest first; with `featured`, only the
/// featured ones, and with `q` only those whose name or handle it finds.
/// Secret groups are never listed, by name or otherwise.
#[utoipa::path(
    get, path = "/groups", tag = "groups", operation_id = "listGroups", security((), ("session" = []), ("bearer" = [])), params(GroupListQuery),
    responses((status = 200, body = Page<Group>), (status = 422, description = "`q` of fewer than 2 or more than 200 characters: `invalid_length` under `errors`.", body = Problem, content_type = "application/problem+json")),
)]
async fn discover(
    State(state): State<AppState>,
    Ext(row_actions): Ext<una_identity::RowActions>,
    viewer: MaybeViewer,
    Query(query): Query<GroupListQuery>,
) -> ApiResult<Json<Page<Group>>> {
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<DiscoverCursor> = request.after()?;
    let q = search_words(query.q.as_deref())?.map(|q| escape_like(&q));
    let ids: Vec<(Id, i32)> = sqlx::query!(
        r#"SELECT g.id AS "id: Id", g.member_count FROM groups g JOIN profiles p ON p.id = g.id
           WHERE g.visibility <> 'secret' AND p.status = 'active' AND p.workspace_id = $6
             AND ($7::bigint IS NULL OR workspace_guest_sees($7, g.id))
             AND (NOT $4 OR p.featured_at IS NOT NULL)
             AND ($5::text IS NULL OR p.display_name ILIKE '%' || $5 || '%' OR p.handle::text ILIKE $5 || '%')
             AND (g.member_count, g.id) < (COALESCE($1::int, 2147483647), $2)
           ORDER BY g.member_count DESC, g.id DESC LIMIT $3"#,
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MAX, |c| c.1.get()),
        request.fetch_limit(),
        query.featured,
        q,
        viewer.workspace_id().get(),
        viewer.place().guest.map(Id::get),
    )
    .fetch_all(state.db().ro())
    .await?
    .into_iter()
    .map(|r| (r.id, r.member_count))
    .collect();
    let page = Page::from_overfetch(ids, request.limit(), |(id, n)| DiscoverCursor(*n, *id));
    let mut groups = load_groups(&state, page.items.iter().map(|(id, _)| *id).collect()).await?;
    let rows: Vec<RowSubject> = groups
        .iter()
        .map(|g| RowSubject {
            id: g.id,
            own: false,
        })
        .collect();
    let actions = row_actions
        .resolve(&state, &viewer, GROUP_ROW, lists::GROUPS, &rows)
        .await?;
    for (group, actions) in groups.iter_mut().zip(actions) {
        group.actions = actions;
    }
    Ok(Json(Page {
        items: groups,
        next_cursor: page.next_cursor,
    }))
}

async fn load_groups(state: &AppState, ids: Vec<Id>) -> Result<Vec<Group>> {
    let mut conn = state.db().ro().acquire().await?;
    Ok(crate::model::load_groups(&mut conn, &ids)
        .await?
        .into_iter()
        .map(|row| to_group(row, None, Rights::default()))
        .collect())
}

/// Groups the acting profile is an active member of, most recently joined first.
#[utoipa::path(get, path = "/me/groups", tag = "groups", operation_id = "listMyGroups", responses((status = 200, body = Vec<Group>)))]
async fn my_groups(State(state): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<Group>>> {
    let profile = viewer.require_profile()?;
    let rows = sqlx::query!(
        r#"SELECT group_id AS "id: Id", role AS "role: Role" FROM group_members
           WHERE profile_id = $1 AND status = 'active' ORDER BY joined_at DESC LIMIT 500"#,
        profile.get(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let mut groups = load_groups(&state, rows.iter().map(|r| r.id).collect()).await?;
    let rights = rights(&state, Some(&viewer));
    for group in &mut groups {
        let role = rows
            .iter()
            .find(|r| r.id == group.id)
            .map_or(Role::Member, |r| r.role);
        group.viewer = Some(ViewerMembership::new(
            Membership {
                status: Status::Active,
                role,
            },
            group.post_policy,
            group.join_policy,
            rights,
        ));
    }
    Ok(Json(groups))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ContextItem {
    pub content_id: Id,
    pub kind: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct ContentCursor(Id);

/// Content posted in a group that the viewer may see, newest first.
#[utoipa::path(get, path = "/groups/{id}/content", tag = "groups", operation_id = "listGroupContent", security((), ("session" = []), ("bearer" = [])), params(("id" = Id, Path), PageRequest), responses((status = 200, body = Page<ContextItem>)))]
async fn group_content(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<ContextItem>>> {
    visible_group(&state, looker(&state, &viewer), id).await?;
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let after: Option<ContentCursor> = request.after()?;
    let mut sql = QueryBuilder::new(
        "SELECT c.id, c.kind FROM content c WHERE c.kind <> 'comment' AND c.state = 'published' AND c.context_id = ",
    );
    sql.push_bind(id.get()).push(" AND ");
    push_visible(&mut sql, "c", &ctx);
    if let Some(ContentCursor(last)) = after {
        sql.push(" AND c.id < ").push_bind(last.get());
    }
    sql.push(" ORDER BY c.id DESC LIMIT ")
        .push_bind(request.fetch_limit());
    let rows: Vec<(i64, String)> = sql.build_query_as().fetch_all(state.db().ro()).await?;
    let items = rows
        .into_iter()
        .map(|(id, kind)| ContextItem {
            content_id: Id::from_raw(id),
            kind,
        })
        .collect();
    Ok(Json(Page::from_overfetch(
        items,
        request.limit(),
        |i: &ContextItem| ContentCursor(i.content_id),
    )))
}
