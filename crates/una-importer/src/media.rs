//! Photos, videos, files and albums, with their files.
//!
//! - Files are read from UNA's storage directory (`<dir>/<storage>/<path>`)
//!   and stored like uploads: the type is sniffed again, images get their
//!   copies and videos their MP4 in the worker. Without the directory, or
//!   when a file can't be read, is larger than an upload may be
//!   (`[media] max_upload_mb`) or isn't a type uploads accept, the item is
//!   skipped and counted. A path that would leave the directory is refused.
//!   A storage UNA keeps elsewhere (S3 and the like, by its engine in
//!   `sys_objects_storage`) isn't read: its files are counted
//!   `not_local_storage`.
//!   The files of profiles, posts, discussions and feed posts are read the
//!   same way (see `attachments`).
//! - An imported upload takes its item's id; media and content are
//!   separate tables, so the two never meet.
//! - Album media (`bx_albums_files2albums`) become photos and videos in
//!   their album, taking the album's author, audience and moderation.
//! - Not imported: categories, EXIF, file folders (their files come
//!   unfiled), bookmarks, star votes and likes.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use sqlx::mysql::MySqlRow;
use una_content::html::sanitize;
use una_content::{Audience, ContentState, Moderation};
use una_core::Id;
use una_media::{ImportedFile, MediaKind};

use crate::content::{Item, deleted_here, placement, read_row, remove_missing, upsert_item};
use crate::map::{self, Entity};
use crate::source::{clip, int, text, time};
use crate::{BATCH, Import};

/// One of UNA's file modules.
struct Source {
    entity: Entity,
    kind: &'static str,
    /// Reads changed rows after an id; columns named as below.
    sql: &'static str,
    storage: &'static str,
    count: &'static str,
    /// Its privacy object, which UNA keeps picks by (`picks`).
    privacy_object: &'static str,
}

/// The storage directories the files of photos, videos, files and album
/// media are read from.
pub(crate) const STORAGES: [&str; 4] = [
    "bx_photos_photos",
    "bx_videos_videos",
    "bx_files_files",
    "bx_albums_files",
];

const SOURCES: [Source; 3] = [
    Source {
        entity: Entity::Photo,
        kind: "photo",
        sql: "SELECT id, author, added, changed, title, text, thumb AS file_id, views, featured, allow_view_to,
                     status, status_admin, '' AS embed, 'file' AS type
              FROM bx_photos_entries WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        storage: "bx_photos_photos",
        privacy_object: "bx_photos_allow_view_to",
        count: "SELECT id FROM bx_photos_entries",
    },
    Source {
        entity: Entity::Video,
        kind: "video",
        sql: "SELECT id, author, added, changed, title, text,
                     IF(video_source = 'embed', 0, video) AS file_id, views, featured, allow_view_to,
                     status, status_admin, IF(video_source = 'embed', video_embed, '') AS embed, 'file' AS type
              FROM bx_videos_entries WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        storage: "bx_videos_videos",
        privacy_object: "bx_videos_allow_view_to",
        count: "SELECT id FROM bx_videos_entries",
    },
    Source {
        entity: Entity::File,
        kind: "file",
        sql: "SELECT id, author, added, changed, title, `desc` AS text, file_id, views, featured, allow_view_to,
                     status, status_admin, '' AS embed, type
              FROM bx_files_main WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        storage: "bx_files_files",
        privacy_object: "bx_files_allow_view_to",
        count: "SELECT id FROM bx_files_main WHERE type = 'file'",
    },
];

pub(crate) async fn table_exists(import: &Import<'_>, table: &str) -> anyhow::Result<bool> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = ?",
    )
    .bind(table)
    .fetch_one(&import.source)
    .await?;
    Ok(n > 0)
}

/// A stored file's row in one of UNA's storage tables.
pub(crate) struct Stored {
    pub(crate) path: String,
    pub(crate) name: String,
    /// When it was uploaded.
    pub(crate) added: i64,
    /// The profile that uploaded it.
    pub(crate) profile: i64,
}

/// Ids per source query: a statement takes 65,535 values at most.
const IDS: usize = 5_000;

