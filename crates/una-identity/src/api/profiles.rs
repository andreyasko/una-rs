//! Person and organization profiles. Group profiles belong to the groups
//! module, which applies group privacy; they are not served here.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use una_acl::{Acl, Limited};
use una_core::{Cursor, Error, Id, Page, PageRequest, escape_like, search_words};
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Query};
use una_kernel::{AppState, publish};
use utoipa::{IntoParams, ToSchema};

use super::auth::{NewProfile, insert_profile};
use crate::events::{ProfileCreated, ProfileUpdated};
use crate::fields::{
    FEW_CANDIDATES, FieldAudience, FieldInput, FieldsForm, FieldsWrite, FilterRequest,
    ProfileFields, SCAN_LIMIT,
};
use crate::model::{ProfileKind, ProfileStatus};
use crate::service::{self, ImagePath, Profile, Validator};
use crate::viewer::{MaybeViewer, Viewer};
use crate::{IdentitySettings, permissions};

#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum NewProfileKind {
    Person,
    Organization,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateProfileRequest {
    pub kind: NewProfileKind,
    pub display_name: String,
    pub handle: Option<String>,
    /// Who may see the profile; `public` when left out.
    pub visible_to: Option<FieldAudience>,
    /// Who may start a conversation with it; `public` when left out.
    pub contactable_by: Option<FieldAudience>,
    /// Values of the kind's fields shown at sign-up (`GET /profiles/fields`);
    /// the required ones must be given.
    #[serde(default)]
    pub fields: Vec<FieldInput>,
}

/// Creates another profile for the signed-in account.
#[utoipa::path(
    post,
    path = "/profiles",
    tag = "profiles",
    operation_id = "createProfile",
    request_body = CreateProfileRequest,
    responses(
        (status = 201, body = Profile),
        (status = 403, description = "`permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`profile_limit`, `handle_taken` or `field_value_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn create_profile(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(profile_fields): Ext<ProfileFields>,
    viewer: Viewer,
    Json(request): Json<CreateProfileRequest>,
) -> ApiResult<(StatusCode, Json<Profile>)> {
    acl.check(&viewer.roles, permissions::PROFILES_CREATE)?;
    if viewer.workspace_id != crate::HOME_WORKSPACE {
        // Who somebody is there is one answer, whichever session asks.
        return Err(Error::conflict("one_profile").into());
    }
    let settings = state.settings().get::<IdentitySettings>();
    let mut v = Validator::default();
    let display_name = v.check(service::validate_display_name(&request.display_name));
    let handle = request
        .handle
        .as_deref()
        .and_then(|h| v.check(service::validate_handle(h)));
    let kind = match request.kind {
        NewProfileKind::Person => ProfileKind::Person,
        NewProfileKind::Organization => ProfileKind::Organization,
    };
    let fields = profile_fields.check(
        &state,
        &FieldsWrite {
            kind,
            form: FieldsForm::Signup,
            roles: &viewer.roles,
            inputs: &request.fields,
        },
        v.errors(),
    )?;
    v.finish()?;
    let Some(display_name) = display_name else {
        unreachable!("validated above")
    };
    let status = if settings.auto_approve_profiles {
        ProfileStatus::Active
    } else {
        ProfileStatus::Pending
    };

    let mut tx = state.db().rw().begin().await?;
    check_room(&mut tx, &state, &viewer, &settings).await?;
    acl.consume_in(
        &mut tx,
        viewer.account_id,
        &viewer.roles,
        permissions::PROFILES_CREATE,
    )
    .await?;
    let id = state.new_id()?;
    let profile = insert_profile(
        &mut tx,
        NewProfile {
            id,
            account_id: viewer.account_id,
            workspace_id: viewer.workspace_id,
            workspace_role: crate::WorkspaceRole::Member,
            kind,
            handle: handle.as_deref(),
            display_name: &display_name,
            status,
            visible_to: request.visible_to.unwrap_or(FieldAudience::Public),
            contactable_by: request.contactable_by.unwrap_or(FieldAudience::Public),
        },
    )
    .await?;
    fields.save(&mut tx, id).await?;
    publish(
        &mut tx,
        state.ids(),
        &ProfileCreated {
            profile_id: id,
            account_id: viewer.account_id,
            kind,
        },
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(profile)))
}

/// Refuses a profile the account may not add: one past the site's limit, or
/// any where people are in workspaces and it has none here to add to.
async fn check_room(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    viewer: &Viewer,
    settings: &IdentitySettings,
) -> una_core::Result<()> {
    // Serializes concurrent creations by one account, so the limit holds,
    // and with the account's deletion, which must leave no profile behind.
    let gone = sqlx::query_scalar!(
        r#"SELECT status = 'deleted' AS "gone!" FROM accounts WHERE id = $1 FOR UPDATE"#,
        viewer.account_id.get()
    )
    .fetch_one(&mut *conn)
    .await?;
    if gone {
        return Err(Error::not_found("account"));
    }
    let owned = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM profiles
           WHERE account_id = $1 AND workspace_id = $2 AND kind <> 'group' AND status NOT IN ('deleted', 'left')"#,
        viewer.account_id.get(),
        viewer.workspace_id.get(),
    )
    .fetch_one(&mut *conn)
    .await?;
    if owned == 0 && state.ext::<crate::SignupPlaces>().makes(state) {
        return Err(Error::forbidden("workspace_required"));
    }
    if owned >= i64::from(settings.max_profiles_per_account) {
        return Err(Error::conflict("profile_limit"));
    }
    Ok(())
}

