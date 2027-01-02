//! Avatars and covers: uploads a profile claims as its pictures, and the
//! stable route that serves them.

use axum::body::Body;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use futures::TryStreamExt;
use object_store::ObjectStoreExt;
use object_store::path::Path as StorePath;
use serde::Deserialize;
use sqlx::PgConnection;
use una_content::page_to_change;
use una_core::{Error, Id, Result};
use una_identity::{Profile, ProfileImage, Viewer, check_shows, load_profile, set_profile_image};
use una_kernel::AppState;
use una_kernel::http::{ApiError, ApiResult, ClientIp, Ext, Json, Path, Problem, Query};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::StoredVariant;
use crate::process::VARIANTS;
use crate::{MediaState, Storage, stand_in};

/// Caches may keep an image this long; a new picture has a new id.
const CACHE_SECS: u32 = 24 * 60 * 60;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(set_avatar, clear_avatar))
        .routes(routes!(set_cover, clear_cover))
        .routes(routes!(image))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ProfileImageRequest {
    /// An image the account uploaded and hasn't attached to anything else.
    pub media_id: Id,
}

/// Makes an upload the profile's avatar: a person's or an organization's by
/// its account, a group's by its admins.
#[utoipa::path(
    put, path = "/profiles/{id}/avatar", tag = "profiles", operation_id = "setProfileAvatar",
    params(("id" = Id, Path)), request_body = ProfileImageRequest,
    responses(
        (status = 200, body = Profile),
        (status = 403, description = "`permission_denied`, or `account_suspended`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`unknown_media` or `not_an_image`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_avatar(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<ProfileImageRequest>,
) -> ApiResult<Json<Profile>> {
    set(
        &state,
        &viewer,
        ip,
        id,
        ProfileImage::Avatar,
        Some(request.media_id),
    )
    .await
}

/// Removes the profile's avatar.
#[utoipa::path(
    delete, path = "/profiles/{id}/avatar", tag = "profiles", operation_id = "clearProfileAvatar",
    params(("id" = Id, Path)),
    responses((status = 200, body = Profile), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn clear_avatar(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<Profile>> {
    set(&state, &viewer, ip, id, ProfileImage::Avatar, None).await
}

/// Makes an upload the profile's cover: a person's or an organization's by
/// its account, a group's by its admins.
#[utoipa::path(
    put, path = "/profiles/{id}/cover", tag = "profiles", operation_id = "setProfileCover",
    params(("id" = Id, Path)), request_body = ProfileImageRequest,
    responses(
        (status = 200, body = Profile),
        (status = 403, description = "`permission_denied`, or `account_suspended`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`unknown_media` or `not_an_image`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_cover(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<ProfileImageRequest>,
) -> ApiResult<Json<Profile>> {
    set(
        &state,
        &viewer,
        ip,
        id,
        ProfileImage::Cover,
        Some(request.media_id),
    )
    .await
}

/// Removes the profile's cover.
#[utoipa::path(
    delete, path = "/profiles/{id}/cover", tag = "profiles", operation_id = "clearProfileCover",
    params(("id" = Id, Path)),
    responses((status = 200, body = Profile), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn clear_cover(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<Profile>> {
    set(&state, &viewer, ip, id, ProfileImage::Cover, None).await
}

/// Keeps an upload as a profile's or a group's picture: the account's own
/// image that nothing else holds, or one that is a picture already. The
/// caller sets it in the same transaction. `field` is the request's, which a
/// refusal (`unknown_media`, `not_an_image`) names.
pub async fn claim_picture(
    conn: &mut PgConnection,
    account_id: Id,
    media_id: Id,
    field: &'static str,
) -> Result<()> {
    let kind = sqlx::query_scalar!(
        r#"UPDATE media SET expires_at = NULL
               WHERE id = $1 AND account_id = $2 AND content_id IS NULL AND state <> 'failed'
               RETURNING kind::text AS "kind!""#,
        media_id.get(),
        account_id.get(),
    )
    .fetch_optional(conn)
    .await?;
    match kind.as_deref() {
        Some("image") => Ok(()),
        Some(_) => Err(Error::invalid(field, "not_an_image", "Upload an image.")),
        None => Err(Error::invalid(
            field,
            "unknown_media",
            "The upload doesn't exist or is already used.",
        )),
    }
}

async fn set(
    state: &AppState,
    viewer: &Viewer,
    ip: ClientIp,
    id: Id,
    image: ProfileImage,
    media_id: Option<Id>,
) -> ApiResult<Json<Profile>> {
    let (mut tx, page) = page_to_change(state, viewer, id).await?;
    let profile = &page.profile;
    // A group's picture is whichever admin's upload; a person's, its own account's.
    let uploader = if page.posted_into {
        viewer.account_id
    } else {
        profile.account_id
    };
    let shown = lock_pictures(&mut tx, id).await?;
    if gone(&mut tx, id).await? {
        return Err(Error::not_found("profile").into());
    }
    let previous = match image {
        ProfileImage::Avatar => shown.avatar,
        ProfileImage::Cover => shown.cover,
    };
    if let Some(media_id) = media_id {
        // A group's is its admins' to change, who are asked already.
        if !page.posted_into {
            check_shows(state, viewer, profile)?;
        }
        claim_picture(&mut tx, uploader, media_id, "media_id").await?;
    }
    set_profile_image(&mut tx, state, id, image, media_id).await?;
    let which = match image {
        ProfileImage::Avatar => "avatar",
        ProfileImage::Cover => "cover",
    };
    page.audit_in(
        &mut tx,
        state,
        viewer,
        ip.0,
        "profile.picture",
        serde_json::json!({ "which": which, "removed": media_id.is_none() }),
    )
    .await?;
    if let Some(old) = previous.filter(|old| Some(*old) != media_id) {
        // No longer a picture anywhere: let the cleanup job remove it.
        crate::release_pictures(&mut tx, &[old]).await?;
    }
    tx.commit().await?;
    let updated = load_profile(state.db(), viewer.place(), id)
        .await?
        .ok_or(Error::not_found("profile"))?;
    Ok(Json(updated))
}

/// The uploads a profile shows.
#[derive(Debug, Default)]
struct Pictures {
    avatar: Option<Id>,
    cover: Option<Id>,
}

/// A profile's pictures, its row locked until the transaction ends, so a
/// change of them and the profile's deletion happen one after the other.
async fn lock_pictures(conn: &mut PgConnection, profile: Id) -> Result<Pictures> {
    Ok(sqlx::query_as!(
        Pictures,
        r#"SELECT avatar_media_id AS "avatar: Id", cover_media_id AS "cover: Id"
           FROM profiles WHERE id = $1 FOR NO KEY UPDATE"#,
        profile.get(),
    )
    .fetch_optional(conn)
    .await?
    .unwrap_or_default())
}

/// Whether a profile was deleted, alone or with its account: a picture set
/// now, by staff or by a request that overlapped the deletion, would outlive
/// [`forget`]. Read after [`lock_pictures`], so a deletion that held the row
/// is seen. A group outlives the account that made it.
async fn gone(conn: &mut PgConnection, profile: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM profiles p JOIN accounts a ON a.id = p.account_id
               WHERE p.id = $1 AND (p.status = 'deleted'
                                    OR (p.kind <> 'group' AND a.status = 'deleted'))) AS "gone!""#,
        profile.get(),
    )
    .fetch_one(conn)
    .await?)
}

/// A deleted profile's avatar and cover go with it. Again, it finds none.
pub(crate) async fn forget(state: &AppState, profile: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    forget_pictures(&mut tx, &[profile]).await?;
    tx.commit().await?;
    Ok(())
}

/// Takes the avatar and cover off profiles that are gone: their rows name
/// them no more, and each upload expires unless something else shows it.
async fn forget_pictures(conn: &mut PgConnection, profiles: &[Id]) -> Result<()> {
    let ids: Vec<i64> = profiles.iter().map(|id| id.get()).collect();
    let shown = sqlx::query_as!(
        Pictures,
        r#"SELECT avatar_media_id AS "avatar: Id", cover_media_id AS "cover: Id"
           FROM profiles
           WHERE id = ANY($1) AND (avatar_media_id IS NOT NULL OR cover_media_id IS NOT NULL)
           ORDER BY id FOR NO KEY UPDATE"#,
        &ids,
    )
    .fetch_all(&mut *conn)
    .await?;
    let pictures: Vec<Id> = shown
        .into_iter()
        .flat_map(|p| [p.avatar, p.cover])
        .flatten()
        .collect();
    if pictures.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "UPDATE profiles SET avatar_media_id = NULL, cover_media_id = NULL WHERE id = ANY($1)",
        &ids,
    )
    .execute(&mut *conn)
    .await?;
    crate::release_pictures(conn, &pictures).await
}

#[derive(Debug, Clone, Copy, Default, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ImageSize {
    Thumb,
    Medium,
    Large,
    /// The largest copy, as `large`. Not the upload itself, which may say
    /// where a photo was taken.
    #[default]
    Original,
}

impl ImageSize {
    /// The copies made up to this size, the largest last.
    fn copies(self) -> &'static [(&'static str, u32)] {
        match self {
            Self::Thumb => &VARIANTS[..1],
            Self::Medium => &VARIANTS[..2],
            Self::Large | Self::Original => &VARIANTS,
        }
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ImageQuery {
    /// At most 320 (`thumb`), 1280 (`medium`) or 2560 (`large`) pixels on the
    /// longer side; the largest when left out, as for `original`.
    #[serde(default)]
    #[param(inline)]
    pub size: ImageSize,
}

/// Serves a profile's or a group's avatar or cover, or one of the site's
/// images. These pictures are public: anyone who has the address may load
/// those of an active profile or group, a closed or a secret group's too.
///
/// What is sent is always a copy re-encoded without the upload's metadata
/// (EXIF, and with it where a photo was taken): a JPEG, or a PNG when the
/// upload can be transparent. An animated upload is its first frame. While
/// the copies of a new upload are being made, the answer is made for the
/// request and sent with `Cache-Control: no-store`; it is `404`, not to be
/// kept either, for an image too large for that or while many are asked for.
#[utoipa::path(
    get, path = "/images/{id}", tag = "media", operation_id = "getImage", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path), ImageQuery),
    responses((status = 200, description = "The image."), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn image(
    State(state): State<AppState>,
    Ext(storage): Ext<Storage>,
    Path(id): Path<Id>,
    Query(query): Query<ImageQuery>,
) -> ApiResult<Response> {
    let picture = find(&state, id).await?;
    if let Some(copy) = picture.copy(query.size) {
        return send_copy(&storage, copy).await;
    }
    // Never the upload itself: it still has its metadata.
    let (MediaState::Processing, Some((_, edge))) = (picture.state, query.size.copies().last())
    else {
        return Err(Error::not_found("image").into());
    };
    let made = stand_in::make(&storage, &picture.storage_key, *edge)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(media = %id, error = format!("{e:#}"), "a picture couldn't be made for a request");
            None
        });
    if let Some((bytes, mime)) = made {
        let length = bytes.len() as u64;
        let cache = "no-store".to_owned();
        return Ok(picture_response(
            mime.to_owned(),
            length,
            cache,
            Body::from(bytes),
        ));
    }
    // The copies may have been made while this waited its turn.
    if let Some(copy) = find(&state, id).await?.copy(query.size) {
        return send_copy(&storage, copy).await;
    }
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        ApiError::from(Error::not_found("image")),
    )
        .into_response())
}

