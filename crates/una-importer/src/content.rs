//! Categories, posts, discussions, the comments of everything, and the
//! counters. Reactions, votes and favorites are in `marks`.

use std::collections::{HashMap, HashSet};

use anyhow::Context as _;
use sqlx::PgConnection;
use sqlx::mysql::MySqlRow;
use una_content::html::sanitize;
use una_content::{Audience, ContentState, Moderation};
use una_core::Id;

use crate::map::{self, Entity, Privacy};
use crate::marks;
use crate::picks;
use crate::source::{clip, int, rows_if_installed, text, time};
use crate::{BATCH, Import};

/// Category names in the site's first language, by language key.
pub(crate) async fn translations(
    import: &Import<'_>,
    keys: &[String],
) -> anyhow::Result<HashMap<String, String>> {
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = vec!["?"; keys.len()].join(", ");
    let sql = format!(
        "SELECT k.`Key` AS k, s.`String` AS s FROM sys_localization_keys k
         JOIN sys_localization_strings s ON s.IDKey = k.ID
         WHERE s.IDLanguage = (SELECT MIN(ID) FROM sys_localization_languages) AND k.`Key` IN ({placeholders})"
    );
    // Only `?` placeholders are interpolated; the keys are bound.
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for key in keys {
        query = query.bind(key);
    }
    Ok(query
        .fetch_all(&import.source)
        .await?
        .iter()
        .map(|r| (text(r, "k"), text(r, "s")))
        .collect())
}

pub(crate) async fn categories(import: &mut Import<'_>) -> anyhow::Result<()> {
    for (entity, key) in [
        (Entity::PostCategory, "bx_posts_cats"),
        (Entity::ForumCategory, "bx_forum_cats"),
    ] {
        let rows = sqlx::query(
            "SELECT Value, LKey, `Order` FROM sys_form_pre_values WHERE `Key` = ? AND Value <> '' ORDER BY `Order`",
        )
        .bind(key)
        .fetch_all(&import.source)
        .await?;
        let keys: Vec<String> = rows.iter().map(|r| text(r, "LKey")).collect();
        let names = translations(import, &keys).await?;
        let visible: HashMap<i64, i64> = if entity == Entity::ForumCategory {
            let rows = sqlx::query("SELECT category, visible_for_levels FROM bx_forum_categories")
                .fetch_all(&import.source)
                .await;
            // Not taken as empty when it can't be read: a category without a
            // row here is everyone's.
            rows_if_installed(rows)?
                .iter()
                .map(|r| (int(r, "category"), int(r, "visible_for_levels")))
                .collect()
        } else {
            HashMap::new()
        };
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts(entity.name()).read += 1;
            let legacy: i64 = text(row, "Value").parse().unwrap_or(0);
            if legacy <= 0 {
                import.report.skip(entity.name(), "invalid_value");
                continue;
            }
            let id = Entity::id(entity, legacy, 0);
            let lkey = text(row, "LKey");
            let slug = map::slug(&lkey, legacy);
            let name = names
                .get(&lkey)
                .map(|n| clip(n.trim(), 80))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| slug.replace('-', " "));
            let position = i32::try_from(int(row, "Order")).unwrap_or(0);
            if entity == Entity::PostCategory {
                sqlx::query!(
                    "INSERT INTO post_categories (id, slug, name, position)
                     VALUES ($1, CASE WHEN EXISTS (SELECT 1 FROM post_categories WHERE slug = $2::text::citext AND id <> $1)
                                      THEN $2 || '-' || $1 ELSE $2 END, $3, $4)
                     ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name, position = EXCLUDED.position",
                    id.get(),
                    slug,
                    name,
                    position,
                )
                .execute(&mut *tx)
                .await?;
            } else {
                let roles = visible
                    .get(&legacy)
                    .and_then(|mask| map::levels_to_roles(*mask));
                sqlx::query!(
                    "INSERT INTO discussion_categories (id, slug, name, visible_to, position)
                     VALUES ($1, CASE WHEN EXISTS (SELECT 1 FROM discussion_categories WHERE slug = $2::text::citext AND id <> $1)
                                      THEN $2 || '-' || $1 ELSE $2 END, $3, $4, $5)
                     ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name, visible_to = EXCLUDED.visible_to, position = EXCLUDED.position",
                    id.get(),
                    slug,
                    name,
                    roles.as_deref() as Option<&[String]>,
                    position,
                )
                .execute(&mut *tx)
                .await?;
            }
            import.remember(entity, legacy, id);
            import.report.counts(entity.name()).imported += 1;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    Ok(())
}

/// Shared columns of an imported item.
pub(crate) struct Item {
    pub(crate) id: Id,
    pub(crate) kind: &'static str,
    pub(crate) author: Id,
    pub(crate) anonymous: bool,
    pub(crate) context: Option<Id>,
    pub(crate) audience: Audience,
    pub(crate) state: ContentState,
    pub(crate) moderation: Moderation,
    pub(crate) publish_at: Option<i64>,
    pub(crate) published: i64,
    pub(crate) featured: i64,
    pub(crate) comments_enabled: bool,
    pub(crate) added: i64,
    pub(crate) changed: i64,
    pub(crate) allowed_roles: Option<Vec<String>>,
    /// With the audience `selected`, the picked roles (`picks`).
    pub(crate) selected_roles: Vec<String>,
}