/// A person or organization profile. Pending and suspended profiles are
/// visible only to their owner and staff.
///
/// A profile that isn't `public` (`visible_to`) is answered in full to
/// those its audience reaches: signed-in members, followers, friends or
/// only its owner, and always its owner and staff who may edit any
/// profile. Anyone else gets it with `restricted: true` and without
/// `about` and `cover`: enough to show a private profile by name and
/// picture, with a way to follow it or ask to be its friend. Its
/// information, timeline and connections then answer `403
/// profile_restricted`.
///
/// Across a block (the profile the viewer acts as and this one) the owner
/// and staff who may edit any profile are answered as ever; anyone else
/// gets the restricted copy, whatever its `visible_to`, whichever of the
/// two blocks: the same a private profile gives.
#[utoipa::path(
    get,
    path = "/profiles/{id}",
    tag = "profiles",
    operation_id = "getProfile", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, body = Profile), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn get_profile(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Profile>> {
    let acting = viewer.0.as_ref().and_then(|v| v.profile_id);
    let found = service::load_profile_facing(state.db(), viewer.place(), id, acting).await?;
    Ok(Json(answered(&state, &viewer, found).await?))
}

/// A profile as its edit form starts from it: in full, with who may contact
/// it, which no other read tells.
#[derive(Debug, Serialize, ToSchema)]
pub struct EditableProfile {
    #[serde(flatten)]
    pub profile: Profile,
    /// Who may start a conversation with the profile: anyone signed in
    /// (`public` or `members`), its followers, its friends, or no one
    /// (`private`). Conversations it is already in go on.
    pub contactable_by: FieldAudience,
}

/// A profile the caller may edit (their own, or any with `edit_any`), for
/// edit forms; 404 or 403 otherwise.
#[utoipa::path(
    get,
    path = "/profiles/{id}/editable",
    tag = "profiles",
    operation_id = "getEditableProfile",
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = EditableProfile),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_editable_profile(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<EditableProfile>> {
    let profile = profile_to_edit(&state, &viewer, id).await?;
    Ok(Json(EditableProfile {
        contactable_by: profile.contactable_by,
        profile,
    }))
}

/// Looks a profile up by its handle.
///
/// Answered as `GET /profiles/{id}` answers it.
#[utoipa::path(
    get,
    path = "/profiles/by-handle/{handle}",
    tag = "profiles",
    operation_id = "getProfileByHandle", security((), ("session" = []), ("bearer" = [])),
    params(("handle" = String, Path)),
    responses((status = 200, body = Profile), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
pub(crate) async fn get_profile_by_handle(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(handle): Path<String>,
) -> ApiResult<Json<Profile>> {
    let acting = viewer.0.as_ref().and_then(|v| v.profile_id);
    let found = if handle.len() <= 30 {
        service::load_profile_by_handle_facing(state.db(), viewer.place(), &handle, acting).await?
    } else {
        None
    };
    Ok(Json(answered(&state, &viewer, found).await?))
}

/// The profile [`visible`] finds, as the viewer gets it once blocks are
/// counted: across a block either way the closed copy, as a private
/// profile is shown, which doesn't say which of the two blocks; otherwise
/// in full when its `visible_to` reaches them, and otherwise the copy
/// anyone may be shown. Blocks don't bind the owner, nor staff with an open
/// elevation of `identity.profiles.view_restricted`, whose read is
/// recorded.
async fn answered(
    state: &AppState,
    viewer: &MaybeViewer,
    found: Option<(Profile, service::Blocking)>,
) -> ApiResult<Profile> {
    let (profile, blocking) = match found {
        Some((profile, blocking)) => (Some(profile), blocking),
        None => (None, service::Blocking::default()),
    };
    let profile = visible(state, viewer, profile)?;
    let looker = crate::Looker::of(state, viewer).await?;
    if blocking.either() && looker.account != Some(profile.account_id) {
        if !looker.staff {
            return Ok(profile.closed());
        }
        // Past a block only under an elevation, recorded.
        crate::record_staff_read(state, viewer, profile.id, "profile").await?;
        return Ok(profile);
    }
    if crate::may_view_as(state, viewer, looker, &profile).await? {
        Ok(profile)
    } else {
        Ok(profile.withheld())
    }
}

fn visible(state: &AppState, viewer: &MaybeViewer, profile: Option<Profile>) -> ApiResult<Profile> {
    let roles = viewer.roles();
    let acl = state.ext::<Acl>();
    let hidden = Error::not_found("profile");
    let profile = profile
        .filter(|p| p.kind != ProfileKind::Group)
        .ok_or(hidden)?;
    // A deleted profile is no longer its owner's to see. Any other is,
    // whatever their standing: they may still clear it.
    let owner = viewer.account_id() == Some(profile.account_id) && !profile.status.over();
    if !owner {
        acl.check(&roles, permissions::PROFILES_VIEW)?;
    }
    if profile.status != ProfileStatus::Active
        && !owner
        && !acl.allows(&roles, permissions::PROFILES_VIEW_INACTIVE)
    {
        return Err(Error::not_found("profile").into());
    }
    Ok(profile)
}

/// Fields to change; omitted fields stay as they are. `handle: null`
/// removes the handle.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateProfileRequest {
    pub display_name: Option<String>,
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>)]
    pub handle: Option<Option<String>>,
    pub about: Option<String>,
    /// Who may see the profile beyond its name and picture: everyone
    /// (`public`), anyone signed in (`members`), its `followers`, its
    /// `friends`, or only its owner (`private`).
    pub visible_to: Option<FieldAudience>,
    /// Who may start a conversation with it; `private`: no one.
    pub contactable_by: Option<FieldAudience>,
    /// The profile's fields to change, of those its edit form shows
    /// (`GET /profiles/fields`); the others stay as they are.
    #[serde(default)]
    pub fields: Vec<FieldInput>,
}

impl UpdateProfileRequest {
    /// Whether it says anything of the profile that `now` doesn't, rather
    /// than clearing what it says or changing who may see it.
    fn shows_more_than(&self, now: &Profile) -> bool {
        let new = |sent: Option<&str>, held: &str| {
            sent.is_some_and(|s| !s.trim().is_empty() && s.trim() != held)
        };
        let handle = self.handle.as_ref().and_then(Option::as_deref);
        new(self.display_name.as_deref(), &now.display_name)
            || new(handle, now.handle.as_deref().unwrap_or_default())
            || new(self.about.as_deref(), &now.about)
            || self
                .fields
                .iter()
                .any(|f| matches!(&f.value, Some(Some(v)) if !v.is_blank()))
    }
}

