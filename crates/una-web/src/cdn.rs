//! Purging guests' pages from a CDN by tag (`[web.cdn]`,
//! docs/web-public.md, "Purging").
//!
//! Triggers put the tags of what changed (`content:<id>` when an item's
//! document gets a new version or its row changes who may see it,
//! `profile:<id>` when a profile's name, picture, words or privacy
//! change) in `web_purge_queue`, in the transaction that made the change,
//! whichever path made it. [`DrainPurges`] runs every few seconds and
//! turns what waits there into [`PagesChanged`] events, in batches; the
//! `web.purge` subscriber asks the CDN to purge each event's tags once,
//! remembering the event's id (`web_purges_sent`), since delivery is at
//! least once. Without a CDN the queue is drained and nothing is sent: a
//! page's `ETag` still saves the bytes.
//!
//! One provider: Cloudflare, whose cache purges by the tags pages carry in
//! `Cache-Tag`. Tests put a fake in its place ([`Cdn::set_purger`]).

use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context as _, bail};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_kernel::outbound::{self, Url};
use una_kernel::{AppState, DomainEvent, Envelope, Job};

/// Tags drained into one event.
const BATCH: i64 = 500;
/// Tags in one call: Cloudflare takes at most 30.
const PER_CALL: usize = 30;
/// How long a sent event is remembered against a second delivery.
const REMEMBER: &str = "1 day";

/// The `[web.cdn]` section: where guests' pages are purged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CdnConfig {
    /// `cloudflare`, or empty: no CDN, nothing purged.
    pub provider: String,
    /// The Cloudflare zone the site is served from.
    pub zone_id: String,
    /// A Cloudflare API token with the zone's Cache Purge permission.
    pub api_token: String,
    /// Cloudflare's API.
    pub api_url: String,
}

impl Default for CdnConfig {
    fn default() -> Self {
        Self {
            provider: String::new(),
            zone_id: String::new(),
            api_token: String::new(),
            api_url: "https://api.cloudflare.com/client/v4".into(),
        }
    }
}

/// Asks a CDN to drop what it keeps under some tags.
pub trait Purger: Send + Sync {
    /// Which, for logs: `cloudflare`.
    fn name(&self) -> &'static str;
    fn purge<'a>(&'a self, tags: &'a [String]) -> BoxFuture<'a, anyhow::Result<()>>;
}

/// The CDN this process purges, if `[web.cdn]` names one.
pub struct Cdn {
    purger: RwLock<Option<Arc<dyn Purger>>>,
}

impl Cdn {
    pub(crate) fn new(config: &CdnConfig) -> anyhow::Result<Self> {
        let purger: Option<Arc<dyn Purger>> = match config.provider.as_str() {
            "" => None,
            "cloudflare" => Some(Arc::new(Cloudflare::new(config)?)),
            other => {
                bail!("[web.cdn] provider {other:?} isn't one una-rs purges: cloudflare")
            }
        };
        Ok(Self {
            purger: RwLock::new(purger),
        })
    }

    /// Purges through `purger` instead: a fake, in tests.
    pub fn set_purger(&self, purger: Option<Arc<dyn Purger>>) {
        *self.purger.write().unwrap_or_else(|e| e.into_inner()) = purger;
    }

    fn purger(&self) -> Option<Arc<dyn Purger>> {
        self.purger
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn enabled(&self) -> bool {
        self.purger().is_some()
    }
}

/// Cloudflare's purge by tag (`POST /zones/{zone}/purge_cache`).
struct Cloudflare {
    url: Url,
    token: String,
}

impl Cloudflare {
    fn new(config: &CdnConfig) -> anyhow::Result<Self> {
        let zone = Some(config.zone_id.as_str())
            .filter(|z| !z.is_empty() && z.bytes().all(|b| b.is_ascii_alphanumeric()))
            .context("[web.cdn] zone_id is required for cloudflare, letters and digits")?;
        let token = Some(config.api_token.clone())
            .filter(|t| !t.is_empty())
            .context("[web.cdn] api_token is required for cloudflare")?;
        let url = Url::parse(&format!(
            "{}/zones/{zone}/purge_cache",
            config.api_url.trim_end_matches('/')
        ))
        .context("[web.cdn] api_url")?;
        Ok(Self { url, token })
    }
}

#[derive(Deserialize)]
struct CloudflareAnswer {
    success: bool,
}

impl Purger for Cloudflare {
    fn name(&self) -> &'static str {
        "cloudflare"
    }