/// The author, group and audience of an item, or why it can't be imported.
pub(crate) fn placement(
    import: &mut Import<'_>,
    entity: &'static str,
    author: i64,
    privacy: &str,
) -> Option<(Id, bool, Option<Id>, Audience)> {
    let Some(author_id) = import.id(Entity::Profile, author.abs()) else {
        import.report.skip(entity, "no_author");
        return None;
    };
    let (context, audience) = match map::privacy(privacy) {
        Privacy::Known(audience) => (None, audience),
        // What was posted in a group goes with it when it is deleted here.
        Privacy::InGroup(group) if import.deleted_groups.contains(&group) => {
            import.report.skip(entity, "deleted_in_una_rs");
            return None;
        }
        Privacy::InGroup(group) => {
            match (import.id(Entity::Profile, group), import.groups.get(&group)) {
                (Some(id), Some(visibility)) => (Some(id), map::audience_in_group(visibility)),
                // Posted in an event's context. An event is an item here,
                // which holds no items: kept to its author.
                _ if import.event_profiles.contains_key(&group) => {
                    import.report.note(entity, "event_context_made_private");
                    (None, Audience::Private)
                }
                _ => {
                    import.report.note(entity, "group_missing_made_private");
                    (None, Audience::Private)
                }
            }
        }
        // Settled with its picks (`picks::settle`): private if none stay.
        Privacy::Picked => (None, Audience::Selected),
        Privacy::Unsupported => {
            import.report.note(entity, "privacy_made_private");
            (None, Audience::Private)
        }
    };
    Some((author_id, author < 0, context, audience))
}

/// Of the items `ids`, all remembered, those deleted in una-rs: in state
/// `deleted`, erased with their author's words (`una_social::erase` leaves
/// no row), a comment erased and kept as a placeholder for its replies, or
/// one that went with the item it was on, whose own `content` row stays.
/// No status of UNA's becomes that state, an item is remembered only once
/// its row is written, and what a full run removes because UNA no longer
/// has it is forgotten as it is removed: whichever it is, it was someone's
/// doing here. Nothing UNA has on such an item is brought, as it has no
/// row to be on.
pub(crate) async fn gone(import: &Import<'_>, ids: &[i64]) -> anyhow::Result<HashSet<Id>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    Ok(sqlx::query_scalar!(
        r#"SELECT u.id AS "id!: Id" FROM UNNEST($1::bigint[]) AS u (id)
           LEFT JOIN content c ON c.id = u.id
           LEFT JOIN comments m ON m.id = u.id
           WHERE c.id IS NULL OR c.state = 'deleted' OR m.erased_at IS NOT NULL
              OR (c.kind = 'comment' AND m.id IS NULL)"#,
        ids,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .collect())
}

/// A row of UNA's to bring: its id there, the one it has here, and its
/// author's profile in UNA (negative when they wrote it anonymously).
pub(crate) type Read = (i64, Id, i64);

/// The items among `rows` that stay out because of a deletion in una-rs:
/// those brought before and deleted here ([`gone`]), which an import would
/// otherwise bring back, and the new ones of a profile deleted here
/// ([`crate::people::gone`]). What such a profile wrote before and left
/// here (it was deleted without its content) follows UNA as before.
pub(crate) async fn deleted_here(
    import: &Import<'_>,
    entity: Entity,
    rows: impl Iterator<Item = Read>,
) -> anyhow::Result<HashSet<Id>> {
    let mut brought = Vec::new();
    let mut new = Vec::new();
    for (legacy, id, author) in rows {
        if import.id(entity, legacy) == Some(id) {
            brought.push(id.get());
        } else if let Some(author) = import.id(Entity::Profile, author.abs()) {
            new.push((id, author));
        }
    }
    let mut deleted = gone(import, &brought).await?;
    if !new.is_empty() {
        let authors: Vec<i64> = new.iter().map(|(_, author)| author.get()).collect();
        let left = crate::people::gone(import.state.db().rw(), &authors).await?;
        deleted.extend(
            new.iter()
                .filter(|(_, author)| left.contains(author))
                .map(|(id, _)| *id),
        );
    }
    Ok(deleted)
}

/// An item's row as [`deleted_here`] takes it.
pub(crate) fn read_row(row: &MySqlRow, entity: Entity) -> Read {
    let legacy = int(row, "id");
    let id = entity.id(legacy, int(row, "added"));
    (legacy, id, int(row, "author"))
}