/// Storage rows for `ids` in `storage`, a table name from this crate.
pub(crate) async fn stored(
    import: &Import<'_>,
    storage: &str,
    ids: &[i64],
) -> anyhow::Result<HashMap<i64, Stored>> {
    let mut rows = HashMap::new();
    for ids in ids.chunks(IDS) {
        let placeholders = vec!["?"; ids.len()].join(", ");
        // `storage` comes from this crate; the ids are bound.
        let sql = format!(
            "SELECT id, path, file_name, added, profile_id FROM {storage} WHERE id IN ({placeholders})"
        );
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for id in ids {
            query = query.bind(id);
        }
        rows.extend(query.fetch_all(&import.source).await?.iter().map(|r| {
            (
                int(r, "id"),
                Stored {
                    path: text(r, "path"),
                    name: text(r, "file_name"),
                    added: int(r, "added"),
                    profile: int(r, "profile_id"),
                },
            )
        }));
    }
    Ok(rows)
}

/// A stored file's bytes, or the reason it can't be had. Paths stay inside
/// the storage directory, and a file larger than an upload may be isn't
/// read.
pub(crate) async fn read(
    import: &Import<'_>,
    storage: &str,
    file: Option<&Stored>,
) -> Result<Vec<u8>, &'static str> {
    let dir: &Path = import.files.as_deref().ok_or("no_files_dir")?;
    if import.remote_storages.contains(storage) {
        return Err("not_local_storage");
    }
    let file = file.ok_or("no_stored_file")?;
    if file
        .path
        .split('/')
        .any(|part| part == ".." || part.is_empty())
    {
        return Err("invalid_path");
    }
    let path = dir.join(storage).join(&file.path);
    let size = tokio::fs::metadata(&path)
        .await
        .map_err(|_| "file_missing")?
        .len();
    if size == 0 {
        return Err("file_missing");
    }
    if size > import.max_file_bytes {
        return Err("too_large");
    }
    let bytes = tokio::fs::read(&path).await.map_err(|_| "file_missing")?;
    if bytes.is_empty() {
        return Err("file_missing");
    }
    Ok(bytes)
}

/// The una-rs account that owns a legacy profile's uploads.
pub(crate) fn account_of(import: &Import<'_>, legacy_profile: i64) -> Option<Id> {
    let account = import.profile_accounts.get(&legacy_profile.abs())?;
    import.id(Entity::Account, *account)
}

/// A video link UNA stored, if it's an address una-rs takes.
fn embed_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    let ok = (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() <= 2_000
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then(|| url.to_owned())
}

/// A title from an upload's file name, as una-rs makes them.
fn title_or_name(title: &str, name: &str) -> String {
    let title = clip(title.trim(), 200);
    if !title.is_empty() {
        return title;
    }
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let stem = clip(stem.trim(), 200);
    if stem.is_empty() {
        "Untitled".to_owned()
    } else {
        stem
    }
}

/// A photo, video or file's own row.
struct FileItemRow<'a> {
    id: Id,
    title: &'a str,
    html: &'a str,
    plain: &'a str,
    media: Option<Id>,
    embed: Option<&'a str>,
    /// The album it's in, and where.
    album: Option<(Id, i64)>,
}

