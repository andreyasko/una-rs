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
//! names are answered, each made at most once an hour by a node and kept
//! for as long (at most [`HELD_BYTES`] of them; one dropped for room is a
//! `503` until its hour is up): any other number is not found without a
//! query, so asking for many costs the origin nothing. Each path answers
//! only in its exact form: with a query string, or a start spelled with a
//! leading zero, it is not found, so the variants a CDN keys apart all
//! cost nothing either. What guests may see is the rule
//! every list uses (`una_content::push_visible`, for a guest), and for
//! profiles their `visible_to`, their status and a group's privacy.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, RETRY_AFTER};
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
const KINDS: &[&str] = &["post", "discussion", "feed_post", "photo", "video", "file"];
/// Crawlers come back often; a CDN keeps these an hour.
const CACHE: HeaderValue = HeaderValue::from_static("public, max-age=3600, s-maxage=3600");
/// How long a node keeps the index and the sitemaps.
const HELD: Duration = Duration::from_secs(3600);
/// The most bytes of sitemaps a node keeps; past it the oldest go, and
/// aren't made again until their hour is up. A sitemap of 50,000
/// addresses is about 5 MB.
const HELD_BYTES: usize = 64 << 20;

/// What the sitemaps' answers are made for: the sitemap's size and the
/// origin.
type Made = (i64, String);

/// The index, the pages' sitemap and the sitemaps the index names, as
/// last made, by node. A sitemap the index doesn't name isn't made: each
/// is a query of `sitemap_urls` rows, and its number is the asker's.
#[derive(Default)]
pub(crate) struct Held {
    index: Slot<Index>,
    pages: Slot<Bytes>,
    sitemaps: std::sync::Mutex<Sitemaps>,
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

/// The sitemaps made, at most [`HELD_BYTES`] of them, when each was last
/// made, and the ones being made, which others asking for the same wait
/// for.
#[derive(Default)]
struct Sitemaps {
    /// `None`: the start had nothing from there on.
    done: HashMap<SitemapKey, (Instant, Option<Bytes>)>,
    bytes: usize,
    /// When each start was last made, held or not: one dropped for room
    /// isn't made again before its hour is up, so asking for more starts
    /// than fit, in turn, makes each once an hour, as a crawler does.
    made_at: HashMap<SitemapKey, Instant>,
    making: HashMap<SitemapKey, Arc<tokio::sync::Mutex<()>>>,
}

/// What a node has of a sitemap asked for.
#[derive(Debug, PartialEq, Eq)]
enum Kept {
    /// It holds it (`None`: there is none).
    Held(Option<Bytes>),
    /// It made it within the hour and dropped it for room: not again for
    /// this long.
    Later(Duration),
}

impl Sitemaps {
    /// What the node has of `key`; `None`: it is to be made.
    fn lookup(&self, key: &SitemapKey) -> Option<Kept> {
        if let Some((at, body)) = self.done.get(key)
            && at.elapsed() < HELD
        {
            return Some(Kept::Held(body.clone()));
        }
        match self.made_at.get(key).map(Instant::elapsed) {
            Some(ago) if ago < HELD => Some(Kept::Later(HELD - ago)),
            _ => None,
        }
    }

    /// Keeps `body`, dropping the oldest others past `cap` bytes.
    fn keep(&mut self, key: SitemapKey, body: Option<Bytes>, cap: usize) {
        let now = Instant::now();
        self.made_at.retain(|_, at| at.elapsed() < HELD);
        self.made_at.insert(key.clone(), now);
        if let Some((_, old)) = self.done.remove(&key) {
            self.bytes -= old.map_or(0, |b| b.len());
        }
        self.bytes += body.as_ref().map_or(0, Bytes::len);
        self.done.insert(key, (now, body));
        while self.bytes > cap && self.done.len() > 1 {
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
}

impl Held {
    fn sitemaps(&self) -> std::sync::MutexGuard<'_, Sitemaps> {
        self.sitemaps.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The sitemap `key` names, made at most [`HELD`] ago, else made now
    /// by `make` (`None`: there is none), unless it was made within the
    /// hour and dropped for room.
    async fn sitemap<F>(&self, key: SitemapKey, make: F) -> anyhow::Result<Kept>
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
        let made = make().await;
        let mut sitemaps = self.sitemaps();
        sitemaps.making.remove(&key);
        let body = made?;
        sitemaps.keep(key, body.clone(), HELD_BYTES);
        Ok(Kept::Held(body))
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
        Ok(Answer::Later(wait)) => unavailable(Some(wait)),
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "a sitemap failed");
            unavailable(None)
        }
    }
}