/// Writes an item's shared row. A run reads the items UNA changed last
/// once more (`changed >=` the mark), so a row that is already as UNA has
/// it isn't written: its triggers would tell clients of a change there
/// wasn't.
pub(crate) async fn upsert_item(conn: &mut PgConnection, item: &Item) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO content (id, kind, author_id, anonymous, context_id, audience, state, moderation, publish_at,
                              published_at, featured_at, comments_enabled, allowed_roles, created_at, updated_at,
                              selected_roles)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, COALESCE($14, now()), COALESCE($15, $14, now()),
                 $16)
         ON CONFLICT (id) DO UPDATE SET
             author_id = EXCLUDED.author_id, anonymous = EXCLUDED.anonymous, context_id = EXCLUDED.context_id,
             audience = EXCLUDED.audience, state = EXCLUDED.state, moderation = EXCLUDED.moderation,
             publish_at = EXCLUDED.publish_at, published_at = EXCLUDED.published_at, featured_at = EXCLUDED.featured_at,
             comments_enabled = EXCLUDED.comments_enabled, allowed_roles = EXCLUDED.allowed_roles,
             updated_at = EXCLUDED.updated_at, selected_roles = EXCLUDED.selected_roles
         WHERE (content.author_id, content.anonymous, content.context_id, content.audience, content.state,
                content.moderation, content.publish_at, content.published_at, content.featured_at,
                content.comments_enabled, content.allowed_roles, content.updated_at, content.selected_roles)
               IS DISTINCT FROM
               (EXCLUDED.author_id, EXCLUDED.anonymous, EXCLUDED.context_id, EXCLUDED.audience, EXCLUDED.state,
                EXCLUDED.moderation, EXCLUDED.publish_at, EXCLUDED.published_at, EXCLUDED.featured_at,
                EXCLUDED.comments_enabled, EXCLUDED.allowed_roles, EXCLUDED.updated_at, EXCLUDED.selected_roles)",
        item.id.get(),
        item.kind,
        item.author.get(),
        item.anonymous,
        item.context.map(Id::get),
        item.audience as Audience,
        item.state as ContentState,
        item.moderation as Moderation,
        item.publish_at.and_then(time),
        (item.state == ContentState::Published)
            .then(|| time(item.published).or(time(item.added)))
            .flatten(),
        time(item.featured),
        item.comments_enabled,
        item.allowed_roles.as_deref() as Option<&[String]>,
        time(item.added),
        time(item.changed),
        &item.selected_roles,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO content_stats (content_id) VALUES ($1) ON CONFLICT DO NOTHING",
        item.id.get()
    )
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn posts(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::Post.name();
    let since = import.mark("post:changed").await?;
    let mut newest = since;
    let mut after = 0_i64;
    loop {
        let rows = rows_if_installed(sqlx::query(
            "SELECT id, author, added, changed, published, title, cat, abstract, text, views, featured,
                    allow_view_to, allow_comments, status, status_admin
             FROM bx_posts_posts WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        )
        .bind(since)
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await)?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let ids = rows.iter().map(|r| read_row(r, Entity::Post));
        let deleted = deleted_here(import, Entity::Post, ids).await?;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts(name).read += 1;
            newest = newest.max(int(row, "changed"));
            post(import, &mut tx, row, &deleted).await?;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark("post:changed", newest).await?;
    remove_missing(import, Entity::Post, "SELECT id FROM bx_posts_posts").await
}

async fn post(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    row: &MySqlRow,
    deleted: &HashSet<Id>,
) -> anyhow::Result<()> {
    let name = Entity::Post.name();
    let legacy = int(row, "id");
    if deleted.contains(&Entity::Post.id(legacy, int(row, "added"))) {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(());
    }
    let Some((author, anonymous, context, audience)) = placement(
        import,
        name,
        int(row, "author"),
        &text(row, "allow_view_to"),
    ) else {
        return Ok(());
    };
    let added = int(row, "added");
    let (state, publish_at) =
        map::content_state(&text(row, "status"), int(row, "published"), import.now);
    let item = Item {
        id: Entity::Post.id(legacy, added),
        kind: "post",
        author,
        anonymous,
        context,
        audience,
        state,
        moderation: map::moderation(&text(row, "status_admin")),
        publish_at,
        published: int(row, "published"),
        featured: int(row, "featured"),
        comments_enabled: int(row, "allow_comments") != 0,
        added,
        changed: int(row, "changed"),
        allowed_roles: None,
        selected_roles: Vec::new(),
    };
    let mut item = item;
    let privacy = text(row, "allow_view_to");
    let settled = picks::settle(
        import,
        &mut *tx,
        name,
        &mut item,
        picks::Source {
            object: "bx_posts_allow_view_to",
            legacy,
            owner: int(row, "author"),
            privacy: &privacy,
            roles: true,
        },
    )
    .await?;
    upsert_item(&mut *tx, &item).await?;
    picks::write(&mut *tx, item.id, &settled).await?;
    write_post(import, tx, &item, row).await?;
    import.remember(Entity::Post, legacy, item.id);
    import.report.counts(name).imported += 1;
    Ok(())
}

/// A post's own row, its first revision, its views and its words.
async fn write_post(
    import: &Import<'_>,
    tx: &mut PgConnection,
    item: &Item,
    row: &MySqlRow,
) -> anyhow::Result<()> {
    let (author, added) = (item.author, item.added);
    let body = sanitize(&text(row, "text"));
    let title = clip(text(row, "title").trim(), 200);
    let title = if title.is_empty() {
        "Untitled".to_owned()
    } else {
        title
    };
    let summary = clip(sanitize(&text(row, "abstract")).text.trim(), 500);
    let summary = if summary.is_empty() {
        body.excerpt(280)
    } else {
        summary
    };
    let category = import.id(Entity::PostCategory, int(row, "cat"));
    sqlx::query!(
                "INSERT INTO posts (id, title, summary, body_html, body_text, category_id, reading_minutes)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (id) DO UPDATE SET title = EXCLUDED.title, summary = EXCLUDED.summary,
                     body_html = EXCLUDED.body_html, body_text = EXCLUDED.body_text,
                     category_id = EXCLUDED.category_id, reading_minutes = EXCLUDED.reading_minutes
                 WHERE (posts.title, posts.summary, posts.body_html, posts.body_text, posts.category_id,
                        posts.reading_minutes)
                       IS DISTINCT FROM
                       (EXCLUDED.title, EXCLUDED.summary, EXCLUDED.body_html, EXCLUDED.body_text,
                        EXCLUDED.category_id, EXCLUDED.reading_minutes)",
                item.id.get(),
                title,
                summary,
                clip(&body.html, 200_000),
                body.text,
                category.map(Id::get),
                body.reading_minutes(),
            )
            .execute(&mut *tx)
            .await?;
    sqlx::query!(
                "INSERT INTO post_revisions (post_id, revision, editor_id, title, summary, body_html, created_at)
                 VALUES ($1, 1, $2, $3, $4, $5, COALESCE($6, now()))
                 ON CONFLICT (post_id, revision) DO UPDATE SET title = EXCLUDED.title, summary = EXCLUDED.summary, body_html = EXCLUDED.body_html
                 WHERE (post_revisions.title, post_revisions.summary, post_revisions.body_html)
                       IS DISTINCT FROM (EXCLUDED.title, EXCLUDED.summary, EXCLUDED.body_html)",
                item.id.get(),
                author.get(),
                title,
                summary,
                clip(&body.html, 200_000),
                time(added),
            )
            .execute(&mut *tx)
            .await?;
    sqlx::query!(
        "UPDATE content_stats SET views = $2 WHERE content_id = $1 AND views < $2",
        item.id.get(),
        int(row, "views"),
    )
    .execute(&mut *tx)
    .await?;
    let document = format!("{title}\n{summary}\n{}", body.text);
    una_social::index_imported_text(&mut *tx, import.state, item.id, &document).await?;
    Ok(())
}

pub(crate) async fn discussions(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::Discussion.name();
    let limits: HashMap<Id, Option<Vec<String>>> =
        sqlx::query!(r#"SELECT id AS "id: Id", visible_to FROM discussion_categories"#)
            .fetch_all(import.state.db().rw())
            .await?
            .into_iter()
            .map(|r| (r.id, r.visible_to))
            .collect();
    let since = import.mark("discussion:changed").await?;
    let mut newest = since;
    let mut after = 0_i64;
    loop {
        let rows = rows_if_installed(sqlx::query(
            "SELECT id, author, added, changed, title, cat, text, views, featured, stick, `lock`, resolvable, resolved,
                    allow_view_to, status, status_admin
             FROM bx_forum_discussions WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        )
        .bind(since)
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await)?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let ids = rows.iter().map(|r| read_row(r, Entity::Discussion));
        let deleted = deleted_here(import, Entity::Discussion, ids).await?;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts(name).read += 1;
            newest = newest.max(int(row, "changed"));
            discussion(import, &mut tx, row, &deleted, &limits).await?;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark("discussion:changed", newest).await?;
    remove_missing(
        import,
        Entity::Discussion,
        "SELECT id FROM bx_forum_discussions",
    )
    .await
}

async fn discussion(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    row: &MySqlRow,
    deleted: &HashSet<Id>,
    limits: &HashMap<Id, Option<Vec<String>>>,
) -> anyhow::Result<()> {
    let name = Entity::Discussion.name();
    let legacy = int(row, "id");
    if deleted.contains(&Entity::Discussion.id(legacy, int(row, "added"))) {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(());
    }
    let Some((author, _, context, audience)) = placement(
        import,
        name,
        int(row, "author"),
        &text(row, "allow_view_to"),
    ) else {
        return Ok(());
    };
    let added = int(row, "added");
    let changed = int(row, "changed");
    let category = import.id(Entity::ForumCategory, int(row, "cat"));
    let (state, publish_at) = map::content_state(&text(row, "status"), added, import.now);
    let item = Item {
        id: Entity::Discussion.id(legacy, added),
        kind: "discussion",
        author,
        anonymous: false,
        context,
        audience,
        state,
        moderation: map::moderation(&text(row, "status_admin")),
        publish_at,
        published: added,
        featured: int(row, "featured"),
        comments_enabled: true,
        added,
        changed,
        allowed_roles: category.and_then(|c| limits.get(&c).cloned().flatten()),
        selected_roles: Vec::new(),
    };
    let mut item = item;
    let privacy = text(row, "allow_view_to");
    let settled = picks::settle(
        import,
        &mut *tx,
        name,
        &mut item,
        picks::Source {
            object: "bx_forum_allow_view_to",
            legacy,
            owner: int(row, "author"),
            privacy: &privacy,
            roles: true,
        },
    )
    .await?;
    upsert_item(&mut *tx, &item).await?;
    picks::write(&mut *tx, item.id, &settled).await?;
    write_discussion(import, tx, &item, row, category).await?;
    import.remember(Entity::Discussion, legacy, item.id);
    import.report.counts(name).imported += 1;
    Ok(())
}

/// A discussion's own row, its views and its words.
async fn write_discussion(
    import: &Import<'_>,
    tx: &mut PgConnection,
    item: &Item,
    row: &MySqlRow,
    category: Option<Id>,
) -> anyhow::Result<()> {
    let (added, changed) = (item.added, item.changed);
    let body = sanitize(&text(row, "text"));
    let title = clip(text(row, "title").trim(), 200);
    let title = if title.is_empty() {
        "Untitled".to_owned()
    } else {
        title
    };
    let resolvable = int(row, "resolvable") != 0;
    let at_change = time(changed).or(time(added));
    sqlx::query!(
                "INSERT INTO discussions (id, title, body_html, body_text, category_id, pinned_at, locked_at,
                                          resolvable, resolved_at, last_activity_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, COALESCE($10, now()))
                 ON CONFLICT (id) DO UPDATE SET title = EXCLUDED.title, body_html = EXCLUDED.body_html,
                     body_text = EXCLUDED.body_text, category_id = EXCLUDED.category_id,
                     pinned_at = CASE WHEN EXCLUDED.pinned_at IS NULL THEN NULL ELSE COALESCE(discussions.pinned_at, EXCLUDED.pinned_at) END,
                     locked_at = CASE WHEN EXCLUDED.locked_at IS NULL THEN NULL ELSE COALESCE(discussions.locked_at, EXCLUDED.locked_at) END,
                     resolvable = EXCLUDED.resolvable,
                     resolved_at = CASE WHEN EXCLUDED.resolved_at IS NULL THEN NULL ELSE COALESCE(discussions.resolved_at, EXCLUDED.resolved_at) END
                 WHERE (discussions.title, discussions.body_html, discussions.body_text, discussions.category_id,
                        discussions.resolvable, discussions.pinned_at IS NULL, discussions.locked_at IS NULL,
                        discussions.resolved_at IS NULL)
                       IS DISTINCT FROM
                       (EXCLUDED.title, EXCLUDED.body_html, EXCLUDED.body_text, EXCLUDED.category_id,
                        EXCLUDED.resolvable, EXCLUDED.pinned_at IS NULL, EXCLUDED.locked_at IS NULL,
                        EXCLUDED.resolved_at IS NULL)",
                item.id.get(),
                title,
                clip(&body.html, 100_000),
                body.text,
                category.map(Id::get),
                (int(row, "stick") != 0).then_some(at_change).flatten(),
                (int(row, "lock") != 0).then_some(at_change).flatten(),
                resolvable,
                (resolvable && int(row, "resolved") != 0).then_some(at_change).flatten(),
                time(added),
            )
            .execute(&mut *tx)
            .await?;
    sqlx::query!(
        "UPDATE content_stats SET views = $2 WHERE content_id = $1 AND views < $2",
        item.id.get(),
        int(row, "views"),
    )
    .execute(&mut *tx)
    .await?;
    let document = format!("{title}\n{}", body.text);
    una_social::index_imported_text(&mut *tx, import.state, item.id, &document).await?;
    Ok(())
}

/// On a full run, items the source no longer has are deleted. A site without
/// the module has no table to read, which is right only when nothing of it was
/// brought: otherwise the run stops here and deletes nothing.
pub(crate) async fn remove_missing(
    import: &mut Import<'_>,
    entity: Entity,
    sql: &str,
) -> anyhow::Result<()> {
    if !import.full || import.legacy_ids(entity).is_empty() {
        return Ok(());
    }
    // `sql` is a fixed query from this crate.
    let source: HashSet<i64> = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
        "SELECT CAST(id AS SIGNED) FROM ({sql}) s"
    )))
    .fetch_all(&import.source)
    .await
    .with_context(|| format!("reading which of `{}` UNA still has", entity.name()))?
    .into_iter()
    .collect();
    let gone: Vec<(i64, Id)> = import
        .legacy_ids(entity)
        .into_iter()
        .filter(|(legacy, _)| !source.contains(legacy))
        .collect();
    if gone.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = gone.iter().map(|g| g.1.get()).collect();
    let mut tx = import.state.db().rw().begin().await?;
    sqlx::query!(
        "UPDATE content SET state = 'deleted', updated_at = now() WHERE id = ANY($1)",
        &ids
    )
    .execute(&mut *tx)
    .await?;
    // A comment that goes is counted out of what it was on with it, so a
    // run that stops after this leaves no counter wrong.
    let on: Vec<i64> = sqlx::query_scalar!(
        "SELECT DISTINCT target_id FROM comments WHERE id = ANY($1)",
        &ids
    )
    .fetch_all(&mut *tx)
    .await?;
    recount_stats(&mut tx, &on).await?;
    recount_replies(&mut tx, &on).await?;
    recount_discussions(&mut tx, &on).await?;
    tx.commit().await?;
    import.report.counts(entity.name()).removed += gone.len() as u64;
    let legacy: Vec<i64> = gone.iter().map(|g| g.0).collect();
    import.forget(entity, &legacy).await
}

