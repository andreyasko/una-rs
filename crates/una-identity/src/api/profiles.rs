//! Person and organization profiles. Group profiles belong to the groups
//! module, which applies group privacy; they are not served here.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use una_acl::Acl;
use una_core::{Error, Id, Page, PageRequest};
use una_kernel::http::{ApiResult, Json, Path, Problem, Query};
use una_kernel::{AppState, publish};
use utoipa::{IntoParams, ToSchema};

use super::auth::insert_profile;
use crate::events::{ProfileCreated, ProfileUpdated};
use crate::fields::{FieldInput, FieldsForm, FieldsWrite, ProfileFields};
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
    viewer: Viewer,
    Json(request): Json<CreateProfileRequest>,
) -> ApiResult<(StatusCode, Json<Profile>)> {
    state
        .ext::<Acl>()
        .consume(
            state.db(),
            viewer.account_id,
            &viewer.roles,
            permissions::PROFILES_CREATE,
        )
        .await?;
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
    let fields = state.ext::<ProfileFields>().check(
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

    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    // Serializes concurrent creations by one account, so the limit holds.
    sqlx::query!(
        "SELECT id FROM accounts WHERE id = $1 FOR UPDATE",
        viewer.account_id.get()
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(Error::from)?;
    let owned = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM profiles WHERE account_id = $1 AND kind <> 'group'"#,
        viewer.account_id.get(),
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(Error::from)?;
    if owned >= i64::from(settings.max_profiles_per_account) {
        return Err(Error::conflict("profile_limit").into());
    }
    let id = state.new_id()?;
    let profile = insert_profile(
        &mut tx,
        id,
        viewer.account_id,
        kind,
        handle.as_deref(),
        &display_name,
        status,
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
    tx.commit().await.map_err(Error::from)?;
    Ok((StatusCode::CREATED, Json(profile)))
}

/// A person or organization profile. Pending and suspended profiles are
/// visible only to their owner and staff.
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
    let profile = service::load_profile(state.db(), id).await?;
    visible(&state, &viewer, profile).map(Json)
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
        (status = 200, body = Profile),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_editable_profile(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Profile>> {
    Ok(Json(profile_to_edit(&state, &viewer, id).await?))
}

/// Looks a profile up by its handle.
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
    let profile = if handle.len() <= 30 {
        service::load_profile_by_handle(state.db(), &handle).await?
    } else {
        None
    };
    visible(&state, &viewer, profile).map(Json)
}

fn visible(state: &AppState, viewer: &MaybeViewer, profile: Option<Profile>) -> ApiResult<Profile> {
    let roles = viewer.roles();
    let acl = state.ext::<Acl>();
    let hidden = Error::not_found("profile");
    let profile = profile
        .filter(|p| p.kind != ProfileKind::Group)
        .ok_or(hidden)?;
    acl.check(&roles, permissions::PROFILES_VIEW)?;
    let owner = viewer.account_id() == Some(profile.account_id);
    if profile.status != ProfileStatus::Active && !owner && !roles.is_staff() {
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
    /// The profile's fields to change, of those its edit form shows
    /// (`GET /profiles/fields`); the others stay as they are.
    #[serde(default)]
    pub fields: Vec<FieldInput>,
}

/// Edits a profile the account owns, or any profile with `edit_any`.
#[utoipa::path(
    patch,
    path = "/profiles/{id}",
    tag = "profiles",
    operation_id = "updateProfile",
    params(("id" = Id, Path)),
    request_body = UpdateProfileRequest,
    responses(
        (status = 200, body = Profile),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`handle_taken` or `field_value_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn update_profile(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<UpdateProfileRequest>,
) -> ApiResult<Json<Profile>> {
    let editing = profile_to_edit(&state, &viewer, id).await?;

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
    let fields = state.ext::<ProfileFields>().check(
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

    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let updated = sqlx::query_as!(
        Profile,
        r#"UPDATE profiles SET
               display_name = COALESCE($2, display_name),
               handle = CASE WHEN $3 THEN ($4::text)::citext ELSE handle END,
               about = COALESCE($5, about),
               updated_at = now()
           WHERE id = $1
           RETURNING id AS "id: Id", account_id AS "account_id: Id", kind AS "kind: ProfileKind",
                     handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                  avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at, featured_at IS NOT NULL AS "featured!""#,
        id.get(),
        display_name,
        handle.is_some(),
        handle.clone().flatten(),
        about,
    )
    .fetch_one(&mut *tx)
    .await;
    let profile = match updated {
        Err(e) if service::is_unique_violation(&e, "profiles_handle_key") => {
            return Err(Error::conflict("handle_taken").into());
        }
        other => other.map_err(Error::from)?,
    };
    // After the profile's row is updated, which holds concurrent edits of
    // the same profile back until this one commits.
    fields.save(&mut tx, id).await?;
    publish(&mut tx, state.ids(), &ProfileUpdated { profile_id: id }).await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(profile))
}

/// A person or organization profile the viewer may edit: their own, or any
/// with `edit_any`. Groups are edited through the groups module.
pub async fn profile_to_edit(
    state: &AppState,
    viewer: &Viewer,
    id: Id,
) -> una_core::Result<Profile> {
    let profile = service::load_profile(state.db(), id)
        .await?
        .filter(|p| p.kind != ProfileKind::Group)
        .ok_or(Error::not_found("profile"))?;
    if profile.account_id != viewer.account_id {
        state
            .ext::<Acl>()
            .check(&viewer.roles, permissions::PROFILES_EDIT_ANY)?;
    }
    Ok(profile)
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
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

/// Parameters of the people list block.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = PeopleListBlock)]
pub struct PeopleListBlock {
    pub featured: Option<bool>,
    pub limit: Option<u32>,
}

/// Keyset position: when the person was featured (featured lists), and the id.
#[derive(Debug, Serialize, Deserialize)]
struct PeopleCursor(Option<DateTime<Utc>>, Id);

struct PersonRow {
    profile: Profile,
    featured_at: Option<DateTime<Utc>>,
}

/// Active people (person profiles): everyone, newest first, or only the
/// featured ones, most recently featured first. People the viewer blocked,
/// or who blocked them, are left out.
#[utoipa::path(get, path = "/people", tag = "profiles", operation_id = "listPeople", security((), ("session" = []), ("bearer" = [])), params(PeopleQuery), responses((status = 200, body = Page<Profile>)))]
pub(crate) async fn list_people(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<PeopleQuery>,
) -> ApiResult<Json<Page<Profile>>> {
    state
        .ext::<Acl>()
        .check(&viewer.roles(), permissions::PROFILES_VIEW)?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<PeopleCursor> = request.after()?;
    let before_id = after.as_ref().map_or(i64::MAX, |c| c.1.get());
    // People the acting profile blocked, or who blocked it, are left out, as in search.
    let acting = viewer.0.as_ref().and_then(|v| v.profile_id).map(Id::get);
    let rows: Vec<PersonRow> = if query.featured {
        sqlx::query!(
            r#"SELECT id AS "id: Id", account_id AS "account_id: Id", kind AS "kind: ProfileKind",
                      handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                      avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at,
                      featured_at AS "featured_at!"
               FROM profiles
               WHERE kind = 'person' AND status = 'active' AND featured_at IS NOT NULL
                 AND ($1::timestamptz IS NULL OR (featured_at, id) < ($1, $2))
                 AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = profiles.id AND b.blocked_id = $4)
                                                        OR (b.blocker_id = $4 AND b.blocked_id = profiles.id))
               ORDER BY featured_at DESC, id DESC LIMIT $3"#,
            after.as_ref().and_then(|c| c.0),
            before_id,
            request.fetch_limit(),
            acting,
        )
        .fetch_all(state.db().ro())
        .await
        .map_err(Error::from)?
        .into_iter()
        .map(|r| PersonRow {
            featured_at: Some(r.featured_at),
            profile: Profile {
                id: r.id,
                account_id: r.account_id,
                kind: r.kind,
                handle: r.handle,
                display_name: r.display_name,
                about: r.about,
                status: r.status,
                avatar: r.avatar,
                cover: r.cover,
                created_at: r.created_at,
                featured: true,
            },
        })
        .collect()
    } else {
        sqlx::query_as!(
            Profile,
            r#"SELECT id AS "id: Id", account_id AS "account_id: Id", kind AS "kind: ProfileKind",
                      handle::text AS handle, display_name, about, status AS "status: ProfileStatus",
                      avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at, featured_at IS NOT NULL AS "featured!"
               FROM profiles
               WHERE kind = 'person' AND status = 'active' AND id < $1
                 AND NOT EXISTS (SELECT 1 FROM blocks b WHERE (b.blocker_id = profiles.id AND b.blocked_id = $3)
                                                        OR (b.blocker_id = $3 AND b.blocked_id = profiles.id))
               ORDER BY id DESC LIMIT $2"#,
            before_id,
            request.fetch_limit(),
            acting,
        )
        .fetch_all(state.db().ro())
        .await
        .map_err(Error::from)?
        .into_iter()
        .map(|profile| PersonRow {
            profile,
            featured_at: None,
        })
        .collect()
    };
    let page = Page::from_overfetch(rows, request.limit(), |r| {
        PeopleCursor(r.featured_at, r.profile.id)
    });
    Ok(Json(page.map(|r| r.profile)))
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
         WHERE id = $1",
        id.get(),
        featured,
    )
    .execute(state.db().rw())
    .await
    .map_err(Error::from)?;
    if updated.rows_affected() == 0 {
        return Err(Error::not_found("profile").into());
    }
    Ok(StatusCode::NO_CONTENT)
}