/// A `503`, with when to ask again when that is known.
fn unavailable(wait: Option<Duration>) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(wait) = wait {
        headers.insert(RETRY_AFTER, HeaderValue::from(wait.as_secs().max(1)));
    }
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
    /// A sitemap not made again yet: a `503` with `Retry-After`.
    Later(Duration),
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
    // Profiles a guest may see: active, open to the public and, for a
    // group, not secret.
    let profiles = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM (
               SELECT p.id, row_number() OVER (ORDER BY p.id) AS n
               FROM profiles p LEFT JOIN groups g ON g.id = p.id
               WHERE p.status = 'active' AND p.visible_to = 'public'
                 AND (p.kind <> 'group' OR g.visibility IN ('public', 'closed'))) s
           WHERE (n - 1) % $1 = 0 ORDER BY id"#,
        size,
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
/// query. Kept by the node for [`HELD`], as the index is; one whose first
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
    Ok(match body {
        Kept::Held(body) => body.map(|body| (XML, body)).into(),
        Kept::Later(wait) => Answer::Later(wait),
    })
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
               WHERE p.status = 'active' AND p.visible_to = 'public'
                 AND (p.kind <> 'group' OR g.visibility IN ('public', 'closed'))
                 AND p.id >= $1
               ORDER BY p.id LIMIT $2"#,
            start.get(),
            size,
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
    let urls = rows.into_iter().map(|(id, kind, updated)| {
        let path = match section {
            Section::Content => item_href(&kind, &id.to_string()),
            Section::Profiles if kind == "group" => format!("/groups/{id}"),
            Section::Profiles => format!("/profiles/{id}"),
        };
        (path, Some(updated))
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

    #[test]
    fn sitemaps_kept_stay_under_their_cap_dropping_the_oldest() {
        let mut sitemaps = Sitemaps::default();
        let key = |start| (Section::Content, start, (2, String::new()));
        let body = |n| Some(Bytes::from(vec![b'x'; n]));
        let held = |s: &Sitemaps, start| matches!(s.lookup(&key(start)), Some(Kept::Held(_)));
        for start in 1..=5 {
            sitemaps.keep(key(start), body(40), 100);
            assert!(sitemaps.bytes <= 100, "{}", sitemaps.bytes);
        }
        assert_eq!(sitemaps.done.len(), 2);
        assert!(held(&sitemaps, 5) && held(&sitemaps, 4));
        // One dropped for room isn't made again within its hour: asking for
        // more starts than fit, in turn, makes each once.
        assert!(
            matches!(sitemaps.lookup(&key(1)), Some(Kept::Later(wait)) if wait > HELD - Duration::from_secs(60)),
            "{:?}",
            sitemaps.lookup(&key(1))
        );
        // One never made is.
        assert_eq!(sitemaps.lookup(&key(9)), None);
        // Kept again in its place, not twice.
        sitemaps.keep(key(5), body(10), 100);
        assert_eq!(sitemaps.bytes, 50);
        // A start with nothing from there on is held as that.
        sitemaps.keep(key(7), None, 100);
        assert_eq!(sitemaps.lookup(&key(7)), Some(Kept::Held(None)));
        assert_eq!(sitemaps.bytes, 50);
        // One larger than the cap is kept alone.
        sitemaps.keep(key(6), body(300), 100);
        assert_eq!(sitemaps.done.len(), 1);
        assert_eq!(sitemaps.bytes, 300);
    }

    #[test]
    fn sitemaps_made_over_an_hour_ago_are_made_again() {
        let mut sitemaps = Sitemaps::default();
        let key = (Section::Content, 1, (2, String::new()));
        let Some(long_ago) = Instant::now().checked_sub(HELD + Duration::from_secs(1)) else {
            return;
        };
        sitemaps.made_at.insert(key.clone(), long_ago);
        sitemaps
            .done
            .insert(key.clone(), (long_ago, Some(Bytes::from_static(b"x"))));
        sitemaps.bytes = 1;
        assert_eq!(sitemaps.lookup(&key), None);
        // And the record of it goes when another is kept.
        sitemaps.keep((Section::Content, 2, (2, String::new())), None, 100);
        assert!(!sitemaps.made_at.contains_key(&key));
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
