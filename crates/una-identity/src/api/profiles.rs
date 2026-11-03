//! Person and organization profiles. Group profiles belong to the groups
//! module, which applies group privacy; they are not served here.

use axum::extract::State;
use axum::http::StatusCode;
use serde::Deserialize;
use una_acl::Acl;
use una_core::{Error, Id};
use una_kernel::http::{ApiResult, Json, Path, Problem};
use una_kernel::{AppState, publish};
use utoipa::ToSchema;

use super::auth::insert_profile;
use crate::events::{ProfileCreated, ProfileUpdated};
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
        (status = 409, description = "`profile_limit` or `handle_taken`.", body = Problem, content_type = "application/problem+json"),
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
    v.finish()?;
    let Some(display_name) = display_name else {
        unreachable!("validated above")
    };
    let kind = match request.kind {
        NewProfileKind::Person => ProfileKind::Person,
        NewProfileKind::Organization => ProfileKind::Organization,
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
    let id = state.new_id();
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
    operation_id = "getProfile",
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
    operation_id = "getProfileByHandle",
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
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>)]
    pub handle: Option<Option<String>>,
    pub about: Option<String>,
}

fn double_option<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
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
        (status = 409, description = "`handle_taken`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn update_profile(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<UpdateProfileRequest>,
) -> ApiResult<Json<Profile>> {
    profile_to_edit(&state, &viewer, id).await?;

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
                  avatar_media_id AS "avatar: ImagePath", cover_media_id AS "cover: ImagePath", created_at"#,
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
