//! `#tags` and `@mentions` extracted from text, and lists by tag.

use std::collections::BTreeSet;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, QueryBuilder};
use una_content::{ViewerCtx, push_visible};
use una_core::{Error, Id, Page, PageRequest, Result};
use una_identity::MaybeViewer;
use una_kernel::http::{ApiResult, Json, Path, Query};
use una_kernel::{AppState, publish};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::Mentioned;

const MAX_TAGS: usize = 20;
const MAX_MENTIONS: usize = 30;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(tagged))
}

/// Lowercased `#tags`: letters, digits and underscores, up to 64 characters.
pub fn extract_tags(text: &str) -> Vec<String> {
    collect(text, '#', 64, |c| c.is_alphanumeric() || c == '_', MAX_TAGS)
}

/// Lowercased `@handles`: 3 to 30 ASCII letters, digits or underscores.
pub fn extract_mentions(text: &str) -> Vec<String> {
    collect(
        text,
        '@',
        30,
        |c| c.is_ascii_alphanumeric() || c == '_',
        MAX_MENTIONS,
    )
    .into_iter()
    .filter(|h| h.len() >= 3)
    .collect()
}

fn collect(
    text: &str,
    sigil: char,
    max_len: usize,
    allowed: impl Fn(char) -> bool,
    limit: usize,
) -> Vec<String> {
    let mut found = BTreeSet::new();
    let mut chars = text.char_indices().peekable();
    let mut previous: Option<char> = None;
    while let Some((_, c)) = chars.next() {
        // A sigil counts only at the start of a word, so `a@b.com` isn't a mention.
        if c == sigil && previous.is_none_or(|p| !p.is_alphanumeric() && p != '_') {
            let mut word = String::new();
            while let Some((_, next)) = chars.peek().copied() {
                if !allowed(next) {
                    break;
                }
                word.push(next);
                chars.next();
            }
            let length = word.chars().count();
            if (1..=max_len).contains(&length) && !word.chars().all(|c| c.is_ascii_digit()) {
                found.insert(word.to_lowercase());
            }
            previous = word.chars().last().or(Some(c));
        } else {
            previous = Some(c);
        }
        if found.len() >= limit {
            break;
        }
    }
    found.into_iter().collect()
}

/// Replaces an item's search document, tags and mentions with those in
/// `text`. Newly mentioned profiles get a `Mentioned` event.
pub async fn index_text(
    conn: &mut PgConnection,
    state: &AppState,
    content_id: Id,
    author_id: Id,
    text: &str,
) -> Result<()> {
    index(conn, state, content_id, Some(author_id), text).await?;
    crate::links::index_links(conn, state, content_id, text).await?;
    crate::spam::remember(conn, author_id, content_id, text).await
}

/// Like [`index_text`] for a comment, which gets no link previews.
pub(crate) async fn index_comment_text(
    conn: &mut PgConnection,
    state: &AppState,
    content_id: Id,
    author_id: Id,
    text: &str,
) -> Result<()> {
    index(conn, state, content_id, Some(author_id), text).await?;
    crate::spam::remember(conn, author_id, content_id, text).await
}

/// Like [`index_text`] but announcing nothing, for imported content whose
/// mentions are old news.
pub async fn index_imported_text(
    conn: &mut PgConnection,
    state: &AppState,
    content_id: Id,
    text: &str,
) -> Result<()> {
    index(conn, state, content_id, None, text).await
}