/// Edits a profile the account owns, or any profile with `edit_any`. While
/// the profile or who acts is suspended, only its texts are cleared and who
/// may see or write to it changed.
#[utoipa::path(
    patch,
    path = "/profiles/{id}",
    tag = "profiles",
    operation_id = "updateProfile",
    params(("id" = Id, Path)),
    request_body = UpdateProfileRequest,
    responses(
        (status = 200, body = Profile),
        (status = 403, description = "`permission_denied`, or `account_suspended`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`handle_taken` or `field_value_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn update_profile(
    State(state): State<AppState>,
    Ext(profile_fields): Ext<ProfileFields>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<UpdateProfileRequest>,
) -> ApiResult<Json<Profile>> {
    let editing = profile_to_edit(&state, &viewer, id).await?;
    if request.shows_more_than(&editing) {
        check_shows(&state, &viewer, &editing)?;
    }

    let mut v = Validator::default();
    let display_name = request
        .display_name
        .as_deref()
        .and_then(|n| v.check(service::validate_display_name(n)));
    let handle = match &request.handle {
        Some(Some(h)) => v.check(service::validate_handle(h)).map(Some),
        Some(None) => Some(None),
        None => None,
    };
    let about = request.about.as_ref().map(|a| a.trim().to_owned());
    if about.as_ref().is_some_and(|a| a.chars().count() > 5_000) {
        v.check::<()>(Err(una_core::FieldError::new(
            "about",
            "too_long",
            "Use at most 5000 characters.",
        )));
    }
    let fields = profile_fields.check(
        &state,
        &FieldsWrite {
            kind: editing.kind,
            form: FieldsForm::Edit,
            roles: &viewer.roles,
            inputs: &request.fields,
        },
        v.errors(),
    )?;
    v.finish()?;

    let mut tx = state.db().rw().begin().await?;
    let updated = sqlx::query_as!(
        Profile,
        r#"UPDATE profiles SET
               display_name = COALESCE($2, display_name),
               handle = CASE WHEN $3 THEN ($4::text)::citext ELSE handle END,
               about = COALESCE($5, about),
               visible_to = COALESCE($6, visible_to),
               contactable_by = COALESCE($7, contactable_by),
               updated_at = now()
           WHERE id = $1
           RETURNING id AS "id: Id", account_id AS "account_id: Id", workspace_id AS "workspace_id: Id", kind AS "kind: ProfileKind",
                     handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                  avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at, featured_at IS NOT NULL AS "featured!",
                  visible_to AS "visible_to: FieldAudience", false AS "restricted!",
                  contactable_by AS "contactable_by: FieldAudience""#,
        id.get(),
        display_name,
        handle.is_some(),
        handle.clone().flatten(),
        about,
        request.visible_to as Option<FieldAudience>,
        request.contactable_by as Option<FieldAudience>,
    )
    .fetch_one(&mut *tx)
    .await;
    let profile = match updated {
        Err(e) if service::is_unique_violation(&e, "profiles_handle_key") => {
            return Err(Error::conflict("handle_taken").into());
        }
        other => other?,
    };
    // The update waited for a deletion under way, whose erasure may be over
    // by now: words written after it would stay.
    let gone = sqlx::query_scalar!(
        r#"SELECT p.status = 'deleted' OR (p.kind <> 'group' AND a.status = 'deleted') AS "gone!"
           FROM profiles p JOIN accounts a ON a.id = p.account_id WHERE p.id = $1"#,
        id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if gone {
        return Err(Error::not_found("profile").into());
    }
    // After the profile's row is updated, which holds concurrent edits of
    // the same profile back until this one commits.
    fields.save(&mut tx, id).await?;
    publish(&mut tx, state.ids(), &ProfileUpdated { profile_id: id }).await?;
    tx.commit().await?;
    Ok(Json(profile))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DeleteProfileQuery {
    /// Erase what the profile wrote too: its items are deleted with what
    /// hangs on them, others' comments and an event's chat included, and
    /// their uploads with their files; its comments on others' items are
    /// deleted, or left as placeholders with no words or author while
    /// replies hang under them; its messages become "deleted" in their
    /// conversations. And what it marked: its reactions, votes, poll
    /// votes, favorites, reactions to and saves of messages, the counts
    /// they added to with them. At once and for good, a batch at a time in
    /// the background. Otherwise what it wrote and marked stays, under a
    /// profile no one can open.
    #[serde(default)]
    pub delete_content: bool,
}

/// Deletes one of the account's person or organization profiles, at once
/// and for good (there is no grace period): it is gone from the site, its
/// page and from `/me`, and no session can act as it; one that did acts as
/// another of the account's profiles. Its fields go and the unique values
/// they held are free for others; the roles granted to it go. Its name,
/// handle and about text go in the background: what it wrote is shown
/// under a name that says it was deleted, and nobody can take its handle,
/// as a deleted account's. Its ties go in the
/// background, the others' counts with them: follows both ways,
/// friendships, friend requests either way, the mutes and blocks it made,
/// its group memberships. Its conversations stay, and so does what it
/// wrote and marked (reactions, votes, favorites, saved messages) unless
/// `delete_content` says otherwise. Recorded in the audit log.
///
/// Asks for a confirmation in the last ten minutes (`confirmIdentity`).
/// The account's last profile isn't deleted (the account is, `POST
/// /me/delete`), nor one that owns groups, which go to another owner first.
#[utoipa::path(
    delete,
    path = "/profiles/{id}",
    tag = "profiles",
    operation_id = "deleteProfile",
    params(("id" = Id, Path), DeleteProfileQuery),
    responses(
        (status = 204),
        (status = 403, description = "`confirmation_required`: this session hasn't confirmed it's the owner in the last ten minutes.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "No such person or organization of the viewer's account.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_profile`: the account's only profile; `owns_groups`: it owns groups (`detail` says how many), to hand to another owner first; `last_admin`: it holds the site's last permanent `admin` grant.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn delete_profile(
    State(state): State<AppState>,
    Ext(profile_fields): Ext<ProfileFields>,
    viewer: Viewer,
    ip: una_kernel::http::ClientIp,
    Path(id): Path<Id>,
    Query(query): Query<DeleteProfileQuery>,
) -> ApiResult<Response> {
    // One that left its workspace is still the person's to delete, wherever
    // they act now.
    let left = sqlx::query_scalar!(
        r#"SELECT status = 'left' AS "left!" FROM profiles
           WHERE id = $1 AND account_id = $2 AND kind <> 'group' AND status <> 'deleted'
             AND (workspace_id = $3 OR status = 'left')"#,
        id.get(),
        viewer.account_id.get(),
        viewer.workspace_id.get(),
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("profile"))?;
    if !super::account::recently_confirmed(&state, viewer.session_id).await? {
        return Err(Error::forbidden("confirmation_required").into());
    }
    let mut tx = state.db().rw().begin().await?;
    let roles = take_profile_roles(&mut tx, id).await?;
    check_deletable(&mut tx, &state, viewer.account_id, id, left).await?;
    let deleted = sqlx::query!(
        "UPDATE profiles SET status = 'deleted', updated_at = now()
         WHERE id = $1 AND status <> 'deleted'",
        id.get(),
    )
    .execute(&mut *tx)
    .await?;
    if deleted.rows_affected() == 0 {
        return Err(Error::not_found("profile").into());
    }
    // What it said about the person goes, and the unique values it held
    // are free for others, as when the account goes.
    profile_fields.forget(&mut tx, &[id]).await?;
    let acts_now = move_sessions(&mut tx, viewer.account_id, id, viewer.session_id).await?;
    una_acl::Record {
        action: "profile.delete",
        target: id.to_string(),
        details: serde_json::json!({ "delete_content": query.delete_content, "roles": roles }),
        account: Some(viewer.account_id),
        profile: viewer.profile_id,
        ip: ip.0,
        subject: una_acl::Subject::profile(id),
        ..una_acl::Record::default()
    }
    .write_in(&mut tx, state.ids())
    .await?;
    publish(
        &mut tx,
        state.ids(),
        &crate::events::ProfileDeleted {
            profile_id: id,
            account_id: viewer.account_id,
            delete_content: query.delete_content,
            account_deleted: false,
        },
    )
    .await?;
    tx.commit().await?;
    crate::forget_sessions(&state, viewer.account_id);
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Some(now) = acts_now {
        response.extensions_mut().insert(now);
    }
    Ok(response)
}

/// Takes the roles given to a profile; which they were.
pub(crate) async fn take_profile_roles(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Id,
) -> una_core::Result<Vec<String>> {
    let roles = sqlx::query_scalar!(
        "SELECT role FROM profile_roles WHERE profile_id = $1",
        id.get()
    )
    .fetch_all(&mut **tx)
    .await?;
    // Its roles go first: an admin grant only while the site keeps a
    // permanent admin, which locks the admins before anything else, as
    // every change of them does.
    for role in &roles {
        una_acl::take_role_in(tx, una_acl::Grantee::Profile(id), role).await?;
    }
    Ok(roles)
}

/// Refuses to delete the account's last profile, or one holding what must
/// go to someone else first.
async fn check_deletable(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    id: Id,
    left: bool,
) -> ApiResult<()> {
    // Serializes with making and deleting the account's other profiles, so
    // two deletions at once can't leave it with none.
    sqlx::query!(
        "SELECT id FROM accounts WHERE id = $1 FOR UPDATE",
        account.get()
    )
    .fetch_one(&mut *conn)
    .await?;
    let others = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM profiles
           WHERE account_id = $1 AND kind <> 'group' AND status NOT IN ('deleted', 'left') AND id <> $2"#,
        account.get(),
        id.get(),
    )
    .fetch_one(&mut *conn)
    .await?;
    if others == 0 && !left {
        return Err(Error::conflict("last_profile").into());
    }
    if let Some(held) = state
        .ext::<crate::deletion::ProfileDeletionChecks>()
        .holding(state, conn, id)
        .await?
    {
        return Err(
            una_kernel::http::ApiError::new(StatusCode::CONFLICT, held.code).with_detail(format!(
                "The profile holds {} that must go to someone else first.",
                held.count
            )),
        );
    }
    Ok(())
}

/// Moves the sessions acting as a profile that goes to another of the
/// account's; what this session acts as now, if it was one of them.
pub(crate) async fn move_sessions(
    conn: &mut sqlx::PgConnection,
    account: Id,
    id: Id,
    session: Id,
) -> una_core::Result<Option<una_kernel::ActsAsNow>> {
    // A session acting as it acts as the account's first profile left, one
    // of the same workspace if there is any.
    let moved = sqlx::query!(
        r#"UPDATE sessions SET active_profile_id = (
               SELECT p.id FROM profiles p
               WHERE p.account_id = $2 AND p.kind <> 'group' AND p.status NOT IN ('deleted', 'left')
               ORDER BY p.workspace_id = (SELECT workspace_id FROM profiles WHERE id = $1) DESC,
                        p.kind = 'person' DESC, p.id LIMIT 1)
           WHERE account_id = $2 AND active_profile_id = $1
           RETURNING id AS "id: Id", active_profile_id AS "profile: Id""#,
        id.get(),
        account.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    // When it was this session's, its `Idempotency-Key` is kept as the
    // profile it acts as now, which a retry of the deletion comes as.
    Ok(moved
        .into_iter()
        .find(|s| s.id == session)
        .map(|s| una_kernel::ActsAsNow(s.profile)))
}

/// A person or organization profile the viewer may edit: their own, or any
/// with `edit_any`. Groups are edited through the groups module.
pub async fn profile_to_edit(
    state: &AppState,
    viewer: &Viewer,
    id: Id,
) -> una_core::Result<Profile> {
    let profile = service::load_profile(state.db(), viewer.place(), id)
        .await?
        .filter(|p| p.kind != ProfileKind::Group)
        .ok_or(Error::not_found("profile"))?;
    if profile.status.over() && profile.account_id == viewer.account_id {
        // No longer its owner's.
        return Err(Error::not_found("profile"));
    }
    if profile.account_id != viewer.account_id {
        state
            .ext::<Acl>()
            .check(&viewer.roles, permissions::PROFILES_EDIT_ANY)?;
    }
    Ok(profile)
}

/// Refuses what a person or an organization would show of itself while it or
/// whoever acts is suspended: `403 account_suspended`, also acting as another
/// profile of the account. Staff who edit any profile may. What clears a
/// text, a picture or a tab doesn't ask, and nor does who may see it.
pub fn check_shows(state: &AppState, viewer: &Viewer, profile: &Profile) -> una_core::Result<()> {
    viewer.roles.check_not_suspended()?;
    if profile.status == ProfileStatus::Suspended
        && !state
            .ext::<Acl>()
            .allows(&viewer.roles, permissions::PROFILES_EDIT_ANY)
    {
        return Err(Error::forbidden(Limited::Suspended.refusal()));
    }
    Ok(())
}

/// Which picture of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileImage {
    Avatar,
    Cover,
}

/// Sets or clears a profile's avatar or cover in the caller's transaction and
/// announces the change. The caller has checked the profile and the upload.
pub async fn set_profile_image(
    tx: &mut sqlx::PgConnection,
    state: &AppState,
    profile_id: Id,
    image: ProfileImage,
    media_id: Option<Id>,
) -> una_core::Result<()> {
    let media = media_id.map(Id::get);
    match image {
        ProfileImage::Avatar => sqlx::query!(
            "UPDATE profiles SET avatar_media_id = $2, updated_at = now() WHERE id = $1",
            profile_id.get(),
            media,
        ),
        ProfileImage::Cover => sqlx::query!(
            "UPDATE profiles SET cover_media_id = $2, updated_at = now() WHERE id = $1",
            profile_id.get(),
            media,
        ),
    }
    .execute(&mut *tx)
    .await?;
    publish(tx, state.ids(), &ProfileUpdated { profile_id }).await?;
    Ok(())
}

/// Which people to list.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PeopleQuery {
    /// Only featured people, most recently featured first. Otherwise
    /// everyone, newest first.
    #[serde(default)]
    pub featured: bool,
    /// Conditions on people's fields, each `<field>:<op>:<value>`, at most
    /// 8, all of which must hold: `eq` (`gender:eq:2`; a line of text is
    /// compared exactly, case included), `any` of a list's values
    /// (`country:any:FR,DE`), `range` (`height:range:150..180`, either end
    /// left out) and `age` of a date (`birthday:age:25..35`). Only fields
    /// that are searchable and shown on profiles (`GET /profiles/fields`),
    /// and only values the viewer may see as public, or for members once
    /// signed in.
    #[serde(default, rename = "where")]
    #[param(style = Form, explode, max_items = 8)]
    pub filters: Vec<String>,
    /// Only people whose name holds these words or whose handle starts with
    /// them: 2 to 200 characters (`invalid_length` otherwise).
    pub q: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the people list block.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = PeopleListBlock)]
