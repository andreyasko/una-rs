//! Link previews: the title, description and picture of web pages linked
//! from an item's text. Indexing an item's text records its links in the
//! item's transaction; a job fetches each new URL once through the guarded
//! fetcher, and items show the previews that are ready. A preview is shared
//! by every item linking the same URL, and its picture is a resized copy in
//! media storage, so viewers never load images from other sites.

use std::collections::HashMap;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use chrono::{DateTime, Utc};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use tokio::sync::Semaphore;
use una_acl::Acl;
use una_content::ViewerCtx;
use una_content::html::comment_end;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Valid};
use una_kernel::{AppState, Enqueue, Job, SettingsGroup};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::fetch::Guard;
use crate::{permissions, visible_item};

const MAX_URL: usize = 2_048;
const MAX_PAGE_BYTES: usize = 512 * 1024;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const IMAGE_EDGE: u32 = 800;
/// What decoding a picture may take: enough for a large photo (24
/// megapixels are 72 MB), and far less than an upload's, since the page is
/// anyone's.
const MAX_DECODE_BYTES: u64 = 128 * 1024 * 1024;
/// Pictures decoded at once in a process, however many previews its jobs
/// and requests are fetching.
const DECODES_AT_ONCE: u32 = 2;
static DECODES: Semaphore = Semaphore::const_new(DECODES_AT_ONCE as usize);
const IMAGE_CACHE_SECS: u32 = 86_400;
/// Ready previews older than this are fetched again when linked anew.
const REFRESH_DAYS: i64 = 30;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(preview))
        .routes(routes!(image))
        .routes(routes!(hide_link))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct LinkPreviewSettings {
    /// Show previews of links in posts, feed posts and discussions.
    pub enabled: bool,
    /// Links previewed per item, in the order they appear.
    pub max_per_item: u8,
}

impl Default for LinkPreviewSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_per_item: 3,
        }
    }
}

impl SettingsGroup for LinkPreviewSettings {
    const KEY: &'static str = "link_previews";

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        if (1..=10).contains(&self.max_per_item) {
            Ok(())
        } else {
            Err(vec![FieldError::new(
                "max_per_item",
                "out_of_range",
                "Must be 1 to 10.",
            )])
        }
    }
}

/// The `[link_previews]` configuration section.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LinkPreviewConfig {
    /// Fetch pages at all; off in tests that don't serve them.
    pub(crate) fetch: bool,
    /// Allow private addresses and any port. Only for tests and closed
    /// installations: it lets members make the server fetch internal URLs.
    pub(crate) allow_private_networks: bool,
}

