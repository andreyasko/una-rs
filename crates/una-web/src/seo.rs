//! What search engines read besides the pages: `robots.txt`, from the
//! `web` settings, and the sitemaps (docs/web-public.md, "Sitemaps").
//!
//! `/sitemap.xml` is an index of sitemaps of at most `sitemap_urls`
//! addresses each: the layout's pages guests get as HTML, items guests may
//! see, and profiles and groups guests may see. A sitemap is named by the
//! first id it holds (`/sitemaps/content/<id>.xml`) and is one keyset
//! query. The index numbers every row it names, so each node keeps it in
//! memory for [`HELD`] and one request an hour pays for that; concurrent
//! requests wait for the one computing it. Only the sitemaps the held index
//! names are answered, each kept by the node for as long (at most
//! [`HELD_BYTES`] of them; one dropped for room is made again when it is
//! next asked for, never refused): any other number is not found without a
//! query, so asking for many costs the origin nothing. A node makes at
//! most [`BUILDS`] sitemaps at once, and one start once however many ask
//! for it, so asking for more starts than it keeps, in turn, costs that
//! many queries at a time and no more; the rest wait their turn. Each path answers
//! only in its exact form: with a query string, or a start spelled with a
//! leading zero, it is not found, so the variants a CDN keys apart all
//! cost nothing either. What guests may see is the rule
//! every list uses (`una_content::push_visible`, for a guest), and for
//! profiles their `visible_to`, their status and a group's privacy.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use chrono::{DateTime, Utc};
use sqlx::{Postgres, QueryBuilder, Row};
use una_content::{ViewerCtx, push_visible};
use una_core::Id;
use una_kernel::AppState;

use crate::WebSettings;
use crate::public::render::{RENDERERS, SPLASH, item_href};

/// Item kinds whose pages guests get as HTML.
const KINDS: &[&str] = &[
    "post",
    "discussion",
    "feed_post",
    "photo",
    "video",
    "file",
    "album",
    "event",
];
/// Crawlers come back often; a CDN keeps these an hour.
const CACHE: HeaderValue = HeaderValue::from_static("public, max-age=3600, s-maxage=3600");
/// How long a node keeps the index and the sitemaps.
const HELD: Duration = Duration::from_hours(1);
/// The most bytes of sitemaps a node keeps; past it the oldest go, and
/// are made again when next asked for. A sitemap of 50,000 addresses is
/// about 5 MB.
const HELD_BYTES: usize = 64 << 20;
/// The most bytes of sitemaps a node has at all: those it keeps, and those
/// it dropped for room that an answer is still sending. One made past it
/// waits for such an answer to end.
const ALIVE_BYTES: usize = 2 * HELD_BYTES;
/// Sitemaps a node makes at once, whatever is asked. Each is a query of up
/// to `sitemap_urls` rows, so asking for more starts than a node keeps, in
/// turn, costs this many queries at a time; it used to be refused instead
/// (a `503` until the start's hour was up), which let anyone keep most of
/// a big site's sitemaps from its crawlers by asking for each once.
const BUILDS: usize = 2;

/// What the sitemaps' answers are made for: the sitemap's size and the
/// origin.
type Made = (i64, String);

/// The index, the pages' sitemap and the sitemaps the index names, as
/// last made, by node. A sitemap the index doesn't name isn't made: each
/// is a query of `sitemap_urls` rows, and its number is the asker's.
pub(crate) struct Held {
    index: Slot<Index>,
    pages: Slot<Bytes>,
    sitemaps: std::sync::Mutex<Sitemaps>,
    /// The most bytes of sitemaps kept ([`HELD_BYTES`]).
    cap: usize,
    /// A place for each sitemap being made ([`BUILDS`]).
    builds: tokio::sync::Semaphore,
    /// A permit for each byte of a sitemap the node may have, `alive` in
    /// all ([`ALIVE_BYTES`]).
    room: Arc<tokio::sync::Semaphore>,
    alive: usize,
}

impl Default for Held {
    fn default() -> Self {
        Self::of(HELD_BYTES, ALIVE_BYTES)
    }
}

/// A sitemap's body with its room of the node's [`ALIVE_BYTES`], given
/// back when its last copy goes: the one the node keeps, and the one in
/// each answer still being sent.
struct Roomed {
    body: Bytes,
    _room: tokio::sync::OwnedSemaphorePermit,
}

