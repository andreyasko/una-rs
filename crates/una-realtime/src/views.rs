//! Views in the change stream: what a client keeps of a page as one of the
//! API's own answers to it, held and checked like any entity
//! (docs/sync-design.md, section 2, "Views").
//!
//! A view is a GET the client already makes (an item's or a profile's
//! layout page, a conversation's newest messages, a profile's
//! connections), named by the type of the view and the id of what it is
//! about. Its `version` is a digest of the answer as this viewer gets it,
//! with what changes on every read left out (signed file links' expiry and
//! signature, view counts). Checking a held view asks that GET again, in
//! this process, as the viewer: the answer is the same the client would
//! get, so who may see what is the endpoint's own rule, and a `403`, `404`
//! or `410` is the view's tombstone.
//!
//! Each check is one GET through the API's routes, so a view costs what
//! its page costs: a client holds the few views its pages show, at most
//! [`MAX_VIEWS`] a type in one request. A view is checked when it is held
//! (`hold`, or a `hello` and `sync` that say every hold), and never pushed
//! when its items change: a page shown keeps itself current as it did
//! (its activities, its thread, the messenger's hints), and re-rendering a
//! whole page for everyone who holds it at every reaction would cost a
//! page a viewer, where an activity costs a few queries for all of them.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use futures::StreamExt;
use futures::future::BoxFuture;
use serde_json::Value;
use tower::ServiceExt;
use una_core::{Error, FieldError, Id, Result};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::ApiRouter;

use crate::sync::{Change, Held, HeldAsk, Part, SyncCtx, SyncSource, version_of};

/// Views of one type a request may hold.
pub const MAX_VIEWS: usize = 64;
/// The largest answer a view is read whole from.
const MAX_VIEW_BYTES: usize = 4 * 1024 * 1024;
/// Views checked at once, per round.
const CONCURRENT: usize = 4;

/// Where each id's view is for the acting profile: the API path
/// (`/api/v1/...`) its GET answers, or none when the id names nothing this
/// type has a view of for them (its tombstone).
pub type Paths =
    for<'a> fn(&'a AppState, Id, &'a [Id]) -> BoxFuture<'a, Result<HashMap<Id, String>>>;

/// A type of view, answered by the GET [`Paths`] names for each id.
pub struct ViewSync {
    /// The source's name (its part of cursors; it keeps none).
    pub name: &'static str,
    /// The entity type it answers, alone: `page`, `messages`, `connections`.
    pub types: &'static [&'static str],
    pub paths: Paths,
    /// Whether an answer that came says the view is gone all the same: a page whose own item, profile or group
    /// refuses the viewer is answered whole, with that block's error.
    pub refused: Option<fn(Id, &Value) -> bool>,
}

/// A view's version: a digest of the answer, with what changes on every
/// read left out, and without a top-level `version` of its own (a page
/// carries the one this makes).
pub fn view_version(answer: &Value) -> String {
    let mut stable = answer.clone();
    if let Value::Object(map) = &mut stable {
        map.remove("version");
    }
    steady(&mut stable);
    version_of(&stable)
}

/// Takes out of `value` what differs between two reads of the same thing:
/// a signed file link's `expires` and `signature` (they are stood for by
/// the rest of the link, which names the file), and view counts.
fn steady(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("views");
            for v in map.values_mut() {
                steady(v);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(steady),
        Value::String(s) if s.contains("/files/") && s.contains("signature=") => {
            if let Some((path, query)) = s.split_once('?') {
                let kept: Vec<&str> = query
                    .split('&')
                    .filter(|p| !p.starts_with("expires=") && !p.starts_with("signature="))
                    .collect();
                *s = if kept.is_empty() {
                    path.to_owned()
                } else {
                    format!("{path}?{}", kept.join("&"))
                };
            }
        }
        _ => {}
    }
}