impl Default for LinkPreviewConfig {
    fn default() -> Self {
        Self {
            fetch: true,
            allow_private_networks: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "link_preview_state", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum LinkPreviewState {
    Pending,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LinkImage {
    /// A stable path on this server, `/api/v1/link-previews/{id}/image`.
    pub path: String,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LinkPreview {
    pub id: Id,
    pub url: String,
    /// The URL's host, for showing where a link goes.
    pub host: String,
    pub state: LinkPreviewState,
    pub title: String,
    pub description: String,
    pub site_name: String,
    pub image: Option<LinkImage>,
}

/// Up to `max` distinct web URLs in `text`, in order, without fragments.
pub fn extract_urls(text: &str, max: usize) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while found.len() < max {
        // Once for both schemes: a text with one of them only isn't read to
        // its end again for the other at every link.
        let Some(at) = lower[from..].find("http").map(|i| from + i) else {
            break;
        };
        let after = &lower[at + "http".len()..];
        if !after.starts_with("://") && !after.starts_with("s://") {
            from = at + "http".len();
            continue;
        }
        from = at + link_length(&text[at..]);
        let candidate = trim_url(&text[at..from]);
        let Some(url) = normalize(candidate) else {
            continue;
        };
        if !found.contains(&url) {
            found.push(url);
        }
    }
    found
}

/// How far the link goes that prose starts with. The full-width marks end
/// one too, being written with no space after them, but for a bracket that
/// was opened in the link.
fn link_length(prose: &str) -> usize {
    const BRACKETS: [(char, char); 5] = [
        ('（', '）'),
        ('「', '」'),
        ('【', '】'),
        ('《', '》'),
        ('『', '』'),
    ];
    let mut open = [0usize; BRACKETS.len()];
    let ends = |c: char| {
        for (open, (opening, closing)) in open.iter_mut().zip(BRACKETS) {
            if c == opening {
                *open += 1;
            } else if c == closing {
                let unopened = *open == 0;
                *open = open.saturating_sub(1);
                return unopened;
            }
        }
        c.is_whitespace() || "<>\"'`。，、".contains(c)
    };
    prose.find(ends).unwrap_or(prose.len())
}

/// A link without the punctuation after it, which belongs to the sentence;
/// a closing bracket belongs to the link only when it opened one.
fn trim_url(link: &str) -> &str {
    let count = |bracket: char| link.matches(bracket).count();
    let mut unopened = [
        count(')').saturating_sub(count('(')),
        count(']').saturating_sub(count('[')),
    ];
    link.trim_end_matches(|c: char| {
        let unopened = match c {
            ')' => &mut unopened[0],
            ']' => &mut unopened[1],
            _ => return ".,;:!?*«»‹›“”„‘’…！？；：".contains(c),
        };
        let dropped = *unopened > 0;
        *unopened = unopened.saturating_sub(1);
        dropped
    })
}

fn normalize(raw: &str) -> Option<String> {
    let mut url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(|h| !h.contains('.'))
    {
        return None;
    }
    url.set_fragment(None);
    let url = url.to_string();
    (url.len() <= MAX_URL).then_some(url)
}

/// Records the links in an item's text, in the caller's transaction, and
/// queues fetching for URLs that have no recent preview. Links the author
/// removed stay removed.
pub(crate) async fn index_links(
    conn: &mut PgConnection,
    state: &AppState,
    content_id: Id,
    text: &str,
) -> Result<()> {
    let settings = state.settings().get::<LinkPreviewSettings>();
    let urls = if settings.enabled {
        extract_urls(text, settings.max_per_item.into())
    } else {
        Vec::new()
    };
    let rows = if urls.is_empty() {
        Vec::new()
    } else {
        let ids = urls
            .iter()
            .map(|_| state.new_id().map(Id::get))
            .collect::<Result<Vec<i64>>>()?;
        // In url order: two items saved at once with the same new links
        // would otherwise each hold one the other is inserting, and wait.
        sqlx::query!(
            "INSERT INTO link_previews (id, url)
             SELECT * FROM unnest($1::bigint[], $2::text[]) AS l(id, url) ORDER BY l.url
             ON CONFLICT (url) DO NOTHING",
            &ids,
            &urls,
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query!(
            r#"SELECT id AS "id: Id", url, state AS "state: LinkPreviewState", fetched_at
               FROM link_previews WHERE url = ANY($1)"#,
            &urls,
        )
        .fetch_all(&mut *conn)
        .await?
    };
    let by_url: HashMap<&str, &_> = rows.iter().map(|r| (r.url.as_str(), r)).collect();
    let ordered: Vec<Id> = urls
        .iter()
        .filter_map(|u| by_url.get(u.as_str()).map(|r| r.id))
        .collect();
    let raw: Vec<i64> = ordered.iter().map(|id| id.get()).collect();
    let positions: Vec<i16> = (0..raw.len() as i16).collect();
    sqlx::query!(
        "DELETE FROM content_links WHERE content_id = $1 AND NOT (link_id = ANY($2))",
        content_id.get(),
        &raw,
    )
    .execute(&mut *conn)
    .await?;
    // In link order, as another edit of the item at once takes them.
    sqlx::query!(
        "INSERT INTO content_links (content_id, link_id, position)
         SELECT $1, l.* FROM unnest($2::bigint[], $3::smallint[]) AS l(link_id, position)
         ORDER BY l.link_id
         ON CONFLICT (content_id, link_id) DO UPDATE SET position = EXCLUDED.position",
        content_id.get(),
        &raw,
        &positions,
    )
    .execute(&mut *conn)
    .await?;
    let stale = state.clock().database_now() - chrono::Duration::days(REFRESH_DAYS);
    for row in &rows {
        let due = match row.state {
            LinkPreviewState::Pending => true,
            _ => row.fetched_at.is_none_or(|at| at < stale),
        };
        if due {
            Enqueue::new(&FetchLinkPreview { link_id: row.id })?
                .unique_key(format!("social.fetch_link_preview:{}", row.id))
                .send(&mut *conn, state.ids())
                .await?;
        }
    }
    Ok(())
}

struct Row {
    id: Id,
    url: String,
    state: LinkPreviewState,
    title: String,
    description: String,
    site_name: String,
    image_key: Option<String>,
    image_width: Option<i32>,
    image_height: Option<i32>,
}

fn to_preview(row: Row) -> LinkPreview {
    LinkPreview {
        host: Url::parse(&row.url)
            .ok()
            .and_then(|u| {
                u.host_str()
                    .map(|h| h.trim_start_matches("www.").to_owned())
            })
            .unwrap_or_default(),
        image: match (row.image_key, row.image_width, row.image_height) {
            (Some(_), Some(width), Some(height)) => Some(LinkImage {
                path: format!("/api/v1/link-previews/{}/image", row.id),
                width,
                height,
            }),
            _ => None,
        },
        id: row.id,
        url: row.url,
        state: row.state,
        title: row.title,
        description: row.description,
        site_name: row.site_name,
    }
}

/// Ready previews of the links in each of `content_ids`, which the caller
/// has checked the viewer may see, in text order. A write reads past the
/// in-memory copies, as it does for media.
pub async fn links_for(
    state: &AppState,
    content_ids: &[Id],
) -> Result<HashMap<Id, Vec<LinkPreview>>> {
    if content_ids.is_empty() {
        return Ok(HashMap::new());
    }
    if state.reads_primary() {
        return load_links(state, content_ids).await;
    }
    let links = state
        .ext::<ContentLinks>()
        .0
        .get_or_load(content_ids, Some(Vec::new()), |missing| async move {
            load_links(state, &missing).await
        })
        .await?;
    Ok(links.into_iter().filter(|(_, l)| !l.is_empty()).collect())
}

/// Like [`links_for`], read from the primary without the in-memory
/// copies, for building what's kept elsewhere.
pub async fn load_links_for(
    state: &AppState,
    content_ids: &[Id],
) -> Result<HashMap<Id, Vec<LinkPreview>>> {
    if content_ids.is_empty() {
        return Ok(HashMap::new());
    }
    load_links(state, content_ids).await
}

/// The change topic whose detail is an item whose link previews changed.
pub(crate) const LINKS_CHANGED: &str = "social.links";

/// Items' ready link previews, kept for `[cache] items_seconds`.
pub(crate) struct ContentLinks(pub(crate) una_kernel::IdCache<Vec<LinkPreview>>);

/// Read from the primary: the results are kept in memory.
async fn load_links(state: &AppState, content_ids: &[Id]) -> Result<HashMap<Id, Vec<LinkPreview>>> {
    let raw: Vec<i64> = content_ids.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT cl.content_id AS "content_id: Id", l.id AS "id: Id", l.url, l.state AS "state: LinkPreviewState",
                  l.title, l.description, l.site_name, l.image_key, l.image_width, l.image_height
           FROM content_links cl JOIN link_previews l ON l.id = cl.link_id
           WHERE cl.content_id = ANY($1) AND NOT cl.hidden AND l.state = 'ready'
           ORDER BY cl.content_id, cl.position"#,
        &raw,
    )
    .fetch_all(state.db().rw())
    .await?;
    let mut grouped: HashMap<Id, Vec<LinkPreview>> = HashMap::new();
    for r in rows {
        grouped
            .entry(r.content_id)
            .or_default()
            .push(to_preview(Row {
                id: r.id,
                url: r.url,
                state: r.state,
                title: r.title,
                description: r.description,
                site_name: r.site_name,
                image_key: r.image_key,
                image_width: r.image_width,
                image_height: r.image_height,
            }));
    }
    Ok(grouped)
}

async fn load(state: &AppState, id: Id) -> Result<Option<LinkPreview>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT id AS "id: Id", url, state AS "state: LinkPreviewState", title, description, site_name,
                  image_key, image_width, image_height
           FROM link_previews WHERE id = $1"#,
        id.get(),
    )
    .fetch_optional(state.db().rw())
    .await?;
    Ok(row.map(to_preview))
}

/// Fetches one page's preview. Failures are recorded, not retried: a page
/// that doesn't answer now gets another try when it's linked again later.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct FetchLinkPreview {
    pub(crate) link_id: Id,
}

impl Job for FetchLinkPreview {
    const KIND: &'static str = "social.fetch_link_preview";
    const MAX_ATTEMPTS: i32 = 2;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        fetch_preview(&state, self.link_id).await
    }
}

