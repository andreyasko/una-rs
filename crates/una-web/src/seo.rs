//! What search engines read besides the pages: `robots.txt`, from the
//! `web` settings, and the sitemaps (docs/web-public.md, "Sitemaps").
//!
//! `/sitemap.xml` is an index of sitemaps of at most `sitemap_urls`
//! addresses each: the site's home, items guests may see, and profiles
//! and groups guests may see. A sitemap is named by the first id it holds
//! (`/sitemaps/content/<id>.xml`), so its addresses stay put as the site
//! grows and each is one keyset query. What guests may see is the rule
//! every list uses (`una_content::push_visible`, for a guest), and for
//! profiles their `visible_to`, their status and a group's privacy.

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use chrono::{DateTime, Utc};
use sqlx::{Postgres, QueryBuilder, Row};
use una_content::{ViewerCtx, push_visible};
use una_core::Id;
use una_kernel::AppState;

use crate::WebSettings;
use crate::public::render::item_href;

/// Item kinds whose pages guests get as HTML.
const KINDS: &[&str] = &["post", "discussion", "feed_post", "photo", "video", "file"];
/// Crawlers come back often; a CDN keeps these an hour.
const CACHE: HeaderValue = HeaderValue::from_static("public, max-age=3600, s-maxage=3600");

/// Which sitemap of the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
pub(crate) enum Seo {
    Robots,
    Index,
    Pages,
    Sitemap(Section, Id),
}

pub(crate) fn parse(path: &str) -> Option<Seo> {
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
    Some(Seo::Sitemap(section, Id::from_raw(start.parse().ok()?)))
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
        Seo::Index if settings.sitemap => index(state, &settings, &origin).await,
        Seo::Pages if settings.sitemap => Ok(urlset(&origin, [("/".to_owned(), None)])),
        Seo::Sitemap(section, start) if settings.sitemap => {
            sitemap(state, &settings, &origin, section, start).await
        }
        _ => return not_found(),
    };
    match result {
        Ok(Some((content_type, body))) => {
            let mut response = Response::new(Body::from(body));
            let headers = response.headers_mut();
            headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
            headers.insert(CACHE_CONTROL, CACHE);
            response
        }
        Ok(None) => not_found(),
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "a sitemap failed");
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
            response
        }
    }
}

fn not_found() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

type Answer = Option<(&'static str, String)>;

fn robots(settings: &WebSettings, origin: &str) -> Answer {
    let mut body = settings.robots_txt.trim_end().to_owned();
    body.push('\n');
    if settings.sitemap {
        body.push_str(&format!("\nSitemap: {origin}/sitemap.xml\n"));
    }
    Some(("text/plain; charset=utf-8", body))
}

/// Items a guest may see, of the kinds with pages: `c` is `content`.
fn push_items(query: &mut QueryBuilder<Postgres>) {
    query.push("c.kind = ANY(");
    query.push_bind(KINDS.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>());
    query.push(") AND ");
    push_visible(query, "c", &ViewerCtx::guest());
}

async fn index(state: &AppState, settings: &WebSettings, origin: &str) -> anyhow::Result<Answer> {
    let size = i64::from(settings.sitemap_urls.max(1));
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
    for (section, starts) in [(Section::Content, content), (Section::Profiles, profiles)] {
        for start in starts {
            entry(format!("/sitemaps/{}/{start}.xml", section.name()));
        }
    }
    body.push_str("</sitemapindex>\n");
    Ok(Some(("application/xml; charset=utf-8", body)))
}

async fn sitemap(
    state: &AppState,
    settings: &WebSettings,
    origin: &str,
    section: Section,
    start: Id,
) -> anyhow::Result<Answer> {
    let size = i64::from(settings.sitemap_urls.max(1));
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
    // A sitemap that starts at no address isn't one the index names.
    if rows.first().is_none_or(|row| row.0 != start.get()) {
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
    Ok(urlset(origin, urls))
}

fn urlset(origin: &str, urls: impl IntoIterator<Item = (String, Option<DateTime<Utc>>)>) -> Answer {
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
    Some(("application/xml; charset=utf-8", body))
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
    fn sitemap_paths_are_exact() {
        assert!(matches!(parse("/robots.txt"), Some(Seo::Robots)));
        assert!(matches!(parse("/sitemap.xml"), Some(Seo::Index)));
        assert!(matches!(
            parse("/sitemaps/content/12.xml"),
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
            assert!(parse(path).is_none(), "{path}");
        }
    }
}