/// Comments, each module's from its own table and the timeline's from
/// `bx_timeline_comments`, which names the event commented on: a timeline
/// post is its event, and the event of a module's item (where UNA keeps
/// the comments when the module's own are switched off) is that item. A
/// comment a moderator in UNA held back or hid (`sys_cmts_ids`) comes
/// held back or rejected, not shown. One deleted here stays deleted, and
/// one edited here keeps its text.
pub(crate) async fn comments(import: &mut Import<'_>) -> anyhow::Result<()> {
    marks::comment_systems(import).await?;
    for (entity, table) in marks::COMMENTS {
        let target = comment_target(entity);
        let name = entity.name();
        let mark = format!("{name}:id");
        let mut after = import.mark(&mark).await?;
        let sql = comments_sql(import, table);
        while let Some(last) = comment_batch(import, entity, target, &sql, after).await? {
            after = last;
        }
        import.set_mark(&mark, after).await?;
        let sql = format!("SELECT cmt_id AS id FROM {table}");
        remove_missing(import, entity, &sql).await?;
    }
    Ok(())
}

/// What a module's comments are on; the timeline's are on whatever its
/// event is.
fn comment_target(entity: Entity) -> Option<Entity> {
    match entity {
        Entity::PostComment => Some(Entity::Post),
        Entity::ForumComment => Some(Entity::Discussion),
        Entity::PhotoComment => Some(Entity::Photo),
        Entity::VideoComment => Some(Entity::Video),
        Entity::FileComment => Some(Entity::File),
        Entity::AlbumComment => Some(Entity::Album),
        Entity::AlbumMediaComment => Some(Entity::AlbumMedia),
        Entity::EventComment => Some(Entity::Event),
        // The timeline's: whatever its event is.
        _ => None,
    }
}

