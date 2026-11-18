//! Categories, posts, discussions, their comments and reactions.

use std::collections::{HashMap, HashSet};

use sqlx::PgConnection;
use una_content::html::sanitize;
use una_content::{Audience, ContentState, Moderation};
use una_core::Id;

use crate::map::{self, Entity, Privacy};
use crate::source::{clip, int, text, time};
use crate::{BATCH, Import};

/// Category names in the site's first language, by language key.
async fn translations(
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
            sqlx::query("SELECT category, visible_for_levels FROM bx_forum_categories")
                .fetch_all(&import.source)
                .await
                .unwrap_or_default()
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
        Privacy::InGroup(group) => {
            match (import.id(Entity::Profile, group), import.groups.get(&group)) {
                (Some(id), Some(visibility)) => (Some(id), map::audience_in_group(visibility)),
                _ => {
                    import.report.note(entity, "group_missing_made_private");
                    (None, Audience::Private)
                }
            }
        }
        Privacy::Unsupported => {
            import.report.note(entity, "privacy_made_private");
            (None, Audience::Private)
        }
    };
    Some((author_id, author < 0, context, audience))
}

/// The items among `ids` that someone deleted in una-rs: imported, still
/// remembered, and in state `deleted`. No status of UNA's becomes that
/// state, and what a full run removes because UNA no longer has it is
/// forgotten as it is removed, so such a row was deleted here, by its
/// member or a moderator. It stays deleted: an import that wrote UNA's
/// state over it would bring back what someone took down.
pub(crate) async fn deleted_here(
    import: &Import<'_>,
    entity: Entity,
    rows: impl Iterator<Item = (i64, Id)>,
) -> anyhow::Result<HashSet<Id>> {
    let ids: Vec<i64> = rows
        .filter(|(legacy, id)| import.id(entity, *legacy) == Some(*id))
        .map(|(_, id)| id.get())
        .collect();
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM content WHERE id = ANY($1) AND state = 'deleted'"#,
        &ids,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .collect())
}

