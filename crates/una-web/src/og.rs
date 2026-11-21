//! `/og/<media id>`: an item's picture at an address that stays put, for
//! link previews (docs/web-public.md, "Page meta").
//!
//! A page's `og:image` can't be the signed URL the page shows, which stops
//! working after `media.url_ttl_secs`, while Slack, X and Facebook fetch a
//! preview's picture again days later. This answers a `302` to a freshly
//! signed copy (the largest still made, else an image's original) while a
//! guest may see the item the media belongs to, by the rule every list
//! uses (`una_content::push_visible`), and `404` otherwise. The redirect
//! is cacheable for a tenth of the signature's life and carries the item's
//! purge tag.

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, LOCATION};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::Value;
use sqlx::{QueryBuilder, Row};
use una_content::{ViewerCtx, push_visible};
use una_core::Id;
use una_kernel::AppState;

use crate::public::CACHE_TAG;

/// The copies tried, largest first: a picture's, then a video's still.
const STILLS: &[&str] = &["large", "medium", "poster", "thumb"];

/// The media id of `/og/<id>`.
pub(crate) fn parse(path: &str) -> Option<Id> {
    let id = path.strip_prefix("/og/")?;
    if id.is_empty() || id.len() > 19 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Id::from_raw(id.parse().ok()?))
}

pub(crate) async fn answer(state: &AppState, id: Id) -> Response {
    match found(state, id).await {
        Ok(Some((content, location))) => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::FOUND;
            let headers = response.headers_mut();
            if let Ok(location) = HeaderValue::from_str(&location) {
                headers.insert(LOCATION, location);
            }
            let ttl = state
                .config()
                .section::<una_media::MediaConfig>("media")
                .map(|media| media.url_ttl_secs)
                .unwrap_or(3_600);
            if let Ok(cache) =
                HeaderValue::from_str(&format!("public, max-age={}", (ttl / 10).max(1)))
            {
                headers.insert(CACHE_CONTROL, cache);
            }
            if let Ok(tags) = HeaderValue::from_str(&format!("content:{content},site")) {
                headers.insert(CACHE_TAG, tags);
            }
            response
        }
        Ok(None) => gone(StatusCode::NOT_FOUND),
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "a preview's picture wasn't found");
            gone(StatusCode::SERVICE_UNAVAILABLE)
        }
    }
}

fn gone(status: StatusCode) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The item the media belongs to and a signed URL of its picture, when a
/// guest may see the item and the media has one.
async fn found(state: &AppState, id: Id) -> anyhow::Result<Option<(i64, String)>> {
    let Some(storage) = state.try_ext::<una_media::Storage>() else {
        return Ok(None);
    };
    let mut query = QueryBuilder::new(
        "SELECT m.content_id, m.storage_key, m.mime, m.variants FROM media m
         JOIN content c ON c.id = m.content_id
         WHERE m.state = 'ready' AND m.id = ",
    );
    query.push_bind(id.get());
    query.push(" AND ");
    push_visible(&mut query, "c", &ViewerCtx::guest());
    let Some(row) = query.build().fetch_optional(state.db().ro()).await? else {
        return Ok(None);
    };
    let content: i64 = row.get(0);
    let variants: Value = row.get(3);
    let picture = STILLS
        .iter()
        .find_map(|size| {
            let v = &variants[size];
            Some((
                v["key"].as_str()?.to_owned(),
                v["mime"].as_str()?.to_owned(),
            ))
        })
        .or_else(|| Some((row.get::<String, _>(1), row.get::<String, _>(2))));
    Ok(picture
        .filter(|(_, mime)| mime.starts_with("image/") && mime != "image/svg+xml")
        .map(|(key, mime)| (content, storage.signed_url(&key, &mime, None))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_media_id_is_one() {
        assert_eq!(parse("/og/12").map(Id::get), Some(12));
        for path in [
            "/og/",
            "/og/1a",
            "/og/1/2",
            "/og/-1",
            "/og/99999999999999999999",
            "/ogx/1",
        ] {
            assert!(parse(path).is_none(), "{path}");
        }
    }
}