/// The query of a batch of `table`'s comments.
fn comments_sql(import: &Import<'_>, table: &str) -> String {
    // The state a moderator gave it, where this UNA keeps one. The
    // system's id is a number of UNA's own.
    let system = import
        .comment_systems
        .as_ref()
        .filter(|systems| systems.moderated)
        .and_then(|systems| systems.of_table(table));
    let (state, join) = match system {
        Some(system) => (
            "i.status_admin",
            format!("LEFT JOIN sys_cmts_ids i ON i.system_id = {system} AND i.cmt_id = c.cmt_id"),
        ),
        None => ("'active'", String::new()),
    };
    format!(
            "SELECT c.cmt_id, c.cmt_parent_id, c.cmt_object_id, c.cmt_author_id, c.cmt_level, c.cmt_text,
                    c.cmt_time, c.cmt_pinned, {state} AS status_admin
             FROM {table} c {join} WHERE c.cmt_id > ? ORDER BY c.cmt_id LIMIT ?"
        )
}

/// What one batch of comments is read against, and what it gathers.
struct Batch<'a> {
    entity: Entity,
    target: Option<Entity>,
    events: &'a HashMap<i64, marks::Event>,
    deleted: &'a HashSet<Id>,
    /// Of what the batch's comments are on, the items deleted here.
    gone: &'a HashSet<Id>,
    /// Of the comments they answer, those with no row here any more.
    lost: &'a HashSet<Id>,
    /// What the batch's comments are on, and how UNA's moderators left
    /// each.
    commented: HashSet<i64>,
    states: Vec<(i64, &'static str)>,
}