impl AsRef<[u8]> for Roomed {
    fn as_ref(&self) -> &[u8] {
        &self.body
    }
}

/// The index's body, and the sitemaps it names.
struct Index {
    body: Bytes,
    starts: HashSet<(Section, i64)>,
}

/// One answer, made at most [`HELD`] ago for its [`Made`]; others asking
/// while it is made wait for it.
struct Slot<T> {
    made: tokio::sync::Mutex<Option<(Made, Instant, Arc<T>)>>,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            made: tokio::sync::Mutex::new(None),
        }
    }
}

impl<T> Slot<T> {
    async fn get<F>(&self, key: Made, make: F) -> anyhow::Result<Arc<T>>
    where
        F: AsyncFnOnce() -> anyhow::Result<T>,
    {
        let mut made = self.made.lock().await;
        if let Some((k, at, value)) = made.as_ref()
            && *k == key
            && at.elapsed() < HELD
        {
            return Ok(value.clone());
        }
        let value = Arc::new(make().await?);
        *made = Some((key, Instant::now(), value.clone()));
        Ok(value)
    }
}

type SitemapKey = (Section, i64, Made);

/// The sitemaps kept, at most [`HELD_BYTES`] of them, and the ones being
/// made, which others asking for the same wait for.
#[derive(Default)]
struct Sitemaps {
    /// When each was made; `None`: the start had nothing from there on.
    done: HashMap<SitemapKey, (Instant, Option<Bytes>)>,
    bytes: usize,
    making: HashMap<SitemapKey, Arc<tokio::sync::Mutex<()>>>,
}

impl Sitemaps {
    /// The sitemap kept for `key` (`Some(None)`: there is none); `None`:
    /// it is to be made, never made, made over [`HELD`] ago or dropped for
    /// room alike.
    fn lookup(&self, key: &SitemapKey) -> Option<Option<Bytes>> {
        self.done
            .get(key)
            .filter(|(at, _)| at.elapsed() < HELD)
            .map(|(_, body)| body.clone())
    }

    /// Drops the oldest kept until `more` bytes fit under `cap` beside
    /// the rest, or none is left.
    fn fit(&mut self, more: usize, cap: usize) {
        while self.bytes + more > cap {
            let Some(oldest) = self
                .done
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some((_, body)) = self.done.remove(&oldest) {
                self.bytes -= body.map_or(0, |b| b.len());
            }
        }
    }

    /// Keeps `body`, dropping the oldest others for room for it under
    /// `cap` bytes; one larger than that is kept alone.
    fn keep(&mut self, key: SitemapKey, body: Option<Bytes>, cap: usize) {
        if let Some((_, old)) = self.done.remove(&key) {
            self.bytes -= old.map_or(0, |b| b.len());
        }
        let len = body.as_ref().map_or(0, Bytes::len);
        self.fit(len, cap);
        self.bytes += len;
        self.done.insert(key, (Instant::now(), body));
    }
}

impl Held {
    /// One that keeps `cap` bytes of sitemaps and has at most `alive`.
    fn of(cap: usize, alive: usize) -> Self {
        Self {
            index: Slot::default(),
            pages: Slot::default(),
            sitemaps: std::sync::Mutex::default(),
            cap,
            builds: tokio::sync::Semaphore::new(BUILDS),
            room: Arc::new(tokio::sync::Semaphore::new(alive)),
            alive,
        }
    }

    fn sitemaps(&self) -> std::sync::MutexGuard<'_, Sitemaps> {
        self.sitemaps.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The sitemap `key` names (`None`: there is none): the one kept, made
    /// at most [`HELD`] ago, else made now by `make`, whatever else was
    /// asked for. Others asking for the same one meanwhile wait for it.
    async fn sitemap<F>(&self, key: SitemapKey, make: F) -> anyhow::Result<Option<Bytes>>
    where
        F: AsyncFnOnce() -> anyhow::Result<Option<Bytes>>,
    {
        let making = {
            let mut sitemaps = self.sitemaps();
            if let Some(kept) = sitemaps.lookup(&key) {
                return Ok(kept);
            }
            sitemaps.making.entry(key.clone()).or_default().clone()
        };
        let _making = making.lock().await;
        if let Some(kept) = self.sitemaps().lookup(&key) {
            return Ok(kept);
        }
        let made = self.build(make).await;
        let mut sitemaps = self.sitemaps();
        sitemaps.making.remove(&key);
        let body = made?;
        sitemaps.keep(key, body.clone(), self.cap);
        Ok(body)
    }

