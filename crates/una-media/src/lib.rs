//! Uploads and files.
//!
//! - The type of an upload is sniffed from its bytes; the client's name and
//!   type are never trusted. SVG and other active formats are served as
//!   downloads only.
//! - Images are decoded with dimension and memory limits, turned upright as
//!   their EXIF says, then re-encoded into variants, which drops EXIF and
//!   other metadata. Videos get an MP4 copy and a poster from ffmpeg in the
//!   worker.
//! - Files are served through short-lived signed URLs, so serving needs no
//!   database work and a URL can't be widened to another file.
//! - Avatars, covers and the site's images are public at a stable address,
//!   which sends their copies only, never the upload with its metadata. A
//!   page's cover is there too, for whoever may open the page.
//! - An upload belongs to its uploader until a module attaches it to
//!   content. From then on it's visible exactly when that content is.
//!   Unattached uploads expire.

mod api;
mod branding;
pub mod events;
mod export;
mod process;
mod profile_images;
mod stand_in;
mod video;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use object_store::aws::AmazonS3Builder;
use object_store::local::LocalFileSystem;
use object_store::path::Path as StorePath;
use object_store::{ObjectStore, ObjectStoreExt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use subtle::ConstantTimeEq;
use una_core::{Error, FieldError, Id, Result};
use una_kernel::http::percent_encode;
use una_kernel::{
    AppState, Envelope, Manifest, Module, PermissionSpec, Quota, Registrar, SettingsGroup, roles,
};
use utoipa::ToSchema;

pub use api::Media;
pub use branding::{Branding, BrandingSettings, Slot as BrandingSlot};
pub use process::thumbnail;
pub use profile_images::{PageCovers, claim_picture};

pub const UPLOAD: &str = "media.upload";

pub struct MediaModule;

impl Module for MediaModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "media",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["identity", "content"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_mail::Branding>();
        r.settings::<MediaSettings>();
        // The words of the media and branding settings in Studio.
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        r.config::<MediaConfig>("media");
        r.extension(|state: AppState| async move { Storage::new(&state) });
        r.extension(|state: AppState| async move {
            Ok(ContentMedia(una_kernel::IdCache::new(
                "media.items",
                state.config().cache.items(),
            )))
        });
        r.on_change_detail(
            MEDIA_CHANGED,
            |state: AppState, id: Option<String>| async move {
                if let Some(media) = state.try_ext::<ContentMedia>() {
                    media.0.changed(id.as_deref());
                }
                Ok(())
            },
        );
        r.permission(PermissionSpec {
            key: UPLOAD,
            description: "Upload files.",
            granted_to: roles::PARTICIPANTS,
            quota: Some(Quota {
                count: 300,
                period_secs: 3_600,
            }),
            sensitive: false,
        });
        r.job::<process::ProcessImage>();
        r.job::<video::ProcessVideo>();
        r.job::<process::PruneUploads>();
        r.cron(
            "media.prune_uploads",
            "0 */15 * * * *",
            process::PruneUploads,
        );
        r.on(
            "forget_profile",
            |state: AppState, e: Envelope<una_identity::events::ProfileDeleted>| async move {
                profile_images::forget(&state, e.event.profile_id).await?;
                Ok(())
            },
        );
        r.settings::<BrandingSettings>();
        r.install(|state: AppState| async move {
            state
                .ext::<una_acl::Acl>()
                .switched(UPLOAD, una_acl::Switch::Uploads);
            state
                .ext::<una_mail::Branding>()
                .install(std::sync::Arc::new(branding::EmailBrand));
            state
                .ext::<una_identity::export::ExportSources>()
                .install(std::sync::Arc::new(export::MediaExport))?;
            Ok(())
        });
        r.routes(
            api::routes()
                .merge(profile_images::routes())
                .merge(branding::routes()),
        );
    }
}