/// Brings the comments after `after`; the last one read, or `None` when
/// there are no more.
async fn comment_batch(
    import: &mut Import<'_>,
    entity: Entity,
    target: Option<Entity>,
    sql: &str,
    after: i64,
) -> anyhow::Result<Option<i64>> {
    let name = entity.name();
    // `table` comes from the list; a module's may not exist.
    let rows = match sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await
    {
        Ok(rows) => rows,
        Err(e) if crate::source::missing_table(&e) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let Some(last) = rows.last().map(|r| int(r, "cmt_id")) else {
        return Ok(None);
    };
    let events = match target {
        Some(_) => HashMap::new(),
        None => {
            let ids: Vec<i64> = rows.iter().map(|r| int(r, "cmt_object_id")).collect();
            marks::events(import, &ids).await?
        }
    };
    let known = rows.iter().map(|r| {
        (
            int(r, "cmt_id"),
            entity.id(int(r, "cmt_id"), int(r, "cmt_time")),
            int(r, "cmt_author_id"),
        )
    });
    let deleted = deleted_here(import, entity, known).await?;
    let on: Vec<i64> = rows
        .iter()
        .filter_map(|r| commented(target, &events, int(r, "cmt_object_id")).ok()?)
        .filter_map(|(entity, legacy)| import.id(entity, legacy))
        .map(Id::get)
        .collect();
    let gone = gone(import, &on).await?;
    let lost = lost_parents(import, entity, &rows).await?;
    let mut tx = import.state.db().rw().begin().await?;
    let mut batch = Batch {
        entity,
        target,
        events: &events,
        deleted: &deleted,
        gone: &gone,
        lost: &lost,
        commented: HashSet::new(),
        states: Vec::new(),
    };
    for row in &rows {
        comment(import, &mut tx, row, &mut batch).await?;
    }
    if import.full {
        let narrowed = narrow(&mut tx, &batch.states).await?;
        for _ in 0..narrowed {
            import.report.note(name, "held_as_in_una");
        }
    }
    // The counters go with the rows: a run that stops here leaves
    // none behind.
    let commented: Vec<i64> = batch.commented.into_iter().collect();
    recount_stats(&mut tx, &commented).await?;
    recount_replies(&mut tx, &commented).await?;
    recount_discussions(&mut tx, &commented).await?;
    tx.commit().await?;
    import.flush().await?;
    Ok(Some(last))
}

async fn comment(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    row: &MySqlRow,
    batch: &mut Batch<'_>,
) -> anyhow::Result<()> {
    let entity = batch.entity;
    let name = entity.name();
    import.report.counts(name).read += 1;
    let legacy = int(row, "cmt_id");
    let Some(target_id) = comment_on(import, row, batch) else {
        return Ok(());
    };
    let Some(author) = import.id(Entity::Profile, int(row, "cmt_author_id").abs()) else {
        import.report.skip(name, "no_author");
        return Ok(());
    };
    let body = clip(sanitize(&text(row, "cmt_text")).text.trim(), 10_000);
    if body.is_empty() {
        import.report.skip(name, "empty");
        return Ok(());
    }
    let at = int(row, "cmt_time");
    let id = entity.id(legacy, at);
    if batch.deleted.contains(&id) {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(());
    }
    // An answer to a comment that has no row here any more stands alone.
    let parent = match int(row, "cmt_parent_id") {
        0 => None,
        p => import.id(entity, p).filter(|p| !batch.lost.contains(p)),
    };
    let depth = if parent.is_some() {
        i16::try_from(int(row, "cmt_level").clamp(1, 8)).unwrap_or(1)
    } else {
        0
    };
    let moderation = map::moderation(&text(row, "status_admin"));
    batch.states.push((
        id.get(),
        match moderation {
            Moderation::Approved => "approved",
            Moderation::Pending => "pending",
            Moderation::Rejected => "rejected",
        },
    ));
    // As UNA's moderators left it when it is first brought.
    sqlx::query!(
                    "INSERT INTO content (id, kind, author_id, context_id, audience, state, moderation, published_at,
                                          comments_enabled, created_at, updated_at)
                     VALUES ($1, 'comment', $2, (SELECT context_id FROM content WHERE id = $3), 'public', 'published',
                             $5, COALESCE($4, now()), false, COALESCE($4, now()), COALESCE($4, now()))
                     ON CONFLICT (id) DO UPDATE SET author_id = EXCLUDED.author_id
                         WHERE content.author_id <> EXCLUDED.author_id",
                    id.get(),
                    author.get(),
                    target_id.get(),
                    time(at),
                    moderation as Moderation,
                )
                .execute(&mut *tx)
                .await?;
    sqlx::query!(
        "INSERT INTO content_stats (content_id) VALUES ($1) ON CONFLICT DO NOTHING",
        id.get()
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
                    "INSERT INTO comments (id, target_id, parent_id, depth, body, pinned_at)
                     VALUES ($1, $2, $3, $4, $5, $6)
                     ON CONFLICT (id) DO UPDATE SET body = EXCLUDED.body, pinned_at = EXCLUDED.pinned_at
                         WHERE comments.edited_at IS NULL
                           AND (comments.body, comments.pinned_at) IS DISTINCT FROM (EXCLUDED.body, EXCLUDED.pinned_at)",
                    id.get(),
                    target_id.get(),
                    parent.map(Id::get),
                    depth,
                    body,
                    time(int(row, "cmt_pinned")),
                )
                .execute(&mut *tx)
                .await?;
    una_social::index_imported_text(&mut *tx, import.state, id, &body).await?;
    import.remember(entity, legacy, id);
    batch.commented.insert(target_id.get());
    import.report.counts(name).imported += 1;
    Ok(())
}