pub struct PeopleListBlock {
    pub featured: Option<bool>,
    /// Conditions on people's fields, as `GET /people` takes them.
    #[serde(default, rename = "where", skip_serializing_if = "Vec::is_empty")]
    #[schema(max_items = 8)]
    pub filters: Vec<String>,
    pub limit: Option<u32>,
}

/// Keyset position: when the person was featured (featured lists), and the id.
#[derive(Debug, Serialize, Deserialize)]
struct PeopleCursor(Option<DateTime<Utc>>, Id);

/// Active people (person profiles): everyone, newest first, or only the
/// featured ones, most recently featured first, either of them only those
/// whose fields meet `where` and whose name or handle has `q`. People the viewer blocked, or who blocked
/// them, are left out.
///
/// A guest is shown only profiles that are `public` (`visible_to`); anyone
/// signed in, all but the `private` ones, by name and picture
/// (`restricted`), and their own; staff who may edit any profile, all of
/// them. With `where`, only profiles open to the public, or to members
/// once signed in, are matched, whatever their values' own audiences.
///
/// A filtered page reads a bounded number of profiles, so when matches are
/// scattered it may hold fewer items than `limit`, or none, while
/// `next_cursor` is still set: keep paging until it is `null`.
#[utoipa::path(
    get,
    path = "/people",
    tag = "profiles",
    operation_id = "listPeople",
    security((), ("session" = []), ("bearer" = [])),
    params(PeopleQuery),
    responses(
        (status = 200, body = Page<crate::ProfileRow>),
        (status = 400, description = "A `where` condition that can't be used: `invalid_filter`, `too_many_filters`, `unknown_field`, `field_not_searchable` or `unsupported_operator`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn list_people(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(profile_fields): Ext<ProfileFields>,
    Ext(row_actions): Ext<crate::RowActions>,
    viewer: MaybeViewer,
    Query(query): Query<PeopleQuery>,
) -> ApiResult<Json<Page<crate::ProfileRow>>> {
    let roles = viewer.roles();
    acl.check(&roles, permissions::PROFILES_VIEW)?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<PeopleCursor> = request.after()?;
    let named = search_words(query.q.as_deref())?.map(|q| escape_like(&q));
    let filter = profile_fields.filter(
        &state,
        &FilterRequest {
            conditions: &query.filters,
            kind: Some(ProfileKind::Person),
            signed_in: viewer.0.is_some(),
            roles: &roles,
        },
    )?;
    if filter.matches_nothing() {
        return Ok(Json(Page {
            items: Vec::new(),
            next_cursor: None,
        }));
    }
    let before_id = after.as_ref().map_or(i64::MAX, |c| c.1.get());
    // People the acting profile blocked, or who blocked it, are left out, as in search.
    let acting = viewer.0.as_ref().and_then(|v| v.profile_id).map(Id::get);
    // Who a profile's `visible_to` lets list it (`ListClass`), and the
    // viewer's account, whose own profiles are always listed. With `where`,
    // only profiles a stranger of the viewer's class may see are tested, so
    // a condition can't tell what a friends-only or private profile holds:
    // public ones, and those for members once signed in.
    let class = ListClass::of(&state, &viewer) as i16;
    let account = viewer.account_id().map(Id::get);
    // People the acting profile dismissed are left out while its rows offer
    // Dismiss: a site that takes the action away gives them back.
    let hide_dismissed = acting.is_some()
        && row_actions.holds(crate::row_actions::PROFILE_ROW, crate::row_actions::DISMISS);
    let f = &filter;
    // Profiles a page may walk: fewer the more conditions each is tested on.
    let scan = SCAN_LIMIT / i64::from(f.conditions.max(1));
    // Every query below that takes `where` has the same test of a profile
    // `p`'s values (`NOT EXISTS (SELECT 1 FROM UNNEST(..`): no condition
    // (`q`, from the per-condition arrays) for which the profile has no
    // value of its field, with an audience its reach (`Reach`) takes, that
    // one of the condition's entries (`c`, its slice of the entry arrays)
    // meets: the entry's column, within its bounds (a null bound is open).
    // One lookup of the profile's values a condition. With no conditions it
    // always holds.
    let people = PeopleScan {
        filter: f,
        named: named.as_deref(),
        featured_before: after.as_ref().and_then(|c| c.0),
        before_id,
        acting,
        class,
        account,
        workspace: viewer.workspace_id().get(),
        guest: viewer.place().guest.map(Id::get),
        hide_dismissed,
        scan,
        fetch_limit: request.fetch_limit(),
    };
    let db = state.db().ro();
    let rows = if query.featured {
        featured_people(db, &people).await?
    } else if named.is_some() {
        named_people(db, &people).await?
    } else if f.conditions == 0 && viewer.0.is_none() {
        public_people(db, &people).await?
    } else if f.conditions == 0 {
        visible_people(db, &people).await?
    } else {
        filtered_people(db, &people).await?
    };
    let page = scanned_page(rows, request.limit(), query.featured);
    let items = crate::profile_rows(
        &state,
        &viewer,
        crate::row_actions::lists::PEOPLE,
        page.items,
    )
    .await?;
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}

/// What a page of people is read with, as the queries bind it.
struct PeopleScan<'a> {
    filter: &'a crate::fields::FieldFilter,
    /// What the name holds or the handle starts with, as an `ILIKE` takes it.
    named: Option<&'a str>,
    /// When the last person of the page before was featured.
    featured_before: Option<DateTime<Utc>>,
    before_id: i64,
    acting: Option<i64>,
    class: i16,
    account: Option<i64>,
    /// The viewer's: nobody of another is listed.
    workspace: i64,
    /// The viewer where they are a guest of it: only whom they share a group
    /// or a conversation with is listed.
    guest: Option<i64>,
    hide_dismissed: bool,
    /// Profiles a page may walk.
    scan: i64,
    fetch_limit: i64,
}