pub(crate) async fn upsert_item(conn: &mut PgConnection, item: &Item) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO content (id, kind, author_id, anonymous, context_id, audience, state, moderation, publish_at,
                              published_at, featured_at, comments_enabled, allowed_roles, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, COALESCE($14, now()), COALESCE($15, $14, now()))
         ON CONFLICT (id) DO UPDATE SET
             author_id = EXCLUDED.author_id, anonymous = EXCLUDED.anonymous, context_id = EXCLUDED.context_id,
             audience = EXCLUDED.audience, state = EXCLUDED.state, moderation = EXCLUDED.moderation,
             publish_at = EXCLUDED.publish_at, published_at = EXCLUDED.published_at, featured_at = EXCLUDED.featured_at,
             comments_enabled = EXCLUDED.comments_enabled, allowed_roles = EXCLUDED.allowed_roles,
             updated_at = EXCLUDED.updated_at",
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
        let rows = sqlx::query(
            "SELECT id, author, added, changed, published, title, cat, abstract, text, views, featured,
                    allow_view_to, allow_comments, status, status_admin
             FROM bx_posts_posts WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        )
        .bind(since)
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let ids = rows
            .iter()
            .map(|r| (int(r, "id"), Entity::Post.id(int(r, "id"), int(r, "added"))));
        let deleted = deleted_here(import, Entity::Post, ids).await?;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts(name).read += 1;
            let legacy = int(row, "id");
            newest = newest.max(int(row, "changed"));
            if deleted.contains(&Entity::Post.id(legacy, int(row, "added"))) {
                import.report.skip(name, "deleted_in_una_rs");
                continue;
            }
            let Some((author, anonymous, context, audience)) = placement(
                import,
                name,
                int(row, "author"),
                &text(row, "allow_view_to"),
            ) else {
                continue;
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
            };
            upsert_item(&mut tx, &item).await?;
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
                     category_id = EXCLUDED.category_id, reading_minutes = EXCLUDED.reading_minutes",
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
                 ON CONFLICT (post_id, revision) DO UPDATE SET title = EXCLUDED.title, summary = EXCLUDED.summary, body_html = EXCLUDED.body_html",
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
                "UPDATE content_stats SET views = GREATEST(views, $2) WHERE content_id = $1",
                item.id.get(),
                int(row, "views"),
            )
            .execute(&mut *tx)
            .await?;
            let document = format!("{title}\n{summary}\n{}", body.text);
            una_social::index_imported_text(&mut tx, import.state, item.id, &document).await?;
            import.remember(Entity::Post, legacy, item.id);
            import.report.counts(name).imported += 1;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark("post:changed", newest).await?;
    remove_missing(import, Entity::Post, "SELECT id FROM bx_posts_posts").await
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
        let rows = sqlx::query(
            "SELECT id, author, added, changed, title, cat, text, views, featured, stick, `lock`, resolvable, resolved,
                    allow_view_to, status, status_admin
             FROM bx_forum_discussions WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        )
        .bind(since)
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let ids = rows.iter().map(|r| {
            (
                int(r, "id"),
                Entity::Discussion.id(int(r, "id"), int(r, "added")),
            )
        });
        let deleted = deleted_here(import, Entity::Discussion, ids).await?;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts(name).read += 1;
            let legacy = int(row, "id");
            newest = newest.max(int(row, "changed"));
            if deleted.contains(&Entity::Discussion.id(legacy, int(row, "added"))) {
                import.report.skip(name, "deleted_in_una_rs");
                continue;
            }
            let Some((author, _, context, audience)) = placement(
                import,
                name,
                int(row, "author"),
                &text(row, "allow_view_to"),
            ) else {
                continue;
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
            };
            upsert_item(&mut tx, &item).await?;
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
                     resolved_at = CASE WHEN EXCLUDED.resolved_at IS NULL THEN NULL ELSE COALESCE(discussions.resolved_at, EXCLUDED.resolved_at) END",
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
                "UPDATE content_stats SET views = GREATEST(views, $2) WHERE content_id = $1",
                item.id.get(),
                int(row, "views"),
            )
            .execute(&mut *tx)
            .await?;
            let document = format!("{title}\n{}", body.text);
            una_social::index_imported_text(&mut tx, import.state, item.id, &document).await?;
            import.remember(Entity::Discussion, legacy, item.id);
            import.report.counts(name).imported += 1;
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

/// On a full run, items the source no longer has are deleted.
pub(crate) async fn remove_missing(
    import: &mut Import<'_>,
    entity: Entity,
    sql: &str,
) -> anyhow::Result<()> {
    if !import.full {
        return Ok(());
    }
    // `sql` is a fixed query from this crate.
    let source: HashSet<i64> = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
        "SELECT CAST(id AS SIGNED) FROM ({sql}) s"
    )))
    .fetch_all(&import.source)
    .await?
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
    sqlx::query!(
        "UPDATE content SET state = 'deleted', updated_at = now() WHERE id = ANY($1)",
        &ids
    )
    .execute(import.state.db().rw())
    .await?;
    import.report.counts(entity.name()).removed += gone.len() as u64;
    let legacy: Vec<i64> = gone.iter().map(|g| g.0).collect();
    import.forget(entity, &legacy).await
}