/// Of the comments brought before that `rows` answer, those whose row is
/// gone: erased here with no answer under them.
async fn lost_parents(
    import: &Import<'_>,
    entity: Entity,
    rows: &[MySqlRow],
) -> anyhow::Result<HashSet<Id>> {
    let parents: Vec<i64> = rows
        .iter()
        .filter_map(|r| import.id(entity, int(r, "cmt_parent_id")))
        .map(Id::get)
        .collect();
    if parents.is_empty() {
        return Ok(HashSet::new());
    }
    Ok(sqlx::query_scalar!(
        r#"SELECT u.id AS "id!: Id" FROM UNNEST($1::bigint[]) AS u (id)
           WHERE NOT EXISTS (SELECT 1 FROM comments m WHERE m.id = u.id)"#,
        &parents,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .collect())
}

/// What a comment is on, if it was brought and is still here.
fn comment_on(import: &mut Import<'_>, row: &MySqlRow, batch: &Batch<'_>) -> Option<Id> {
    let name = batch.entity.name();
    let on = match commented(batch.target, batch.events, int(row, "cmt_object_id")) {
        Ok(on) => on.and_then(|(entity, legacy)| import.id(entity, legacy)),
        Err(reason) => {
            import.report.skip(name, reason);
            return None;
        }
    };
    let Some(target_id) = on else {
        import.report.skip(name, "no_target");
        return None;
    };
    if batch.gone.contains(&target_id) {
        import.report.skip(name, "deleted_in_una_rs");
        return None;
    }
    Some(target_id)
}

/// The item UNA's `object` stands for in a table of comments: the module's
/// own (`target`), or the one of a timeline event; `None` when it isn't an
/// item.
fn commented(
    target: Option<Entity>,
    events: &HashMap<i64, marks::Event>,
    object: i64,
) -> Result<Option<(Entity, i64)>, &'static str> {
    if let Some(target) = target {
        return Ok(Some((target, object)));
    }
    match events.get(&object) {
        Some(marks::Event::Of(entity, legacy)) => Ok(Some((*entity, *legacy))),
        Some(marks::Event::Repost) => Err("on_a_repost"),
        Some(marks::Event::Other) | None => Ok(None),
    }
}