async fn featured_people(db: &sqlx::PgPool, people: &PeopleScan<'_>) -> sqlx::Result<Vec<Scanned>> {
    let PeopleScan {
        filter: f,
        named,
        featured_before,
        before_id,
        acting,
        class,
        account,
        workspace,
        guest,
        hide_dismissed,
        scan,
        fetch_limit,
    } = *people;
    // The featured people, most recently featured first, each tested,
    // `scan` at most.
    Ok(sqlx::query_as!(
            ScannedRow,
            r#"SELECT x.id AS "id!: Id", x.account_id AS "account_id!: Id", x.workspace_id AS "workspace_id!: Id", x.kind AS "kind!: ProfileKind",
                      x.handle, x.display_name AS "display_name!", x.about AS "about!", x.status AS "status!: ProfileStatus",
                      x.avatar AS "avatar: ImagePath", x.cover AS "cover: ImagePath", x.created_at AS "created_at!",
                      x.featured_at, x.visible_to AS "visible_to!: FieldAudience",
                      x.contactable_by AS "contactable_by!: FieldAudience", x.ok AS "ok!", x.edge AS "edge!"
               FROM (
                   SELECT p.id, p.account_id, p.workspace_id, p.kind, p.handle::text AS handle, p.display_name, p.about, p.status,
                           p.avatar_media_id AS avatar, p.cover_media_id AS cover, p.created_at,
                           p.featured_at, p.visible_to, p.contactable_by,
                          (p.status = 'active'
                           AND ($22::text IS NULL OR p.display_name ILIKE '%' || $22 || '%' OR p.handle::text ILIKE $22 || '%')
                           AND (p.visible_to = 'public' OR ($18::int2 >= 1 AND p.visible_to <> 'private')
                                OR $18 = 2 OR p.account_id = $19::int8)
                           AND ($20::int4 = 0 OR p.visible_to = 'public'
                                OR ($18 >= 1 AND p.visible_to = 'members') OR $18 = 2)
                           AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = p.id AND b.blocked_id = $3)
                                OR (b.blocker_id = $3 AND b.blocked_id = p.id))
                           AND NOT ($21::bool AND EXISTS (SELECT 1 FROM dismissed_profiles d
                                                          WHERE d.profile_id = $3 AND d.dismissed_id = p.id))
                           AND NOT EXISTS (
                                   SELECT 1 FROM UNNEST($12::int8[], $13::int2[], $14::int4[], $15::int4[]) AS q(f, r, s, e)
                                   WHERE NOT EXISTS (
                                       SELECT 1 FROM profile_field_values v
                                       WHERE v.profile_id = p.id AND v.field_id = q.f
                                         AND (q.r = 3 OR (q.r >= 1 AND v.audience = 'public') OR (q.r = 2 AND v.audience = 'members'))
                                         AND EXISTS (
                                             SELECT 1
                                             FROM UNNEST(($4::text[])[q.s:q.e], ($5::float8[])[q.s:q.e], ($6::float8[])[q.s:q.e],
                                                         ($7::date[])[q.s:q.e], ($8::date[])[q.s:q.e], ($9::timestamptz[])[q.s:q.e],
                                                         ($10::timestamptz[])[q.s:q.e], ($11::bool[])[q.s:q.e])
                                                  AS c(t, nl, nh, dl, dh, sl, sh, b)
                                             WHERE (c.t IS NULL OR v.t = c.t)
                                               AND (c.nl IS NULL OR v.n >= c.nl) AND (c.nh IS NULL OR v.n <= c.nh)
                                               AND (c.dl IS NULL OR v.d >= c.dl) AND (c.dh IS NULL OR v.d <= c.dh)
                                               AND (c.sl IS NULL OR v.ts >= c.sl) AND (c.sh IS NULL OR v.ts <= c.sh)
                                               AND (c.b IS NULL OR v.b = c.b))))) AS ok,
                          row_number() OVER (ORDER BY p.featured_at DESC, p.id DESC) = $16 AS edge
                   FROM profiles p
                   WHERE p.kind = 'person' AND p.featured_at IS NOT NULL AND p.workspace_id = $23
                     AND ($24::bigint IS NULL OR workspace_guest_sees($24, p.id))
                     AND (p.featured_at, p.id) < (COALESCE($1::timestamptz, 'infinity'), $2)
                   ORDER BY p.featured_at DESC, p.id DESC LIMIT $16
               ) x
               WHERE x.ok OR x.edge
               ORDER BY x.featured_at DESC, x.id DESC LIMIT $17::int8 + 1"#,
            featured_before,
            before_id,
            acting,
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
            scan,
            fetch_limit,
            class,
            account,
            f.conditions,
            hide_dismissed,
            named,
            workspace,
            guest,
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(Scanned::from)
        .collect())
}

/// The people of a name, newest first, with or without `where`. Its own
/// query, whose condition on the name always holds a pattern, so the trigram
/// indexes find a rare one whatever plan is kept.
async fn named_people(db: &sqlx::PgPool, people: &PeopleScan<'_>) -> sqlx::Result<Vec<Scanned>> {
    let PeopleScan {
        filter: f,
        named,
        before_id,
        acting,
        class,
        account,
        workspace,
        guest,
        hide_dismissed,
        fetch_limit,
        ..
    } = *people;
    Ok(sqlx::query_as!(
            Profile,
            r#"SELECT p.id AS "id: Id", p.account_id AS "account_id: Id", p.workspace_id AS "workspace_id: Id", p.kind AS "kind: ProfileKind",
                      p.handle::text AS handle, p.display_name, p.about, p.status AS "status: ProfileStatus",
                      p.avatar_media_id AS "avatar: ImagePath", p.cover_media_id AS "cover: ImagePath", p.created_at,
                      p.featured_at IS NOT NULL AS "featured!",
                      p.visible_to AS "visible_to: FieldAudience", false AS "restricted!",
                      p.contactable_by AS "contactable_by: FieldAudience"
               FROM profiles p
               WHERE p.kind = 'person' AND p.status = 'active' AND p.id < $1 AND p.workspace_id = $21
                 AND ($22::bigint IS NULL OR workspace_guest_sees($22, p.id))
                 AND (p.display_name ILIKE '%' || $19::text || '%' OR p.handle::text ILIKE $19 || '%')
                 AND (p.visible_to = 'public' OR ($4::int2 >= 1 AND p.visible_to <> 'private')
                      OR $4 = 2 OR p.account_id = $5::int8)
                 AND ($7::int4 = 0 OR p.visible_to = 'public'
                      OR ($4 >= 1 AND p.visible_to = 'members') OR $4 = 2)
                 AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = p.id AND b.blocked_id = $3)
                                                        OR (b.blocker_id = $3 AND b.blocked_id = p.id))
                 AND NOT ($6::bool AND EXISTS (SELECT 1 FROM dismissed_profiles d
                                               WHERE d.profile_id = $3 AND d.dismissed_id = p.id))
                 AND NOT EXISTS (
                     SELECT 1 FROM UNNEST($16::int8[], $17::int2[], $18::int4[], $20::int4[]) AS q(f, r, s, e)
                     WHERE NOT EXISTS (
                         SELECT 1 FROM profile_field_values v
                         WHERE v.profile_id = p.id AND v.field_id = q.f
                           AND (q.r = 3 OR (q.r >= 1 AND v.audience = 'public') OR (q.r = 2 AND v.audience = 'members'))
                           AND EXISTS (
                               SELECT 1
                               FROM UNNEST(($8::text[])[q.s:q.e], ($9::float8[])[q.s:q.e], ($10::float8[])[q.s:q.e],
                                           ($11::date[])[q.s:q.e], ($12::date[])[q.s:q.e], ($13::timestamptz[])[q.s:q.e],
                                           ($14::timestamptz[])[q.s:q.e], ($15::bool[])[q.s:q.e])
                                    AS c(t, nl, nh, dl, dh, sl, sh, b)
                               WHERE (c.t IS NULL OR v.t = c.t)
                                 AND (c.nl IS NULL OR v.n >= c.nl) AND (c.nh IS NULL OR v.n <= c.nh)
                                 AND (c.dl IS NULL OR v.d >= c.dl) AND (c.dh IS NULL OR v.d <= c.dh)
                                 AND (c.sl IS NULL OR v.ts >= c.sl) AND (c.sh IS NULL OR v.ts <= c.sh)
                                 AND (c.b IS NULL OR v.b = c.b))))
               ORDER BY p.id DESC LIMIT $2"#,
            before_id,
            fetch_limit,
            acting,
            class,
            account,
            hide_dismissed,
            f.conditions,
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
            named,
            &f.cond_last,
            workspace,
            guest,
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(Scanned::listed)
        .collect())
}