async fn fetch_preview(state: &AppState, id: Id) -> anyhow::Result<()> {
    let config: LinkPreviewConfig = state.config().section("link_previews")?;
    if !config.fetch {
        return Ok(());
    }
    let Some(row) = sqlx::query!(
        "SELECT url, image_key FROM link_previews WHERE id = $1",
        id.get()
    )
    .fetch_optional(state.db().rw())
    .await?
    else {
        return Ok(());
    };
    let guard = Guard {
        allow_private: config.allow_private_networks,
    };
    let page = match read_page(guard, &row.url).await {
        Ok(page) => page,
        Err(e) => {
            tracing::debug!(link = %id, error = format!("{e:#}"), "link preview failed");
            sqlx::query!(
                "UPDATE link_previews SET state = 'failed', attempts = attempts + 1, fetched_at = now() WHERE id = $1",
                id.get()
            )
            .execute(state.db().rw())
            .await?;
            return Ok(());
        }
    };
    let image = match &page.image {
        Some(url) => match store_image(state, guard, id, url).await {
            Ok(image) => Some(image),
            Err(e) => {
                tracing::debug!(link = %id, error = format!("{e:#}"), "link preview image failed");
                None
            }
        },
        None => None,
    };
    if let Some(old) = row
        .image_key
        .filter(|old| image.as_ref().is_none_or(|i| &i.0 != old))
    {
        una_media::delete_object(state, &old).await;
    }
    let (key, mime, width, height) = match image {
        Some((key, mime, w, h)) => (Some(key), Some(mime), Some(w as i32), Some(h as i32)),
        None => (None, None, None, None),
    };
    sqlx::query!(
        "UPDATE link_previews SET state = 'ready', title = $2, description = $3, site_name = $4,
             image_key = $5, image_mime = $6, image_width = $7, image_height = $8,
             attempts = attempts + 1, fetched_at = now()
         WHERE id = $1",
        id.get(),
        page.title,
        page.description,
        page.site_name,
        key,
        mime,
        width,
        height,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

async fn read_page(guard: Guard, url: &str) -> anyhow::Result<PageMeta> {
    let url = Url::parse(url)?;
    let fetched = guard
        .get(
            &url,
            "text/html,application/xhtml+xml",
            MAX_PAGE_BYTES,
            true,
        )
        .await?;
    if !fetched.content_type.starts_with("text/html")
        && !fetched.content_type.starts_with("application/xhtml")
    {
        anyhow::bail!("not a web page: {}", fetched.content_type);
    }
    // As browsers read it; the database can't hold the character.
    let html = String::from_utf8_lossy(&fetched.body).replace('\0', "\u{fffd}");
    let meta = parse_meta(&html, &fetched.url);
    if meta.title.is_empty() && meta.description.is_empty() {
        anyhow::bail!("nothing to show");
    }
    Ok(meta)
}

async fn store_image(
    state: &AppState,
    guard: Guard,
    id: Id,
    url: &Url,
) -> anyhow::Result<(String, String, u32, u32)> {
    let fetched = guard.get(url, "image/*", MAX_IMAGE_BYTES, false).await?;
    let (bytes, mime, width, height) = shrink(fetched.body).await?;
    let extension = if mime == "image/png" { "png" } else { "jpg" };
    let key = format!("l/{id}.{extension}");
    una_media::put_object(state, &key, bytes).await?;
    Ok((key, mime.to_owned(), width, height))
}

/// The picture as a preview keeps it, decoded when it's this one's turn.
async fn shrink(picture: Vec<u8>) -> anyhow::Result<(Vec<u8>, &'static str, u32, u32)> {
    let turn = DECODES.acquire().await?;
    tokio::task::spawn_blocking(move || {
        // Held until the decoding ends, also when the request is gone.
        let _turn = turn;
        una_media::thumbnail(&picture, IMAGE_EDGE, MAX_DECODE_BYTES)
    })
    .await?
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PageMeta {
    title: String,
    description: String,
    site_name: String,
    image: Option<Url>,
}

/// Reads Open Graph and Twitter card tags, falling back to `<title>` and
/// the description meta tag. Only the start of the page is read.
fn parse_meta(html: &str, base: &Url) -> PageMeta {
    let HeadTags { og, title } = head_tags(html);
    let pick = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| og.get(*k).filter(|v| !v.trim().is_empty()))
            .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let title = pick(&["og:title", "twitter:title"])
        .or(title.map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")))
        .unwrap_or_default();
    PageMeta {
        title: cut(&title, 300),
        description: cut(
            &pick(&["og:description", "twitter:description", "description"]).unwrap_or_default(),
            1_000,
        ),
        site_name: cut(
            &pick(&["og:site_name", "application-name"]).unwrap_or_default(),
            100,
        ),
        image: pick(&[
            "og:image:secure_url",
            "og:image",
            "og:image:url",
            "twitter:image",
            "twitter:image:src",
        ])
        .and_then(|src| base.join(&src).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https")),
    }
}

#[derive(Default)]
struct HeadTags {
    /// The first `<meta>` of each name or property, by it in lower case.
    og: HashMap<String, String>,
    title: Option<String>,
}

/// The tags of a page a preview is made from, without those in comments and
/// in scripts.
fn head_tags(html: &str) -> HeadTags {
    let mut tags = HeadTags::default();
    let lower = html.to_ascii_lowercase();
    let mut titles = true;
    // Until one has no end, which is looked for to the page's.
    let mut tags_end = true;
    let mut from = 0;
    while let Some(at) = lower[from..].find('<').map(|i| from + i) {
        let rest = &lower[at..];
        from = at + 1;
        if let Some(comment) = rest.strip_prefix("<!--") {
            let Some(end) = comment_end(comment) else {
                break;
            };
            from = at + "<!--".len() + end;
        } else if opens(rest, "<script") {
            let Some(end) = rest.find("</script") else {
                break;
            };
            from = at + end + 1;
        } else if opens(rest, "<meta") {
            let Some(end) = tag_end(html, at) else { break };
            let attrs = attributes(&html[at + 5..end]);
            from = end;
            let key = attrs.get("property").or_else(|| attrs.get("name"));
            if let (Some(key), Some(content)) = (key, attrs.get("content")) {
                tags.og
                    .entry(key.to_ascii_lowercase())
                    .or_insert_with(|| decode(content));
            }
        } else if titles && opens(rest, "<title") {
            // Only the first: each one is looked for to the page's end.
            titles = false;
            tags.title = tag_end(html, at).and_then(|end| {
                let start = end + 1;
                let length = lower[start..].find("</title")?;
                from = start + length;
                Some(decode(&html[start..from]))
            });
        } else if tags_end && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            // Its values may hold what looks like a tag or a comment.
            match tag_end(html, at) {
                Some(end) => from = end,
                None => tags_end = false,
            }
        }
    }
    tags
}

/// Whether `html` starts with the tag `tag` and not with a longer name.
fn opens(html: &str, tag: &str) -> bool {
    html.strip_prefix(tag).is_some_and(|rest| {
        rest.chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || c == '/' || c == '>')
    })
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// The index of the `>` closing the tag that starts at `at`, skipping
/// quoted attribute values. Only right after a `=` does a quote open one.
fn tag_end(html: &str, at: usize) -> Option<usize> {
    let mut quote = None;
    let mut value_next = false;
    for (i, c) in html[at..].char_indices() {
        match (quote, c) {
            (None, '"' | '\'') if value_next => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(at + i),
            _ => {}
        }
        value_next = quote.is_none() && (c == '=' || value_next && c.is_whitespace());
    }
    None
}

/// A tag's attributes; of two with one name the first counts, as in browsers.
fn attributes(tag: &str) -> HashMap<String, String> {
    let mut attrs = HashMap::new();
    let mut rest = tag.trim_start();
    while !rest.is_empty() {
        let name_end = rest
            .find(|c: char| c == '=' || c.is_whitespace() || c == '/')
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (value, next) = match after.chars().next() {
                Some(q @ ('"' | '\'')) => match after[1..].find(q) {
                    Some(close) => (&after[1..=close], &after[close + 2..]),
                    None => (&after[1..], ""),
                },
                _ => {
                    let end = after.find(char::is_whitespace).unwrap_or(after.len());
                    (&after[..end], &after[end..])
                }
            };
            if !name.is_empty() {
                attrs.entry(name).or_insert_with(|| value.to_owned());
            }
            rest = next.trim_start();
        } else {
            // Without a name here, `rest` starts with a slash.
            rest = rest.trim_start_matches('/').trim_start();
        }
    }
    attrs
}

/// Decodes the entities pages commonly use in meta tags.
fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = entity
            .strip_prefix('#')
            .map_or_else(|| named_entity(entity), numbered_entity);
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.trim().to_owned()
}

fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "laquo" => '«',
        "raquo" => '»',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "copy" => '©',
        _ => return None,
    })
}