pub(crate) async fn comments(import: &mut Import<'_>) -> anyhow::Result<()> {
    for (entity, target, table) in [
        (Entity::PostComment, Entity::Post, "bx_posts_cmts"),
        (Entity::ForumComment, Entity::Discussion, "bx_forum_cmts"),
        (Entity::PhotoComment, Entity::Photo, "bx_photos_cmts"),
        (Entity::VideoComment, Entity::Video, "bx_videos_cmts"),
        (Entity::FileComment, Entity::File, "bx_files_cmts"),
        (Entity::AlbumComment, Entity::Album, "bx_albums_cmts"),
        (
            Entity::AlbumMediaComment,
            Entity::AlbumMedia,
            "bx_albums_cmts_media",
        ),
    ] {
        let name = entity.name();
        let mark = format!("{name}:id");
        let mut after = import.mark(&mark).await?;
        let sql = format!(
            "SELECT cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time, cmt_pinned
             FROM {table} WHERE cmt_id > ? ORDER BY cmt_id LIMIT ?"
        );
        loop {
            // `table` comes from the list above; a module's may not exist.
            let rows = match sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(after)
                .bind(BATCH)
                .fetch_all(&import.source)
                .await
            {
                Ok(rows) => rows,
                Err(e) if crate::source::missing_table(&e) => break,
                Err(e) => return Err(e.into()),
            };
            let Some(last) = rows.last().map(|r| int(r, "cmt_id")) else {
                break;
            };
            after = last;
            let mut tx = import.state.db().rw().begin().await?;
            for row in &rows {
                import.report.counts(name).read += 1;
                let legacy = int(row, "cmt_id");
                let Some(target_id) = import.id(target, int(row, "cmt_object_id")) else {
                    import.report.skip(name, "no_target");
                    continue;
                };
                let Some(author) = import.id(Entity::Profile, int(row, "cmt_author_id").abs())
                else {
                    import.report.skip(name, "no_author");
                    continue;
                };
                let body = clip(sanitize(&text(row, "cmt_text")).text.trim(), 10_000);
                if body.is_empty() {
                    import.report.skip(name, "empty");
                    continue;
                }
                let parent = match int(row, "cmt_parent_id") {
                    0 => None,
                    p => import.id(entity, p),
                };
                let depth = if parent.is_some() {
                    i16::try_from(int(row, "cmt_level").clamp(1, 8)).unwrap_or(1)
                } else {
                    0
                };
                let at = int(row, "cmt_time");
                let id = entity.id(legacy, at);
                sqlx::query!(
                    "INSERT INTO content (id, kind, author_id, context_id, audience, state, moderation, published_at,
                                          comments_enabled, created_at, updated_at)
                     VALUES ($1, 'comment', $2, (SELECT context_id FROM content WHERE id = $3), 'public', 'published',
                             'approved', COALESCE($4, now()), false, COALESCE($4, now()), COALESCE($4, now()))
                     ON CONFLICT (id) DO UPDATE SET author_id = EXCLUDED.author_id",
                    id.get(),
                    author.get(),
                    target_id.get(),
                    time(at),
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
                     ON CONFLICT (id) DO UPDATE SET body = EXCLUDED.body, pinned_at = EXCLUDED.pinned_at",
                    id.get(),
                    target_id.get(),
                    parent.map(Id::get),
                    depth,
                    body,
                    time(int(row, "cmt_pinned")),
                )
                .execute(&mut *tx)
                .await?;
                una_social::index_imported_text(&mut tx, import.state, id, &body).await?;
                import.remember(entity, legacy, id);
                import.report.counts(name).imported += 1;
            }
            tx.commit().await?;
            import.flush().await?;
        }
        import.set_mark(&mark, after).await?;
        let sql = format!("SELECT cmt_id AS id FROM {table}");
        if !import.legacy_ids(entity).is_empty() {
            remove_missing(import, entity, &sql).await?;
        }
    }
    Ok(())
}