/// A guest's people, unfiltered.
async fn public_people(db: &sqlx::PgPool, people: &PeopleScan<'_>) -> sqlx::Result<Vec<Scanned>> {
    let PeopleScan {
        before_id,
        workspace,
        fetch_limit,
        ..
    } = *people;
    // A guest's list is the public profiles alone, read from the index
    // of exactly those (`profiles_public_people`): a page reads as
    // many as it shows, however many profiles in between aren't
    // public. The conditions are written out rather than bound, so the
    // planner matches them to the index whatever plan it keeps; and a
    // guest acts as no profile, so there are no blocks to leave out.
    Ok(sqlx::query_as!(
            Profile,
            r#"SELECT id AS "id: Id", account_id AS "account_id: Id", workspace_id AS "workspace_id: Id", kind AS "kind: ProfileKind",
                      handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                      avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at, featured_at IS NOT NULL AS "featured!",
                      visible_to AS "visible_to: FieldAudience", false AS "restricted!",
                      contactable_by AS "contactable_by: FieldAudience"
               FROM profiles
               WHERE kind = 'person' AND status = 'active' AND visible_to = 'public' AND id < $1 AND workspace_id = $3
               ORDER BY id DESC LIMIT $2"#,
            before_id,
            fetch_limit,
            workspace,
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(Scanned::listed)
        .collect())
}

/// A signed-in viewer's people, unfiltered.
async fn visible_people(db: &sqlx::PgPool, people: &PeopleScan<'_>) -> sqlx::Result<Vec<Scanned>> {
    let PeopleScan {
        before_id,
        acting,
        class,
        account,
        workspace,
        guest,
        hide_dismissed,
        fetch_limit,
        ..
    } = *people;
    Ok(sqlx::query_as!(
            Profile,
            r#"SELECT id AS "id: Id", account_id AS "account_id: Id", workspace_id AS "workspace_id: Id", kind AS "kind: ProfileKind",
                      handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                      avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at, featured_at IS NOT NULL AS "featured!",
                      visible_to AS "visible_to: FieldAudience", false AS "restricted!",
                      contactable_by AS "contactable_by: FieldAudience"
               FROM profiles
               WHERE kind = 'person' AND status = 'active' AND id < $1 AND workspace_id = $7
                 AND ($8::bigint IS NULL OR workspace_guest_sees($8, profiles.id))
                 AND (visible_to = 'public' OR ($4::int2 >= 1 AND visible_to <> 'private')
                      OR $4 = 2 OR account_id = $5::int8)
                 AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = profiles.id AND b.blocked_id = $3)
                                                        OR (b.blocker_id = $3 AND b.blocked_id = profiles.id))
                 AND NOT ($6::bool AND EXISTS (SELECT 1 FROM dismissed_profiles d
                                               WHERE d.profile_id = $3 AND d.dismissed_id = profiles.id))
               ORDER BY id DESC LIMIT $2"#,
            before_id,
            fetch_limit,
            acting,
            class,
            account,
            hide_dismissed,
            workspace,
            guest,
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(Scanned::listed)
        .collect())
}