/// A public picture's upload and the copies made of it.
struct Picture {
    storage_key: String,
    state: MediaState,
    variants: serde_json::Value,
}

impl Picture {
    /// The copy to send for `size`. A size that wasn't made is larger than
    /// the image: the largest copy made up to it is the image at its own.
    fn copy(&self, size: ImageSize) -> Option<StoredVariant> {
        size.copies()
            .iter()
            .rev()
            .find_map(|(name, _)| StoredVariant::deserialize(self.variants.get(*name)?).ok())
    }
}

async fn find(state: &AppState, id: Id) -> Result<Picture> {
    sqlx::query_as!(
        Picture,
        r#"SELECT m.storage_key, m.state AS "state: MediaState", m.variants FROM media m
           WHERE m.id = $1 AND m.kind = 'image' AND m.state <> 'failed'
             AND (EXISTS (SELECT 1 FROM profiles WHERE avatar_media_id = $1 AND status = 'active')
                  OR EXISTS (SELECT 1 FROM profiles WHERE cover_media_id = $1 AND status = 'active')
                  OR EXISTS (SELECT 1 FROM site_images WHERE media_id = $1))"#,
        id.get(),
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("image"))
}

async fn send_copy(storage: &Storage, copy: StoredVariant) -> ApiResult<Response> {
    let object = storage
        .store
        .get(&StorePath::from(copy.key.as_str()))
        .await
        .map_err(|_| Error::not_found("image"))?;
    let length = object.meta.size;
    let stream = object.into_stream().map_err(std::io::Error::other);
    let cache = format!("public, max-age={CACHE_SECS}");
    Ok(picture_response(
        copy.mime,
        length,
        cache,
        Body::from_stream(stream),
    ))
}

fn picture_response(mime: String, length: u64, cache: String, body: Body) -> Response {
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CONTENT_LENGTH, length.to_string()),
            (header::CACHE_CONTROL, cache),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_owned(),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        body,
    )
        .into_response()
}