/// The `[media]` configuration section.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaConfig {
    /// `local` or `s3` (any S3-compatible service).
    pub backend: String,
    pub local_path: String,
    pub s3_bucket: Option<String>,
    /// For S3-compatible services other than AWS.
    pub s3_endpoint: Option<String>,
    pub s3_region: Option<String>,
    /// Upper bound on any upload request, in megabytes.
    pub max_upload_mb: u64,
    /// How long signed file URLs stay valid.
    pub url_ttl_secs: u64,
    /// Make an MP4 copy and a poster of every video. Off, or without
    /// ffmpeg, videos are served as uploaded.
    pub transcode_videos: bool,
    pub ffmpeg: String,
    pub ffprobe: String,
    /// The tallest MP4 copy made, in lines.
    pub video_max_height: u32,
    /// Longer transcodes fail.
    pub video_timeout_secs: u64,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            backend: "local".into(),
            local_path: "data/media".into(),
            s3_bucket: None,
            s3_endpoint: None,
            s3_region: None,
            max_upload_mb: 200,
            url_ttl_secs: 3_600,
            transcode_videos: true,
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            video_max_height: 720,
            video_timeout_secs: 1_800,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct MediaSettings {
    pub max_image_mb: u32,
    pub max_video_mb: u32,
    pub max_audio_mb: u32,
    pub max_file_mb: u32,
    /// Hours an unattached upload is kept.
    pub unattached_hours: u32,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            max_image_mb: 20,
            max_video_mb: 200,
            max_audio_mb: 50,
            max_file_mb: 50,
            unattached_hours: 24,
        }
    }
}

impl SettingsGroup for MediaSettings {
    const KEY: &'static str = "media";

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let limits = [
            ("max_image_mb", self.max_image_mb),
            ("max_video_mb", self.max_video_mb),
            ("max_audio_mb", self.max_audio_mb),
            ("max_file_mb", self.max_file_mb),
        ];
        let mut errors: Vec<FieldError> = limits
            .into_iter()
            .filter(|(_, mb)| !(1..=2_048).contains(mb))
            .map(|(field, _)| FieldError::new(field, "out_of_range", "Must be 1 to 2048."))
            .collect();
        if !(1..=720).contains(&self.unattached_hours) {
            errors.push(FieldError::new(
                "unattached_hours",
                "out_of_range",
                "Must be 1 to 720.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "media_kind", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "media_state", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum MediaState {
    Processing,
    Ready,
    Failed,
}

/// Classifies sniffed bytes. Anything not listed is refused.
pub(crate) fn classify(mime: &str) -> Option<MediaKind> {
    Some(match mime {
        "image/jpeg" | "image/png" | "image/gif" | "image/webp" => MediaKind::Image,
        "video/mp4" | "video/webm" | "video/quicktime" => MediaKind::Video,
        "audio/mpeg" | "audio/ogg" | "audio/x-wav" | "audio/wav" | "audio/m4a" | "audio/x-flac"
        | "audio/aac" => MediaKind::Audio,
        "application/pdf"
        | "application/zip"
        | "application/gzip"
        | "application/epub+zip"
        | "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        | "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        | "application/vnd.openxmlformats-officedocument.presentationml.presentation"
        | "application/vnd.oasis.opendocument.text"
        | "application/vnd.oasis.opendocument.spreadsheet" => MediaKind::File,
        _ => return None,
    })
}

/// Object storage plus the key that signs file URLs.
pub struct Storage {
    pub(crate) store: Arc<dyn ObjectStore>,
    signing_key: [u8; 32],
    pub(crate) config: MediaConfig,
    public_url: String,
}

impl Storage {
    fn new(state: &AppState) -> anyhow::Result<Self> {
        let config: MediaConfig = state.config().section("media")?;
        let store: Arc<dyn ObjectStore> = match config.backend.as_str() {
            "local" => {
                std::fs::create_dir_all(&config.local_path)
                    .with_context(|| format!("creating {}", config.local_path))?;
                Arc::new(LocalFileSystem::new_with_prefix(&config.local_path)?)
            }
            "s3" => {
                let mut builder = AmazonS3Builder::from_env().with_bucket_name(
                    config
                        .s3_bucket
                        .clone()
                        .context("media.s3_bucket is required")?,
                );
                if let Some(endpoint) = &config.s3_endpoint {
                    builder = builder.with_endpoint(endpoint);
                }
                if let Some(region) = &config.s3_region {
                    builder = builder.with_region(region);
                }
                Arc::new(builder.build()?)
            }
            other => anyhow::bail!("unknown media.backend `{other}`"),
        };
        let mut hasher = Sha256::new();
        hasher.update(b"una.media.v1\0");
        hasher.update(state.config().secret_key.as_bytes());
        Ok(Self {
            store,
            signing_key: hasher.finalize().into(),
            public_url: state
                .config()
                .http
                .public_url
                .trim_end_matches('/')
                .to_owned(),
            config,
        })
    }

    /// An absolute, expiring URL for one stored object; with `download`, it
    /// is sent as an attachment under that file name.
    pub fn signed_url(&self, key: &str, mime: &str, download: Option<&str>) -> String {
        let expires = Utc::now().timestamp() + self.config.url_ttl_secs as i64;
        let disposition = if download.is_some() {
            "attachment"
        } else {
            "inline"
        };
        let name = download.map(download_name).unwrap_or_default();
        let signature = self.sign(key, mime, disposition, expires, &name);
        let mut url = format!(
            "{}/api/v1/files/{key}?type={}&disposition={disposition}&expires={expires}&signature={signature}",
            self.public_url,
            mime.replace('/', "%2F").replace('+', "%2B"),
        );
        if !name.is_empty() {
            url.push_str("&name=");
            url.push_str(&percent_encode(&name));
        }
        url
    }

    pub(crate) fn verify(&self, signed: &api::Signed, key: &str) -> bool {
        if signed.expires < Utc::now().timestamp() {
            return false;
        }
        let name = signed.name.as_deref().unwrap_or_default();
        self.sign(key, &signed.mime, &signed.disposition, signed.expires, name)
            .as_bytes()
            .ct_eq(signed.signature.as_bytes())
            .into()
    }

    fn sign(&self, key: &str, mime: &str, disposition: &str, expires: i64, name: &str) -> String {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&self.signing_key)
            .unwrap_or_else(|_| unreachable!());
        mac.update(format!("{key}\n{mime}\n{disposition}\n{expires}\n{name}").as_bytes());
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    }

    /// The object store itself, for a module that keeps files of its own
    /// beside media's (a member's data export, under `exports/`).
    pub fn objects(&self) -> &Arc<dyn ObjectStore> {
        &self.store
    }

    pub(crate) fn url_ttl(&self) -> Duration {
        Duration::from_secs(self.config.url_ttl_secs)
    }
}

/// A download's file name: the uploaded name without path, quotes or
/// control characters, or `download` when nothing is left.
fn download_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | '\\' | '/' | ';'))
        .take(200)
        .collect();
    let clean = clean.trim().trim_start_matches('.').to_owned();
    if clean.is_empty() {
        "download".to_owned()
    } else {
        clean
    }
}