async fn filtered_people(db: &sqlx::PgPool, people: &PeopleScan<'_>) -> sqlx::Result<Vec<Scanned>> {
    let PeopleScan {
        filter: f,
        before_id,
        acting,
        class,
        workspace,
        guest,
        hide_dismissed,
        scan,
        fetch_limit,
        ..
    } = *people;
    // Each condition's values the viewer may find are read from their
    // index first, at most `FEW_CANDIDATES` + 1 of each (booleans have
    // none to read). If some condition has no more than that, only the
    // profiles of the one with the fewest are tested, newest first: a
    // rare condition costs no more than its matches. Otherwise every
    // condition is common, and people are walked newest first, each
    // tested, `scan` at most: a page that reaches it before it is full
    // ends at the last profile walked (`edge`). Only one of the two
    // branches runs (each is gated on what was read), and the lateral
    // join keeps the first driven by the candidates, also with a
    // generic plan.
    Ok(sqlx::query_as!(
            ScannedRow,
            r#"WITH cand AS MATERIALIZED (
                   SELECT k.i, x.profile_id
                   FROM generate_series(0, $4::int4 - 1) AS k(i)
                   CROSS JOIN LATERAL (
                       SELECT y.profile_id
                       FROM UNNEST($5::int4[], $6::int8[], $7::text[], $8::float8[], $9::float8[], $10::date[],
                                   $11::date[], $12::timestamptz[], $13::timestamptz[], $14::bool[], $15::int2[])
                            AS c(i, f, t, nl, nh, dl, dh, sl, sh, b, r)
                       CROSS JOIN LATERAL (
                           SELECT v.profile_id, v.audience FROM profile_field_values v
                           WHERE v.field_id = c.f AND v.t = c.t AND octet_length(v.t) <= 256
                           UNION ALL
                           SELECT v.profile_id, v.audience FROM profile_field_values v
                           WHERE v.field_id = c.f
                             AND v.n BETWEEN coalesce(c.nl, '-Infinity') AND coalesce(c.nh, 'Infinity')
                           UNION ALL
                           SELECT v.profile_id, v.audience FROM profile_field_values v
                           WHERE v.field_id = c.f
                             AND v.d BETWEEN coalesce(c.dl, '-infinity') AND coalesce(c.dh, 'infinity')
                           UNION ALL
                           SELECT v.profile_id, v.audience FROM profile_field_values v
                           WHERE v.field_id = c.f
                             AND v.ts BETWEEN coalesce(c.sl, '-infinity') AND coalesce(c.sh, 'infinity')
                       ) y
                       WHERE c.i = k.i AND c.b IS NULL
                         AND (c.r = 3 OR (c.r >= 1 AND y.audience = 'public') OR (c.r = 2 AND y.audience = 'members'))
                       LIMIT $16::int8 + 1
                   ) x
               ),
               pick AS MATERIALIZED (
                   SELECT k.i, (SELECT count(*) FROM cand WHERE cand.i = k.i) AS n
                   FROM generate_series(0, $4::int4 - 1) AS k(i)
                   WHERE EXISTS (SELECT 1 FROM UNNEST($5::int4[], $14::bool[]) AS u(i, b) WHERE u.i = k.i AND u.b IS NULL)
                   ORDER BY 2, 1 LIMIT 1
               )
               SELECT x.id AS "id!: Id", x.account_id AS "account_id!: Id", x.workspace_id AS "workspace_id!: Id", x.kind AS "kind!: ProfileKind",
                      x.handle, x.display_name AS "display_name!", x.about AS "about!", x.status AS "status!: ProfileStatus",
                      x.avatar AS "avatar: ImagePath", x.cover AS "cover: ImagePath", x.created_at AS "created_at!",
                      x.featured_at, x.visible_to AS "visible_to!: FieldAudience",
                      x.contactable_by AS "contactable_by!: FieldAudience", x.ok AS "ok!", x.edge AS "edge!"
               FROM (
                   (SELECT p.id, p.account_id, p.workspace_id, p.kind, p.handle::text AS handle, p.display_name, p.about, p.status,
                           p.avatar_media_id AS avatar, p.cover_media_id AS cover, p.created_at,
                           p.featured_at, p.visible_to, p.contactable_by,
                           true AS ok, false AS edge
                    FROM (SELECT DISTINCT cand.profile_id FROM cand
                          WHERE cand.i = (SELECT pick.i FROM pick) AND cand.profile_id < $1
                          ORDER BY cand.profile_id DESC) c
                    CROSS JOIN LATERAL (SELECT * FROM profiles p WHERE p.id = c.profile_id) p
                    WHERE EXISTS (SELECT 1 FROM pick WHERE pick.n <= $16)
                      AND p.kind = 'person' AND p.status = 'active' AND p.workspace_id = $24
                      AND ($25::bigint IS NULL OR workspace_guest_sees($25, p.id))
                      AND (p.visible_to = 'public' OR ($22::int2 >= 1 AND p.visible_to = 'members')
                           OR $22 = 2)
                      AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = p.id AND b.blocked_id = $3)
                                       OR (b.blocker_id = $3 AND b.blocked_id = p.id))
                      AND NOT ($23::bool AND EXISTS (SELECT 1 FROM dismissed_profiles d
                                                     WHERE d.profile_id = $3 AND d.dismissed_id = p.id))
                      AND NOT EXISTS (
                          SELECT 1 FROM UNNEST($18::int8[], $19::int2[], $20::int4[], $21::int4[]) AS q(f, r, s, e)
                          WHERE NOT EXISTS (
                              SELECT 1 FROM profile_field_values v
                              WHERE v.profile_id = p.id AND v.field_id = q.f
                                AND (q.r = 3 OR (q.r >= 1 AND v.audience = 'public') OR (q.r = 2 AND v.audience = 'members'))
                                AND EXISTS (
                                    SELECT 1
                                    FROM UNNEST(($7::text[])[q.s:q.e], ($8::float8[])[q.s:q.e], ($9::float8[])[q.s:q.e],
                                                ($10::date[])[q.s:q.e], ($11::date[])[q.s:q.e], ($12::timestamptz[])[q.s:q.e],
                                                ($13::timestamptz[])[q.s:q.e], ($14::bool[])[q.s:q.e])
                                         AS c(t, nl, nh, dl, dh, sl, sh, b)
                                    WHERE (c.t IS NULL OR v.t = c.t)
                                      AND (c.nl IS NULL OR v.n >= c.nl) AND (c.nh IS NULL OR v.n <= c.nh)
                                      AND (c.dl IS NULL OR v.d >= c.dl) AND (c.dh IS NULL OR v.d <= c.dh)
                                      AND (c.sl IS NULL OR v.ts >= c.sl) AND (c.sh IS NULL OR v.ts <= c.sh)
                                      AND (c.b IS NULL OR v.b = c.b))))
                    ORDER BY c.profile_id DESC LIMIT $2)
                   UNION ALL
                   (SELECT w.*
                    FROM (
                        SELECT p.id, p.account_id, p.workspace_id, p.kind, p.handle::text AS handle, p.display_name, p.about, p.status,
                           p.avatar_media_id AS avatar, p.cover_media_id AS cover, p.created_at,
                           p.featured_at, p.visible_to, p.contactable_by,
                               (p.kind = 'person' AND p.status = 'active'
                                AND (p.visible_to = 'public' OR ($22 >= 1 AND p.visible_to = 'members')
                                     OR $22 = 2)
                                AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = p.id AND b.blocked_id = $3)
                                     OR (b.blocker_id = $3 AND b.blocked_id = p.id))
                                AND NOT ($23::bool AND EXISTS (SELECT 1 FROM dismissed_profiles d
                                                               WHERE d.profile_id = $3 AND d.dismissed_id = p.id))
                                AND NOT EXISTS (
                                        SELECT 1 FROM UNNEST($18::int8[], $19::int2[], $20::int4[], $21::int4[]) AS q(f, r, s, e)
                                        WHERE NOT EXISTS (
                                            SELECT 1 FROM profile_field_values v
                                            WHERE v.profile_id = p.id AND v.field_id = q.f
                                              AND (q.r = 3 OR (q.r >= 1 AND v.audience = 'public') OR (q.r = 2 AND v.audience = 'members'))
                                              AND EXISTS (
                                                  SELECT 1
                                                  FROM UNNEST(($7::text[])[q.s:q.e], ($8::float8[])[q.s:q.e], ($9::float8[])[q.s:q.e],
                                                              ($10::date[])[q.s:q.e], ($11::date[])[q.s:q.e], ($12::timestamptz[])[q.s:q.e],
                                                              ($13::timestamptz[])[q.s:q.e], ($14::bool[])[q.s:q.e])
                                                       AS c(t, nl, nh, dl, dh, sl, sh, b)
                                                  WHERE (c.t IS NULL OR v.t = c.t)
                                                    AND (c.nl IS NULL OR v.n >= c.nl) AND (c.nh IS NULL OR v.n <= c.nh)
                                                    AND (c.dl IS NULL OR v.d >= c.dl) AND (c.dh IS NULL OR v.d <= c.dh)
                                                    AND (c.sl IS NULL OR v.ts >= c.sl) AND (c.sh IS NULL OR v.ts <= c.sh)
                                                    AND (c.b IS NULL OR v.b = c.b))))) AS ok,
                               row_number() OVER (ORDER BY p.id DESC) = $17 AS edge
                        FROM profiles p
                        WHERE NOT EXISTS (SELECT 1 FROM pick WHERE pick.n <= $16) AND p.id < $1 AND p.workspace_id = $24
                          AND ($25::bigint IS NULL OR workspace_guest_sees($25, p.id))
                        ORDER BY p.id DESC LIMIT $17
                    ) w
                    WHERE w.ok OR w.edge
                    ORDER BY w.id DESC LIMIT $2 + 1)
               ) x
               ORDER BY x.id DESC"#,
            before_id,
            fetch_limit,
            acting,
            f.conditions,
            &f.cond,
            &f.field,
            &f.t as &[Option<String>],
            &f.n_lo as &[Option<f64>],
            &f.n_hi as &[Option<f64>],
            &f.d_lo as &[Option<NaiveDate>],
            &f.d_hi as &[Option<NaiveDate>],
            &f.ts_lo as &[Option<DateTime<Utc>>],
            &f.ts_hi as &[Option<DateTime<Utc>>],
            &f.b as &[Option<bool>],
            &f.reach,
            FEW_CANDIDATES,
            scan,
            &f.cond_field,
            &f.cond_reach,
            &f.cond_first,
            &f.cond_last,
            class,
            hide_dismissed,
            workspace,
            guest,
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(Scanned::from)
        .collect())
}

/// A person read for a page that may be filtered, with whether they matched
/// and whether they are the last the page walked.
struct ScannedRow {
    id: Id,
    account_id: Id,
    workspace_id: Id,
    kind: ProfileKind,
    handle: Option<String>,
    display_name: String,
    about: String,
    status: ProfileStatus,
    avatar: Option<ImagePath>,
    cover: Option<ImagePath>,
    created_at: DateTime<Utc>,
    featured_at: Option<DateTime<Utc>>,
    visible_to: FieldAudience,
    contactable_by: FieldAudience,
    ok: bool,
    edge: bool,
}

