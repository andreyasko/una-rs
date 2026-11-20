//! Writes made offline wait in `localStorage` with the Idempotency-Key they
//! were given when made, and are sent in order when the connection returns.
//! (The Solid spike uses IndexedDB; `localStorage` keeps this one short.)

use leptos::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Write {
    pub key: String,
    pub method: String,
    pub path: String,
    pub body: Option<serde_json::Value>,
    pub target: String,
}

#[derive(Clone, Copy)]
pub struct Outbox {
    pub pending: RwSignal<Vec<Write>>,
    pub online: RwSignal<bool>,
}

const STORE: &str = "una-outbox";

impl Outbox {
    /// Created on the server too, empty: what's queued is read only after hydration.
    pub fn provide() -> Self {
        let outbox = Outbox { pending: RwSignal::new(vec![]), online: RwSignal::new(true) };
        provide_context(outbox);
        #[cfg(feature = "hydrate")]
        Effect::new(move |_| {
            outbox.online.set(window().navigator().on_line());
            outbox.pending.set(load());
            outbox.flush();
            let _ = window_event_listener(leptos::ev::online, move |_| {
                outbox.online.set(true);
                outbox.flush();
            });
            let _ = window_event_listener(leptos::ev::offline, move |_| outbox.online.set(false));
        });
        outbox
    }

    pub fn enqueue(self, method: &str, path: String, body: Option<serde_json::Value>, target: String) {
        #[cfg(feature = "hydrate")]
        {
            let key = window().crypto().map(|c| c.random_uuid()).unwrap_or_default();
            self.pending.update(|p| {
                p.retain(|w| w.target != target); // a later write to the same target replaces an unsent one
                p.push(Write { key, method: method.into(), path, body, target });
            });
            save(&self.pending.get_untracked());
            self.flush();
        }
        #[cfg(not(feature = "hydrate"))]
        let _ = (method, path, body, target);
    }

    pub fn flush(self) {
        #[cfg(feature = "hydrate")]
        leptos::task::spawn_local(async move {
            if !window().navigator().on_line() {
                return;
            }
            while let Some(w) = self.pending.get_untracked().first().cloned() {
                let status = match crate::app::send(&w.method, &w.path, w.body.clone(), &w.key).await {
                    Ok(s) => s,
                    Err(_) => break, // still offline: keep it, keep the order
                };
                // 5xx and 429 are retried later with the same key; any other answer is final.
                if status >= 500 || status == 429 {
                    break;
                }
                self.pending.update(|p| p.retain(|x| x.key != w.key));
                save(&self.pending.get_untracked());
            }
        });
    }
}

#[cfg(feature = "hydrate")]
fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

#[cfg(feature = "hydrate")]
fn load() -> Vec<Write> {
    storage()
        .and_then(|s| s.get_item(STORE).ok().flatten())
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

#[cfg(feature = "hydrate")]
fn save(writes: &[Write]) {
    if let Some(s) = storage() {
        let _ = s.set_item(STORE, &serde_json::to_string(writes).unwrap_or_default());
    }
}

#[cfg(not(feature = "hydrate"))]
#[allow(dead_code)]
const _: &str = STORE;
