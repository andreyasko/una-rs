use std::collections::BTreeMap;

use axum::body::Body;
use axum::extract::multipart::MultipartRejection;
use axum::extract::{DefaultBodyLimit, Multipart, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::BytesMut;
use chrono::Utc;
use futures::TryStreamExt;
use object_store::path::Path as StorePath;
use object_store::{ObjectStoreExt, WriteMultipart};
use serde::{Deserialize, Serialize};
use una_acl::Acl;
use una_content::ViewerCtx;
use una_core::{Error, Id, Result};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiError, ApiResult, Ext, Json, Path, Problem, Query, percent_encode};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{
    MediaKind, MediaSettings, MediaState, NewMedia, Storage, UPLOAD, classify, file_name, record,
    sniff, storage_key,
};

const SNIFF_BYTES: usize = 8 * 1024;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    // Uploads may be far larger than the API's default body limit.
    let max_upload = crate::MediaConfig::default().max_upload_mb;
    OpenApiRouter::new()
        .routes(routes!(upload))
        .layer(DefaultBodyLimit::max((max_upload * 1024 * 1024) as usize))
        .routes(routes!(get_media, delete_media))
        .routes(routes!(file))
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Variant {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Media {
    pub id: Id,
    pub kind: MediaKind,
    pub mime: String,
    pub size: i64,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub state: MediaState,
    pub original_name: String,
    /// A video's length, once processed.
    pub duration_ms: Option<i32>,
    /// The original file. Signed; valid for a limited time. Files that
    /// aren't images, videos or audio are sent as downloads.
    pub url: String,
    /// The original as a download, named as it was uploaded.
    pub download_url: String,
    /// Copies by name, once processed: resized images (`thumb`, `medium`,
    /// `large`); for a video an MP4 to play (`mp4`) and a still (`poster`).
    pub variants: BTreeMap<String, Variant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct StoredVariant {
    pub(crate) key: String,
    pub(crate) mime: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// A media row without signed URLs, as kept in memory and in prebuilt
/// item documents.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct MediaRow {
    pub(crate) id: Id,
    pub(crate) account_id: Id,
    pub(crate) kind: MediaKind,
    pub(crate) mime: String,
    pub(crate) size: i64,
    pub(crate) width: Option<i32>,
    pub(crate) height: Option<i32>,
    pub(crate) duration_ms: Option<i32>,
    pub(crate) original_name: String,
    pub(crate) storage_key: String,
    pub(crate) state: MediaState,
    pub(crate) variants: serde_json::Value,
    pub(crate) content_id: Option<i64>,
}

pub(crate) fn to_media(storage: &Storage, row: MediaRow) -> Media {
    let variants: BTreeMap<String, StoredVariant> =
        serde_json::from_value(row.variants).unwrap_or_default();
    Media {
        id: row.id,
        kind: row.kind,
        url: storage.signed_url(
            &row.storage_key,
            &row.mime,
            (row.kind == MediaKind::File).then_some(row.original_name.as_str()),
        ),
        download_url: storage.signed_url(&row.storage_key, &row.mime, Some(&row.original_name)),
        mime: row.mime,
        size: row.size,
        width: row.width,
        height: row.height,
        state: row.state,
        duration_ms: row.duration_ms,
        original_name: row.original_name,
        variants: variants
            .into_iter()
            .map(|(name, v)| {
                let url = storage.signed_url(&v.key, &v.mime, None);
                (
                    name,
                    Variant {
                        url,
                        width: v.width,
                        height: v.height,
                    },
                )
            })
            .collect(),
    }
}

async fn load_row(state: &AppState, id: Id) -> Result<Option<MediaRow>> {
    Ok(sqlx::query_as!(
        MediaRow,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", kind AS "kind: MediaKind", mime, size, width, height, duration_ms,
                  original_name, storage_key, state AS "state: MediaState", variants, content_id
           FROM media WHERE id = $1"#,
        id.get(),
    )
    .fetch_optional(state.db().rw())
    .await?)
}

/// Read from the primary: the results are kept in memory.
pub(crate) async fn load_rows_for_content(state: &AppState, ids: &[i64]) -> Result<Vec<MediaRow>> {
    Ok(sqlx::query_as!(
        MediaRow,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", kind AS "kind: MediaKind", mime, size, width, height, duration_ms,
                  original_name, storage_key, state AS "state: MediaState", variants, content_id
           FROM media WHERE content_id = ANY($1) ORDER BY content_id, position"#,
        ids,
    )
    .fetch_all(state.db().rw())
    .await?)
}

pub(crate) async fn load_rows_by_ids(state: &AppState, ids: &[i64]) -> Result<Vec<MediaRow>> {
    Ok(sqlx::query_as!(
        MediaRow,
        r#"SELECT id AS "id: Id", account_id AS "account_id: Id", kind AS "kind: MediaKind", mime, size, width, height, duration_ms,
                  original_name, storage_key, state AS "state: MediaState", variants, content_id
           FROM media WHERE id = ANY($1)"#,
        ids,
    )
    .fetch_all(state.db().rw())
    .await?)
}

fn bad_body(detail: String) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "invalid_body").with_detail(detail)
}

