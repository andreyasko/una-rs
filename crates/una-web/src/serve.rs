//! How a build is answered with.
//!
//! - `/assets/…`: the build's hashed files, cached for a year and never
//!   revalidated. A name that isn't one is a problem `404`, never the
//!   shell: a page that asks for last week's chunk learns it is gone.
//! - A file at the top of the build (`/sw.js`): `no-cache` with its `ETag`,
//!   so a new service worker is seen at once.
//! - Every other GET or HEAD outside [`crate::SERVER_PATHS`]: the shell,
//!   `no-cache` with the build's `ETag`, `304` when the client holds it.
//! - Anything else (another method, a path of the server's): the problem
//!   `404` the API answered before there was an app.
//!
//! Every answer carries the build's CSP. The API's middleware stack sits
//! around all of this (`una_api::app`): request ids, tracing, the security
//! headers, compression and the caps on requests in flight.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG, IF_NONE_MATCH,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use una_kernel::http::ApiError;

use crate::build::{ASSETS, Build, File};

const IMMUTABLE: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");
const NO_CACHE: HeaderValue = HeaderValue::from_static("no-cache");

/// What an answer was, for `una_web_answers_total`.
#[derive(Debug, Clone, Copy)]
enum Answer {
    Shell,
    NotModified,
    Asset,
    File,
    NotFound,
}

impl Answer {
    fn label(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::NotModified => "not_modified",
            Self::Asset => "asset",
            Self::File => "file",
            Self::NotFound => "not_found",
        }
    }
}

pub(crate) fn router(build: Arc<Build>) -> Router {
    Router::new().fallback(answer).with_state(build)
}

async fn answer(State(build): State<Arc<Build>>, request: Request) -> Response {
    let head = request.method() == Method::HEAD;
    if !(head || request.method() == Method::GET) || crate::is_server_path(request.uri().path()) {
        return ApiError::not_found().into_response();
    }
    let (answer, response) = respond(&build, request.uri().path(), request.headers(), head);
    metrics::counter!("una_web_answers_total", "answer" => answer.label()).increment(1);
    response
}

fn respond(build: &Build, path: &str, headers: &HeaderMap, head: bool) -> (Answer, Response) {
    let assets = path
        .strip_prefix('/')
        .and_then(|p| p.strip_prefix(ASSETS))
        .filter(|rest| rest.is_empty() || rest.starts_with('/'));
    if let Some(rest) = assets {
        return match build.assets.get(rest.trim_start_matches('/')) {
            Some(file) if !rest.is_empty() => {
                (Answer::Asset, send(build, file, IMMUTABLE, None, head))
            }
            _ => (Answer::NotFound, ApiError::not_found().into_response()),
        };
    }
    let (answer, file) = match path.strip_prefix('/').and_then(|name| build.top.get(name)) {
        Some(file) => (Answer::File, file),
        None => (Answer::Shell, &build.shell),
    };
    if headers
        .get(IF_NONE_MATCH)
        .is_some_and(|wanted| matches(wanted, &file.tag))
    {
        let response = (
            StatusCode::NOT_MODIFIED,
            [
                (ETAG, file.tag.clone()),
                (CACHE_CONTROL, NO_CACHE),
                (CONTENT_SECURITY_POLICY, build.csp.clone()),
            ],
        )
            .into_response();
        return (Answer::NotModified, response);
    }
    (answer, send(build, file, NO_CACHE, Some(&file.tag), head))
}

/// A file with its headers; for HEAD, the headers alone.
fn send(
    build: &Build,
    file: &File,
    cache: HeaderValue,
    tag: Option<&HeaderValue>,
    head: bool,
) -> Response {
    let body = if head {
        Body::empty()
    } else {
        Body::from(file.body.clone())
    };
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, file.content_type.clone());
    headers.insert(CONTENT_LENGTH, HeaderValue::from(file.body.len()));
    headers.insert(CACHE_CONTROL, cache);
    headers.insert(CONTENT_SECURITY_POLICY, build.csp.clone());
    if let Some(tag) = tag {
        headers.insert(ETAG, tag.clone());
    }
    response
}

/// Whether `If-None-Match` names `tag`, compared weakly, or is `*`.
fn matches(wanted: &HeaderValue, tag: &HeaderValue) -> bool {
    let bare = |t: &str| t.trim().trim_start_matches("W/").to_owned();
    let (Ok(wanted), Ok(tag)) = (wanted.to_str(), tag.to_str()) else {
        return false;
    };
    let tag = bare(tag);
    wanted.split(',').any(|w| w.trim() == "*" || bare(w) == tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_match_weakly_in_lists_and_as_a_star() {
        let tag = HeaderValue::from_static("W/\"abc\"");
        for wanted in ["W/\"abc\"", "\"abc\"", "\"x\", W/\"abc\"", "*"] {
            assert!(matches(&HeaderValue::from_static(wanted), &tag), "{wanted}");
        }
        for wanted in ["\"abd\"", "W/\"ab\"", ""] {
            assert!(
                !matches(&HeaderValue::from_static(wanted), &tag),
                "{wanted}"
            );
        }
    }
}