/// Attaches the account's unattached uploads to `content_id`, in order.
/// Fails without changes if any id isn't such an upload, or is one that
/// expired: its files may be going.
pub async fn attach(
    conn: &mut PgConnection,
    account_id: Id,
    content_id: Id,
    media_ids: &[Id],
) -> Result<()> {
    if media_ids.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = media_ids.iter().map(|id| id.get()).collect();
    let attached = sqlx::query!(
        "UPDATE media SET content_id = $1, expires_at = NULL, position = array_position($3::bigint[], id) - 1
         WHERE id = ANY($3) AND account_id = $2 AND content_id IS NULL AND state <> 'failed'
           AND (expires_at IS NULL OR expires_at > now())",
        content_id.get(),
        account_id.get(),
        &ids,
    )
    .execute(conn)
    .await?;
    if attached.rows_affected() as usize != media_ids.len() {
        return Err(Error::invalid(
            "media",
            "unknown_media",
            "One of the uploads doesn't exist or is already used.",
        ));
    }
    Ok(())
}

/// Media attached to each of `content_ids`, in order. The caller has
/// already checked that the viewer may see those items.
pub async fn for_content(state: &AppState, content_ids: &[Id]) -> Result<HashMap<Id, Vec<Media>>> {
    Ok(stored_for_content(state, content_ids)
        .await?
        .into_iter()
        .map(|(id, media)| (id, sign(state, media)))
        .collect())
}

/// An item's media as kept in prebuilt documents: everything but the
/// URLs, which [`sign`] adds as the media is sent.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StoredMedia(api::MediaRow);

