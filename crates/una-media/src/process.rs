//! Background work: image variants and expired uploads.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::time::{Duration, Instant};

use anyhow::Context;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use object_store::ObjectStoreExt;
use object_store::path::Path as StorePath;
use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::{AppState, Job};

use crate::api::StoredVariant;
use crate::{MediaState, Storage};

/// The copies made of an image, with the longer side each is made to fit.
pub(crate) const VARIANTS: [(&str, u32); 3] = [("thumb", 320), ("medium", 1_280), ("large", 2_560)];
const MAX_DIMENSION: u32 = 20_000;
/// What decoding an upload may take.
pub(crate) const MAX_DECODE_BYTES: u64 = 512 * 1024 * 1024;
const JPEG_QUALITY: u8 = 82;
/// How long one cleanup of expired uploads goes on: less than the time to
/// the next, so they don't pile up while storage doesn't answer.
const PRUNE_BUDGET: Duration = Duration::from_mins(10);

/// Decodes an uploaded image and stores resized variants.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ProcessImage {
    pub(crate) media_id: Id,
}

impl Job for ProcessImage {
    const KIND: &'static str = "media.process_image";
    /// About four minutes of tries, so a short storage outage doesn't leave
    /// the upload in `processing` for good.
    const MAX_ATTEMPTS: i32 = 8;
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
        // Not one that was deleted or expired meanwhile (`PruneUploads`).
        sqlx::query!(
            "UPDATE media SET state = 'ready', width = $2, height = $3, variants = $4
             WHERE id = $1 AND state = 'processing'",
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
    let image = decode(original, MAX_DECODE_BYTES)?;
    let (width, height) = (image.width(), image.height());
    let mut out = Vec::new();
    for (name, edge) in VARIANTS {
        let fits = width.max(height) <= edge;
        let resized = if fits {
            image.clone()
        } else {
            image.resize(edge, edge, FilterType::Lanczos3)
        };
        let (bytes, mime) = encode(&resized)?;
        out.push((
            name.to_owned(),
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

/// Decodes any supported image with dimension and memory limits, and turns it
/// upright: cameras store a photo as the sensor saw it and say in its EXIF how
/// to turn it, which re-encoding drops. An orientation that can't be read
/// turns nothing. A quarter turn holds a second copy of the pixels for a
/// moment, which `max_bytes` doesn't count.
fn decode(original: &[u8], max_bytes: u64) -> anyhow::Result<DynamicImage> {
    let (mut image, orientation) = decode_as_stored(original, max_bytes)?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// The image as it is stored, and how to turn it upright.
fn decode_as_stored(
    original: &[u8],
    max_bytes: u64,
) -> anyhow::Result<(DynamicImage, Orientation)> {
    let mut reader = ImageReader::new(Cursor::new(original)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(max_bytes);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    // `ImageReader::decode` checks this, and `into_decoder` doesn't.
    limits.reserve(decoder.total_bytes())?;
    decoder.set_limits(limits)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((DynamicImage::from_decoder(decoder)?, orientation))
}

/// An image re-encoded to fit `edge` (never upscaled), upright and without
/// metadata: the bytes, their type, width and height. One that takes more than
/// `max_decode_bytes` to decode is refused. CPU-bound; call it from a
/// blocking task.
pub fn thumbnail(
    original: &[u8],
    edge: u32,
    max_decode_bytes: u64,
) -> anyhow::Result<(Vec<u8>, &'static str, u32, u32)> {
    let image = decode(original, max_decode_bytes)?;
    let image = if image.width().max(image.height()) > edge {
        image.resize(edge, edge, FilterType::Lanczos3)
    } else {
        image
    };
    let (bytes, mime) = encode(&image)?;
    Ok((bytes, mime, image.width(), image.height()))
}

/// As [`thumbnail`], for an answer that is waited for and not kept: shrunk by
/// averaging, which holds the decoded image and the result and little else,
/// and turned upright after that.
/// The sharper filter the copies get works in floats, on a strip as wide as
/// the upload, which for a large one is several times what decoding took.
pub(crate) fn quick_thumbnail(
    original: &[u8],
    edge: u32,
    max_decode_bytes: u64,
) -> anyhow::Result<(Vec<u8>, &'static str)> {
    let (image, orientation) = decode_as_stored(original, max_decode_bytes)?;
    let mut image = if image.width().max(image.height()) > edge {
        image.thumbnail(edge, edge)
    } else {
        image
    };
    image.apply_orientation(orientation);
    encode(&image)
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
///
/// Each is claimed first, by the state that attaching an upload or making it
/// a picture refuses: from then on nobody can use it, so its files can go. A
/// row locked by an attachment being made is left for the next run, which
/// sees where it went. An upload whose files couldn't all be deleted keeps
/// its row and is tried again by the next run too.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneUploads;

impl Job for PruneUploads {
    const KIND: &'static str = "media.prune_uploads";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let started = Instant::now();
        let mut after = 0;
        loop {
            let claimed = sqlx::query!(
                r#"UPDATE media SET state = 'failed'
                   WHERE id IN (SELECT id FROM media
                                WHERE content_id IS NULL AND expires_at < now() AND id > $1
                                ORDER BY id LIMIT 200 FOR UPDATE SKIP LOCKED)
                   RETURNING id AS "id: Id", storage_key, variants"#,
                after,
            )
            .fetch_all(state.db().rw())
            .await?;
            let Some(last) = claimed.iter().map(|m| m.id.get()).max() else {
                return Ok(());
            };
            after = last;
            for media in &claimed {
                if started.elapsed() >= PRUNE_BUDGET {
                    return Ok(());
                }
                if let Err(e) =
                    delete_claimed(&state, media.id, &media.storage_key, &media.variants).await
                {
                    tracing::warn!(media = %media.id, error = format!("{e:#}"), "an expired upload couldn't be deleted");
                }
            }
        }
    }
}

/// Deletes an upload that was claimed (see [`PruneUploads`]) and has
/// expired: its files, then its row, which stays while one of them does so
/// that a later run can find it.
pub(crate) async fn delete_claimed(
    state: &AppState,
    id: Id,
    original: &str,
    variants: &serde_json::Value,
) -> anyhow::Result<()> {
    let storage = state.ext::<Storage>();
    let variants: BTreeMap<String, StoredVariant> =
        serde_json::from_value(variants.clone()).unwrap_or_default();
    for key in std::iter::once(original.to_owned()).chain(variants.into_values().map(|v| v.key)) {
        remove(&storage, &key)
            .await
            .with_context(|| format!("deleting the stored object {key}"))?;
    }
    sqlx::query!(
        "DELETE FROM media WHERE id = $1 AND content_id IS NULL AND expires_at <= now()",
        id.get()
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

/// Deletes a stored object; one that's gone already is fine.
pub(crate) async fn remove(storage: &Storage, key: &str) -> object_store::Result<()> {
    match storage.store.delete(&StorePath::from(key)).await {
        Err(object_store::Error::NotFound { .. }) => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use image::{Rgb, RgbImage};

    use super::*;

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const YELLOW: [u8; 3] = [255, 255, 0];

    /// 800 by 400, a colour in each quarter: red and green above blue and
    /// yellow.
    fn quarters() -> DynamicImage {
        RgbImage::from_fn(800, 400, |x, y| {
            Rgb(match (x < 400, y < 200) {
                (true, true) => RED,
                (false, true) => GREEN,
                (true, false) => BLUE,
                (false, false) => YELLOW,
            })
        })
        .into()
    }

    /// The image as a camera held another way stores it: a JPEG whose EXIF
    /// holds this orientation and nothing else.
    fn jpeg(image: &DynamicImage, orientation: u8) -> Vec<u8> {
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01".to_vec();
        exif.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
        exif.extend([0; 4]);
        with_exif(image, &exif)
    }

    /// The image as a JPEG with these bytes as its APP1 segment.
    fn with_exif(image: &DynamicImage, exif: &[u8]) -> Vec<u8> {
        let mut plain = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut plain), ImageFormat::Jpeg)
            .unwrap();
        let length = u16::try_from(exif.len() + 2).unwrap();
        let mut bytes = plain[..2].to_vec();
        bytes.extend([0xff, 0xe1]);
        bytes.extend(length.to_be_bytes());
        bytes.extend(exif);
        bytes.extend(&plain[2..]);
        bytes
    }

    /// The colours in the middle of a picture's quarters, in reading order.
    fn shown(bytes: &[u8]) -> [[u8; 3]; 4] {
        let image = image::load_from_memory(bytes).unwrap().to_rgb8();
        let (w, h) = image.dimensions();
        [(1, 1), (3, 1), (1, 3), (3, 3)].map(|(x, y)| {
            image
                .get_pixel(w * x / 4, h * y / 4)
                .0
                .map(|c| if c > 127 { 255 } else { 0 })
        })
    }

    #[test]
    fn a_photo_is_turned_as_its_orientation_says() {
        // What each value means is EXIF's: 6 has the stored top at the right.
        for (orientation, turned, expected) in [
            (1, false, [RED, GREEN, BLUE, YELLOW]),
            (2, false, [GREEN, RED, YELLOW, BLUE]),
            (3, false, [YELLOW, BLUE, GREEN, RED]),
            (4, false, [BLUE, YELLOW, RED, GREEN]),
            (5, true, [RED, BLUE, GREEN, YELLOW]),
            (6, true, [BLUE, RED, YELLOW, GREEN]),
            (7, true, [YELLOW, GREEN, BLUE, RED]),
            (8, true, [GREEN, YELLOW, RED, BLUE]),
        ] {
            let photo = jpeg(&quarters(), orientation);
            let mut decoder = ImageReader::new(Cursor::new(&photo))
                .with_guessed_format()
                .unwrap()
                .into_decoder()
                .unwrap();
            assert_eq!(
                decoder.orientation().unwrap(),
                Orientation::from_exif(orientation).unwrap()
            );
            let size = |long: u32| {
                if turned {
                    (long / 2, long)
                } else {
                    (long, long / 2)
                }
            };

            let (width, height, variants) = render(&photo).unwrap();
            assert_eq!((width, height), size(800), "orientation {orientation}");
            let sizes: Vec<_> = variants.iter().map(|v| (v.0.as_str(), v.3, v.4)).collect();
            let (thumb, medium) = (size(320), size(800));
            assert_eq!(
                sizes,
                [("thumb", thumb.0, thumb.1), ("medium", medium.0, medium.1)],
                "orientation {orientation}"
            );
            for (name, bytes, ..) in &variants {
                assert_eq!(shown(bytes), expected, "{name}, orientation {orientation}");
            }

            let (bytes, _, width, height) = thumbnail(&photo, 200, MAX_DECODE_BYTES).unwrap();
            assert_eq!((width, height), size(200), "orientation {orientation}");
            assert_eq!(shown(&bytes), expected, "orientation {orientation}");

            let (bytes, _) = quick_thumbnail(&photo, 200, MAX_DECODE_BYTES).unwrap();
            let made = image::load_from_memory(&bytes).unwrap();
            assert_eq!((made.width(), made.height()), size(200), "{orientation}");
            assert_eq!(shown(&bytes), expected, "orientation {orientation}");
        }
    }

    #[test]
    fn a_picture_without_a_readable_orientation_stays_as_it_is() {
        let mut png = Vec::new();
        quarters()
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        for (what, bytes) in [
            ("a PNG", png),
            ("orientation 0", jpeg(&quarters(), 0)),
            ("orientation 9", jpeg(&quarters(), 9)),
            (
                "EXIF cut short",
                with_exif(&quarters(), b"Exif\0\0MM\0\x2a\0"),
            ),
        ] {
            let (bytes, _, width, height) = thumbnail(&bytes, 200, MAX_DECODE_BYTES).unwrap();
            assert_eq!((width, height), (200, 100), "{what}");
            assert_eq!(shown(&bytes), [RED, GREEN, BLUE, YELLOW], "{what}");
        }
    }

    #[test]
    fn a_photo_is_decoded_within_the_limits_however_it_is_turned() {
        let photo = quarters();
        let decoded = photo.as_bytes().len() as u64;
        let wide = DynamicImage::new_rgb8(MAX_DIMENSION + 1, 1);
        for orientation in [1, 6] {
            let bytes = jpeg(&photo, orientation);
            assert!(thumbnail(&bytes, 320, decoded - 1).is_err());
            // Turning takes a second copy, which isn't counted.
            assert!(thumbnail(&bytes, 320, decoded).is_ok());
            assert!(thumbnail(&jpeg(&wide, orientation), 320, MAX_DECODE_BYTES).is_err());
        }
    }

    #[test]
    fn a_thumbnail_is_decoded_within_the_limit_given() {
        // 144 MB decoded, and a few hundred kilobytes as a PNG.
        let mut png = Vec::new();
        DynamicImage::new_rgb8(8_000, 6_000)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        assert!(thumbnail(&png, 320, 128 * 1024 * 1024).is_err());
        let (_, _, width, height) = thumbnail(&png, 320, MAX_DECODE_BYTES).unwrap();
        assert_eq!((width, height), (320, 240));
    }
}