async fn index(
    conn: &mut PgConnection,
    state: &AppState,
    content_id: Id,
    announce_as: Option<Id>,
    text: &str,
) -> Result<()> {
    let tags = extract_tags(text);
    sqlx::query!(
        "DELETE FROM content_tags WHERE content_id = $1",
        content_id.get()
    )
    .execute(&mut *conn)
    .await?;
    for tag in &tags {
        let tag_id = sqlx::query_scalar!(
            r#"WITH new AS (
                   INSERT INTO tags (id, name) VALUES ($1, $2::text) ON CONFLICT (name) DO NOTHING RETURNING id
               )
               SELECT id AS "id!" FROM new UNION ALL SELECT id FROM tags WHERE name = ($2::text)::citext LIMIT 1"#,
            state.new_id()?.get(),
            tag,
        )
        .fetch_one(&mut *conn)
        .await?;
        sqlx::query!(
            "INSERT INTO content_tags (content_id, tag_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            content_id.get(),
            tag_id,
        )
        .execute(&mut *conn)
        .await?;
    }

    sqlx::query!(
        "INSERT INTO content_search (content_id, document) VALUES ($1, to_tsvector('simple', $2))
         ON CONFLICT (content_id) DO UPDATE SET document = EXCLUDED.document",
        content_id.get(),
        text,
    )
    .execute(&mut *conn)
    .await?;

    let handles = extract_mentions(text);
    let new_mentions = sqlx::query_scalar!(
        r#"WITH wanted AS (
               SELECT p.id FROM profiles p
               WHERE p.handle = ANY($2::text[]::citext[]) AND p.status = 'active' AND p.kind <> 'group'
                 AND EXISTS (SELECT 1 FROM content c JOIN profiles a ON a.id = c.author_id
                             WHERE c.id = $1 AND c.workspace_id = p.workspace_id
                               AND (a.workspace_role <> 'guest' OR workspace_guest_sees(a.id, p.id)))
           ),
           gone AS (
               DELETE FROM content_mentions WHERE content_id = $1 AND profile_id NOT IN (SELECT id FROM wanted)
           )
           INSERT INTO content_mentions (content_id, profile_id)
           SELECT $1, id FROM wanted
           ON CONFLICT DO NOTHING
           RETURNING profile_id AS "id: Id""#,
        content_id.get(),
        &handles,
    )
    .fetch_all(&mut *conn)
    .await?;
    let Some(author_id) = announce_as else {
        return Ok(());
    };
    // Held items announce nothing; mentions in them stay quiet if approved later.
    let approved = sqlx::query_scalar!(
        r#"SELECT moderation = 'approved' AS "approved!" FROM content WHERE id = $1"#,
        content_id.get()
    )
    .fetch_optional(&mut *conn)
    .await?
    .unwrap_or(false);
    if !approved {
        return Ok(());
    }
    for profile_id in new_mentions.into_iter().filter(|p| *p != author_id) {
        publish(
            conn,
            state.ids(),
            &Mentioned {
                content_id,
                profile_id,
                by_id: author_id,
            },
        )
        .await?;
    }
    Ok(())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TaggedItem {
    pub content_id: Id,
    pub kind: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Visible items carrying a tag, newest first.
#[utoipa::path(
    get, path = "/tags/{tag}/content", tag = "social", operation_id = "listTagged", security((), ("session" = []), ("bearer" = [])),
    params(("tag" = String, Path), PageRequest),
    responses((status = 200, body = Page<TaggedItem>)),
)]
async fn tagged(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(tag): Path<String>,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<TaggedItem>>> {
    if tag.chars().count() > 64 {
        return Err(Error::not_found("tag").into());
    }
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let after: Option<Cursor> = request.after()?;
    let mut query = QueryBuilder::new(
        "SELECT c.id, c.kind FROM content_tags ct JOIN tags t ON t.id = ct.tag_id JOIN content c ON c.id = ct.content_id
         WHERE t.name = (",
    );
    query
        .push_bind(tag.to_lowercase())
        .push("::text)::citext AND c.kind <> 'comment' AND ");
    push_visible(&mut query, "c", &ctx);
    if let Some(Cursor(last)) = after {
        query.push(" AND c.id < ").push_bind(last.get());
    }
    query
        .push(" ORDER BY c.id DESC LIMIT ")
        .push_bind(request.fetch_limit());
    let rows: Vec<(i64, String)> = query.build_query_as().fetch_all(state.db().ro()).await?;
    let items = rows
        .into_iter()
        .map(|(id, kind)| TaggedItem {
            content_id: Id::from_raw(id),
            kind,
        })
        .collect();
    Ok(Json(Page::from_overfetch(
        items,
        request.limit(),
        |i: &TaggedItem| Cursor(i.content_id),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_tags_and_mentions_at_word_starts() {
        let text = "Hi @Ana and @bo! Mail ana@example.com about #Rust, #rust_lang #2026 and #Ñandú. @ana again";
        assert_eq!(extract_mentions(text), ["ana"]);
        assert_eq!(extract_tags(text), ["rust", "rust_lang", "ñandú"]);
        assert!(extract_tags("x#notatag").is_empty());
    }
}