    /// Makes a sitemap in one of the node's [`BUILDS`] places, waiting for
    /// one, and gives its body its room of what the node may have
    /// ([`Roomed`]), waiting for that too, in its place: no more are made
    /// while there is no room for them.
    async fn build<F>(&self, make: F) -> anyhow::Result<Option<Bytes>>
    where
        F: AsyncFnOnce() -> anyhow::Result<Option<Bytes>>,
    {
        let _place = self.builds.acquire().await?;
        let Some(body) = make().await? else {
            return Ok(None);
        };
        // What is kept gives way first, so the wait is only ever for
        // answers still sending what was dropped.
        self.sitemaps().fit(body.len(), self.cap);
        let bytes = u32::try_from(body.len().min(self.alive)).unwrap_or(u32::MAX);
        let room = self.room.clone().acquire_many_owned(bytes).await?;
        Ok(Some(Bytes::from_owner(Roomed { body, _room: room })))
    }
}

/// Which sitemap of the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Section {
    Content,
    Profiles,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Profiles => "profiles",
        }
    }
}

/// What a path of this module's is, when it is one.
#[derive(Debug)]
pub(crate) enum Seo {
    Robots,
    Index,
    Pages,
    Sitemap(Section, Id),
    /// One of these, but not in its exact form (a query string, a start
    /// with a leading zero): not found, without a query.
    Inexact,
}

/// The path as this module answers it, with `query` the request's query
/// string: only the bare path is one of these.
pub(crate) fn parse(path: &str, query: Option<&str>) -> Option<Seo> {
    let seo = exact(path)?;
    Some(if query.is_some() { Seo::Inexact } else { seo })
}

fn exact(path: &str) -> Option<Seo> {
    match path {
        "/robots.txt" => return Some(Seo::Robots),
        "/sitemap.xml" => return Some(Seo::Index),
        "/sitemaps/pages.xml" => return Some(Seo::Pages),
        _ => {}
    }
    let rest = path.strip_prefix("/sitemaps/")?;
    let (section, file) = rest.split_once('/')?;
    let section = match section {
        "content" => Section::Content,
        "profiles" => Section::Profiles,
        _ => return None,
    };
    let start = file.strip_suffix(".xml")?;
    if start.is_empty() || !start.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id: i64 = start.parse().ok()?;
    // `012.xml` is `12.xml` to the number, and another key to a CDN.
    if id.to_string() != start {
        return Some(Seo::Inexact);
    }
    Some(Seo::Sitemap(section, Id::from_raw(id)))
}

pub(crate) async fn answer(state: &AppState, seo: Seo) -> Response {
    let settings = state.settings().get::<WebSettings>();
    let origin = state
        .config()
        .http
        .public_url
        .trim_end_matches('/')
        .to_owned();
    let result = match seo {
        Seo::Robots => Ok(robots(&settings, &origin)),
        Seo::Inexact => return not_found(),
        Seo::Index if settings.sitemap => index(state, &settings, &origin).await,
        Seo::Pages if settings.sitemap => pages(state, &origin).await,
        Seo::Sitemap(section, start) if settings.sitemap => {
            sitemap(state, &settings, &origin, section, start).await
        }
        _ => return not_found(),
    };
    match result {
        Ok(Answer::Found(content_type, body)) => {
            let mut response = Response::new(Body::from(body));
            let headers = response.headers_mut();
            headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
            headers.insert(CACHE_CONTROL, CACHE);
            response
        }
        Ok(Answer::None) => not_found(),
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "a sitemap failed");
            unavailable()
        }
    }
}

