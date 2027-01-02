//! Video transcoding in the worker, with ffmpeg as a subprocess.
//!
//! Every video gets an H.264/AAC MP4 copy that browsers and phones play
//! (at most `video_max_height` lines, streamable from the start) and a
//! poster frame, which is re-encoded like any image. ffmpeg reads only the
//! local file, with the demuxer the sniffed type names: an upload can't make
//! it open other files or URLs, as playlists would.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use futures::TryStreamExt;
use object_store::ObjectStoreExt;
use object_store::buffered::BufWriter;
use object_store::path::Path as StorePath;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use una_core::Id;
use una_kernel::{AppState, Job};

use crate::api::StoredVariant;
use crate::process::MAX_DECODE_BYTES;
use crate::{MediaState, Storage};

const POSTER_EDGE: u32 = 1_280;

/// Transcodes an uploaded video and stores its MP4 copy and poster.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ProcessVideo {
    pub(crate) media_id: Id,
}

impl Job for ProcessVideo {
    const KIND: &'static str = "media.process_video";
    /// Only storage and the database fail a run (a video that can't be
    /// transcoded is marked `failed`), so as many tries as an image's.
    const MAX_ATTEMPTS: i32 = 8;
    const HEAVY: bool = true;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let Some(row) = sqlx::query!(
            r#"SELECT storage_key, mime, state AS "state: MediaState" FROM media WHERE id = $1"#,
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
        let config = storage.config.clone();
        if !config.transcode_videos {
            return mark(&state, self.media_id, MediaState::Ready).await;
        }
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("input");
        download(&storage, &row.storage_key, &input).await?;

        let timeout = Duration::from_secs(config.video_timeout_secs);
        let result = tokio::time::timeout(
            timeout,
            transcode(
                &config.ffmpeg,
                &config.ffprobe,
                &row.mime,
                &input,
                dir.path(),
                config.video_max_height,
            ),
        )
        .await
        .unwrap_or_else(|_| Err(anyhow::anyhow!("timed out")));
        let done = match result {
            Ok(done) => done,
            Err(e) if is_missing_tool(&e) => {
                // Without ffmpeg the original is served as uploaded.
                tracing::warn!(media = %self.media_id, "ffmpeg isn't installed; video served as uploaded");
                return mark(&state, self.media_id, MediaState::Ready).await;
            }
            Err(e) => {
                tracing::warn!(media = %self.media_id, error = format!("{e:#}"), "video couldn't be processed");
                return mark(&state, self.media_id, MediaState::Failed).await;
            }
        };

        let variants = store_variants(&storage, self.media_id, &done).await?;
        let mut tx = state.db().rw().begin().await?;
        let updated = sqlx::query_scalar!(
            r#"UPDATE media SET state = 'ready', width = $2, height = $3, duration_ms = $4, variants = $5
               WHERE id = $1 AND state = 'processing'
               RETURNING content_id AS "content_id: Id""#,
            self.media_id.get(),
            done.source_width as i32,
            done.source_height as i32,
            done.duration_ms,
            serde_json::to_value(&variants)?,
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(content_id) = updated {
            announce(
                &mut tx,
                &state,
                self.media_id,
                content_id,
                MediaState::Ready,
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Copies the original to `input`: straight to disk and back, a video is
/// never held in memory whole.
async fn download(storage: &Storage, key: &str, input: &Path) -> anyhow::Result<()> {
    let mut original = storage
        .store
        .get(&StorePath::from(key))
        .await?
        .into_stream();
    let mut file = tokio::fs::File::create(input).await?;
    while let Some(chunk) = original.try_next().await? {
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    drop(file);
    Ok(())
}

/// Stores the MP4 copy and the poster, and answers them as variants; a
/// poster that couldn't be made is left out.
async fn store_variants(
    storage: &Storage,
    media_id: Id,
    done: &Transcoded,
) -> anyhow::Result<BTreeMap<String, StoredVariant>> {
    let poster_bytes = tokio::fs::read(&done.poster).await?;
    let poster = tokio::task::spawn_blocking(move || {
        crate::thumbnail(&poster_bytes, POSTER_EDGE, MAX_DECODE_BYTES)
    })
    .await
    .context("poster task failed")?;
    let mut variants = BTreeMap::new();
    let mp4_key = format!("m/{}/video.mp4", media_id);
    let mut upload = BufWriter::new(storage.store.clone(), StorePath::from(mp4_key.as_str()));
    tokio::io::copy(&mut tokio::fs::File::open(&done.mp4).await?, &mut upload).await?;
    upload.shutdown().await?;
    variants.insert(
        "mp4".to_owned(),
        StoredVariant {
            key: mp4_key,
            mime: "video/mp4".into(),
            width: done.width,
            height: done.height,
        },
    );
    match poster {
        Ok((bytes, mime, width, height)) => {
            let extension = if mime == "image/png" { "png" } else { "jpg" };
            let key = format!("m/{}/poster.{extension}", media_id);
            storage
                .store
                .put(&StorePath::from(key.as_str()), bytes.into())
                .await?;
            variants.insert(
                "poster".to_owned(),
                StoredVariant {
                    key,
                    mime: mime.to_owned(),
                    width,
                    height,
                },
            );
        }
        Err(e) => {
            tracing::warn!(media = %media_id, error = format!("{e:#}"), "video poster couldn't be made");
        }
    }
    Ok(variants)
}

async fn mark(state: &AppState, id: Id, to: MediaState) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let updated = sqlx::query_scalar!(
        r#"UPDATE media SET state = $2 WHERE id = $1 AND state = 'processing'
           RETURNING content_id AS "content_id: Id""#,
        id.get(),
        to as MediaState,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(content_id) = updated {
        announce(&mut tx, state, id, content_id, to).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Tells the module owning the content a video is attached to that it's
/// done. Modules that attach a video lock its row while attaching, so this
/// waits for them and always sees where it went.
async fn announce(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    media_id: Id,
    content_id: Option<Id>,
    to: MediaState,
) -> anyhow::Result<()> {
    let event = crate::events::VideoProcessed {
        media_id,
        content_id,
        ready: to == MediaState::Ready,
    };
    una_kernel::publish(conn, state.ids(), &event).await?;
    Ok(())
}

fn is_missing_tool(e: &anyhow::Error) -> bool {
    e.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
    })
}

struct Transcoded {
    mp4: std::path::PathBuf,
    poster: std::path::PathBuf,
    width: u32,
    height: u32,
    source_width: u32,
    source_height: u32,
    duration_ms: Option<i32>,
}

/// The ffmpeg demuxer for a sniffed type.
fn demuxer(mime: &str) -> anyhow::Result<&'static str> {
    Ok(match mime {
        "video/mp4" | "video/quicktime" => "mov",
        "video/webm" => "matroska",
        other => bail!("not a video type: {other}"),
    })
}

#[derive(Deserialize)]
struct Probe {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeStream {
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    #[serde(default)]
    side_data_list: Vec<ProbeSideData>,
}

#[derive(Deserialize)]
struct ProbeSideData {
    /// Any JSON, so that a rotation that isn't a number doesn't fail the
    /// video.
    rotation: Option<serde_json::Value>,
}

impl ProbeStream {
    /// The width and height the video shows at. A phone held upright stores
    /// its frames on their side and says how to turn them; ffprobe's own
    /// width and height are the stored frames'.
    fn shown_size(&self) -> (u32, u32) {
        let (width, height) = (self.width.unwrap_or(0), self.height.unwrap_or(0));
        let rotation = self
            .side_data_list
            .iter()
            .find_map(|side| side.rotation.as_ref()?.as_i64());
        // ffprobe cuts the angle to a whole number, and ffmpeg takes one a
        // little short of a quarter turn for it.
        match rotation.map(|degrees| (degrees % 180).abs()) {
            Some(89 | 90) => (height, width),
            _ => (width, height),
        }
    }
}

#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

async fn run(command: &mut Command) -> anyhow::Result<Vec<u8>> {
    let output = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output()
        .await?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("{}", stderr.lines().last().unwrap_or("failed"));
    }
    Ok(output.stdout)
}

async fn transcode(
    ffmpeg: &str,
    ffprobe: &str,
    mime: &str,
    input: &Path,
    dir: &Path,
    max_height: u32,
) -> anyhow::Result<Transcoded> {
    let format = demuxer(mime)?;
    let probed = run(Command::new(ffprobe)
        .args(["-v", "error", "-protocol_whitelist", "file", "-f", format])
        .args([
            "-show_entries",
            // The whole list: ffprobe before 5.1 has no name for one entry of
            // it, and fails over a name it doesn't know.
            "format=duration:stream=codec_type,width,height:stream_side_data_list",
        ])
        .args(["-of", "json"])
        .arg(input))
    .await?;
    let probe: Probe = serde_json::from_slice(&probed)?;
    let video = probe
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("video"))
        .context("no video stream")?;
    let (source_width, source_height) = video.shown_size();
    let duration = probe
        .format
        .and_then(|f| f.duration)
        .and_then(|d| d.parse::<f64>().ok());

    let mp4 = dir.join("video.mp4");
    let scale = format!("scale=-2:'min({max_height},trunc(ih/2)*2)'");
    run(Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error"])
        .args(["-protocol_whitelist", "file", "-f", format, "-i"])
        .arg(input)
        .args(["-map", "0:v:0", "-map", "0:a:0?", "-vf", &scale])
        .args([
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p",
        ])
        .args(["-c:a", "aac", "-b:a", "128k", "-ac", "2"])
        .args(["-map_metadata", "-1", "-movflags", "+faststart", "-y"])
        .arg(&mp4))
    .await?;

    let poster = dir.join("poster.png");
    let at = duration.map_or(0.0, |d| (d / 3.0).min(1.0));
    run(Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error"])
        .args([
            "-protocol_whitelist",
            "file",
            "-ss",
            &format!("{at:.2}"),
            "-i",
        ])
        .arg(&mp4)
        .args(["-frames:v", "1", "-y"])
        .arg(&poster))
    .await?;

    let dimensions = run(Command::new(ffprobe)
        .args(["-v", "error", "-protocol_whitelist", "file"])
        .args([
            "-show_entries",
            "stream=codec_type,width,height",
            "-of",
            "json",
        ])
        .arg(&mp4))
    .await?;
    let out: Probe = serde_json::from_slice(&dimensions)?;
    let stream = out
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("video"))
        .context("no video in the result")?;
    Ok(Transcoded {
        mp4,
        poster,
        width: stream.width.unwrap_or(0),
        height: stream.height.unwrap_or(0),
        source_width,
        source_height,
        duration_ms: duration.map(|d| (d * 1_000.0).round() as i32),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_quarter_turn_swaps_the_size() {
        let shown = |side_data: serde_json::Value| {
            let stream = json!({ "width": 320, "height": 180, "side_data_list": side_data });
            serde_json::from_value::<ProbeStream>(stream)
                .unwrap()
                .shown_size()
        };
        for degrees in [90, -90, 270, -270, 89, -89] {
            assert_eq!(shown(json!([{ "rotation": degrees }])), (180, 320));
        }
        for degrees in [0, 180, -180, 45] {
            assert_eq!(shown(json!([{ "rotation": degrees }])), (320, 180));
        }
        // Other side data may come first, and has no rotation.
        assert_eq!(shown(json!([{}, { "rotation": -90 }])), (180, 320));
        // One that can't be read turns nothing.
        for unreadable in [json!("nan"), json!(null), json!({})] {
            assert_eq!(shown(json!([{ "rotation": unreadable }])), (320, 180));
        }
        assert_eq!(shown(json!([])), (320, 180));
    }
}