impl From<ScannedRow> for Scanned {
    fn from(r: ScannedRow) -> Self {
        Scanned {
            ok: r.ok,
            edge: r.edge,
            featured_at: r.featured_at,
            profile: Profile {
                id: r.id,
                account_id: r.account_id,
                workspace_id: r.workspace_id,
                kind: r.kind,
                handle: r.handle,
                display_name: r.display_name,
                about: r.about,
                status: r.status,
                avatar: r.avatar,
                cover: r.cover,
                created_at: r.created_at,
                featured: r.featured_at.is_some(),
                visible_to: r.visible_to,
                restricted: false,
                contactable_by: r.contactable_by,
            }
            .withheld(),
        }
    }
}

/// Which profiles a list shows a viewer, by their `visible_to`, as the
/// number the lists' queries bind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i16)]
pub enum ListClass {
    /// A guest: profiles open to the public.
    Guest = 0,
    /// Signed in: all but the private ones, and their own.
    Member = 1,
    /// May edit any profile: all of them.
    Staff = 2,
}

impl ListClass {
    pub fn of(state: &AppState, viewer: &MaybeViewer) -> Self {
        match &viewer.0 {
            None => Self::Guest,
            Some(v)
                if state
                    .ext::<Acl>()
                    .allows(&v.roles, permissions::PROFILES_EDIT_ANY) =>
            {
                Self::Staff
            }
            Some(_) => Self::Member,
        }
    }
}

/// A profile a filtered list read: whether it matched, and whether it was
/// the last one a page may walk.
struct Scanned {
    profile: Profile,
    featured_at: Option<DateTime<Utc>>,
    ok: bool,
    edge: bool,
}

impl Scanned {
    /// One of a list whose query answers only what it shows.
    fn listed(profile: Profile) -> Self {
        Self {
            profile: profile.withheld(),
            featured_at: None,
            ok: true,
            edge: false,
        }
    }
}

/// The page of what was read: the matches, a cursor after the last shown
/// if there were more, or else after the last profile walked if the walk
/// stopped at its limit (a page that may hold fewer than `limit`, or none).
fn scanned_page(rows: Vec<Scanned>, limit: u32, featured: bool) -> Page<Profile> {
    // Featured lists are ordered by when, the others by id alone.
    let key = |r: &Scanned| PeopleCursor(r.featured_at.filter(|_| featured), r.profile.id);
    let edge = rows.iter().find(|r| r.edge).map(key);
    let matches: Vec<Scanned> = rows.into_iter().filter(|r| r.ok).collect();
    match edge {
        Some(edge) if matches.len() <= limit as usize => Page {
            items: matches.into_iter().map(|r| r.profile).collect(),
            next_cursor: Some(Cursor::encode(&edge)),
        },
        _ => Page::from_overfetch(matches, limit, key).map(|r| r.profile),
    }
}

/// Features a profile: a person, organization or group. Staff only.
#[utoipa::path(
    put,
    path = "/profiles/{id}/featured",
    tag = "profiles",
    operation_id = "featureProfile",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn feature_profile(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    set_featured(&state, &viewer, id, true).await
}

/// Stops featuring a profile. Staff only.
#[utoipa::path(
    delete,
    path = "/profiles/{id}/featured",
    tag = "profiles",
    operation_id = "unfeatureProfile",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn unfeature_profile(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    set_featured(&state, &viewer, id, false).await
}

async fn set_featured(
    state: &AppState,
    viewer: &Viewer,
    id: Id,
    featured: bool,
) -> ApiResult<StatusCode> {
    state
        .ext::<Acl>()
        .check(&viewer.roles, permissions::PROFILES_FEATURE)?;
    let updated = sqlx::query!(
        "UPDATE profiles SET featured_at = CASE WHEN $2 THEN COALESCE(featured_at, now()) END
         WHERE id = $1 AND workspace_id = $3",
        id.get(),
        featured,
        viewer.workspace_id.get(),
    )
    .execute(state.db().rw())
    .await?;
    if updated.rows_affected() == 0 {
        return Err(Error::not_found("profile").into());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Hides a person from the acting profile's People (`GET /people` leaves
/// them out while the `profile_row` menu offers Dismiss), as UNA's Ignore
/// hides a friend suggestion. Nothing else changes: they can still be
/// found, followed and written to. Dismissing again changes nothing.
#[utoipa::path(
    post,
    path = "/profiles/{id}/dismiss",
    tag = "profiles",
    operation_id = "dismissProfile",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 404, description = "No such person.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`own_profile`: a profile of the viewer's own account.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn dismiss_profile(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let acting = viewer.require_profile()?;
    let target = sqlx::query!(
        r#"SELECT account_id AS "account_id: Id" FROM profiles
           WHERE id = $1 AND kind = 'person' AND workspace_id = $2
             AND ($3::bigint IS NULL OR workspace_guest_sees($3, id))"#,
        id.get(),
        viewer.workspace_id.get(),
        viewer.place().guest.map(Id::get),
    )
    .fetch_optional(state.db().rw())
    .await?
    .ok_or(Error::not_found("profile"))?;
    if target.account_id == viewer.account_id {
        return Err(
            Error::invalid("id", "own_profile", "That's a profile of your own account.").into(),
        );
    }
    sqlx::query!(
        "INSERT INTO dismissed_profiles (profile_id, dismissed_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        acting.get(),
        id.get(),
    )
    .execute(state.db().rw())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Keyset position in the dismissed list: when, and the person.
#[derive(Debug, Serialize, Deserialize)]
struct DismissedCursor(DateTime<Utc>, Id);

/// People the acting profile hid from its People (`dismissProfile`), most
/// recently hidden first, with when. People who aren't active since are
/// listed too, so they can be brought back.
#[utoipa::path(
    get,
    path = "/me/dismissed",
    tag = "profiles",
    operation_id = "listDismissed",
    params(PageRequest),
    responses((status = 200, body = Page<crate::Connected>)),
)]
pub(crate) async fn list_dismissed(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<crate::Connected>>> {
    let acting = viewer.require_profile()?;
    let after: Option<DismissedCursor> = request.after()?;
    let rows = sqlx::query!(
        r#"SELECT dismissed_id AS "id: Id", created_at FROM dismissed_profiles
           WHERE profile_id = $1 AND (created_at, dismissed_id) < (COALESCE($2::timestamptz, 'infinity'), $3)
           ORDER BY created_at DESC, dismissed_id DESC LIMIT $4"#,
        acting.get(),
        after.as_ref().map(|c| c.0),
        after.as_ref().map_or(i64::MAX, |c| c.1.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let ids: Vec<Id> = rows.iter().map(|r| r.id).collect();
    let mut profiles: std::collections::HashMap<Id, Profile> =
        service::load_profiles_by_ids(&state, &ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
    let page = Page::from_overfetch(rows, request.limit(), |r| {
        DismissedCursor(r.created_at, r.id)
    });
    Ok(Json(Page {
        items: page
            .items
            .into_iter()
            .filter_map(|r| {
                profiles.remove(&r.id).map(|profile| crate::Connected {
                    profile,
                    since: r.created_at,
                    actions: Vec::new(),
                })
            })
            .collect(),
        next_cursor: page.next_cursor,
    }))
}

/// Brings a person the acting profile dismissed back to its People.
#[utoipa::path(
    delete,
    path = "/profiles/{id}/dismiss",
    tag = "profiles",
    operation_id = "undismissProfile",
    params(("id" = Id, Path)),
    responses((status = 204)),
)]
pub(crate) async fn undismiss_profile(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let acting = viewer.require_profile()?;
    sqlx::query!(
        "DELETE FROM dismissed_profiles WHERE profile_id = $1 AND dismissed_id = $2",
        acting.get(),
        id.get(),
    )
    .execute(state.db().rw())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