/// A `503`: making the answer failed.
fn unavailable() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn not_found() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// What a path of this module's answers.
enum Answer {
    /// Its type and body.
    Found(&'static str, Bytes),
    /// Nothing: a `404`.
    None,
}

impl From<Option<(&'static str, Bytes)>> for Answer {
    fn from(found: Option<(&'static str, Bytes)>) -> Self {
        found.map_or(Self::None, |(content_type, body)| {
            Self::Found(content_type, body)
        })
    }
}

fn robots(settings: &WebSettings, origin: &str) -> Answer {
    let mut body = settings.robots_txt.trim_end().to_owned();
    body.push('\n');
    if settings.sitemap {
        body.push_str(&format!("\nSitemap: {origin}/sitemap.xml\n"));
    }
    Answer::Found("text/plain; charset=utf-8", body.into())
}

/// Items a guest may see, of the kinds with pages: `c` is `content`.
fn push_items(query: &mut QueryBuilder<Postgres>) {
    query.push("c.kind = ANY(");
    query.push_bind(KINDS.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>());
    query.push(") AND ");
    push_visible(query, "c", &ViewerCtx::guest());
}

fn made(settings: &WebSettings, origin: &str) -> Made {
    (i64::from(settings.sitemap_urls.max(1)), origin.to_owned())
}

/// The index as this node holds it, made now if it holds none.
async fn held_index(
    state: &AppState,
    held: &Held,
    settings: &WebSettings,
    origin: &str,
) -> anyhow::Result<Arc<Index>> {
    let key = made(settings, origin);
    let size = key.0;
    held.index
        .get(key, async || make_index(state, size, origin).await)
        .await
}

async fn index(state: &AppState, settings: &WebSettings, origin: &str) -> anyhow::Result<Answer> {
    let Some(held) = state.try_ext::<Held>() else {
        return Ok(Answer::None);
    };
    let index = held_index(state, &held, settings, origin).await?;
    Ok(Answer::Found(XML, index.body.clone()))
}

const XML: &str = "application/xml; charset=utf-8";

/// The index: where each sitemap of `size` addresses starts, found by
/// numbering the rows guests may see.
async fn make_index(state: &AppState, size: i64, origin: &str) -> anyhow::Result<Index> {
    let mut query = QueryBuilder::new(
        "SELECT id FROM (SELECT c.id, row_number() OVER (ORDER BY c.id) AS n FROM content c WHERE ",
    );
    push_items(&mut query);
    query.push(") s WHERE (n - 1) % ");
    query.push_bind(size);
    query.push(" = 0 ORDER BY id");
    let content: Vec<i64> = query
        .build()
        .fetch_all(state.db().ro())
        .await?
        .iter()
        .map(|row| row.get(0))
        .collect();
    // Profiles a guest may see: of the site's own workspace, active, open to the public and, for a
    // group, not secret.
    let profiles = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM (
               SELECT p.id, row_number() OVER (ORDER BY p.id) AS n
               FROM profiles p LEFT JOIN groups g ON g.id = p.id
               WHERE p.status = 'active' AND p.visible_to = 'public' AND p.workspace_id = $2
                 AND (p.kind <> 'group' OR g.visibility IN ('public', 'closed'))) s
           WHERE (n - 1) % $1 = 0 ORDER BY id"#,
        size,
        una_identity::HOME_WORKSPACE.get(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    let mut entry = |path: String| {
        body.push_str(&format!(
            "<sitemap><loc>{}{}</loc></sitemap>\n",
            origin,
            xml(&path)
        ));
    };
    entry("/sitemaps/pages.xml".into());
    let mut starts = HashSet::new();
    for (section, ids) in [(Section::Content, content), (Section::Profiles, profiles)] {
        for start in ids {
            entry(format!("/sitemaps/{}/{start}.xml", section.name()));
            starts.insert((section, start));
        }
    }
    body.push_str("</sitemapindex>\n");
    Ok(Index {
        body: body.into(),
        starts,
    })
}

/// The layout's pages guests get as HTML that name nothing (`/about`,
/// `/posts`, not `/posts/{id}`): open to guests, with a block of a kind
/// una-rs renders that guests may see on the web. The home page always;
/// the app's own pages (sign-in, Studio) never.
async fn pages(state: &AppState, origin: &str) -> anyhow::Result<Answer> {
    let Some(held) = state.try_ext::<Held>() else {
        return Ok(Answer::None);
    };
    let body = held
        .pages
        .get((0, origin.to_owned()), async || {
            let kinds: Vec<String> = RENDERERS
                .iter()
                .map(|(kind, _)| *kind)
                .filter(|kind| *kind != SPLASH)
                .map(str::to_owned)
                .collect();
            let uris: Vec<String> = sqlx::query_scalar!(
                r#"SELECT p.uri FROM pages p
                   WHERE strpos(p.uri, '{') = 0 AND p.uri <> '/'
                     AND (p.visible_to IS NULL OR 'guest' = ANY(p.visible_to))
                     AND EXISTS (
                         SELECT 1 FROM page_blocks b
                         WHERE b.page_id = p.id AND b.enabled AND b.kind = ANY($1)
                           AND (b.visible_to IS NULL OR 'guest' = ANY(b.visible_to))
                           AND (b.platforms IS NULL OR 'web' = ANY(b.platforms)))
                   ORDER BY p.uri"#,
                &kinds,
            )
            .fetch_all(state.db().ro())
            .await?;
            let urls = std::iter::once("/".to_owned())
                .chain(
                    uris.into_iter()
                        .filter(|uri| !crate::public::is_app_path(uri)),
                )
                .map(|uri| (uri, None));
            Ok(urlset(origin, urls))
        })
        .await?;
    Ok(Answer::Found(XML, Bytes::clone(&body)))
}

/// A sitemap the held index names: anything else is not found, without a
/// query. Kept by the node for [`HELD`], as the index is, while there is
/// room, and made again when it isn't kept; one whose first
/// row has gone since the index named it lists from the next, overlapping
/// the one after it until the index is made again, which crawlers don't
/// mind.
async fn sitemap(
    state: &AppState,
    settings: &WebSettings,
    origin: &str,
    section: Section,
    start: Id,
) -> anyhow::Result<Answer> {
    let Some(held) = state.try_ext::<Held>() else {
        return Ok(Answer::None);
    };
    let index = held_index(state, &held, settings, origin).await?;
    if !index.starts.contains(&(section, start.get())) {
        return Ok(Answer::None);
    }
    let key = (section, start.get(), made(settings, origin));
    let size = key.2.0;
    let body = held
        .sitemap(key, async || {
            make_sitemap(state, origin, section, start, size).await
        })
        .await?;
    Ok(body.map(|body| (XML, body)).into())
}

async fn make_sitemap(
    state: &AppState,
    origin: &str,
    section: Section,
    start: Id,
    size: i64,
) -> anyhow::Result<Option<Bytes>> {
    let rows: Vec<(i64, String, DateTime<Utc>)> = match section {
        Section::Content => {
            let mut query =
                QueryBuilder::new("SELECT c.id, c.kind, c.updated_at FROM content c WHERE ");
            push_items(&mut query);
            query.push(" AND c.id >= ");
            query.push_bind(start.get());
            query.push(" ORDER BY c.id LIMIT ");
            query.push_bind(size);
            query
                .build()
                .fetch_all(state.db().ro())
                .await?
                .iter()
                .map(|row| (row.get(0), row.get(1), row.get(2)))
                .collect()
        }
        Section::Profiles => sqlx::query!(
            r#"SELECT p.id, p.kind::text AS "kind!", p.updated_at FROM profiles p
               LEFT JOIN groups g ON g.id = p.id
               WHERE p.status = 'active' AND p.visible_to = 'public' AND p.workspace_id = $3
                 AND (p.kind <> 'group' OR g.visibility IN ('public', 'closed'))
                 AND p.id >= $1
               ORDER BY p.id LIMIT $2"#,
            start.get(),
            size,
            una_identity::HOME_WORKSPACE.get(),
        )
        .fetch_all(state.db().ro())
        .await?
        .into_iter()
        .map(|row| (row.id, row.kind, row.updated_at))
        .collect(),
    };
    // Nothing from there on: no sitemap.
    if rows.is_empty() {
        return Ok(None);
    }
    let urls = rows.into_iter().filter_map(|(id, kind, updated)| {
        let path = match section {
            Section::Content => item_href(&kind, &id.to_string())?,
            Section::Profiles => state.profile_types().path(&kind, id),
        };
        Some((path, Some(updated)))
    });
    Ok(Some(urlset(origin, urls)))
}

fn urlset(origin: &str, urls: impl IntoIterator<Item = (String, Option<DateTime<Utc>>)>) -> Bytes {
    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for (path, updated) in urls {
        body.push_str(&format!("<url><loc>{origin}{}</loc>", xml(&path)));
        if let Some(updated) = updated {
            body.push_str(&format!(
                "<lastmod>{}</lastmod>",
                updated.format("%Y-%m-%d")
            ));
        }
        body.push_str("</url>\n");
    }
    body.push_str("</urlset>\n");
    body.into()
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(start: i64) -> SitemapKey {
        (Section::Content, start, (2, String::new()))
    }

    fn body(n: usize) -> Option<Bytes> {
        Some(Bytes::from(vec![b'x'; n]))
    }

    #[test]
    fn sitemaps_kept_stay_under_their_cap_dropping_the_oldest() {
        let mut sitemaps = Sitemaps::default();
        let held = |s: &Sitemaps, start| s.lookup(&key(start)).is_some();
        for start in 1..=5 {
            sitemaps.keep(key(start), body(40), 100);
            assert!(sitemaps.bytes <= 100, "{}", sitemaps.bytes);
        }
        assert_eq!(sitemaps.done.len(), 2);
        assert!(held(&sitemaps, 5) && held(&sitemaps, 4));
        // One dropped for room is to be made again, as one never made is.
        assert_eq!(sitemaps.lookup(&key(1)), None);
        assert_eq!(sitemaps.lookup(&key(9)), None);
        // Kept again in its place, not twice.
        sitemaps.keep(key(5), body(10), 100);
        assert_eq!(sitemaps.bytes, 50);
        // A start with nothing from there on is held as that.
        sitemaps.keep(key(7), None, 100);
        assert_eq!(sitemaps.lookup(&key(7)), Some(None));
        assert_eq!(sitemaps.bytes, 50);
        // One larger than the cap is kept alone.
        sitemaps.keep(key(6), body(300), 100);
        assert_eq!(sitemaps.done.len(), 1);
        assert_eq!(sitemaps.bytes, 300);
    }

    #[test]
    fn sitemaps_made_over_an_hour_ago_are_made_again() {
        let mut sitemaps = Sitemaps::default();
        let Some(long_ago) = Instant::now().checked_sub(HELD + Duration::from_secs(1)) else {
            return;
        };
        sitemaps
            .done
            .insert(key(1), (long_ago, Some(Bytes::from_static(b"x"))));
        sitemaps.bytes = 1;
        assert_eq!(sitemaps.lookup(&key(1)), None);
        // And it is the first to go for room.
        sitemaps.keep(key(2), body(100), 100);
        assert!(!sitemaps.done.contains_key(&key(1)));
        assert_eq!(sitemaps.bytes, 100);
    }

    /// Asking for more starts than a node keeps never has one refused:
    /// what was dropped for room is made again when it is asked for, in
    /// the hour it was made as after it, and what is kept is not.
    #[tokio::test]
    async fn a_sitemap_dropped_for_room_is_made_again_when_asked_for() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        // Room to keep two of 40 bytes.
        let held = Held::of(100, 1_000);
        let made = AtomicUsize::new(0);
        let ask = |start| {
            held.sitemap(key(start), async || {
                made.fetch_add(1, Ordering::SeqCst);
                Ok(body(40))
            })
        };
        for start in 1..=5 {
            assert_eq!(ask(start).await.unwrap(), body(40), "{start}");
        }
        assert_eq!(made.load(Ordering::SeqCst), 5);
        // The two kept cost nothing more.
        for start in [4, 5, 5, 4] {
            assert_eq!(ask(start).await.unwrap(), body(40), "{start}");
        }
        assert_eq!(made.load(Ordering::SeqCst), 5);
        // Whoever asked for the others since, each one is answered: the
        // first, dropped three sitemaps ago, and every one of a rotation
        // over them all, again and again.
        assert_eq!(ask(1).await.unwrap(), body(40));
        assert_eq!(made.load(Ordering::SeqCst), 6);
        for round in 0..3 {
            for start in 1..=5 {
                assert_eq!(ask(start).await.unwrap(), body(40), "{start} in {round}");
            }
        }
        // And the node keeps no more for it.
        assert!(held.sitemaps().bytes <= 100);
        assert_eq!(held.sitemaps().done.len(), 2);
        // A start with nothing from there on is an answer too, kept as one.
        let none = || held.sitemap(key(9), async || Ok(None));
        assert_eq!(none().await.unwrap(), None);
        assert_eq!(held.sitemaps().lookup(&key(9)), Some(None));
        // One that fails is made again the next time.
        let failed = held
            .sitemap(key(8), async || Err(anyhow::anyhow!("no database")))
            .await;
        assert!(failed.is_err());
        assert_eq!(ask(8).await.unwrap(), body(40));
    }

    /// However many starts are asked for at once, a node makes
    /// [`BUILDS`] at a time, and each start once for all who ask for it:
    /// what asking for many costs is bounded by waiting, not by refusing.
    #[tokio::test]
    async fn sitemaps_are_made_a_few_at_a_time_and_a_start_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let held = Held::of(10_000, 10_000);
        let (running, most, made) = (
            AtomicUsize::new(0),
            AtomicUsize::new(0),
            AtomicUsize::new(0),
        );
        let ask = |start| {
            held.sitemap(key(start), async || {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                made.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(5)).await;
                running.fetch_sub(1, Ordering::SeqCst);
                Ok(body(40))
            })
        };
        // Twelve starts, each asked for four times, all at once.
        let answers = futures::future::join_all((0..48).map(|i| ask(i % 12 + 1))).await;
        for answer in answers {
            assert_eq!(answer.unwrap(), body(40));
        }
        assert_eq!(most.load(Ordering::SeqCst), BUILDS);
        assert_eq!(made.load(Ordering::SeqCst), 12);
    }