/// A GET through the API's routes in this process, as `viewer`: its status
/// and its JSON.
async fn get(api: &ApiRouter, viewer: &Viewer, path: &str) -> Result<(StatusCode, Value)> {
    let mut request = Request::builder()
        .method(Method::GET)
        .uri(path)
        .body(Body::empty())
        .map_err(|e| Error::Internal(e.into()))?;
    request
        .extensions_mut()
        .insert(MaybeViewer(Some(viewer.clone())));
    request.extensions_mut().insert(api.clone());
    // From the primary, as every source reads what it compares: a replica that is behind would answer "unchanged",
    // and a view isn't checked again until it is shown again.
    request
        .extensions_mut()
        .insert(una_kernel::http::ReadsPrimary);
    let Ok(response) = api.0.clone().oneshot(request).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), MAX_VIEW_BYTES)
        .await
        .map_err(|e| Error::Internal(e.into()))?;
    Ok((
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

impl ViewSync {
    /// What changed in `held` for `viewer`: views that answer differently,
    /// and tombstones for those whose GET refuses them now.
    async fn check(
        &self,
        state: &AppState,
        viewer: &Viewer,
        profile: Id,
        held: &[&Held],
    ) -> Result<Part> {
        let mut part = Part::default();
        if held.is_empty() {
            return Ok(part);
        }
        if held.len() > MAX_VIEWS {
            return Err(Error::Invalid(vec![FieldError::new(
                "holds",
                "too_many",
                format!("At most {MAX_VIEWS} views of a type."),
            )]));
        }
        // A process that serves no API (a worker) answers nothing of views.
        let Some(api) = state.internal_api() else {
            return Ok(part);
        };
        let ids: Vec<Id> = held.iter().map(|h| h.id).collect();
        let paths = (self.paths)(state, profile, &ids).await?;
        let asked: Vec<(Held, Option<String>)> = held
            .iter()
            .map(|h| ((*h).clone(), paths.get(&h.id).cloned()))
            .collect();
        let answers: Vec<(Held, Option<(StatusCode, Value)>)> = futures::stream::iter(asked)
            .map(|(h, path): (Held, Option<String>)| {
                let api: Arc<ApiRouter> = api.clone();
                let viewer = viewer.clone();
                async move {
                    match path {
                        Some(path) => get(&api, &viewer, &path).await.map(|a| (h, Some(a))),
                        None => Ok((h, None)),
                    }
                }
            })
            .buffered(CONCURRENT)
            .collect::<Vec<Result<_>>>()
            .await
            .into_iter()
            .collect::<Result<_>>()?;
        for (h, answer) in answers {
            match answer {
                None => part.changes.push(Change::gone(&h.kind, h.id)),
                Some((status, body))
                    if status.is_success() && self.refused.is_some_and(|r| r(h.id, &body)) =>
                {
                    part.changes.push(Change::gone(&h.kind, h.id));
                }
                Some((status, body)) if status.is_success() => {
                    let version = view_version(&body);
                    if version != h.version {
                        let mut body = body;
                        if let Value::Object(map) = &mut body
                            && map.contains_key("version")
                        {
                            map.insert("version".into(), Value::String(version.clone()));
                        }
                        part.changes
                            .push(Change::changed(&h.kind, h.id, version, body));
                    }
                }
                Some((StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::GONE, _)) => {
                    part.changes.push(Change::gone(&h.kind, h.id));
                }
                // Anything else (a server's trouble, a limit) says nothing of
                // the view: the next round that checks it asks again.
                Some(_) => {}
            }
        }
        Ok(part)
    }
}

impl SyncSource for ViewSync {
    fn name(&self) -> &'static str {
        self.name
    }

    fn types(&self) -> &'static [&'static str] {
        self.types
    }

    fn sync<'a>(&'a self, ctx: SyncCtx<'a>) -> BoxFuture<'a, Result<Part>> {
        Box::pin(async move {
            self.check(ctx.state, ctx.viewer, ctx.profile, &ctx.held)
                .await
        })
    }

    fn held_many<'a>(
        &'a self,
        state: &'a AppState,
        asks: &'a [HeldAsk<'a>],
    ) -> BoxFuture<'a, Result<Vec<Part>>> {
        Box::pin(async move {
            let mut parts = Vec::with_capacity(asks.len());
            for ask in asks {
                // Rounds over held items are batched for many connections: one that holds too many views is checked
                // for the first `MAX_VIEWS` (a `hello` or `POST /sync` over the cap is refused, to that client alone),
                // and nobody else's round fails for it.
                let held = &ask.held[..ask.held.len().min(MAX_VIEWS)];
                parts.push(self.check(state, ask.viewer, ask.profile, held).await?);
            }
            Ok(parts)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changes_on_every_read_is_left_out_of_a_views_version() {
        let a = serde_json::json!({
            "version": "abc",
            "cells": [{ "blocks": [{ "data": {
                "url": "/api/v1/files/k1?type=image%2Fpng&disposition=inline&expires=100&signature=x",
                "counts": { "reactions": 2, "views": 7 },
            }}]}],
        });
        let b = serde_json::json!({
            "version": "def",
            "cells": [{ "blocks": [{ "data": {
                "url": "/api/v1/files/k1?type=image%2Fpng&disposition=inline&expires=200&signature=y",
                "counts": { "reactions": 2, "views": 9 },
            }}]}],
        });
        assert_eq!(view_version(&a), view_version(&b));
        let c = serde_json::json!({
            "cells": [{ "blocks": [{ "data": {
                "url": "/api/v1/files/k2?type=image%2Fpng&disposition=inline&expires=200&signature=y",
                "counts": { "reactions": 2, "views": 9 },
            }}]}],
        });
        assert_ne!(view_version(&a), view_version(&c), "another file");
        let d = serde_json::json!({
            "cells": [{ "blocks": [{ "data": {
                "url": "/api/v1/files/k1?type=image%2Fpng&disposition=inline&expires=200&signature=y",
                "counts": { "reactions": 3, "views": 9 },
            }}]}],
        });
        assert_ne!(view_version(&a), view_version(&d), "another count");
    }
}