/// A comment's moderation follows UNA where that narrows who sees it: one
/// UNA's moderators hold back or hide (`pending`, `hidden`) is held back
/// or rejected here too, on a full run, when it is shown here and nobody
/// here has decided about it. That covers the comments an earlier version
/// brought as approved whatever UNA said, and the ones UNA's moderators
/// hid since. The other way isn't followed: a comment UNA approved later
/// stays held here until a moderator here approves it.
///
/// "Nobody decided here" is read from two places. Approving or rejecting
/// what waits, rejecting or deleting what was reported, and deleting stamp
/// `content.updated_at`, which the importer writes equal to `created_at`
/// and never touches again. Dismissing a report leaves the comment as it
/// is, so a report on it that isn't open any more (dismissed or acted on)
/// says a moderator here looked at it and kept it. Returns how many were
/// narrowed.
async fn narrow(conn: &mut PgConnection, states: &[(i64, &'static str)]) -> anyhow::Result<u64> {
    let held: Vec<&(i64, &str)> = states.iter().filter(|s| s.1 != "approved").collect();
    if held.is_empty() {
        return Ok(0);
    }
    let ids: Vec<i64> = held.iter().map(|s| s.0).collect();
    let moderation: Vec<String> = held.iter().map(|s| s.1.to_owned()).collect();
    Ok(sqlx::query!(
        "UPDATE content c SET moderation = u.moderation::moderation_state
         FROM UNNEST($1::bigint[], $2::text[]) AS u (id, moderation)
         WHERE c.id = u.id AND c.kind = 'comment' AND c.moderation = 'approved'
           AND c.updated_at = c.created_at
           AND NOT EXISTS (SELECT 1 FROM reports r WHERE r.target_id = c.id AND r.status <> 'open')",
        &ids,
        &moderation,
    )
    .execute(conn)
    .await?
    .rows_affected())
}

/// The counters of items made equal to their rows: comments, reactions,
/// favorites, votes and reports. A counter that is right already isn't
/// written. Reports are every report on the item, as una-rs counts them:
/// one dealt with still counts.
pub(crate) async fn recount_stats(conn: &mut PgConnection, items: &[i64]) -> anyhow::Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "UPDATE content_stats s
         SET comments = n.comments, reactions = n.reactions, favorites = n.favorites,
             score_up = n.up, score_down = n.down, reports = n.reports
         FROM (SELECT x.id,
                      (SELECT count(*) FROM comments cm JOIN content c ON c.id = cm.id
                       WHERE cm.target_id = x.id AND c.state = 'published')::int AS comments,
                      (SELECT count(*) FROM reactions r WHERE r.target_id = x.id)::int AS reactions,
                      (SELECT count(*) FROM favorites f WHERE f.content_id = x.id)::int AS favorites,
                      (SELECT count(*) FROM votes v WHERE v.target_id = x.id AND v.value = 1)::int AS up,
                      (SELECT count(*) FROM votes v WHERE v.target_id = x.id AND v.value = -1)::int AS down,
                      (SELECT count(*) FROM reports r WHERE r.target_id = x.id)::int AS reports
               FROM UNNEST($1::bigint[]) AS x (id)) n
         WHERE s.content_id = n.id
           AND (s.comments, s.reactions, s.favorites, s.score_up, s.score_down, s.reports)
               IS DISTINCT FROM (n.comments, n.reactions, n.favorites, n.up, n.down, n.reports)",
        items,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Items' reactions by kind made equal to the rows.
pub(crate) async fn recount_reactions(
    conn: &mut PgConnection,
    items: &[i64],
) -> anyhow::Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "DELETE FROM reaction_counts rc WHERE rc.target_id = ANY($1)
           AND NOT EXISTS (SELECT 1 FROM reactions r WHERE r.target_id = rc.target_id AND r.kind = rc.kind)",
        items
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO reaction_counts (target_id, kind, count)
         SELECT target_id, kind, count(*) FROM reactions WHERE target_id = ANY($1) GROUP BY target_id, kind
         ON CONFLICT (target_id, kind) DO UPDATE SET count = EXCLUDED.count
             WHERE reaction_counts.count <> EXCLUDED.count",
        items,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The replies of the comments on items, counted.
async fn recount_replies(conn: &mut PgConnection, items: &[i64]) -> anyhow::Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "UPDATE comments p SET replies = n.replies
         FROM (SELECT q.id, (SELECT count(*) FROM comments r JOIN content c ON c.id = r.id
                             WHERE r.parent_id = q.id AND c.state = 'published')::int AS replies
               FROM comments q WHERE q.target_id = ANY($1)) n
         WHERE p.id = n.id AND p.replies <> n.replies",
        items,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Discussions' last replies. One that is right already isn't written:
/// its card would be made again for nothing.
async fn recount_discussions(conn: &mut PgConnection, items: &[i64]) -> anyhow::Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "UPDATE discussions d
         SET last_reply_id = n.reply, last_reply_by = n.author, last_activity_at = n.at
         FROM (SELECT c.id, latest.id AS reply, latest.author_id AS author,
                      GREATEST(c.created_at, COALESCE(latest.created_at, c.created_at)) AS at
               FROM content c
               LEFT JOIN LATERAL (
                   SELECT cm.id, cc.author_id, cc.created_at FROM comments cm JOIN content cc ON cc.id = cm.id
                   WHERE cm.target_id = c.id AND cc.state = 'published' ORDER BY cm.id DESC LIMIT 1
               ) latest ON true
               WHERE c.id = ANY($1)) n
         WHERE d.id = n.id
           AND (d.last_reply_id, d.last_reply_by, d.last_activity_at) IS DISTINCT FROM (n.reply, n.author, n.at)",
        items,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Counters made equal to the rows: an item's comments, reactions (all of
/// them and by kind), favorites and votes, a comment's replies, a
/// discussion's last reply. Every batch of comments and of marks counts
/// what it touched in its own transaction; this goes over every imported
/// item once more at the end of a run, and over timeline posts and
/// comments too on a full run. A counter that is right already isn't
/// written.
pub(crate) async fn recount(import: &mut Import<'_>) -> anyhow::Result<()> {
    let mut entities = vec![
        Entity::Post,
        Entity::Discussion,
        Entity::Photo,
        Entity::Video,
        Entity::File,
        Entity::Album,
        Entity::AlbumMedia,
        Entity::Event,
    ];
    if import.full {
        entities.push(Entity::FeedPost);
        entities.extend(marks::COMMENTS.iter().map(|(entity, _)| *entity));
    }
    let mut items: Vec<i64> = Vec::new();
    for entity in entities {
        items.extend(
            import
                .legacy_ids(entity)
                .into_iter()
                .map(|(_, id)| id.get()),
        );
    }
    let mut conn = import.state.db().rw().acquire().await?;
    for chunk in items.chunks(2_000) {
        recount_stats(&mut conn, chunk).await?;
        recount_reactions(&mut conn, chunk).await?;
        recount_replies(&mut conn, chunk).await?;
        recount_discussions(&mut conn, chunk).await?;
    }
    Ok(())
}