/// The media of each of `content_ids` that has any, in order, unsigned.
/// A write answers with what it saved, which the in-memory copies learn of
/// only a moment later, so it reads past them.
pub async fn stored_for_content(
    state: &AppState,
    content_ids: &[Id],
) -> Result<HashMap<Id, Vec<StoredMedia>>> {
    if state.reads_primary() {
        return load_stored_for_content(state, content_ids).await;
    }
    let rows = state
        .ext::<ContentMedia>()
        .0
        .get_or_load(content_ids, Some(Vec::new()), |missing| async move {
            let ids: Vec<i64> = missing.iter().map(|id| id.get()).collect();
            let mut grouped: HashMap<Id, Vec<api::MediaRow>> = HashMap::new();
            for row in api::load_rows_for_content(state, &ids).await? {
                if let Some(content_id) = row.content_id {
                    grouped
                        .entry(Id::from_raw(content_id))
                        .or_default()
                        .push(row);
                }
            }
            Ok::<_, una_core::Error>(grouped)
        })
        .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(id, rows)| (id, rows.into_iter().map(StoredMedia).collect()))
        .collect())
}

/// Like [`stored_for_content`], read from the primary without the
/// in-memory copies, for building what's kept elsewhere.
pub async fn load_stored_for_content(
    state: &AppState,
    content_ids: &[Id],
) -> Result<HashMap<Id, Vec<StoredMedia>>> {
    if content_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids: Vec<i64> = content_ids.iter().map(|id| id.get()).collect();
    let mut grouped: HashMap<Id, Vec<StoredMedia>> = HashMap::new();
    for row in api::load_rows_for_content(state, &ids).await? {
        if let Some(content_id) = row.content_id {
            grouped
                .entry(Id::from_raw(content_id))
                .or_default()
                .push(StoredMedia(row));
        }
    }
    Ok(grouped)
}

/// Media with freshly signed URLs. URLs are signed as they're sent, so a
/// kept row never carries an expired one.
pub fn sign(state: &AppState, media: impl IntoIterator<Item = StoredMedia>) -> Vec<Media> {
    let storage = state.ext::<Storage>();
    media
        .into_iter()
        .map(|m| api::to_media(&storage, m.0))
        .collect()
}

/// The change topic whose detail is an item whose media changed.
pub const MEDIA_CHANGED: &str = "media.content";

/// Items' media rows, kept for `[cache] items_seconds`.
pub(crate) struct ContentMedia(una_kernel::IdCache<Vec<api::MediaRow>>);

