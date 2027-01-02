//! What a public picture shows until its copies are made.
//!
//! The route that serves avatars, covers and the site's images
//! (`profile_images`) is anyone's, and an upload may say where a photo was
//! taken, so it never sends the upload itself. While the copies wait for the
//! worker, the picture asked for is made for that request, more roughly than
//! the worker makes it, and not kept: whoever just chose a picture sees it at once.

use std::time::Duration;

use anyhow::Context;
use object_store::ObjectStoreExt;
use object_store::path::Path as StorePath;
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::{Storage, process};

/// What decoding one may take, and about what making one does: enough for a
/// photo of 50 megapixels, and far less than the worker may use, since anyone
/// may ask. A larger one waits for its copies.
const MAX_DECODE_BYTES: u64 = 160 * 1024 * 1024;
/// The largest upload read into memory for one.
const MAX_UPLOAD_BYTES: u64 = 32 * 1024 * 1024;
/// Made at once in a process, however many are asked for.
static TURNS: Semaphore = Semaphore::const_new(1);
/// How long a request waits for its turn.
const WAIT: Duration = Duration::from_secs(2);

/// `None` when others keep it waiting too long.
async fn turn() -> anyhow::Result<Option<SemaphorePermit<'static>>> {
    match tokio::time::timeout(WAIT, TURNS.acquire()).await {
        Ok(turn) => Ok(Some(turn?)),
        Err(_) => Ok(None),
    }
}

/// The upload at `key` re-encoded to fit `edge`, without its metadata, and
/// its type. `None` when others are being made or it is too large.
pub(crate) async fn make(
    storage: &Storage,
    key: &str,
    edge: u32,
) -> anyhow::Result<Option<(Vec<u8>, &'static str)>> {
    let Some(turn) = turn().await? else {
        return Ok(None);
    };
    let object = storage.store.get(&StorePath::from(key)).await?;
    if object.meta.size > MAX_UPLOAD_BYTES {
        return Ok(None);
    }
    let upload = object.bytes().await?;
    let made = tokio::task::spawn_blocking(move || {
        // Held until the decoding ends, also when the request is gone.
        let _turn = turn;
        process::quick_thumbnail(&upload, edge, MAX_DECODE_BYTES)
    })
    .await
    .context("image task failed")?;
    Ok(Some(made?))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[tokio::test]
    async fn one_is_made_at_a_time_and_the_rest_dont_wait_for_long() {
        let first = turn().await.unwrap();
        assert!(first.is_some());
        assert!(turn().await.unwrap().is_none());
        drop(first);
        assert!(turn().await.unwrap().is_some());
    }
}