async fn upsert_file_item(
    conn: &mut sqlx::PgConnection,
    row: FileItemRow<'_>,
) -> anyhow::Result<()> {
    let FileItemRow {
        id,
        title,
        html,
        plain,
        media,
        embed,
        album,
    } = row;
    sqlx::query!(
        "INSERT INTO file_items (id, title, text_html, text, media_id, embed_url, album_id, album_position)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (id) DO UPDATE SET title = EXCLUDED.title, text_html = EXCLUDED.text_html,
             text = EXCLUDED.text, media_id = EXCLUDED.media_id, embed_url = EXCLUDED.embed_url,
             album_id = EXCLUDED.album_id, album_position = EXCLUDED.album_position",
        id.get(),
        title,
        html,
        plain,
        media.map(Id::get),
        embed,
        album.map(|(a, _)| a.get()),
        album.map_or(0, |(_, p)| i32::try_from(p).unwrap_or(i32::MAX)),
    )
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn items(import: &mut Import<'_>) -> anyhow::Result<()> {
    for source in &SOURCES {
        if !table_exists(import, source.storage).await? {
            continue;
        }
        let name = source.entity.name();
        let mark = format!("{name}:changed");
        let since = import.mark(&mark).await?;
        let mut newest = since;
        let mut after = 0_i64;
        loop {
            let rows = sqlx::query(source.sql)
                .bind(since)
                .bind(after)
                .bind(BATCH)
                .fetch_all(&import.source)
                .await?;
            let Some(last) = rows.last().map(|r| int(r, "id")) else {
                break;
            };
            after = last;
            let file_ids: Vec<i64> = rows
                .iter()
                .map(|r| int(r, "file_id"))
                .filter(|f| *f > 0)
                .collect();
            let files = stored(import, source.storage, &file_ids).await?;
            let id_of = |r: &MySqlRow| source.entity.id(int(r, "id"), int(r, "added"));
            let ids = rows
                .iter()
                .map(|r| (int(r, "id"), id_of(r), int(r, "author")));
            let deleted = deleted_here(import, source.entity, ids).await?;
            let mut tx = import.state.db().rw().begin().await?;
            for row in &rows {
                import.report.counts(name).read += 1;
                newest = newest.max(int(row, "changed"));
                // Deleted in una-rs: it stays so, and its file isn't read.
                if deleted.contains(&id_of(row)) {
                    import.report.skip(name, "deleted_in_una_rs");
                    continue;
                }
                item(import, &mut tx, source, row, &files).await?;
            }
            tx.commit().await?;
            import.flush().await?;
        }
        import.set_mark(&mark, newest).await?;
        remove_missing(import, source.entity, source.count).await?;
    }
    Ok(())
}

async fn item(
    import: &mut Import<'_>,
    tx: &mut sqlx::PgConnection,
    source: &Source,
    row: &MySqlRow,
    files: &HashMap<i64, Stored>,
) -> anyhow::Result<()> {
    let name = source.entity.name();
    let legacy = int(row, "id");
    if text(row, "type") == "folder" {
        import.report.skip(name, "folder");
        return Ok(());
    }
    let author_legacy = int(row, "author");
    let Some((author, _, context, audience)) =
        placement(import, name, author_legacy, &text(row, "allow_view_to"))
    else {
        return Ok(());
    };
    let Some(account) = account_of(import, author_legacy) else {
        import.report.skip(name, "no_account");
        return Ok(());
    };
    let embed = embed_url(&text(row, "embed"));
    let stored_file = files.get(&int(row, "file_id"));
    let Some(bytes) = item_bytes(import, source, row, embed.as_deref(), stored_file).await else {
        return Ok(());
    };
    let item = content_row(source, row, legacy, author, context, audience);
    let mut item = item;
    let privacy = text(row, "allow_view_to");
    let settled = crate::picks::settle(
        import,
        &mut *tx,
        name,
        &mut item,
        crate::picks::Source {
            object: source.privacy_object,
            legacy,
            owner: author_legacy,
            privacy: &privacy,
            roles: true,
        },
    )
    .await?;
    upsert_item(&mut *tx, &item).await?;
    crate::picks::write(&mut *tx, item.id, &settled).await?;
    let file_name = stored_file.map(|f| f.name.clone()).unwrap_or_default();
    let media = store_file(import, tx, &item, account, bytes, &file_name).await?;
    let body = sanitize(&text(row, "text"));
    let title = title_or_name(&text(row, "title"), &file_name);
    let html = clip(&body.html, 50_000);
    let own = FileItemRow {
        id: item.id,
        title: &title,
        html: &html,
        plain: &body.text,
        media,
        embed: embed.as_deref(),
        album: None,
    };
    upsert_file_item(&mut *tx, own).await?;
    sqlx::query!(
        "UPDATE content_stats SET views = $2 WHERE content_id = $1 AND views < $2",
        item.id.get(),
        int(row, "views"),
    )
    .execute(&mut *tx)
    .await?;
    let mut document = format!("{title}\n{}", body.text);
    if let Some(url) = &embed {
        document.push('\n');
        document.push_str(url);
    }
    una_social::index_imported_text(&mut *tx, import.state, item.id, &document).await?;
    import.remember(source.entity, legacy, item.id);
    import.report.counts(name).imported += 1;
    Ok(())
}

/// An item's file, `None` for an embedded video; `None` when it is left
/// out.
async fn item_bytes(
    import: &mut Import<'_>,
    source: &Source,
    row: &MySqlRow,
    embed: Option<&str>,
    stored_file: Option<&Stored>,
) -> Option<Option<Vec<u8>>> {
    let name = source.entity.name();
    let bytes = if source.entity == Entity::Video && !text(row, "embed").is_empty() {
        if embed.is_none() {
            import.report.skip(name, "invalid_embed");
            return None;
        }
        None
    } else {
        match read(import, source.storage, stored_file).await {
            Ok(bytes) => Some(bytes),
            Err(reason) => {
                import.report.skip(name, reason);
                return None;
            }
        }
    };
    if let Some(bytes) = &bytes {
        let wanted = match source.entity {
            Entity::Photo => Some(MediaKind::Image),
            Entity::Video => Some(MediaKind::Video),
            _ => None,
        };
        match una_media::sniff(bytes) {
            None => {
                import.report.skip(name, "unsupported_type");
                return None;
            }
            Some((kind, _)) if wanted.is_some_and(|w| w != kind) => {
                import.report.skip(name, "wrong_kind");
                return None;
            }
            Some(_) => {}
        }
    }
    Some(bytes)
}

fn content_row(
    source: &Source,
    row: &MySqlRow,
    legacy: i64,
    author: Id,
    context: Option<Id>,
    audience: Audience,
) -> Item {
    let added = int(row, "added");
    Item {
        id: source.entity.id(legacy, added),
        kind: source.kind,
        author,
        anonymous: false,
        context,
        audience,
        state: map::file_state(&text(row, "status")),
        moderation: map::moderation(&text(row, "status_admin")),
        publish_at: None,
        published: added,
        featured: int(row, "featured"),
        comments_enabled: true,
        added,
        changed: int(row, "changed"),
        allowed_roles: None,
        selected_roles: Vec::new(),
    }
}

/// The item's file, stored; its media id when it was.
async fn store_file(
    import: &Import<'_>,
    tx: &mut sqlx::PgConnection,
    item: &Item,
    account: Id,
    bytes: Option<Vec<u8>>,
    file_name: &str,
) -> anyhow::Result<Option<Id>> {
    let (author, added) = (item.author, item.added);
    let mut media = None;
    if let Some(bytes) = bytes {
        let file = ImportedFile {
            id: item.id,
            account_id: account,
            owner_id: author,
            original_name: file_name,
            content_id: Some(item.id),
            position: 0,
            created_at: time(added),
        };
        if una_media::import_file(&mut *tx, import.state, &file, bytes)
            .await?
            .is_some()
        {
            media = Some(item.id);
        }
    }
    Ok(media)
}

pub(crate) async fn albums(import: &mut Import<'_>) -> anyhow::Result<()> {
    if !table_exists(import, "bx_albums_albums").await? {
        return Ok(());
    }
    let name = Entity::Album.name();
    let since = import.mark("album:changed").await?;
    let mut newest = since;
    let mut after = 0_i64;
    loop {
        let rows = sqlx::query(
            "SELECT id, author, added, changed, title, text, views, featured, allow_view_to, status, status_admin
             FROM bx_albums_albums WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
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
        let ids = rows.iter().map(|r| read_row(r, Entity::Album));
        let deleted = deleted_here(import, Entity::Album, ids).await?;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts(name).read += 1;
            newest = newest.max(int(row, "changed"));
            album(import, &mut tx, row, &deleted).await?;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark("album:changed", newest).await?;
    remove_missing(import, Entity::Album, "SELECT id FROM bx_albums_albums").await?;
    album_media(import).await
}

async fn album(
    import: &mut Import<'_>,
    tx: &mut sqlx::PgConnection,
    row: &MySqlRow,
    deleted: &HashSet<Id>,
) -> anyhow::Result<()> {
    let name = Entity::Album.name();
    let legacy = int(row, "id");
    if deleted.contains(&Entity::Album.id(legacy, int(row, "added"))) {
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
    let item = Item {
        id: Entity::Album.id(legacy, added),
        kind: "album",
        author,
        anonymous: false,
        context,
        audience,
        state: map::file_state(&text(row, "status")),
        moderation: map::moderation(&text(row, "status_admin")),
        publish_at: None,
        published: added,
        featured: int(row, "featured"),
        comments_enabled: true,
        added,
        changed: int(row, "changed"),
        allowed_roles: None,
        selected_roles: Vec::new(),
    };
    // An album waiting for media in UNA is shown here as it is.
    let item = Item {
        state: if item.state == ContentState::Processing {
            ContentState::Published
        } else {
            item.state
        },
        ..item
    };
    let mut item = item;
    let privacy = text(row, "allow_view_to");
    let settled = crate::picks::settle(
        import,
        &mut *tx,
        name,
        &mut item,
        crate::picks::Source {
            object: "bx_albums_allow_view_to",
            legacy,
            owner: int(row, "author"),
            privacy: &privacy,
            roles: true,
        },
    )
    .await?;
    upsert_item(&mut *tx, &item).await?;
    crate::picks::write(&mut *tx, item.id, &settled).await?;
    write_album(import, tx, row, &item, (author, context, audience)).await?;
    import.remember(Entity::Album, legacy, item.id);
    import.report.counts(name).imported += 1;
    Ok(())
}

/// An album's own row, what its media take from it, its views and its
/// words.
async fn write_album(
    import: &Import<'_>,
    tx: &mut sqlx::PgConnection,
    row: &MySqlRow,
    item: &Item,
    (author, context, audience): (Id, Option<Id>, Audience),
) -> anyhow::Result<()> {
    let body = sanitize(&text(row, "text"));
    let title = title_or_name(&text(row, "title"), "");
    sqlx::query!(
                "INSERT INTO albums (id, title, text_html, text) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (id) DO UPDATE SET title = EXCLUDED.title, text_html = EXCLUDED.text_html,
                     text = EXCLUDED.text",
                item.id.get(),
                title,
                clip(&body.html, 50_000),
                body.text,
            )
            .execute(&mut *tx)
            .await?;
    // Its media follow it, as they do in una-rs.
    sqlx::query!(
        "UPDATE content SET author_id = $2, audience = $3, context_id = $4, moderation = $5
                 WHERE id IN (SELECT id FROM file_items WHERE album_id = $1)",
        item.id.get(),
        author.get(),
        audience as Audience,
        context.map(Id::get),
        item.moderation as Moderation,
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

/// What an album's media take from it.
struct AlbumRow {
    id: Id,
    author_id: Id,
    audience: Audience,
    selected_roles: Vec<String>,
    context_id: Option<Id>,
    state: ContentState,
    moderation: Moderation,
}

async fn album_media(import: &mut Import<'_>) -> anyhow::Result<()> {
    let mark = "album_media:id";
    let mut after = import.mark(mark).await?;
    loop {
        let rows = sqlx::query(
            "SELECT m.id, m.content_id, m.file_id, m.author, m.title, m.views, m.`order` AS position, m.featured,
                    f.path, f.file_name, f.added
             FROM bx_albums_files2albums m LEFT JOIN bx_albums_files f ON f.id = m.file_id
             WHERE m.id > ? ORDER BY m.id LIMIT ?",
        )
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let albums = album_rows(import, &rows).await?;
        let ids = rows.iter().map(|r| read_row(r, Entity::AlbumMedia));
        let deleted = deleted_here(import, Entity::AlbumMedia, ids).await?;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            album_medium(import, &mut tx, row, &deleted, &albums).await?;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark(mark, after).await?;
    remove_missing(
        import,
        Entity::AlbumMedia,
        "SELECT id FROM bx_albums_files2albums",
    )
    .await
}

/// The albums a batch's media are in, by id.
async fn album_rows(
    import: &Import<'_>,
    rows: &[MySqlRow],
) -> anyhow::Result<HashMap<Id, AlbumRow>> {
    let album_ids: Vec<i64> = rows
        .iter()
        .filter_map(|r| import.id(Entity::Album, int(r, "content_id")))
        .map(Id::get)
        .collect();
    Ok(sqlx::query_as!(
            AlbumRow,
            r#"SELECT id AS "id: Id", author_id AS "author_id: Id", audience AS "audience: Audience",
                      selected_roles, context_id AS "context_id: Id", state AS "state: ContentState",
                      moderation AS "moderation: Moderation"
               FROM content WHERE id = ANY($1)"#,
            &album_ids,
        )
        .fetch_all(import.state.db().rw())
        .await?
        .into_iter()
        .map(|a| (a.id, a))
        .collect())
}

async fn album_medium(
    import: &mut Import<'_>,
    tx: &mut sqlx::PgConnection,
    row: &MySqlRow,
    deleted: &HashSet<Id>,
    albums: &HashMap<Id, AlbumRow>,
) -> anyhow::Result<()> {
    let name = Entity::AlbumMedia.name();
    import.report.counts(name).read += 1;
    let legacy = int(row, "id");
    if deleted.contains(&Entity::AlbumMedia.id(legacy, int(row, "added"))) {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(());
    }
    let Some(album) = import.id(Entity::Album, int(row, "content_id")) else {
        import.report.skip(name, "no_album");
        return Ok(());
    };
    // Deleted here, with or without its row: nothing more goes in it.
    let Some(album) = albums
        .get(&album)
        .filter(|a| a.state != ContentState::Deleted)
    else {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(());
    };
    let Some(account) = sqlx::query_scalar!(
        r#"SELECT account_id AS "id: Id" FROM profiles WHERE id = $1"#,
        album.author_id.get()
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        import.report.skip(name, "no_account");
        return Ok(());
    };
    let Some((file, bytes, kind)) = album_file(import, row).await else {
        return Ok(());
    };
    let item = album_item(row, legacy, album, kind);
    upsert_item(&mut *tx, &item).await?;
    // An album's media are picked as the album is.
    if album.audience == Audience::Selected {
        una_content::copy_shared(&mut *tx, album.id, &[item.id]).await?;
    }
    let imported = ImportedFile {
        id: item.id,
        account_id: account,
        owner_id: album.author_id,
        original_name: &file.name,
        content_id: Some(item.id),
        position: 0,
        created_at: time(item.added),
    };
    una_media::import_file(&mut *tx, import.state, &imported, bytes).await?;
    let title = title_or_name(&text(row, "title"), &file.name);
    let photo = FileItemRow {
        id: item.id,
        title: &title,
        html: "",
        plain: "",
        media: Some(item.id),
        embed: None,
        album: Some((album.id, int(row, "position"))),
    };
    upsert_file_item(&mut *tx, photo).await?;
    sqlx::query!(
        "UPDATE content_stats SET views = $2 WHERE content_id = $1 AND views < $2",
        item.id.get(),
        int(row, "views"),
    )
    .execute(&mut *tx)
    .await?;
    una_social::index_imported_text(&mut *tx, import.state, item.id, &title).await?;
    import.remember(Entity::AlbumMedia, legacy, item.id);
    import.report.counts(name).imported += 1;
    Ok(())
}

/// A medium's file and kind, or `None` when it is left out.
async fn album_file(
    import: &mut Import<'_>,
    row: &MySqlRow,
) -> Option<(Stored, Vec<u8>, &'static str)> {
    let name = Entity::AlbumMedia.name();
    let file = Stored {
        path: text(row, "path"),
        name: text(row, "file_name"),
        added: int(row, "added"),
        profile: 0,
    };
    let present = !file.path.is_empty();
    let bytes = match read(import, "bx_albums_files", present.then_some(&file)).await {
        Ok(bytes) => bytes,
        Err(reason) => {
            import.report.skip(name, reason);
            return None;
        }
    };
    let kind = match una_media::sniff(&bytes) {
        Some((MediaKind::Image, _)) => "photo",
        Some((MediaKind::Video, _)) => "video",
        _ => {
            import.report.skip(name, "unsupported_type");
            return None;
        }
    };
    Some((file, bytes, kind))
}

fn album_item(row: &MySqlRow, legacy: i64, album: &AlbumRow, kind: &'static str) -> Item {
    let added = int(row, "added");
    Item {
        id: Entity::AlbumMedia.id(legacy, added),
        kind,
        author: album.author_id,
        anonymous: false,
        context: album.context_id,
        audience: album.audience,
        state: if album.state == ContentState::Deleted {
            ContentState::Deleted
        } else {
            ContentState::Published
        },
        moderation: album.moderation,
        publish_at: None,
        published: added,
        featured: int(row, "featured"),
        comments_enabled: true,
        added,
        changed: added,
        allowed_roles: None,
        selected_roles: album.selected_roles.clone(),
    }
}
