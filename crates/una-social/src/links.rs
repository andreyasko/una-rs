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
        let Some(at) = ["https://", "http://"]
            .iter()
            .filter_map(|p| lower[from..].find(p).map(|i| from + i))
            .min()
        else {
            break;
        };
        let end = text[at..]
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
            .map_or(text.len(), |i| at + i);
        from = end.max(at + 1);
        let mut candidate = &text[at..end];
        // Punctuation after a link belongs to the sentence; a closing
        // bracket belongs to the link only when it opened one.
        loop {
            let trimmed = candidate.trim_end_matches(['.', ',', ';', ':', '!', '?', '*']);
            let trimmed = match trimmed.chars().last() {
                Some(close @ (')' | ']')) => {
                    let open = if close == ')' { '(' } else { '[' };
                    if trimmed.matches(open).count() < trimmed.matches(close).count() {
                        &trimmed[..trimmed.len() - 1]
                    } else {
                        trimmed
                    }
                }
                _ => trimmed,
            };
            if trimmed.len() == candidate.len() {
                break;
            }
            candidate = trimmed;
        }
        let Some(url) = normalize(candidate) else {
            continue;
        };
        if !found.contains(&url) {
            found.push(url);
        }
    }
    found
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
    let mut og: HashMap<String, String> = HashMap::new();
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("<meta").map(|i| from + i) {
        let Some(end) = tag_end(html, at) else { break };
        let attrs = attributes(&html[at + 5..end]);
        from = end;
        let key = attrs
            .get("property")
            .or_else(|| attrs.get("name"))
            .map(|k| k.to_ascii_lowercase());
        if let (Some(key), Some(content)) = (key, attrs.get("content")) {
            og.entry(key).or_insert_with(|| decode(content));
        }
    }
    let title_tag = lower.find("<title").and_then(|at| {
        let start = tag_end(html, at)? + 1;
        let end = lower[start..].find("</title").map(|i| start + i)?;
        Some(decode(&html[start..end]))
    });
    let pick = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| og.get(*k).filter(|v| !v.trim().is_empty()))
            .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let title = pick(&["og:title", "twitter:title"])
        .or(title_tag.map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")))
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

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// The index of the `>` closing the tag that starts at `at`, skipping
/// quoted attribute values.
fn tag_end(html: &str, at: usize) -> Option<usize> {
    let mut quote = None;
    for (i, c) in html[at..].char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(at + i),
            _ => {}
        }
    }
    None
}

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
                attrs.insert(name, value.to_owned());
            }
            rest = next.trim_start();
        } else {
            rest = rest.trim_start_matches('/').trim_start();
            if name.is_empty() && !rest.is_empty() {
                rest = &rest[rest.chars().next().map_or(0, char::len_utf8)..];
            }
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
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32)
                .map(|c| if c == '\0' { '\u{fffd}' } else { c }),
        };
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

    /// A page's NUL would make its preview a fault of the server's.
    #[test]
    fn an_entity_for_a_nul_is_the_replacement_character() {
        assert_eq!(decode("Hi&#0;there&#x0;"), "Hi\u{fffd}there\u{fffd}");
    }
}