    /// A sitemap dropped for room lives on while an answer is sending it,
    /// so the node counts it until that answer ends, and makes no more
    /// than it has room for: the next one waits, it isn't added.
    #[tokio::test]
    async fn a_sitemap_still_being_sent_keeps_its_room() {
        // Two of 40 bytes kept, three in all.
        let held = Held::of(100, 150);
        let ask = |start| held.sitemap(key(start), async || Ok(body(40)));
        // Three answers being sent, the first's sitemap dropped for the
        // third.
        let first = ask(1).await.unwrap();
        let _second = ask(2).await.unwrap();
        let _third = ask(3).await.unwrap();
        assert_eq!(held.sitemaps().done.len(), 2);
        assert_eq!(held.room.available_permits(), 30);
        // A fourth is made and waits for room.
        let fourth = ask(4);
        tokio::pin!(fourth);
        let waited = tokio::time::timeout(Duration::from_millis(50), &mut fourth).await;
        assert!(waited.is_err(), "made with no room for it");
        // One kept is still answered meanwhile.
        assert_eq!(ask(3).await.unwrap(), body(40));
        // The first answer ends: there is room.
        drop(first);
        assert_eq!(fourth.await.unwrap(), body(40));
        assert_eq!(held.room.available_permits(), 30);
        // Nothing sent any more, the node has only what it keeps.
        drop((_second, _third));
        assert_eq!(held.room.available_permits(), 150 - held.sitemaps().bytes);
        // One larger than all the room takes all of it, and no more.
        let big = held.sitemap(key(5), async || Ok(body(400))).await.unwrap();
        assert_eq!(big, body(400));
        assert_eq!(held.room.available_permits(), 0);
    }

