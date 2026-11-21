//! The signed tokens providers take: APNs a provider token signed with the
//! team's ES256 key, Google an assertion signed with the service account's
//! RS256 key, exchanged for an access token, and web push services a VAPID
//! token signed with the server's ES256 key. The signing is
//! `una_kernel::jose`'s; what is kept here is push's own.

use std::time::{Duration, Instant};

pub(crate) use una_kernel::jose::{SigningKey as Key, pem_der};

/// A bearer token kept until shortly before it expires.
#[derive(Default)]
pub(crate) struct Cached(std::sync::Mutex<Option<(String, Instant)>>);

impl Cached {
    pub(crate) fn get(&self) -> Option<String> {
        let held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        held.as_ref()
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(token, _)| token.clone())
    }

    pub(crate) fn set(&self, token: String, valid_for: Duration) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((token, Instant::now() + valid_for));
    }

    /// Forgets it, when the provider refused it.
    pub(crate) fn clear(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Seconds since the epoch.
pub(crate) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
