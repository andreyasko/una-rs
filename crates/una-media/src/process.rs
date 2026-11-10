//! Background work: image variants and expired uploads.

use std::collections::BTreeMap;
use std::io::Cursor;

use anyhow::Context;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use object_store::ObjectStoreExt;
use object_store::path::Path as StorePath;
use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::{AppState, Job};

use crate::api::StoredVariant;
use crate::{MediaState, Storage};

const VARIANTS: &[(&str, u32)] = &[("thumb", 320), ("medium", 1_280), ("large", 2_560)];
const MAX_DIMENSION: u32 = 20_000;
const MAX_DECODE_BYTES: u64 = 512 * 1024 * 1024;
const JPEG_QUALITY: u8 = 82;

/// Decodes an uploaded image and stores resized variants.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ProcessImage {
    pub(crate) media_id: Id,
}

impl Job for ProcessImage {
    const KIND: &'static str = "media.process_image";
    const MAX_ATTEMPTS: i32 = 3;
    const HEAVY: bool = true;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let Some(row) = sqlx::query!(
            r#"SELECT storage_key, state AS "state: MediaState" FROM media WHERE id = $1"#,
            self.media_id.get(),
        )
        .fetch_optional(state.db().rw())
        .await?
        else {
            return Ok(());
        };
        if row.state != MediaState::Processing {
            return Ok(());
        }
        let storage = state.ext::<Storage>();
        let original = storage
            .store
            .get(&StorePath::from(row.storage_key.as_str()))
            .await?
            .bytes()
            .await?;

        let decoded = tokio::task::spawn_blocking(move || render(&original))
            .await
            .context("image task failed")?;
        let (width, height, rendered) = match decoded {
            Ok(result) => result,
            Err(e) => {
                tracing::warn!(media = %self.media_id, error = format!("{e:#}"), "image couldn't be processed");
                sqlx::query!(
                    "UPDATE media SET state = 'failed' WHERE id = $1",
                    self.media_id.get()
                )
                .execute(state.db().rw())
                .await?;
                return Ok(());
            }
        };

        let mut variants = BTreeMap::new();
        for (name, bytes, mime, w, h) in rendered {
            let extension = if mime == "image/png" { "png" } else { "jpg" };
            let key = format!("m/{}/{name}.{extension}", self.media_id);
            storage
                .store
                .put(&StorePath::from(key.as_str()), bytes.into())
                .await?;
            variants.insert(
                name,
                StoredVariant {
                    key,
                    mime: mime.to_owned(),
                    width: w,
                    height: h,
                },
            );
        }
        sqlx::query!(
            "UPDATE media SET state = 'ready', width = $2, height = $3, variants = $4 WHERE id = $1",
            self.media_id.get(),
            width as i32,
            height as i32,
            serde_json::to_value(&variants)?,
        )
        .execute(state.db().rw())
        .await?;
        Ok(())
    }
}

type Rendered = Vec<(String, Vec<u8>, &'static str, u32, u32)>;

/// Decodes with limits, then encodes each variant: resized down to its edge,
/// or, for the first edge the image fits in, at its own size, which also
/// stands in for the larger ones. Never upscales. Re-encoding drops EXIF and
/// other metadata, so even a small image gets a copy clients can show.
fn render(original: &[u8]) -> anyhow::Result<(u32, u32, Rendered)> {
    let image = decode(original)?;
    let (width, height) = (image.width(), image.height());
    let mut out = Vec::new();
    for (name, edge) in VARIANTS {
        let fits = width.max(height) <= *edge;
        let resized = if fits {
            image.clone()
        } else {
            image.resize(*edge, *edge, FilterType::Lanczos3)
        };
        let (bytes, mime) = encode(&resized)?;
        out.push((
            (*name).to_owned(),
            bytes,
            mime,
            resized.width(),
            resized.height(),
        ));
        if fits {
            break;
        }
    }
    Ok((width, height, out))
}

/// Decodes any supported image with dimension and memory limits.
fn decode(original: &[u8]) -> anyhow::Result<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(original)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    Ok(reader.decode()?)
}

/// An image re-encoded to fit `edge` (never upscaled), without metadata:
/// the bytes, their type, width and height. CPU-bound; call it from a
/// blocking task.
pub fn thumbnail(original: &[u8], edge: u32) -> anyhow::Result<(Vec<u8>, &'static str, u32, u32)> {
    let image = decode(original)?;
    let image = if image.width().max(image.height()) > edge {
        image.resize(edge, edge, FilterType::Lanczos3)
    } else {
        image
    };
    let (bytes, mime) = encode(&image)?;
    Ok((bytes, mime, image.width(), image.height()))
}

fn encode(image: &DynamicImage) -> anyhow::Result<(Vec<u8>, &'static str)> {
    let mut bytes = Vec::new();
    if image.color().has_alpha() {
        image.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)?;
        Ok((bytes, "image/png"))
    } else {
        let rgb = image.to_rgb8();
        JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY).encode_image(&rgb)?;
        Ok((bytes, "image/jpeg"))
    }
}

/// Deletes uploads that were never attached, with their stored objects.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneUploads;

impl Job for PruneUploads {
    const KIND: &'static str = "media.prune_uploads";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        loop {
            let expired = sqlx::query!(
                r#"SELECT id AS "id: Id", storage_key, variants FROM media
                   WHERE content_id IS NULL AND expires_at < now() LIMIT 200"#
            )
            .fetch_all(state.db().rw())
            .await?;
            if expired.is_empty() {
                return Ok(());
            }
            for media in &expired {
                delete_objects(&state, &media.storage_key, &media.variants).await;
                sqlx::query!("DELETE FROM media WHERE id = $1", media.id.get())
                    .execute(state.db().rw())
                    .await?;
            }
        }
    }
}

pub(crate) async fn delete_objects(state: &AppState, original: &str, variants: &serde_json::Value) {
    let storage = state.ext::<Storage>();
    let variants: BTreeMap<String, StoredVariant> =
        serde_json::from_value(variants.clone()).unwrap_or_default();
    for key in std::iter::once(original.to_owned()).chain(variants.into_values().map(|v| v.key)) {
        if let Err(e) = storage.store.delete(&StorePath::from(key.as_str())).await {
            tracing::warn!(key, error = %e, "failed to delete a stored object");
        }
    }
}