    fn purge<'a>(&'a self, tags: &'a [String]) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let client = outbound::pinned(&self.url, false).await?;
            let body = serde_json::to_vec(&serde_json::json!({ "tags": tags }))?;
            let response = client
                .post(self.url.clone())
                .bearer_auth(&self.token)
                .header("content-type", "application/json")
                .body(body)
                .send()
                .await
                // Without the URL, which holds nothing secret, but the
                // error should say only what failed.
                .map_err(|e| anyhow::anyhow!("cloudflare: {}", e.without_url()))?;
            let status = response.status();
            let answer: Option<CloudflareAnswer> = response.json().await.ok();
            if !status.is_success() || !answer.is_some_and(|a| a.success) {
                bail!("cloudflare refused the purge ({status})");
            }
            Ok(())
        })
    }
}

/// Some of what guests' pages show changed: purge these tags.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PagesChanged {
    pub tags: Vec<String>,
}

impl DomainEvent for PagesChanged {
    const TYPE: &'static str = "web.pages_changed";
}

/// Turns the tags waiting in `web_purge_queue` into [`PagesChanged`]
/// events, a batch at a time, each in the transaction that takes them
/// off the queue. Without a CDN they're taken off and dropped.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct DrainPurges;

impl Job for DrainPurges {
    const KIND: &'static str = "web.drain_purges";
    const MAX_ATTEMPTS: i32 = 3;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let enabled = state.ext::<Cdn>().enabled();
        una_kernel::jobs::in_batches(BATCH as u64, Duration::from_secs(20), || {
            let state = state.clone();
            async move {
                let mut tx = state.db().rw().begin().await?;
                let tags = sqlx::query_scalar!(
                    "DELETE FROM web_purge_queue WHERE tag IN (
                         SELECT tag FROM web_purge_queue ORDER BY queued_at
                         LIMIT $1 FOR UPDATE SKIP LOCKED)
                     RETURNING tag",
                    BATCH,
                )
                .fetch_all(&mut *tx)
                .await?;
                if enabled && !tags.is_empty() {
                    una_kernel::publish(&mut tx, state.ids(), &PagesChanged { tags: tags.clone() })
                        .await
                        .map_err(|e| sqlx::Error::Protocol(format!("{e:#}")))?;
                }
                tx.commit().await?;
                Ok(tags.len() as u64)
            }
        })
        .await?;
        Ok(())
    }
}

/// Forgets sent events after a day.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct PruneSent;

impl Job for PruneSent {
    const KIND: &'static str = "web.prune_purges";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        una_kernel::jobs::in_batches(1000, Duration::from_secs(30), || {
            let state = state.clone();
            async move {
                Ok(sqlx::query!(
                    "DELETE FROM web_purges_sent WHERE event_id IN (
                         SELECT event_id FROM web_purges_sent
                         WHERE sent_at < now() - $1::text::interval LIMIT 1000)",
                    REMEMBER,
                )
                .execute(state.db().rw())
                .await?
                .rows_affected())
            }
        })
        .await?;
        Ok(())
    }
}

/// The `web.purge` subscriber: asks the CDN to purge the event's tags,
/// once per event.
pub(crate) async fn purge(state: AppState, event: Envelope<PagesChanged>) -> anyhow::Result<()> {
    let Some(purger) = state.ext::<Cdn>().purger() else {
        return Ok(());
    };
    let sent = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM web_purges_sent WHERE event_id = $1) AS "sent!""#,
        event.id.get(),
    )
    .fetch_one(state.db().rw())
    .await?;
    if sent {
        return Ok(());
    }
    for tags in event.event.tags.chunks(PER_CALL) {
        purger
            .purge(tags)
            .await
            .with_context(|| format!("purging {} tags from {}", tags.len(), purger.name()))?;
    }
    sqlx::query!(
        "INSERT INTO web_purges_sent (event_id) VALUES ($1) ON CONFLICT DO NOTHING",
        event.id.get(),
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_and_cloudflare_needs_its_zone_and_token() {
        assert!(!Cdn::new(&CdnConfig::default()).unwrap().enabled());
        let cloudflare = |zone: Option<&str>, token: Option<&str>| CdnConfig {
            provider: "cloudflare".into(),
            zone_id: zone.unwrap_or_default().to_owned(),
            api_token: token.unwrap_or_default().to_owned(),
            ..CdnConfig::default()
        };
        assert!(
            Cdn::new(&cloudflare(Some("abc123"), Some("t")))
                .unwrap()
                .enabled()
        );
        assert!(Cdn::new(&cloudflare(None, Some("t"))).is_err());
        assert!(Cdn::new(&cloudflare(Some("abc"), None)).is_err());
        assert!(Cdn::new(&cloudflare(Some("a/../b"), Some("t"))).is_err());
        let other = CdnConfig {
            provider: "akamai".into(),
            ..CdnConfig::default()
        };
        assert!(Cdn::new(&other).is_err());
    }
}