/// The character of a numeric reference, given as what follows its `#`.
fn numbered_entity(number: &str) -> Option<char> {
    let (digits, radix) = match number.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (number, 10),
    };
    // Rust reads a number with a sign, HTML doesn't.
    if digits.starts_with('+') {
        return None;
    }
    let code = u32::from_str_radix(digits, radix).ok()?;
    match code {
        0 => Some('\u{fffd}'),
        0x80..=0x9f => Some(WINDOWS_1252[code as usize - 0x80]),
        _ => char::from_u32(code),
    }
}

/// What browsers read the numbers 0x80 to 0x9F as: pages count them in
/// Windows-1252, where they are no control characters. Five are nothing.
#[rustfmt::skip]
const WINDOWS_1252: [char; 32] = [
    '€', '\u{fffd}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{fffd}', 'Ž', '\u{fffd}',
    '\u{fffd}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{fffd}', 'ž', 'Ÿ',
];

#[derive(Debug, Deserialize, ToSchema)]
pub struct PreviewRequest {
    pub url: String,
}

/// The address, normalized.
impl Validate for PreviewRequest {
    type Checked = String;

    fn validate(self) -> std::result::Result<String, Vec<FieldError>> {
        normalize(self.url.trim()).ok_or_else(|| {
            vec![FieldError::new(
                "url",
                "invalid_url",
                "Enter a web address.",
            )]
        })
    }
}