#[derive(ToSchema)]
#[allow(dead_code)]
struct UploadForm {
    #[schema(format = Binary, content_media_type = "application/octet-stream")]
    file: String,
}

/// Uploads a file as multipart field `file`. Images are resized and
/// videos transcoded in the background; attach the upload to content within the site's time limit
/// or it's deleted.
#[utoipa::path(
    post, path = "/uploads", tag = "media", operation_id = "upload",
    request_body(content = UploadForm, content_type = "multipart/form-data"),
    responses(
        (status = 201, body = Media),
        (status = 413, description = "`too_large`.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "`unsupported_type`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn upload(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(storage): Ext<Storage>,
    viewer: Viewer,
    multipart: std::result::Result<Multipart, MultipartRejection>,
) -> ApiResult<(StatusCode, Json<Media>)> {
    let owner = viewer.require_profile()?;
    acl.consume(state.db(), viewer.account_id, &viewer.roles, UPLOAD)
        .await?;
    // The roles' storage limits: refuse before reading a byte when the
    // account is already full, and cap this file at what's left.
    let quota = acl.storage_limits(&viewer.roles);
    let settings = state.settings().get::<MediaSettings>();
    let used = storage_used(&state, viewer.account_id, &quota, &settings).await?;
    if quota.files.is_some_and(|max| used.files >= max)
        || quota.bytes.is_some_and(|max| used.bytes >= max)
    {
        return Err(Error::forbidden("storage_full").into());
    }
    let mut multipart = multipart.map_err(|e| bad_body(e.body_text()))?;
    // The field named `file`; the rest are skipped.
    let mut field = loop {
        match multipart
            .next_field()
            .await
            .map_err(|e| bad_body(e.body_text()))?
        {
            Some(field) if field.name() == Some("file") => break field,
            Some(_) => continue,
            None => {
                return Err(Error::invalid(
                    "file",
                    "missing_file",
                    "Send the file in a field named `file`.",
                )
                .into());
            }
        }
    };
    let original_name = field.file_name().map(file_name).unwrap_or_default();
    let head = read_head(&mut field).await?;
    let unsupported = || ApiError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_type");
    let (kind, mime) = sniff(&head).ok_or_else(unsupported)?;
    let limit = SizeLimit::new(&settings, kind, &quota, used.bytes);

    let id = state.new_id()?;
    let key = storage_key(id);
    let size = store(&storage, &key, head, field, &limit).await?;

    let mut tx = state.db().rw().begin().await?;
    if !fits(&mut tx, viewer.account_id, &quota, size).await? {
        drop(tx);
        let _ = storage.store.delete(&StorePath::from(key.as_str())).await;
        return Err(Error::forbidden("storage_full").into());
    }
    record(
        &mut tx,
        &state,
        &NewMedia {
            id,
            account_id: viewer.account_id,
            owner_id: owner,
            kind,
            mime,
            size: size as i64,
            original_name: &original_name,
            storage_key: &key,
            content_id: None,
            position: 0,
            created_at: None,
            expires_in_hours: Some(settings.unattached_hours as i32),
        },
    )
    .await?;
    tx.commit().await?;

    let row = load_row(&state, id)
        .await?
        .ok_or(Error::not_found("media"))?;
    Ok((StatusCode::CREATED, Json(to_media(&storage, row))))
}

struct StorageUsed {
    bytes: i64,
    files: i32,
}

/// What counts against the account's limit. `account_storage` has what is
/// stored; what of it is on its way out ([`leaving`]) is counted only when
/// that decides whether the largest file still fits.
async fn storage_used(
    state: &AppState,
    account: Id,
    quota: &una_acl::StorageLimits,
    settings: &MediaSettings,
) -> Result<StorageUsed> {
    let row = sqlx::query!(
        "SELECT bytes, files FROM account_storage WHERE account_id = $1",
        account.get(),
    )
    .fetch_optional(state.db().rw())
    .await?;
    let stored = row.map_or(StorageUsed { bytes: 0, files: 0 }, |r| StorageUsed {
        bytes: r.bytes,
        files: r.files,
    });
    let largest = [
        settings.max_image_mb,
        settings.max_video_mb,
        settings.max_audio_mb,
        settings.max_file_mb,
    ]
    .into_iter()
    .max()
    .map_or(0, |mb| i64::from(mb) * 1024 * 1024);
    if stored.leave_room(quota, largest) {
        return Ok(stored);
    }
    let mut conn = state.db().rw().acquire().await?;
    Ok(stored.without(&leaving(&mut conn, account).await?))
}

impl StorageUsed {
    /// Whether another file of `size` bytes stays within the limits.
    fn leave_room(&self, quota: &una_acl::StorageLimits, size: i64) -> bool {
        quota
            .bytes
            .is_none_or(|max| self.bytes.saturating_add(size) <= max)
            && quota.files.is_none_or(|max| self.files < max)
    }

    fn without(&self, leaving: &Self) -> Self {
        Self {
            bytes: (self.bytes - leaving.bytes).max(0),
            files: (self.files - leaving.files).max(0),
        }
    }
}

/// What the account has stored that goes by itself, and so no longer counts
/// against its limit: the files of its deleted items, kept until the items
/// are erased, and uploads that have expired. Not one that something else
/// still shows.
async fn leaving(conn: &mut sqlx::PgConnection, account: Id) -> Result<StorageUsed> {
    let row = sqlx::query!(
        r#"SELECT COALESCE(sum(m.size), 0)::bigint AS "bytes!", count(*)::int AS "files!"
           FROM media m LEFT JOIN content c ON c.id = m.content_id
           WHERE m.account_id = $1
             AND ((c.state = 'deleted' AND NOT media_held(m.id))
                  OR (m.content_id IS NULL AND m.expires_at <= now()))"#,
        account.get(),
    )
    .fetch_one(conn)
    .await?;
    Ok(StorageUsed {
        bytes: row.bytes,
        files: row.files,
    })
}

/// The first bytes of the file, enough to tell its type.
async fn read_head(field: &mut axum::extract::multipart::Field<'_>) -> ApiResult<BytesMut> {
    let mut head = BytesMut::new();
    while head.len() < SNIFF_BYTES {
        match field.chunk().await.map_err(|e| bad_body(e.body_text()))? {
            Some(chunk) => head.extend_from_slice(&chunk),
            None => break,
        }
    }
    Ok(head)
}

/// The most a file may hold: the site's limit for its kind, the roles' limit
/// per file, and what's left of the account's storage.
struct SizeLimit {
    bytes: u64,
    /// Whether what's left of the account's storage is the limit.
    by_storage: bool,
}

impl SizeLimit {
    fn new(
        settings: &MediaSettings,
        kind: MediaKind,
        quota: &una_acl::StorageLimits,
        used: i64,
    ) -> Self {
        let limit_mb = match kind {
            MediaKind::Image => settings.max_image_mb,
            MediaKind::Video => settings.max_video_mb,
            MediaKind::Audio => settings.max_audio_mb,
            MediaKind::File => settings.max_file_mb,
        };
        let left = quota.bytes.map(|max| (max - used).max(0) as u64);
        let bytes = [
            Some(u64::from(limit_mb) * 1024 * 1024),
            quota.max_file_bytes.map(|b| b as u64),
            left,
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(u64::MAX);
        Self {
            bytes,
            by_storage: left == Some(bytes),
        }
    }

    fn exceeded(&self) -> ApiError {
        let code = if self.by_storage {
            "storage_full"
        } else {
            "too_large"
        };
        ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, code).with_detail(format!(
            "The limit is {} MB.",
            self.bytes.div_ceil(1024 * 1024)
        ))
    }
}

/// Streams the file to storage at `key` and answers its size. Nothing is
/// left stored when it fails or goes over `limit`.
async fn store(
    storage: &Storage,
    key: &str,
    head: BytesMut,
    mut field: axum::extract::multipart::Field<'_>,
    limit: &SizeLimit,
) -> ApiResult<u64> {
    let mut size = head.len() as u64;
    if size > limit.bytes {
        return Err(limit.exceeded());
    }
    let target = storage
        .store
        .put_multipart(&StorePath::from(key))
        .await
        .map_err(anyhow::Error::from)?;
    let mut writer = WriteMultipart::new(target);
    writer.write(&head);
    let failure = loop {
        match field.chunk().await {
            Ok(Some(chunk)) => {
                size += chunk.len() as u64;
                if size > limit.bytes {
                    break Some(limit.exceeded());
                }
                writer.write(&chunk);
                writer
                    .wait_for_capacity(8)
                    .await
                    .map_err(anyhow::Error::from)?;
            }
            Ok(None) => break None,
            Err(e) => break Some(bad_body(e.body_text())),
        }
    };
    if let Some(failure) = failure {
        let _ = writer.abort().await;
        return Err(failure);
    }
    writer.finish().await.map_err(anyhow::Error::from)?;
    Ok(size)
}

/// Whether a file of `size` still fits the account's storage, checked
/// against concurrent uploads by the same account.
async fn fits(
    conn: &mut sqlx::PgConnection,
    account: Id,
    quota: &una_acl::StorageLimits,
    size: u64,
) -> Result<bool> {
    if quota.bytes.is_none() && quota.files.is_none() {
        return Ok(true);
    }
    let now = sqlx::query!(
        "INSERT INTO account_storage (account_id) VALUES ($1)
         ON CONFLICT (account_id) DO UPDATE SET account_id = EXCLUDED.account_id
         RETURNING bytes, files",
        account.get(),
    )
    .fetch_one(&mut *conn)
    .await?;
    let stored = StorageUsed {
        bytes: now.bytes,
        files: now.files,
    };
    let size = size as i64;
    Ok(stored.leave_room(quota, size)
        || stored
            .without(&leaving(conn, account).await?)
            .leave_room(quota, size))
}

async fn readable(state: &AppState, viewer: &MaybeViewer, id: Id) -> Result<MediaRow> {
    let row = load_row(state, id)
        .await?
        .ok_or(Error::not_found("media"))?;
    match row.content_id {
        None if viewer.account_id() == Some(row.account_id) => Ok(row),
        None => Err(Error::not_found("media")),
        Some(content) => {
            let ctx = ViewerCtx::load(state, viewer).await?;
            una_content::visible(state, &ctx, Id::from_raw(content)).await?;
            Ok(row)
        }
    }
}

/// An upload, with fresh signed URLs. Visible to its uploader until it's
/// attached, then to whoever may see the content it's attached to.
#[utoipa::path(
    get, path = "/media/{id}", tag = "media", operation_id = "getMedia", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, body = Media), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_media(
    State(state): State<AppState>,
    Ext(storage): Ext<Storage>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Media>> {
    let row = readable(&state, &viewer, id).await?;
    Ok(Json(to_media(&storage, row)))
}

/// Deletes one of your uploads that nothing uses.
///
/// One attached to an item, or in use as an avatar, a cover, one of the
/// site's images or a message's file, is `404`.
#[utoipa::path(delete, path = "/media/{id}", tag = "media", operation_id = "deleteMedia", params(("id" = Id, Path)), responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")))]
async fn delete_media(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db().rw().begin().await?;
    // Locked first, in a statement of its own, so the check below sees what
    // was taking the upload up at the same moment.
    sqlx::query!(
        "SELECT id FROM media WHERE id = $1 AND account_id = $2 FOR UPDATE",
        id.get(),
        viewer.account_id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("media"))?;
    // Claimed before its files go, as `PruneUploads` does, which finishes
    // what storage refuses here. One that doesn't expire is in use, perhaps
    // by a module `media_held` doesn't know.
    let claimed = sqlx::query!(
        "UPDATE media SET state = 'failed', expires_at = now()
         WHERE id = $1 AND content_id IS NULL AND expires_at IS NOT NULL AND NOT media_held(id)
         RETURNING storage_key, variants",
        id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("media"))?;
    tx.commit().await?;
    crate::process::delete_claimed(&state, id, &claimed.storage_key, &claimed.variants).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Signed {
    #[serde(rename = "type")]
    #[param(rename = "type")]
    pub mime: String,
    pub disposition: String,
    pub expires: i64,
    pub signature: String,
    /// A download's file name.
    pub name: Option<String>,
}

/// Serves a stored file from a signed URL returned by another endpoint.
#[utoipa::path(
    get, path = "/files/m/{media}/{name}", tag = "media", operation_id = "getFile", security((), ("session" = []), ("bearer" = [])),
    params(("media" = Id, Path), ("name" = String, Path), Signed),
    responses((status = 200, description = "The file."), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn file(
    Ext(storage): Ext<Storage>,
    Path((media, name)): Path<(Id, String)>,
    Query(signed): Query<Signed>,
) -> ApiResult<Response> {
    let key = format!("m/{media}/{name}");
    let inline = signed.disposition == "inline";
    if !(inline || signed.disposition == "attachment") || !storage.verify(&signed, &key) {
        return Err(Error::not_found("file").into());
    }
    let object = storage
        .store
        .get(&StorePath::from(key.as_str()))
        .await
        .map_err(|_| Error::not_found("file"))?;
    let length = object.meta.size;
    let stream = object.into_stream().map_err(std::io::Error::other);
    let remaining =
        (signed.expires - Utc::now().timestamp()).clamp(0, storage.url_ttl().as_secs() as i64);
    // Only types we classified are sent as such; signing already fixed the type.
    let content_type = if classify(&signed.mime).is_some() || signed.mime.starts_with("image/") {
        signed.mime.as_str()
    } else {
        "application/octet-stream"
    };
    let disposition = if inline {
        "inline".to_owned()
    } else {
        let file = signed.name.as_deref().unwrap_or(name.as_str());
        let ascii: String = file
            .chars()
            .map(|c| {
                if c.is_ascii_graphic() || c == ' ' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        format!(
            "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
            percent_encode(file)
        )
    };
    Ok((
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (header::CONTENT_LENGTH, length.to_string()),
            (header::CONTENT_DISPOSITION, disposition),
            (
                header::CACHE_CONTROL,
                format!("private, max-age={remaining}"),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_owned(),
            ),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}