pub(crate) async fn reactions(import: &mut Import<'_>) -> anyhow::Result<()> {
    for (target, table) in [
        (Entity::Post, "bx_posts_reactions_track"),
        (Entity::Discussion, "bx_forum_reactions_track"),
        (Entity::Photo, "bx_photos_reactions_track"),
        (Entity::Video, "bx_videos_reactions_track"),
        (Entity::File, "bx_files_reactions_track"),
        (Entity::Album, "bx_albums_reactions_track"),
    ] {
        let mark = format!("{table}:id");
        let mut after = import.mark(&mark).await?;
        let sql = format!(
            "SELECT id, object_id, author_id, reaction, date FROM {table} WHERE id > ? ORDER BY id LIMIT ?"
        );
        loop {
            // `table` comes from the list above; it may not exist.
            let Ok(rows) = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(after)
                .bind(BATCH)
                .fetch_all(&import.source)
                .await
            else {
                break;
            };
            let Some(last) = rows.last().map(|r| int(r, "id")) else {
                break;
            };
            after = last;
            let mut tx = import.state.db().rw().begin().await?;
            for row in &rows {
                import.report.counts("reaction").read += 1;
                let (Some(item), Some(profile)) = (
                    import.id(target, int(row, "object_id")),
                    import.id(Entity::Profile, int(row, "author_id")),
                ) else {
                    import.report.skip("reaction", "no_target_or_author");
                    continue;
                };
                sqlx::query!(
                    "INSERT INTO reactions (target_id, profile_id, kind, created_at) VALUES ($1, $2, $3, COALESCE($4, now()))
                     ON CONFLICT (target_id, profile_id) DO UPDATE SET kind = EXCLUDED.kind",
                    item.get(),
                    profile.get(),
                    map::reaction(&text(row, "reaction")),
                    time(int(row, "date")),
                )
                .execute(&mut *tx)
                .await?;
                import.report.counts("reaction").imported += 1;
            }
            tx.commit().await?;
        }
        import.set_mark(&mark, after).await?;
    }
    Ok(())
}

/// Counters, reply counts and discussions' last replies, recomputed from
/// the imported rows.
pub(crate) async fn recount(import: &mut Import<'_>) -> anyhow::Result<()> {
    let mut items: Vec<i64> = Vec::new();
    for entity in [
        Entity::Post,
        Entity::Discussion,
        Entity::Photo,
        Entity::Video,
        Entity::File,
        Entity::Album,
        Entity::AlbumMedia,
    ] {
        items.extend(
            import
                .legacy_ids(entity)
                .into_iter()
                .map(|(_, id)| id.get()),
        );
    }
    let db = import.state.db().rw();
    for chunk in items.chunks(2_000) {
        sqlx::query!(
            "UPDATE content_stats s SET
                 comments = (SELECT count(*) FROM comments cm JOIN content c ON c.id = cm.id
                             WHERE cm.target_id = s.content_id AND c.state = 'published'),
                 reactions = (SELECT count(*) FROM reactions r WHERE r.target_id = s.content_id)
             WHERE s.content_id = ANY($1)",
            chunk,
        )
        .execute(db)
        .await?;
        sqlx::query!(
            "DELETE FROM reaction_counts WHERE target_id = ANY($1)",
            chunk
        )
        .execute(db)
        .await?;
        sqlx::query!(
            "INSERT INTO reaction_counts (target_id, kind, count)
             SELECT target_id, kind, count(*) FROM reactions WHERE target_id = ANY($1) GROUP BY target_id, kind",
            chunk,
        )
        .execute(db)
        .await?;
        sqlx::query!(
            "UPDATE comments p SET replies = (SELECT count(*) FROM comments r JOIN content c ON c.id = r.id
                                              WHERE r.parent_id = p.id AND c.state = 'published')
             WHERE p.target_id = ANY($1)",
            chunk,
        )
        .execute(db)
        .await?;
        sqlx::query!(
            "UPDATE discussions d
             SET last_reply_id = latest.id, last_reply_by = latest.author_id,
                 last_activity_at = GREATEST(c.created_at, COALESCE(latest.created_at, c.created_at))
             FROM content c
             LEFT JOIN LATERAL (
                 SELECT cm.id, cc.author_id, cc.created_at FROM comments cm JOIN content cc ON cc.id = cm.id
                 WHERE cm.target_id = c.id AND cc.state = 'published' ORDER BY cm.id DESC LIMIT 1
             ) latest ON true
             WHERE d.id = ANY($1) AND c.id = d.id",
            chunk,
        )
        .execute(db)
        .await?;
    }
    Ok(())
}