/// A link's preview, fetched now if there's none yet, for showing it while
/// writing. Items get previews of their links by themselves.
#[utoipa::path(
    post, path = "/link-previews", tag = "social", operation_id = "previewLink",
    request_body = PreviewRequest,
    responses(
        (status = 200, description = "The preview; `failed` when the page gave nothing to show.", body = LinkPreview),
        (status = 422, description = "`invalid_url`.", body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn preview(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Valid(url): Valid<PreviewRequest>,
) -> ApiResult<Json<LinkPreview>> {
    // Held, not switched on: a preview is for writing, not a reaction.
    acl.check_held(&viewer.roles, permissions::REACT)?;
    let existing = sqlx::query!(
        r#"SELECT id AS "id: Id", state AS "state: LinkPreviewState", fetched_at FROM link_previews WHERE url = $1"#,
        url
    )
    .fetch_optional(state.db().rw())
    .await?;
    let recent = |at: Option<DateTime<Utc>>| {
        at.is_some_and(|at| {
            at > state.clock().database_now() - chrono::Duration::days(REFRESH_DAYS)
        })
    };
    let id = match existing {
        Some(row) if row.state != LinkPreviewState::Pending && recent(row.fetched_at) => row.id,
        existing => {
            una_kernel::rate::hit(
                state.db(),
                &format!("link_preview:{}", viewer.account_id),
                60,
                Duration::from_hours(1),
            )
            .await?;
            let id = match existing {
                Some(row) => row.id,
                None => {
                    let id = state.new_id()?;
                    sqlx::query!(
                        "INSERT INTO link_previews (id, url) VALUES ($1, $2) ON CONFLICT (url) DO NOTHING",
                        id.get(),
                        url
                    )
                    .execute(state.db().rw())
                    .await?;
                    sqlx::query_scalar!(
                        r#"SELECT id AS "id: Id" FROM link_previews WHERE url = $1"#,
                        url
                    )
                    .fetch_one(state.db().rw())
                    .await?
                }
            };
            fetch_preview(&state, id).await.map_err(Error::Internal)?;
            id
        }
    };
    Ok(Json(
        load(&state, id).await?.ok_or(Error::not_found("link"))?,
    ))
}

/// A preview's picture. Previews come from public pages, so anyone may load it.
#[utoipa::path(
    get, path = "/link-previews/{id}/image", tag = "social", operation_id = "getLinkPreviewImage", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, description = "The image."), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn image(State(state): State<AppState>, Path(id): Path<Id>) -> ApiResult<Response> {
    let row = sqlx::query!(
        r#"SELECT image_key AS "key!", image_mime AS "mime!" FROM link_previews
           WHERE id = $1 AND state = 'ready' AND image_key IS NOT NULL AND image_mime IS NOT NULL"#,
        id.get()
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("image"))?;
    Ok(una_media::serve_image(&state, &row.key, &row.mime, IMAGE_CACHE_SECS).await?)
}

/// Removes a link's preview from an item. Only its author may; editing the
/// text keeps it removed.
#[utoipa::path(
    delete, path = "/content/{id}/links/{link_id}", tag = "social", operation_id = "hideLinkPreview",
    params(("id" = Id, Path), ("link_id" = Id, Path)),
    responses(
        (status = 204, description = "Removed."),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn hide_link(
    State(state): State<AppState>,
    viewer: Viewer,
    Path((id, link_id)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let item = visible_item(&state, &ctx, id).await?;
    if !ctx.owns(item.author_id) {
        return Err(Error::forbidden("not_author").into());
    }
    let hidden = sqlx::query!(
        "UPDATE content_links SET hidden = true WHERE content_id = $1 AND link_id = $2",
        id.get(),
        link_id.get(),
    )
    .execute(state.db().rw())
    .await?;
    if hidden.rows_affected() == 0 {
        return Err(Error::not_found("link").into());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes previews no item links any more, with their pictures.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneLinkPreviews;

impl Job for PruneLinkPreviews {
    const KIND: &'static str = "social.prune_link_previews";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        loop {
            let unused = sqlx::query!(
                r#"DELETE FROM link_previews l
                   WHERE l.id IN (SELECT id FROM link_previews p
                                  WHERE p.created_at < now() - interval '1 day'
                                    AND NOT EXISTS (SELECT 1 FROM content_links cl WHERE cl.link_id = p.id)
                                  LIMIT 500)
                   RETURNING image_key"#
            )
            .fetch_all(state.db().rw())
            .await?;
            for key in unused.iter().filter_map(|r| r.image_key.as_deref()) {
                una_media::delete_object(&state, key).await;
            }
            if unused.len() < 500 {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use proptest::prelude::*;

    use super::*;

    #[tokio::test]
    async fn a_picture_waits_for_its_turn_to_be_decoded() {
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(10, 10)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let others = DECODES.acquire_many(DECODES_AT_ONCE).await.unwrap();
        let mut waiting = std::pin::pin!(shrink(png));
        let early = tokio::time::timeout(Duration::from_millis(300), &mut waiting).await;
        assert!(early.is_err(), "as many as may are being decoded");
        drop(others);
        let (_, _, width, height) = waiting.await.unwrap();
        assert_eq!((width, height), (10, 10));
    }

    /// An `&` with no entity after it, where the twelfth byte is inside a
    /// letter of two bytes.
    #[test]
    fn a_title_with_a_bare_ampersand_keeps_its_letters() {
        let page = "<title>R&Дружба народов</title>";
        let base = Url::parse("https://example.com/").unwrap();
        assert_eq!(parse_meta(page, &base).title, "R&Дружба народов");
    }

    #[test]
    fn urls_come_out_of_prose() {
        let text = "See https://example.com/a?b=1#top, and (http://Example.org/wiki/X_(y)). \
                    Also https://example.com/a?b=1 again, https://localhost/x and http://x.io!";
        assert_eq!(
            extract_urls(text, 5),
            [
                "https://example.com/a?b=1",
                "http://example.org/wiki/X_(y)",
                "http://x.io/"
            ]
        );
        assert_eq!(extract_urls(text, 1), ["https://example.com/a?b=1"]);
        assert!(extract_urls("javascript:alert(1) ftp://a.b", 3).is_empty());
    }

    #[test]
    fn meta_tags_and_title() {
        let base = Url::parse("https://news.example/story/1").unwrap();
        let html = r#"<html><head><title> Fallback
            title </title>
            <meta property="og:title" content="Big &amp; bold">
            <meta name='description' content="Plain &#8217;desc&#x2019;">
            <META content="/img/a.png" property=og:image>
            <meta property="og:site_name" content="News"/></head>"#;
        assert_eq!(
            parse_meta(html, &base),
            PageMeta {
                title: "Big & bold".into(),
                description: "Plain \u{2019}desc\u{2019}".into(),
                site_name: "News".into(),
                image: Some(Url::parse("https://news.example/img/a.png").unwrap()),
            }
        );
        let bare = parse_meta("<title>Only a title</title>", &base);
        assert_eq!(bare.title, "Only a title");
        assert_eq!(
            parse_meta(
                r#"<meta property="og:image" content="javascript:x">"#,
                &base
            )
            .image,
            None
        );
    }

    /// What ends a quotation or a sentence in any language isn't the link's.
    #[test]
    fn typographic_marks_are_the_sentences() {
        for after in [
            "»", "”", "“", "’", "…", "。", "，", "）。", "», и", "。次", "！", ")…", ".",
        ] {
            let text = format!("«https://una.io/a{after}");
            assert_eq!(extract_urls(&text, 1), ["https://una.io/a"], "{text}");
        }
        assert_eq!(
            extract_urls("https://una.io/L’Équipe", 1),
            ["https://una.io/L%E2%80%99%C3%89quipe"]
        );
        // A bracket opened in the link is closed in it.
        for (text, link) in [
            ("https://a.io/苹果（消歧义）", "https://a.io/苹果（消歧义）"),
            (
                "（https://a.io/苹果（消歧义））。",
                "https://a.io/苹果（消歧义）",
            ),
            ("《https://a.io/「x」》", "https://a.io/「x」"),
            ("【https://a.io/（x】", "https://a.io/（x"),
        ] {
            let link = Url::parse(link).unwrap().to_string();
            assert_eq!(extract_urls(text, 1), [link], "{text}");
        }
    }

    /// Long texts, longer than any there are, take a moment. The limit is
    /// far above that, and far below the minutes they took.
    #[test]
    fn hostile_texts_are_searched_quickly() {
        let started = std::time::Instant::now();
        let closing = format!("http://a.b/{}", ")".repeat(200_000));
        assert_eq!(extract_urls(&closing, 3), ["http://a.b/"]);
        let mixed = format!("http://a.b/{}", "].)".repeat(60_000));
        assert_eq!(extract_urls(&mixed, 3), ["http://a.b/"]);
        for refused in ["http://x ", "https://x ", "http", "http://"] {
            let text = refused.repeat(2_000_000 / refused.len());
            assert!(extract_urls(&text, 3).is_empty());
        }
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn hostile_pages_are_read_quickly() {
        let started = std::time::Instant::now();
        let base = Url::parse("https://news.example/").unwrap();
        for part in [
            "<p x=\"",
            "<p ",
            "<!---",
            "<",
            "<!-- --!>",
            "<title>",
            "<p x='<!--'>",
        ] {
            let page = part.repeat(MAX_PAGE_BYTES / part.len());
            assert_eq!(parse_meta(&page, &base), PageMeta::default());
        }
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// Browsers read tags so, and pages are written for them.
    #[test]
    fn tags_are_read_as_browsers_read_them() {
        let base = Url::parse("https://news.example/").unwrap();
        for (page, title) in [
            (r#"<meta property="og:title"/content="x">"#, "x"),
            (r#"<meta /property="og:title" / content="x" />"#, "x"),
            (
                "<meta property=og:title content=Don't><title>T</title>",
                "Don't",
            ),
            (r#"<meta property="og:title" content="x" content="y">"#, "x"),
            (
                r#"<!-- <meta property="og:title" content="old"> --><meta property="og:title" content="x">"#,
                "x",
            ),
            (
                r#"<!--><meta property="og:title" content="x"><!-- -->"#,
                "x",
            ),
            (
                r#"<script>"<meta property='og:title' content='js'>"</script><title>x</title>"#,
                "x",
            ),
            (
                r#"<metadata name="og:title" content="no"><titles>no</titles><title>x</title>"#,
                "x",
            ),
            ("<title>a<title>b</title>", "a<title>b"),
            (r#"<body data-x="<!--"><title>x</title>"#, "x"),
            (r#"<html data-a="<script "><title>x</title>"#, "x"),
            (r#"<p title="<title>no</title>"><title>x</title>"#, "x"),
            ("<!-- <title>no</title> --!><title>x</title>", "x"),
            ("<!--!><title>no</title>--><title>x</title>", "x"),
            // A tag without an end hides nothing after it.
            (r#"<title>x</title><p class="><b"#, "x"),
            (
                r#"<p class="a><meta name=og:title content=x><p class=b>"#,
                "x",
            ),
        ] {
            assert_eq!(parse_meta(page, &base).title, title, "of {page}");
        }
    }

    #[test]
    fn references_are_read_as_browsers_read_them() {
        assert_eq!(decode("&laquo;a&raquo; &mdash; b&hellip;"), "«a» — b…");
        assert_eq!(decode("a &#150; b&#x92;s &#x80;"), "a – b’s €");
        assert_eq!(
            decode("&#+65; &#x+42; &#-1; &#;"),
            "&#+65; &#x+42; &#-1; &#;"
        );
        for code in 0x80..0xa0 {
            assert!(!decode(&format!("a&#{code};b")).contains(char::is_control));
        }
    }

    /// A page's NUL would make its preview a fault of the server's.
    #[test]
    fn an_entity_for_a_nul_is_the_replacement_character() {
        assert_eq!(decode("Hi&#0;there&#x0;"), "Hi\u{fffd}there\u{fffd}");
    }

    fn one_of(pieces: &'static [&'static str]) -> impl Strategy<Value = String> {
        prop::sample::select(pieces).prop_map(String::from)
    }

    fn joined(part: impl Strategy<Value = String>, most: usize) -> impl Strategy<Value = String> {
        prop::collection::vec(part, 0..=most).prop_map(|parts| parts.concat())
    }

    /// Letters of one to four bytes, which an index counted in bytes can
    /// land inside.
    const LETTERS: &[&str] = &[
        "a",
        "x1",
        "Д",
        "ружба",
        "字",
        "👋🏽",
        "\u{a0}",
        "İ",
        "\u{fffd}",
    ];

    /// Every tag a preview is made from.
    const KEYS: &[&str] = &[
        "og:title",
        "twitter:title",
        "og:description",
        "twitter:description",
        "description",
        "og:site_name",
        "application-name",
        "og:image:secure_url",
        "og:image",
        "og:image:url",
        "twitter:image",
        "twitter:image:src",
    ];

    /// Pieces of a page's head in any order: tags cut short, quotes left
    /// open, entities with and without their end.
    fn page_like() -> impl Strategy<Value = String> {
        joined(
            prop_oneof![
                4 => one_of(&[
                    "<meta", "<META ", "<meta property=", "<meta name='description'", "<title",
                    "<title>", "</title", "</title>", " property=\"og:title\"", " content=",
                    " content=\"", " name=og:image", " name=\"twitter:title\"", "og:site_name",
                    "<metadata", "<meta property=\"og:title\" content=\"",
                    "<meta property=\"og:image\" content=\"", "https://x.io/a.png", "//h/",
                    "javascript:x", "data:,x",
                ]),
                3 => one_of(&["<", ">", "/", "=", "\"", "'", "/>", " ", "\n", "\r\n", "\t"]),
                2 => one_of(&[
                    "&", ";", "&#", "&#x", "&amp;", "&lt;", "&nbsp;", "&#0;", "&#x0;", "&#xD800;",
                    "&#1114112;", "&#99999999999;", "&#x41;", "&#1044;", "&nosuch;",
                ]),
                3 => one_of(LETTERS),
                1 => any::<char>().prop_map(String::from),
            ],
            24,
        )
    }

    /// How a page's author wrote one character.
    #[derive(Debug, Clone, Copy)]
    enum Written {
        Plain,
        Decimal,
        Hex,
    }

    /// Text of a page, and the same text in its HTML. Characters that end a
    /// value or start markup are always written as references.
    fn escaped_text() -> impl Strategy<Value = (String, String)> {
        let text = prop_oneof![
            3 => one_of(&[
                "&", ";", "#", "amp;", "&lt;", "<b>", "</title>", "<meta", "\"", "'", "=", "/",
                ">", " ", "\n",
            ]),
            4 => one_of(LETTERS),
            1 => any::<char>()
                // And the numbers of those others are of Windows-1252.
                .prop_filter("read_page leaves no NUL", |c| {
                    *c != '\0' && !('\u{80}'..'\u{a0}').contains(c)
                })
                .prop_map(String::from),
        ];
        let written = prop_oneof![
            3 => Just(Written::Plain),
            1 => Just(Written::Decimal),
            1 => Just(Written::Hex),
        ];
        prop::collection::vec((text, written), 0..10).prop_map(|parts| {
            let mut html = String::new();
            for (text, written) in &parts {
                for c in text.chars() {
                    let code = u32::from(c);
                    html += &match (written, c) {
                        (Written::Decimal, _) => format!("&#{code};"),
                        (Written::Hex, _) => format!("&#x{code:X};"),
                        (_, '&') => "&amp;".to_owned(),
                        (_, '<') => "&lt;".to_owned(),
                        (_, '"') => "&quot;".to_owned(),
                        (_, '\'') => "&apos;".to_owned(),
                        _ => c.to_string(),
                    };
                }
            }
            (parts.into_iter().map(|(text, _)| text).collect(), html)
        })
    }

    /// A tag with `attributes`, spaced and quoted in the ways pages do it.
    fn tag(
        name: &'static str,
        attributes: [(&'static str, String); 2],
    ) -> impl Strategy<Value = String> {
        (
            any::<bool>(),
            one_of(&["\"", "'"]),
            one_of(&["=", " = ", "=\n"]),
            one_of(&[" ", "\r\n\t", "  "]),
            one_of(&["", " ", "/", " /"]),
            any::<bool>(),
        )
            .prop_map(move |(swapped, quote, equals, space, end, upper)| {
                let mut out = format!("<{name}");
                let mut attributes = attributes.clone();
                if swapped {
                    attributes.reverse();
                }
                for (key, value) in attributes {
                    let key = if upper {
                        key.to_uppercase()
                    } else {
                        key.to_owned()
                    };
                    out += &format!("{space}{key}{equals}{quote}{value}{quote}");
                }
                out + &end + ">"
            })
    }

    /// A `<meta>` saying `key` is a text, and that text.
    fn meta(key: &'static str) -> impl Strategy<Value = (String, String)> {
        let attribute = prop::sample::select(vec!["property", "name"]);
        (escaped_text(), attribute, any::<bool>()).prop_flat_map(
            move |((text, html), attribute, raw)| {
                // A quoted value may hold a `<` as it is, so also another tag.
                let html = if raw { html.replace("&lt;", "<") } else { html };
                tag("meta", [(attribute, key.to_owned()), ("content", html)])
                    .prop_map(move |tag| (text.clone(), tag))
            },
        )
    }

    /// What else is in a head, none of it a preview's.
    fn noise() -> impl Strategy<Value = String> {
        joined(
            one_of(&[
                "<link rel='icon' href=/i.png>",
                "<p class=\"a>b\">it's",
                "Дружба & народов",
                "\n",
                "<meta charset=utf-8>",
                "<meta property=\"og:locale\" content=\"ru_RU\"/>",
                "\"",
                "<meta name=viewport content='width=device-width'>",
                "</head>",
                "<",
                "&amp",
            ]),
            3,
        )
    }

    fn one_line(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Prose with links in it: the words between them, and what follows one.
    fn prose_like() -> impl Strategy<Value = String> {
        joined(
            prop_oneof![
                4 => one_of(&[
                    "http://", "https://", "HTTPS://", "http:", "//", "a.b", "una.io", "localhost",
                    "[::1]", "1.2.3.4", ":80", ":99999", "u:p@", "xn--", "ß.de", "/a", "?q=1&r=",
                    "#top", "/%", "%00", "\\",
                ]),
                3 => one_of(&[
                    ".", ",", ":", "!", "*", "(", ")", "[", "]", " ", "\n", "<", ">", "\"", "'",
                    "`", "\0",
                ]),
                2 => one_of(LETTERS),
                1 => one_of(&["http://a.b/", "https://una.io/p", "http://a.b/#x"]),
                // Short of the longest address until its letters are encoded.
                1 => Just("字".repeat(300)),
                1 => any::<char>().prop_map(String::from),
            ],
            24,
        )
    }

    proptest! {
        /// Whatever a page holds, what is kept of it fits a preview.
        #[test]
        fn any_page_is_read(page in page_like()) {
            let meta = parse_meta(&page, &Url::parse("https://example.com/a/").unwrap());
            for (text, most) in [
                (&meta.title, 300),
                (&meta.description, 1_000),
                (&meta.site_name, 100),
            ] {
                prop_assert!(text.chars().count() <= most);
                prop_assert_eq!(text, &one_line(text));
                prop_assert!(page.contains('\0') || !text.contains('\0'));
            }
            if let Some(image) = meta.image {
                prop_assert!(["http", "https"].contains(&image.scheme()), "{}", image);
            }
        }

        /// The database takes no more of a title, a description or a name.
        #[test]
        fn what_a_page_says_is_cut(letter in one_of(LETTERS), times in 0usize..1_200) {
            let value = letter.repeat(times);
            let page: String = ["og:title", "description", "og:site_name"]
                .iter()
                .map(|key| format!("<meta property=\"{key}\" content=\"{value}\">"))
                .collect();
            let meta = parse_meta(&page, &Url::parse("https://example.com/").unwrap());
            prop_assert!(meta.title.chars().count() <= 300);
            prop_assert!(meta.description.chars().count() <= 1_000);
            prop_assert!(meta.site_name.chars().count() <= 100);
        }

        /// Of the tags a page has, each part is the first of the first kind
        /// it may come from.
        #[test]
        fn the_first_tag_of_the_best_kind_counts(
            tags in prop::collection::vec((prop::sample::select(KEYS), "[a-z]{1,5}"), 0..12),
        ) {
            let page: String = tags
                .iter()
                .map(|(key, value)| format!("<meta name=\"{key}\" content=\"{value}\">"))
                .collect();
            let meta = parse_meta(&page, &Url::parse("https://example.com/").unwrap());
            let first = |order: &[&str]| {
                order
                    .iter()
                    .find_map(|key| tags.iter().find(|(k, _)| k == key))
                    .map(|(_, value)| value.clone())
                    .unwrap_or_default()
            };
            prop_assert_eq!(meta.title, first(&["og:title", "twitter:title"]));
            prop_assert_eq!(
                meta.description,
                first(&["og:description", "twitter:description", "description"])
            );
            prop_assert_eq!(meta.site_name, first(&["og:site_name", "application-name"]));
            let image = meta.image.map(|url| url.path()[1..].to_owned());
            prop_assert_eq!(
                image.unwrap_or_default(),
                first(&[
                    "og:image:secure_url",
                    "og:image",
                    "og:image:url",
                    "twitter:image",
                    "twitter:image:src",
                ])
            );
        }

        /// A page that says what it is gets a preview saying the same,
        /// however its tags are written.
        #[test]
        fn a_page_is_read_as_it_was_written(
            (title, title_tag) in meta("og:title"),
            (about, about_tag) in meta("description"),
            (site, site_tag) in meta("og:site_name"),
            (name, name_html) in escaped_text(),
            between in prop::collection::vec(noise(), 5),
            order in Just([0, 1, 2, 3]).prop_shuffle(),
        ) {
            let tags = [title_tag, about_tag, site_tag, format!("<title>{name_html}</title >")];
            let mut page = between[4].clone();
            for (at, noise) in order.iter().zip(&between) {
                page += &tags[*at];
                page += noise;
            }
            let meta = parse_meta(&page, &Url::parse("https://example.com/").unwrap());
            let title = if title.trim().is_empty() { name } else { title };
            prop_assert_eq!(meta.title, one_line(&title), "in {}", page);
            prop_assert_eq!(meta.description, one_line(&about), "in {}", page);
            prop_assert_eq!(meta.site_name, one_line(&site), "in {}", page);
        }

        /// A picture is fetched from the web or not at all.
        #[test]
        fn a_picture_is_a_web_address(
            start in one_of(&["", " ", "https:", "HTTP:", "javascript:", "data:", "file:", "blob:"]),
            rest in joined(one_of(&["/", "//", "x.io", "a.png", "?w=1", ":", ",", "字"]), 5),
        ) {
            let base = Url::parse("https://example.com/a/").unwrap();
            let page = format!("<meta property=\"og:image\" content=\"{start}{rest}\">");
            let image = parse_meta(&page, &base).image;
            if let Some(image) = &image {
                prop_assert!(["http", "https"].contains(&image.scheme()), "{}", image);
            }
            if start.is_empty() && rest.starts_with("a.png") && !rest.contains(':') {
                prop_assert!(image.unwrap().as_str().starts_with("https://example.com/a/a.png"));
            }
        }

        /// A value may hold anything but its own quote, also a `>`.
        #[test]
        fn a_tag_ends_after_its_attributes(
            (first, second) in ("[a-z>='/& Дш👋]{0,8}", "[a-z>='/& Дш👋]{0,8}"),
            before in page_like(),
            after in page_like(),
        ) {
            let tag = format!("<meta name=\"{first}\" data-x=\"{second}\" bare>");
            let page = format!("{before}{tag}{after}");
            let end = tag_end(&page, before.len());
            prop_assert_eq!(end, Some(before.len() + tag.len() - 1));
            let read = attributes(&tag[5..tag.len() - 1]);
            prop_assert_eq!(
                read,
                HashMap::from([("name".to_owned(), first), ("data-x".to_owned(), second)])
            );
        }

        /// Anything in a tag is read to its end, and nothing is made up.
        #[test]
        fn any_tag_is_read(tag in page_like()) {
            for (name, value) in attributes(&tag) {
                prop_assert!(!name.is_empty() && !name.contains(['=', '/', ' ', '\n']));
                prop_assert!(tag.to_ascii_lowercase().contains(&name));
                prop_assert!(tag.contains(&value));
            }
            if let Some(end) = tag_end(&tag, 0) {
                prop_assert_eq!(&tag[end..=end], ">");
            }
        }

        #[test]
        fn escaped_text_is_decoded((text, html) in escaped_text()) {
            prop_assert_eq!(decode(&html), text.trim());
        }

        /// Only an entity is ever changed.
        #[test]
        fn text_without_entities_is_kept(text in page_like()) {
            let text = text.replace(';', "");
            prop_assert_eq!(decode(&text), text.trim());
        }

        #[test]
        fn a_cut_text_is_its_start(text in joined(one_of(LETTERS), 12), max in 1usize..12) {
            let cut = cut(&text, max);
            prop_assert!(cut.chars().count() <= max);
            if cut != text {
                prop_assert_eq!(cut.chars().count(), max);
                prop_assert!(text.starts_with(cut.strip_suffix('…').unwrap()));
            }
        }

        /// Every link kept can be fetched, and is stored once.
        #[test]
        fn any_text_gives_web_addresses(text in prose_like(), max in 0usize..5) {
            let all = extract_urls(&text, usize::MAX);
            for (i, link) in all.iter().enumerate() {
                let url = Url::parse(link).unwrap();
                prop_assert!(["http", "https"].contains(&url.scheme()));
                prop_assert!(url.host_str().unwrap().contains('.') && url.fragment().is_none());
                prop_assert!(link.len() <= MAX_URL && !all[..i].contains(link));
                prop_assert_eq!(normalize(link), Some(link.clone()));
            }
            let first: Vec<_> = all.into_iter().take(max).collect();
            prop_assert_eq!(extract_urls(&text, max), first);
        }

        /// The sentence around a link never becomes part of it.
        #[test]
        fn links_come_out_of_any_sentence(
            parts in prop::collection::vec(
                (
                    "https?://[a-z]{1,5}\\.(io|com)/([a-z0-9_=&?-]|%D0|http://c\\.io|\\([a-z]{0,3}\\)|\\[x\\]){0,8}",
                    one_of(&["", "(", "[", "see ", "Дружба: ", "\"", "«", "<", "👋🏽"]),
                    one_of(&["", "#top", "#a(b)"]),
                    one_of(&["", ".", ",", ")", ").", "]!", "?!", "...", "**", "\"", "'", ">", "`"]),
                ),
                0..5,
            ),
        ) {
            let mut text = String::new();
            let mut links = Vec::new();
            for (link, before, fragment, after) in parts {
                // A `?` at the end is the sentence's.
                let link = link.trim_end_matches('?').to_owned();
                text += &format!("{before}{link}{fragment}{after} и ");
                if !links.contains(&link) {
                    links.push(link);
                }
            }
            prop_assert_eq!(extract_urls(&text, usize::MAX), links, "in {}", text);
        }
    }
}