/// Makes `media_ids`, in order, the attachments of `content_id`: uploads no
/// longer listed are detached and expire, unless something else still shows
/// them (the `media_orphaned` trigger asks); new ones must be the account's
/// own unattached uploads.
pub async fn replace_attachments(
    conn: &mut PgConnection,
    account_id: Id,
    content_id: Id,
    media_ids: &[Id],
) -> Result<()> {
    let keep: Vec<i64> = media_ids.iter().map(|id| id.get()).collect();
    sqlx::query!(
        "UPDATE media SET content_id = NULL, expires_at = now() + interval '1 hour'
         WHERE content_id = $1 AND NOT (id = ANY($2))",
        content_id.get(),
        &keep,
    )
    .execute(&mut *conn)
    .await?;
    let attached: Vec<i64> = sqlx::query_scalar!(
        "SELECT id FROM media WHERE content_id = $1",
        content_id.get()
    )
    .fetch_all(&mut *conn)
    .await?;
    let new: Vec<Id> = media_ids
        .iter()
        .copied()
        .filter(|id| !attached.contains(&id.get()))
        .collect();
    attach(&mut *conn, account_id, content_id, &new).await?;
    sqlx::query!(
        "UPDATE media SET position = array_position($2::bigint[], id) - 1 WHERE content_id = $1",
        content_id.get(),
        &keep,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// An item's cover and its other uploads as one list of attachments: the
/// cover first, without repeats.
pub fn with_cover(cover: Option<Id>, media: &[Id]) -> Vec<Id> {
    let mut all: Vec<Id> = cover.into_iter().collect();
    for id in media {
        if !all.contains(id) {
            all.push(*id);
        }
    }
    all
}

/// Fails with `too_many` when an item would have more than `max`
/// attachments.
pub fn check_count(count: usize, max: u32) -> Result<()> {
    if count > max as usize {
        return Err(Error::invalid(
            "media_ids",
            "too_many",
            format!("Attach at most {max}."),
        ));
    }
    Ok(())
}

/// Attaches a new item's uploads (`media`, as [`with_cover`] lists them),
/// its cover among them: an image, refused otherwise.
pub async fn attach_with_cover(
    conn: &mut PgConnection,
    account_id: Id,
    content_id: Id,
    cover: Option<Id>,
    media: &[Id],
) -> Result<()> {
    attach(&mut *conn, account_id, content_id, media).await?;
    check_cover(conn, cover).await
}

/// Refuses a cover that isn't an image. Asked once it's attached, so that
/// nothing is said of an upload that isn't the account's own.
async fn check_cover(conn: &mut PgConnection, cover: Option<Id>) -> Result<()> {
    let Some(cover) = cover else {
        return Ok(());
    };
    let image = sqlx::query_scalar!(
        r#"SELECT kind::text = 'image' AS "image!" FROM media WHERE id = $1"#,
        cover.get(),
    )
    .fetch_one(conn)
    .await?;
    if !image {
        return Err(Error::invalid(
            "cover_media_id",
            "not_an_image",
            "Upload an image.",
        ));
    }
    Ok(())
}

/// Applies an edit to an item's cover and attachments. A new list (`media`)
/// replaces the old one, with `cover` first. A new cover alone, or none any
/// more, takes the place of the `previous` one, which leaves the item, and
/// the other attachments stay. Either way the item keeps at most `max`, and
/// a new cover is an image.
pub async fn change_attachments(
    conn: &mut PgConnection,
    account_id: Id,
    content_id: Id,
    cover: Option<Id>,
    previous: Option<Id>,
    media: Option<&[Id]>,
    max: u32,
) -> Result<()> {
    let changed = cover != previous;
    let all = match media {
        Some(media) => with_cover(cover, media),
        None if changed => {
            let mut keep: Vec<Id> = sqlx::query_scalar!(
                r#"SELECT id AS "id: Id" FROM media WHERE content_id = $1 ORDER BY position"#,
                content_id.get()
            )
            .fetch_all(&mut *conn)
            .await?;
            keep.retain(|id| Some(*id) != previous);
            with_cover(cover, &keep)
        }
        None => return Ok(()),
    };
    check_count(all.len(), max)?;
    replace_attachments(&mut *conn, account_id, content_id, &all).await?;
    if changed {
        check_cover(conn, cover).await?;
    }
    Ok(())
}

/// An item's attachments as its cover and the rest.
pub fn split_cover(attached: Vec<Media>, cover: Option<Id>) -> (Option<Media>, Vec<Media>) {
    let Some(cover) = cover else {
        return (None, attached);
    };
    let (covers, rest): (Vec<Media>, Vec<Media>) =
        attached.into_iter().partition(|m| m.id == cover);
    (covers.into_iter().next(), rest)
}

/// Keeps the account's own unattached uploads for something other than
/// content, such as a message: they stop expiring. Fails without changes if
/// any id isn't such an upload, or something keeps it already. The caller
/// records what they belong to, serves them with [`stored_by_ids`] and lets
/// them go with [`release_pictures`].
pub async fn claim(conn: &mut PgConnection, account_id: Id, media_ids: &[Id]) -> Result<()> {
    if media_ids.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = media_ids.iter().map(|id| id.get()).collect();
    let claimed = sqlx::query!(
        "UPDATE media SET expires_at = NULL
         WHERE id = ANY($2) AND account_id = $1 AND content_id IS NULL AND expires_at IS NOT NULL
           AND state <> 'failed'",
        account_id.get(),
        &ids,
    )
    .execute(conn)
    .await?;
    if claimed.rows_affected() as usize != media_ids.len() {
        return Err(Error::invalid(
            "media_ids",
            "unknown_media",
            "One of the uploads doesn't exist or is already used.",
        ));
    }
    Ok(())
}

/// Lets go of uploads something kept by id and no longer does (a profile's
/// avatar and cover, replaced or deleted with it, a message's files): each
/// expires like any unattached upload, unless something else still holds it.
/// One upload may be several things' picture or file, and expiring removes it
/// from all of them. Call it after the change that stops naming them, in its
/// transaction: what still names an upload holds it (`media_held` in the
/// database, which the triggers on `media` and `message_media` ask too).
pub async fn release_pictures(conn: &mut PgConnection, media_ids: &[Id]) -> Result<()> {
    if media_ids.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = media_ids.iter().map(|id| id.get()).collect();
    // Taken first, in a statement of its own, so the check below sees what
    // others letting go of the same upload, or taking it up, committed. Two
    // profiles that share a picture and go at once would otherwise each see
    // the other still holding it, and neither would let it go.
    sqlx::query_scalar!(
        "SELECT id FROM media WHERE id = ANY($1) ORDER BY id FOR UPDATE",
        &ids,
    )
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE media m SET expires_at = now() + interval '1 hour'
         WHERE m.id = ANY($1) AND m.content_id IS NULL AND m.expires_at IS NULL
           AND NOT media_held(m.id)",
        &ids,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Uploads by id, unsigned, read from the primary. The caller has already
/// checked that the viewer may see them.
pub async fn stored_by_ids(state: &AppState, media_ids: &[Id]) -> Result<HashMap<Id, StoredMedia>> {
    if media_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids: Vec<i64> = media_ids.iter().map(|id| id.get()).collect();
    Ok(api::load_rows_by_ids(state, &ids)
        .await?
        .into_iter()
        .map(|row| (row.id, StoredMedia(row)))
        .collect())
}

/// What an upload of `bytes` would be: its kind and sniffed type, or
/// `None` when uploads don't accept it.
pub fn sniff(bytes: &[u8]) -> Option<(MediaKind, &'static str)> {
    let mime = infer::get(bytes)?.mime_type();
    Some((classify(mime)?, mime))
}

/// A file brought over from another site by the importer, already
/// belonging to an item, or to a profile as its picture.
pub struct ImportedFile<'a> {
    pub id: Id,
    pub account_id: Id,
    pub owner_id: Id,
    pub original_name: &'a str,
    /// The item it is attached to. `None` for a profile's avatar or cover,
    /// which the caller sets on the profile in the same transaction: such
    /// a file is kept, as one a profile claimed is.
    pub content_id: Option<Id>,
    pub position: i16,
    pub created_at: Option<chrono::DateTime<Utc>>,
}

/// An imported file's bytes in the store, before its row is written.
pub struct ImportedObject {
    pub kind: MediaKind,
    mime: &'static str,
    size: i64,
    key: String,
}

/// Puts an imported file's bytes in the store, under the key its id gives
/// it, without a transaction: the row is written afterwards with
/// [`record_imported`]. The type is sniffed like an upload's; `None` when
/// it isn't one uploads accept, and nothing is stored. An object whose row
/// is never written (the run failed in between) is overwritten by the next
/// run, which derives the same id.
pub async fn store_imported(
    state: &AppState,
    id: Id,
    bytes: Vec<u8>,
) -> Result<Option<ImportedObject>> {
    let Some((kind, mime)) = sniff(&bytes) else {
        return Ok(None);
    };
    let key = storage_key(id);
    let size = bytes.len() as i64;
    put_object(state, &key, bytes).await?;
    Ok(Some(ImportedObject {
        kind,
        mime,
        size,
        key,
    }))
}

/// Writes the row of a file stored with [`store_imported`] and queues its
/// processing, in the importer's transaction.
pub async fn record_imported(
    conn: &mut PgConnection,
    state: &AppState,
    file: &ImportedFile<'_>,
    object: &ImportedObject,
) -> Result<()> {
    let name = file_name(file.original_name);
    record(
        conn,
        state,
        &NewMedia {
            id: file.id,
            account_id: file.account_id,
            owner_id: file.owner_id,
            kind: object.kind,
            mime: object.mime,
            size: object.size,
            original_name: &name,
            storage_key: &object.key,
            content_id: file.content_id,
            position: file.position,
            created_at: file.created_at,
            expires_in_hours: None,
        },
    )
    .await
}

/// Writes the rows of several files stored with [`store_imported`] and
/// queues their processing, in the importer's transaction: one statement
/// for the rows and one for the jobs, however many files. A file whose row
/// exists already is left as it is, and isn't processed again.
pub async fn record_imported_all(
    conn: &mut PgConnection,
    state: &AppState,
    files: &[(ImportedFile<'_>, &ImportedObject)],
) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = files.iter().map(|(f, _)| f.id.get()).collect();
    let accounts: Vec<i64> = files.iter().map(|(f, _)| f.account_id.get()).collect();
    let owners: Vec<i64> = files.iter().map(|(f, _)| f.owner_id.get()).collect();
    let kinds: Vec<MediaKind> = files.iter().map(|(_, o)| o.kind).collect();
    let mimes: Vec<String> = files.iter().map(|(_, o)| o.mime.to_owned()).collect();
    let sizes: Vec<i64> = files.iter().map(|(_, o)| o.size).collect();
    let names: Vec<String> = files
        .iter()
        .map(|(f, _)| file_name(f.original_name))
        .collect();
    let keys: Vec<String> = files.iter().map(|(_, o)| o.key.clone()).collect();
    let states: Vec<MediaState> = files
        .iter()
        .map(|(_, o)| {
            if matches!(o.kind, MediaKind::Image | MediaKind::Video) {
                MediaState::Processing
            } else {
                MediaState::Ready
            }
        })
        .collect();
    let contents: Vec<Option<i64>> = files
        .iter()
        .map(|(f, _)| f.content_id.map(Id::get))
        .collect();
    let positions: Vec<i16> = files.iter().map(|(f, _)| f.position).collect();
    let created: Vec<Option<chrono::DateTime<Utc>>> =
        files.iter().map(|(f, _)| f.created_at).collect();
    let written: std::collections::HashSet<Id> = sqlx::query_scalar!(
        r#"INSERT INTO media (id, account_id, owner_id, kind, mime, size, original_name, storage_key, state,
                            content_id, position, created_at)
         SELECT u.id, u.account, u.owner, u.kind, u.mime, u.size, u.name, u.key, u.state, u.content,
                u.position, COALESCE(u.created, now())
         FROM UNNEST($1::bigint[], $2::bigint[], $3::bigint[], $4::media_kind[], $5::text[], $6::bigint[],
                     $7::text[], $8::text[], $9::media_state[], $10::bigint[], $11::smallint[],
                     $12::timestamptz[])
             AS u (id, account, owner, kind, mime, size, name, key, state, content, position, created)
         ON CONFLICT (id) DO NOTHING
         RETURNING id AS "id: Id""#,
        &ids,
        &accounts,
        &owners,
        &kinds as &[MediaKind],
        &mimes,
        &sizes,
        &names,
        &keys,
        &states as &[MediaState],
        &contents as &[Option<i64>],
        &positions,
        &created as &[Option<chrono::DateTime<Utc>>],
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect();
    let mut jobs = Vec::new();
    for (file, object) in files.iter().filter(|(f, _)| written.contains(&f.id)) {
        match object.kind {
            MediaKind::Image => jobs.push(una_kernel::Enqueue::new(&process::ProcessImage {
                media_id: file.id,
            })?),
            MediaKind::Video => jobs.push(una_kernel::Enqueue::new(&video::ProcessVideo {
                media_id: file.id,
            })?),
            MediaKind::Audio | MediaKind::File => {}
        }
    }
    una_kernel::Enqueue::send_all(jobs, conn, state.ids()).await?;
    Ok(())
}

/// A file's name as an imported file's row keeps it.
pub fn imported_name(name: &str) -> String {
    file_name(name)
}

/// Stores an imported file and queues its processing, in the importer's
/// transaction, unless it was imported before (the stored copy is kept).
/// The type is sniffed like an upload's; `None` when it isn't one uploads
/// accept, and nothing is stored.
pub async fn import_file(
    conn: &mut PgConnection,
    state: &AppState,
    file: &ImportedFile<'_>,
    bytes: Vec<u8>,
) -> Result<Option<MediaKind>> {
    let existing = sqlx::query_scalar!(
        r#"UPDATE media SET content_id = $2, position = $3 WHERE id = $1 RETURNING kind AS "kind: MediaKind""#,
        file.id.get(),
        file.content_id.map(Id::get),
        file.position,
    )
    .fetch_optional(&mut *conn)
    .await?;
    if existing.is_some() {
        return Ok(existing);
    }
    let Some(object) = store_imported(state, file.id, bytes).await? else {
        return Ok(None);
    };
    record_imported(conn, state, file, &object).await?;
    Ok(Some(object.kind))
}

/// Where a media item's original is stored.
pub(crate) fn storage_key(id: Id) -> String {
    format!("m/{id}/original")
}

/// A file name as uploaded, without any path, control characters or more
/// than 255 characters.
pub(crate) fn file_name(name: &str) -> String {
    name.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(255)
        .collect()
}

/// A media row for a file already stored at `storage_key`.
pub(crate) struct NewMedia<'a> {
    pub id: Id,
    pub account_id: Id,
    pub owner_id: Id,
    pub kind: MediaKind,
    pub mime: &'a str,
    pub size: i64,
    pub original_name: &'a str,
    pub storage_key: &'a str,
    /// The item it belongs to; `None` for an upload not attached yet.
    pub content_id: Option<Id>,
    pub position: i16,
    pub created_at: Option<chrono::DateTime<Utc>>,
    /// How long an unattached upload is kept.
    pub expires_in_hours: Option<i32>,
}

/// Writes the media row and queues the processing its kind needs, in the
/// caller's transaction.
pub(crate) async fn record(
    conn: &mut PgConnection,
    state: &AppState,
    media: &NewMedia<'_>,
) -> Result<()> {
    let processing = matches!(media.kind, MediaKind::Image | MediaKind::Video);
    sqlx::query!(
        "INSERT INTO media (id, account_id, owner_id, kind, mime, size, original_name, storage_key, state,
                            content_id, position, created_at, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, COALESCE($12, now()),
                 now() + make_interval(hours => $13))",
        media.id.get(),
        media.account_id.get(),
        media.owner_id.get(),
        media.kind as MediaKind,
        media.mime,
        media.size,
        media.original_name,
        media.storage_key,
        if processing { MediaState::Processing } else { MediaState::Ready } as MediaState,
        media.content_id.map(Id::get),
        media.position,
        media.created_at,
        media.expires_in_hours,
    )
    .execute(&mut *conn)
    .await?;
    let job = match media.kind {
        MediaKind::Image => Some(una_kernel::Enqueue::new(&process::ProcessImage {
            media_id: media.id,
        })?),
        MediaKind::Video => Some(una_kernel::Enqueue::new(&video::ProcessVideo {
            media_id: media.id,
        })?),
        MediaKind::Audio | MediaKind::File => None,
    };
    if let Some(job) = job {
        job.send(&mut *conn, state.ids()).await?;
    }
    Ok(())
}

/// Stores an object that isn't an upload (a link preview's image), under a
/// key the caller owns.
pub async fn put_object(state: &AppState, key: &str, bytes: Vec<u8>) -> Result<()> {
    state
        .ext::<Storage>()
        .store
        .put(&StorePath::from(key), bytes.into())
        .await
        .map_err(|e| Error::Internal(anyhow::anyhow!(e)))?;
    Ok(())
}

/// Deletes an object stored with [`put_object`]; a missing one is fine.
pub async fn delete_object(state: &AppState, key: &str) {
    if let Err(e) = process::remove(&state.ext::<Storage>(), key).await {
        tracing::warn!(key, error = %e, "failed to delete a stored object");
    }
}

/// Serves a stored image publicly, cached for `cache_secs`.
pub async fn serve_image(
    state: &AppState,
    key: &str,
    mime: &str,
    cache_secs: u32,
) -> Result<axum::response::Response> {
    use axum::response::IntoResponse;
    use futures::TryStreamExt;
    if !mime.starts_with("image/") || mime == "image/svg+xml" {
        return Err(Error::not_found("image"));
    }
    let object = state
        .ext::<Storage>()
        .store
        .get(&StorePath::from(key))
        .await
        .map_err(|_| Error::not_found("image"))?;
    let length = object.meta.size;
    let stream = object.into_stream().map_err(std::io::Error::other);
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, mime.to_owned()),
            (axum::http::header::CONTENT_LENGTH, length.to_string()),
            (
                axum::http::header::CACHE_CONTROL,
                format!("public, max-age={cache_secs}"),
            ),
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_owned(),
            ),
            (
                axum::http::header::X_CONTENT_TYPE_OPTIONS,
                "nosniff".to_owned(),
            ),
        ],
        axum::body::Body::from_stream(stream),
    )
        .into_response())
}
