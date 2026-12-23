//! Purging guests' pages from a CDN by tag (`[web.cdn]`,
//! docs/web-public.md, "Purging").
//!
//! Triggers put the tags of what changed (`content:<id>` when an item's
//! document gets a new version or its row changes who may see it,
//! `profile:<id>` when a profile's name, picture, words or privacy
//! change) in `web_purge_queue`, in the transaction that made the change,
//! whichever path made it. [`DrainPurges`] runs every few seconds and
//! turns what waits there into [`PagesChanged`] events of one call's tags
//! each; the `web.purge` subscriber asks the CDN to purge each event's tags
//! once, remembering the event's id (`web_purges_sent`), since delivery is
//! at least once. When more than [`EVERYTHING_AT`] tags wait (an import, a
//! moderation sweep), or an admin's change queued [`SITE`], which every
//! page carries, one event purges `site` instead. The job also tells the
//! triggers whether there is a CDN (`web_cdn`): without one they queue
//! nothing, and a page's `ETag` still saves the bytes.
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

/// Tags drained in one transaction.
const BATCH: i64 = 500;
/// Tags in one event, and so in one call: Cloudflare takes up to 100 tags
/// in a purge on every plan.
const PER_CALL: usize = 100;
/// The tag every page for guests carries: purging it purges them all.
pub(crate) const SITE: &str = "site";
/// Past this many tags waiting, one purge of [`SITE`] does instead: fewer
/// calls than the provider's rate limit would let through.
pub const EVERYTHING_AT: i64 = 1_000;
/// The longest a refused call waits for the `Retry-After` it was told.
const MAX_RETRY_AFTER: Duration = Duration::from_mins(1);
/// How long a sent event is remembered against a second delivery.
const REMEMBER: &str = "1 day";

/// The `[web.cdn]` section: where guests' pages are purged. Its `Debug`
/// leaves the token out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CdnConfig {
    /// `cloudflare`, or empty: no CDN, nothing purged.
    pub provider: String,
    /// The Cloudflare zone the site is served from.
    pub zone_id: String,
    /// A Cloudflare API token with the zone's Cache Purge permission.
    pub api_token: String,
    /// Cloudflare's API, over https.
    pub api_url: String,
}

impl std::fmt::Debug for CdnConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CdnConfig")
            .field("provider", &self.provider)
            .field("zone_id", &self.zone_id)
            .field(
                "api_token",
                &if self.api_token.is_empty() {
                    ""
                } else {
                    "<redacted>"
                },
            )
            .field("api_url", &self.api_url)
            .finish()
    }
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
        // The token goes in a header: never in the clear.
        if url.scheme() != "https" {
            bail!("[web.cdn] api_url must be https");
        }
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
            // A call over the zone's rate limit waits as long as it is told
            // to, once; past that the job's retries take over.
            for attempt in 0..2 {
                let request = client
                    .post(self.url.clone())
                    .bearer_auth(&self.token)
                    .header("content-type", "application/json")
                    .body(body.clone());
                let response = outbound::send(request)
                    .await
                    // Without the URL, which holds nothing secret, but the
                    // error should say only what failed.
                    .map_err(|e| anyhow::anyhow!("cloudflare: {}", e.without_url()))?;
                let status = response.status();
                if status == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt == 0 {
                    let wait = retry_after(response.headers());
                    tokio::time::sleep(wait).await;
                    continue;
                }
                let answer: Option<CloudflareAnswer> = response
                    .bytes()
                    .await
                    .ok()
                    .and_then(|body| serde_json::from_slice(&body).ok());
                if !status.is_success() || !answer.is_some_and(|a| a.success) {
                    bail!("cloudflare refused the purge ({status})");
                }
                return Ok(());
            }
            bail!("cloudflare refused the purge (429 twice)")
        })
    }
}