    #[test]
    fn sitemap_paths_are_exact() {
        assert!(matches!(parse("/robots.txt", None), Some(Seo::Robots)));
        assert!(matches!(parse("/sitemap.xml", None), Some(Seo::Index)));
        assert!(matches!(
            parse("/sitemaps/content/12.xml", None),
            Some(Seo::Sitemap(Section::Content, id)) if id.get() == 12
        ));
        for path in [
            "/sitemaps/content/.xml",
            "/sitemaps/content/1a.xml",
            "/sitemaps/content/1",
            "/sitemaps/other/1.xml",
            "/sitemaps/content/-1.xml",
            "/sitemaps/content/99999999999999999999.xml",
        ] {
            assert!(parse(path, None).is_none(), "{path}");
        }
        // Another spelling of one of these is one of these, not found.
        for (path, query) in [
            ("/sitemaps/content/012.xml", None),
            ("/sitemaps/content/00.xml", None),
            ("/sitemaps/content/12.xml", Some("x=1")),
            ("/sitemaps/content/12.xml", Some("")),
            ("/sitemap.xml", Some("r=1")),
            ("/sitemaps/pages.xml", Some("r=1")),
            ("/robots.txt", Some("r=1")),
        ] {
            assert!(
                matches!(parse(path, query), Some(Seo::Inexact)),
                "{path} {query:?}"
            );
        }
    }
}