/// How long a `429` says to wait: its `Retry-After` in seconds, at most
/// [`MAX_RETRY_AFTER`]; a second without one.
fn retry_after(headers: &reqwest::header::HeaderMap) -> Duration {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or(Duration::from_secs(1))
        .min(MAX_RETRY_AFTER)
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
/// events of [`PER_CALL`] tags, a batch at a time, each in the
/// transaction that takes them off the queue; past [`EVERYTHING_AT`]
/// waiting, or when [`SITE`] waits, one event of `site`. Without a CDN
/// they're taken off and dropped. Sets `web_cdn` first, so the triggers
/// queue only while there is a CDN.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct DrainPurges;

impl Job for DrainPurges {
    const KIND: &'static str = "web.drain_purges";
    const MAX_ATTEMPTS: i32 = 3;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let enabled = state.ext::<Cdn>().enabled();
        sqlx::query!(
            "UPDATE web_cdn SET enabled = $1 WHERE enabled IS DISTINCT FROM $1",
            enabled,
        )
        .execute(state.db().rw())
        .await?;
        let everything = enabled
            && sqlx::query_scalar!(
                r#"SELECT (SELECT count(*) FROM (SELECT 1 FROM web_purge_queue LIMIT $1::bigint + 1) w) > $1::bigint
                          OR EXISTS (SELECT 1 FROM web_purge_queue WHERE tag = $2) AS "everything!""#,
                EVERYTHING_AT,
                SITE,
            )
            .fetch_one(state.db().rw())
            .await?;
        // Taken off first and then purged as one: whatever is queued
        // meanwhile changed before the purge is sent, so it is covered.
        let publish = enabled && !everything;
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
                if publish {
                    for tags in tags.chunks(PER_CALL) {
                        changed(&mut tx, &state, tags.to_vec()).await?;
                    }
                }
                tx.commit().await?;
                Ok(tags.len() as u64)
            }
        })
        .await?;
        if everything {
            let mut tx = state.db().rw().begin().await?;
            changed(&mut tx, &state, vec![SITE.to_owned()]).await?;
            tx.commit().await?;
        }
        Ok(())
    }
}

async fn changed(
    tx: &mut sqlx::PgConnection,
    state: &AppState,
    tags: Vec<String>,
) -> sqlx::Result<()> {
    una_kernel::publish(tx, state.ids(), &PagesChanged { tags })
        .await
        .map_err(|e| sqlx::Error::Protocol(format!("{e:#}")))?;
    Ok(())
}

/// The tag of the build this process serves, if it serves one.
fn served_build(state: &AppState) -> Option<String> {
    let web = state.try_ext::<crate::Web>()?;
    web.build().map(|build| build.tag().to_owned())
}

/// This process starts serving pages: records its build's tag in
/// `web_cdn` and, when that is another build than the one recorded (a
/// deploy) and a CDN is configured, queues [`SITE`], so the next drain
/// purges every page the CDN kept from the old build, whose chunks this
/// build doesn't have. A restart of the same build queues nothing.
/// `una serve` calls it after [`crate::serve`]; nothing happens in a
/// process without a build.
pub async fn announce_build(state: &AppState) -> anyhow::Result<()> {
    let Some(tag) = served_build(state) else {
        return Ok(());
    };
    let enabled = state.ext::<Cdn>().enabled();
    // One statement: two processes of the new build starting together
    // queue it once, since the second's UPDATE finds the tag already set.
    sqlx::query!(
        "WITH changed AS (
             UPDATE web_cdn SET build = $1 WHERE build IS DISTINCT FROM $1 RETURNING 1)
         INSERT INTO web_purge_queue (tag)
         SELECT $2 FROM changed WHERE $3
         ON CONFLICT (tag) DO NOTHING",
        tag,
        SITE,
        enabled,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

/// This process stops serving pages: when its build is no longer the
/// recorded one (a rolling deploy has started the next), queues [`SITE`]
/// again, since the CDN may have taken pages of the old build from this
/// process after the new build's first purge. `una serve` calls it on
/// shutdown.
pub async fn retire_build(state: &AppState) -> anyhow::Result<()> {
    let Some(tag) = served_build(state) else {
        return Ok(());
    };
    if !state.ext::<Cdn>().enabled() {
        return Ok(());
    }
    sqlx::query!(
        "INSERT INTO web_purge_queue (tag)
         SELECT $2 FROM web_cdn WHERE build IS DISTINCT FROM $1
         ON CONFLICT (tag) DO NOTHING",
        tag,
        SITE,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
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
        let cleartext = CdnConfig {
            api_url: "http://api.cloudflare.com/client/v4".into(),
            ..cloudflare(Some("abc"), Some("t"))
        };
        assert!(Cdn::new(&cleartext).is_err());
        let other = CdnConfig {
            provider: "akamai".into(),
            ..CdnConfig::default()
        };
        assert!(Cdn::new(&other).is_err());
    }

    #[test]
    fn the_token_is_never_printed() {
        let config = CdnConfig {
            provider: "cloudflare".into(),
            zone_id: "abc".into(),
            api_token: "very-secret-token".into(),
            ..CdnConfig::default()
        };
        let printed = format!("{config:?}");
        assert!(!printed.contains("very-secret-token"), "{printed}");
        assert!(printed.contains("<redacted>"), "{printed}");
    }

    #[test]
    fn a_refusal_waits_what_it_says_and_no_longer() {
        let mut headers = reqwest::header::HeaderMap::new();
        assert_eq!(retry_after(&headers), Duration::from_secs(1));
        headers.insert(reqwest::header::RETRY_AFTER, "7".parse().unwrap());
        assert_eq!(retry_after(&headers), Duration::from_secs(7));
        headers.insert(reqwest::header::RETRY_AFTER, "3600".parse().unwrap());
        assert_eq!(retry_after(&headers), MAX_RETRY_AFTER);
    }
}
