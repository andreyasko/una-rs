//! The files of profiles, posts, discussions and timeline posts.
//!
//! - **Profiles.** A person's, organization's or group's `picture` and
//!   `cover` (ids in `bx_persons_pictures`, `bx_organizations_pics`,
//!   `bx_groups_pics`) become the profile's avatar and cover. UNA keeps the
//!   picture as its member cropped it, and that is the file brought.
//! - **Posts.** `bx_posts_posts.thumb` (a file of `bx_posts_covers`) is the
//!   post's cover; the photos, videos, sounds and files UNA lists under a
//!   post (`sys_storage_ghosts` rows of `bx_posts_photos`, `_videos`,
//!   `_sounds`, `_files`) are its attachments, in that order, each
//!   storage's as UNA shows them. UNA lists the ghosts of a post's owner
//!   alone, and so are they read: anyone can upload a file that names
//!   someone else's post.
//! - **Discussions.** `bx_forum_discussions.thumb` (`bx_forum_covers`) and
//!   the ghosts of `bx_forum_photos`, `_videos`, `_files` are the
//!   discussion's attachments; una-rs's discussions have no cover of their
//!   own, so UNA's comes first among them.
//! - **Timeline posts.** `bx_timeline_photos2events`, `_videos2events` and
//!   `_files2events` name a post's photos, videos and files.
//! - **Pictures in the text.** una-rs's rich text has no pictures, so one
//!   written into a body with UNA's editor (a file of `sys_images_editor`)
//!   is brought as an attachment of the item, after its own, when the
//!   item's author uploaded it: UNA serves such a picture only through a
//!   link it signed, so its id in a text doesn't make it the writer's.
//!   Pictures of other addresses are counted and left out, as the text's
//!   `<img>` is.
//!
//! Every file is stored like an upload, once. Its una-rs id comes from its
//! storage row; its bytes are read and put in the store first, and then
//! one transaction writes its row and what the importer remembers of it:
//! a row of `import_ids` (one entity, `upload`, whose keys say what kind
//! of file each is) with the file's storage and id and the item or
//! profile that holds it. A later run reads none of them again. A file
//! follows UNA only while it is what the importer wrote: an avatar or
//! cover someone changed or removed in una-rs stays as they left it, and
//! an item someone attached a file to or removed one from keeps its files
//! as they are. A full run removes what UNA no longer has, where nobody
//! changed it here.
//!
//! An attachment takes its item's audience, as an upload does, and a
//! profile's pictures are public, as UNA's are. An item holds as many
//! files as una-rs lets one hold; the rest are counted (`over_limit`).

use std::collections::{BTreeSet, HashMap, HashSet};

use sqlx::PgConnection;
use una_core::Id;
use una_media::{ImportedFile, ImportedObject, MediaKind};

use crate::map::Entity;
use crate::media::{self, Stored};
use crate::source::{count_if_installed, int, missing_table, rows_if_installed, text, time};
use crate::{BATCH, Import};

/// UNA's storage of pictures uploaded in its editor.
const EDITOR: &str = "sys_images_editor";
/// Pictures read from one body; the rest are counted.
const PICTURES_PER_BODY: usize = 100;

/// UNA's storages the importer reads the files of profiles and items
/// from. A storage's place is part of its files' una-rs ids, so new ones go
/// last; there is room for 64.
pub(crate) const STORAGES: [&str; 19] = [
    "bx_persons_pictures",
    "bx_organizations_pics",
    "bx_groups_pics",
    "bx_posts_covers",
    "bx_posts_photos",
    "bx_posts_videos",
    "bx_posts_sounds",
    "bx_posts_files",
    "bx_forum_covers",
    "bx_forum_photos",
    "bx_forum_videos",
    "bx_forum_files",
    "bx_timeline_photos",
    "bx_timeline_videos",
    "bx_timeline_files",
    EDITOR,
    EVENTS,
    MESSENGER,
    CONVOS,
];

/// The storage of events' pictures and covers.
const EVENTS: &str = "bx_events_pics";
/// The storage of the files of talks' messages.
pub(crate) const MESSENGER: &str = "bx_messenger_files";
/// The storage of conversations' files.
pub(crate) const CONVOS: &str = "bx_convos_files";

/// What a file is to una-rs. Every kind is a row of the report, and all of
/// them are rows of one entity in `import_ids` (`Entity::Upload`), told
/// apart by their keys: import node ids are few, and a file's id needs
/// none of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    ProfilePicture,
    ProfileCover,
    PostCover,
    PostAttachment,
    DiscussionAttachment,
    FeedPostAttachment,
    EmbeddedPicture,
    EventCover,
    EventPicture,
    /// A file of a talk's message.
    MessageFile,
    /// A file of a conversation, its opening message's.
    ConvoFile,
}

impl Kind {
    // A kind's place is part of its keys: new ones go last.
    pub(crate) const ALL: [Self; 11] = [
        Self::ProfilePicture,
        Self::ProfileCover,
        Self::PostCover,
        Self::PostAttachment,
        Self::DiscussionAttachment,
        Self::FeedPostAttachment,
        Self::EmbeddedPicture,
        Self::EventCover,
        Self::EventPicture,
        Self::MessageFile,
        Self::ConvoFile,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ProfilePicture => "profile_picture",
            Self::ProfileCover => "profile_cover",
            Self::PostCover => "post_cover",
            Self::PostAttachment => "post_attachment",
            Self::DiscussionAttachment => "discussion_attachment",
            Self::FeedPostAttachment => "feed_post_attachment",
            Self::EmbeddedPicture => "embedded_picture",
            Self::EventCover => "event_cover",
            Self::EventPicture => "event_picture",
            Self::MessageFile => "message_file",
            Self::ConvoFile => "convo_file",
        }
    }

    /// Whether a message holds it, not an item or a profile: its files are
    /// the messages' own to follow (see `messages`).
    pub(crate) fn of_messages(self) -> bool {
        matches!(self, Self::MessageFile | Self::ConvoFile)
    }

    /// The legacy keys of the kind's rows: `from` up to `to`.
    pub(crate) fn keys(self) -> (i64, i64) {
        let place = Self::ALL.iter().position(|k| *k == self).unwrap_or(0) as i64;
        (place << 56, (place + 1) << 56)
    }

    /// The key of one of the kind's rows: of the profile or post a picture
    /// or cover is remembered for, or of a file (`Wanted::key`).
    fn key(self, of: i64) -> i64 {
        self.keys().0 | (of & ((1 << 56) - 1))
    }

    fn of(key: i64) -> Option<Self> {
        Self::ALL.get(usize::try_from(key >> 56).ok()?).copied()
    }
}

/// A file UNA ties to an item or a profile.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wanted {
    kind: Kind,
    storage: &'static str,
    file: i64,
}

impl Wanted {
    /// The storage's place among the ones files are read from.
    fn part(&self) -> u8 {
        STORAGES
            .iter()
            .position(|s| *s == self.storage)
            .unwrap_or_default() as u8
    }

    /// The key the importer remembers the file by.
    fn key(&self) -> i64 {
        self.kind
            .key(i64::from(self.part()) << 48 | (self.file & ((1 << 48) - 1)))
    }

    /// The una-rs id of the file, from its storage row.
    fn id(&self, stored: &Stored) -> Id {
        Entity::Upload.id_in(self.part(), self.file, stored.added)
    }
}

/// What a batch of items refers to in UNA, read in a fixed number of
/// queries.
#[derive(Default)]
pub(crate) struct Refs {
    /// Each item's files by its legacy id, in UNA's order.
    wanted: HashMap<i64, Vec<Wanted>>,
    /// Each post's cover.
    covers: HashMap<i64, Wanted>,
    stored: HashMap<(&'static str, i64), Stored>,
}

impl Refs {
    pub(crate) fn is_empty(&self) -> bool {
        self.wanted.is_empty() && self.covers.is_empty()
    }

    /// Whether UNA ties any file to the item.
    pub(crate) fn has(&self, legacy: i64) -> bool {
        self.wanted.contains_key(&legacy) || self.covers.contains_key(&legacy)
    }

    /// Adds a file to an item's, unless it is among them already.
    fn push(&mut self, item: i64, wanted: Wanted) -> bool {
        let files = self.wanted.entry(item).or_default();
        if files
            .iter()
            .any(|w| w.storage == wanted.storage && w.file == wanted.file)
        {
            return false;
        }
        files.push(wanted);
        true
    }

    fn all(&self) -> impl Iterator<Item = &Wanted> {
        self.wanted.values().flatten().chain(self.covers.values())
    }

    /// Reads the storage rows of every file named, a query per storage,
    /// and notes on a full run that UNA still has each post's cover. An
    /// item's files are noted as they are gone through ([`prepare`]): a
    /// file is still UNA's for the item that holds it, not for whoever
    /// else names it.
    async fn settle(&mut self, import: &mut Import<'_>) -> anyhow::Result<()> {
        let mut by_storage: HashMap<&'static str, Vec<i64>> = HashMap::new();
        for wanted in self.all() {
            by_storage
                .entry(wanted.storage)
                .or_default()
                .push(wanted.file);
        }
        for (storage, ids) in by_storage {
            for (id, row) in stored(import, storage, &ids).await? {
                self.stored.insert((storage, id), row);
            }
        }
        if import.full {
            for (item, wanted) in &self.covers {
                import.seen.insert(wanted.kind.key(*item));
            }
        }
        Ok(())
    }

    /// Leaves an item's files as they are: on a full run, the ones `item`
    /// holds count as still UNA's. For an item that isn't gone through,
    /// such as one deleted in una-rs.
    pub(crate) fn keep(&self, import: &mut Import<'_>, legacy: i64, item: Id) {
        if !import.full {
            return;
        }
        for wanted in self.wanted.get(&legacy).into_iter().flatten() {
            let key = wanted.key();
            if import.uploads.get(&key).is_some_and(|b| b.holder == item) {
                import.seen.insert(key);
            }
        }
    }

    /// The files UNA lists under each of `items` (each with its owner's
    /// profile): the owner's ghosts in `storages`, each storage's in the
    /// order UNA shows them. Anyone may upload a file naming someone
    /// else's item; UNA lists the owner's alone, and so are they read.
    async fn ghosts(
        &mut self,
        import: &mut Import<'_>,
        kind: Kind,
        storages: &[&'static str],
        items: &[(i64, i64)],
    ) -> anyhow::Result<()> {
        if items.is_empty() || storages.is_empty() {
            return Ok(());
        }
        let order = ghost_order(import).await?;
        let owner_of: HashMap<i64, i64> = items.iter().copied().collect();
        let owners: BTreeSet<i64> = owner_of.values().copied().collect();
        // By the table's key on profile, storage and item.
        let sql = format!(
            "SELECT CAST(id AS SIGNED) AS id, object, CAST(content_id AS SIGNED) AS content_id,
                    CAST(profile_id AS SIGNED) AS profile_id
             FROM sys_storage_ghosts WHERE profile_id IN ({}) AND object IN ({}) AND content_id IN ({})
             ORDER BY content_id{order}",
            vec!["?"; owners.len()].join(", "),
            vec!["?"; storages.len()].join(", "),
            vec!["?"; items.len()].join(", "),
        );
        // Placeholders and this file's own column names are interpolated;
        // the values are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for owner in &owners {
            query = query.bind(owner);
        }
        for storage in storages {
            query = query.bind(*storage);
        }
        for (item, _) in items {
            query = query.bind(item);
        }
        let rows = match query.fetch_all(&import.source).await {
            Ok(rows) => rows,
            Err(e) if missing_table(&e) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        // Photos, then videos, sounds and files, as UNA lists them.
        for storage in storages {
            for row in rows.iter().filter(|r| text(r, "object") == *storage) {
                let item = int(row, "content_id");
                if owner_of.get(&item) != Some(&int(row, "profile_id")) {
                    continue;
                }
                let file = int(row, "id");
                self.push(
                    item,
                    Wanted {
                        kind,
                        storage,
                        file,
                    },
                );
            }
        }
        Ok(())
    }

    /// The files a link table (`<storage>2events`) names for each of
    /// `items`.
    async fn links(
        &mut self,
        import: &Import<'_>,
        kind: Kind,
        storages: &[&'static str],
        items: &[i64],
    ) -> anyhow::Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let placeholders = vec!["?"; items.len()].join(", ");
        for storage in storages {
            // `storage` comes from this file; the ids are bound.
            let sql = format!(
                "SELECT event_id, media_id FROM {storage}2events WHERE event_id IN ({placeholders})
                 ORDER BY event_id, media_id"
            );
            let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
            for item in items {
                query = query.bind(item);
            }
            let rows = match query.fetch_all(&import.source).await {
                Ok(rows) => rows,
                Err(e) if missing_table(&e) => continue,
                Err(e) => return Err(e.into()),
            };
            for row in &rows {
                self.push(
                    int(row, "event_id"),
                    Wanted {
                        kind,
                        storage,
                        file: int(row, "media_id"),
                    },
                );
            }
        }
        Ok(())
    }

    /// The pictures in each item's text that are files of UNA's editor,
    /// after the item's own files. A picture of the item's own storages
    /// (`own`) that is one of its files already adds nothing; any other is
    /// counted and left out.
    async fn embedded(
        &mut self,
        import: &mut Import<'_>,
        bodies: &[(i64, String)],
        own: &[&'static str],
    ) -> anyhow::Result<()> {
        let name = Kind::EmbeddedPicture.name();
        let mut found: Vec<(i64, Picture)> = Vec::new();
        for (item, body) in bodies {
            let mut pictures = pictures(body);
            for _ in pictures.drain(PICTURES_PER_BODY.min(pictures.len())..) {
                skip(import, name, "over_limit");
            }
            found.extend(pictures.into_iter().map(|p| (*item, p)));
        }
        if found.is_empty() {
            return Ok(());
        }
        // Files named by their remote id, a query per storage.
        let mut remotes: HashMap<&'static str, Vec<String>> = HashMap::new();
        for (_, picture) in &found {
            if let Picture::Stored { object, remote } = picture
                && let Some(storage) = [EDITOR]
                    .iter()
                    .chain(own)
                    .find(|storage| **storage == object.as_str())
            {
                remotes.entry(storage).or_default().push(remote.clone());
            }
        }
        let mut by_remote: HashMap<(&'static str, String), i64> = HashMap::new();
        for (storage, remotes) in remotes {
            for (remote, id) in ids_by_remote(import, storage, &remotes).await? {
                by_remote.insert((storage, remote), id);
            }
        }
        for (item, picture) in found {
            let (storage, file) = match picture {
                Picture::Elsewhere => {
                    skip(import, name, "not_una_storage");
                    continue;
                }
                Picture::Transcoded { object, file } if object == EDITOR => (EDITOR, Some(file)),
                Picture::Stored { object, remote } => {
                    let Some(storage) = [EDITOR]
                        .iter()
                        .chain(own)
                        .find(|storage| **storage == object.as_str())
                    else {
                        skip(import, name, "other_storage");
                        continue;
                    };
                    (*storage, by_remote.get(&(*storage, remote)).copied())
                }
                Picture::Transcoded { .. } | Picture::Other => {
                    skip(import, name, "other_storage");
                    continue;
                }
            };
            let Some(file) = file else {
                skip(import, name, "no_stored_file");
                continue;
            };
            if storage == EDITOR {
                self.push(
                    item,
                    Wanted {
                        kind: Kind::EmbeddedPicture,
                        storage: EDITOR,
                        file,
                    },
                );
            } else if !self
                .wanted
                .get(&item)
                .is_some_and(|files| files.iter().any(|w| w.storage == storage && w.file == file))
            {
                // A file of another item, or of none.
                skip(import, name, "other_item");
            }
        }
        Ok(())
    }

    /// Counts every file of an item that isn't brought, for one reason.
    pub(crate) fn skip_item(&self, import: &mut Import<'_>, legacy: i64, reason: &'static str) {
        let files = self.wanted.get(&legacy).into_iter().flatten();
        for wanted in files.chain(self.covers.get(&legacy)) {
            skip(import, wanted.kind.name(), reason);
        }
    }
}

/// How UNA orders an item's ghosts, by the columns its `sys_storage_ghosts`
/// has: an older one lacks `order`, and may lack `iid`.
async fn ghost_order(import: &mut Import<'_>) -> anyhow::Result<String> {
    if let Some(order) = &import.ghost_order {
        return Ok(order.clone());
    }
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT CAST(column_name AS CHAR) FROM information_schema.columns
         WHERE table_schema = DATABASE() AND table_name = 'sys_storage_ghosts'",
    )
    .fetch_all(&import.source)
    .await?;
    let has = |name: &str| columns.iter().any(|c| c.eq_ignore_ascii_case(name));
    let mut order = String::new();
    if has("order") {
        order.push_str(", `order`");
    }
    if has("created") {
        order.push_str(", created DESC");
    }
    order.push_str(if has("iid") { ", iid" } else { ", id" });
    import.ghost_order = Some(order.clone());
    Ok(order)
}

/// Counts a file read and left out.
fn skip(import: &mut Import<'_>, entity: &'static str, reason: &'static str) {
    import.report.counts(entity).read += 1;
    import.report.skip(entity, reason);
}

/// Storage rows for `ids`; none when the site has no such storage.
async fn stored(
    import: &Import<'_>,
    storage: &'static str,
    ids: &[i64],
) -> anyhow::Result<HashMap<i64, Stored>> {
    match media::stored(import, storage, ids).await {
        Ok(rows) => Ok(rows),
        Err(e) if e.downcast_ref::<sqlx::Error>().is_some_and(missing_table) => Ok(HashMap::new()),
        Err(e) => Err(e),
    }
}

/// The ids of the files of `storage` with these remote ids.
async fn ids_by_remote(
    import: &Import<'_>,
    storage: &'static str,
    remotes: &[String],
) -> anyhow::Result<Vec<(String, i64)>> {
    let mut found = Vec::new();
    for remotes in remotes.chunks(5_000) {
        let placeholders = vec!["?"; remotes.len()].join(", ");
        // `storage` comes from this crate; the remote ids are bound.
        let sql =
            format!("SELECT id, remote_id FROM {storage} WHERE remote_id IN ({placeholders})");
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for remote in remotes {
            query = query.bind(remote);
        }
        match query.fetch_all(&import.source).await {
            Ok(rows) => found.extend(rows.iter().map(|r| (text(r, "remote_id"), int(r, "id")))),
            Err(e) if missing_table(&e) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(found)
}

/// A picture in a body, by where its address points.
#[derive(Debug, PartialEq, Eq)]
enum Picture {
    /// `image_transcoder.php?o=<transcoder>&h=<file id>`: what UNA's editor
    /// writes for a picture uploaded in it. The id is the file's in the
    /// transcoder's source storage.
    Transcoded { object: String, file: i64 },
    /// `s/<storage>/<remote id>.<ext>`, or `storage.php?o=<storage>&f=`
    /// with the same name: a stored file itself.
    Stored { object: String, remote: String },
    /// One of UNA's addresses that names no file.
    Other,
    /// Any other address.
    Elsewhere,
}

/// Where a tag that starts at the beginning of `rest` ends: at the first
/// `>` outside a quoted attribute value, or with the text.
fn tag_end(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'>' => return at,
            b'=' => {
                at += 1;
                while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                    at += 1;
                }
                if let Some(quote @ (b'"' | b'\'')) = bytes.get(at).copied() {
                    at += 1;
                    while at < bytes.len() && bytes[at] != quote {
                        at += 1;
                    }
                    at += 1;
                }
            }
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The pictures of a body as UNA stored it, in order.
fn pictures(html: &str) -> Vec<Picture> {
    // Lowered byte for byte, so offsets hold in both.
    let lower = html.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(tag) = lower[at..].find("<img") {
        let start = at + tag + 4;
        let end = (start + tag_end(&html[start..])).min(html.len());
        at = end;
        let named = html[start..end]
            .chars()
            .next()
            .is_some_and(|c| c.is_whitespace() || c == '/');
        if !named {
            continue;
        }
        if let Some(src) = attribute(&html[start..end], "src") {
            found.push(address(&src.replace("&amp;", "&")));
        }
    }
    found
}

/// The value of a tag's attribute, read as a browser reads attributes: a
/// name inside another one's value is not one.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return None;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '=' || c == '/')
            .unwrap_or(rest.len());
        let (key, after) = rest.split_at(end.max(1));
        rest = after.trim_start();
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let (value, after) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let inner = &value[1..];
                let close = inner.find(quote).unwrap_or(inner.len());
                (&inner[..close], inner.get(close + 1..).unwrap_or_default())
            }
            _ => {
                let close = value.find(char::is_whitespace).unwrap_or(value.len());
                value.split_at(close)
            }
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(value.to_owned());
        }
        rest = after;
    }
}

/// A storage or transcoder object's name, as UNA's are.
fn object_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The remote id in a stored file's name, `<remote id>.<ext>`.
fn remote_id(file: &str) -> Option<&str> {
    let remote = file.split('.').next().unwrap_or_default();
    ((1..=128).contains(&remote.len()) && remote.chars().all(|c| c.is_ascii_alphanumeric()))
        .then_some(remote)
}

/// What a picture's address points at. The host isn't looked at: a file is
/// UNA's when the source has its row.
fn address(src: &str) -> Picture {
    let src = src.trim();
    let (path, query) = src.split_once('?').unwrap_or((src, ""));
    let query = query.split('#').next().unwrap_or_default();
    let param = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
    };
    let mut parts = path.rsplit('/');
    let file = parts.next().unwrap_or_default();
    match file {
        "image_transcoder.php" => {
            let id = param("h").and_then(|h| h.split('@').next()?.parse::<i64>().ok());
            match (param("o").filter(|o| object_name(o)), id) {
                (Some(object), Some(file)) if file > 0 => Picture::Transcoded {
                    object: object.to_owned(),
                    file,
                },
                _ => Picture::Other,
            }
        }
        "storage.php" => match (
            param("o").filter(|o| object_name(o)),
            param("f").and_then(remote_id),
        ) {
            (Some(object), Some(remote)) => Picture::Stored {
                object: object.to_owned(),
                remote: remote.to_owned(),
            },
            _ => Picture::Other,
        },
        _ => match (parts.next(), parts.next(), remote_id(file)) {
            (Some(object), Some("s"), Some(remote)) if object_name(object) => Picture::Stored {
                object: object.to_owned(),
                remote: remote.to_owned(),
            },
            _ => Picture::Elsewhere,
        },
    }
}

/// What the importer remembers of a file it brought: a row of `import_ids`
/// under `Entity::Upload`, written in the transaction that writes the
/// file's own row, so the two never disagree.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Brought {
    pub(crate) media: Id,
    /// The item it was attached to, or the profile it is a picture of.
    pub(crate) holder: Id,
}

/// Remembers a file as brought, with what holds it and which file of UNA's
/// it is (`import_ids.written`).
async fn remember(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    key: i64,
    media: Id,
    holder: Id,
    wanted: &Wanted,
) -> anyhow::Result<()> {
    let written = serde_json::json!({
        "holder": holder.get().to_string(),
        "storage": wanted.storage,
        "file": wanted.file,
    });
    sqlx::query!(
        "INSERT INTO import_ids (entity, legacy_id, id, written) VALUES ($1, $2, $3, $4)
         ON CONFLICT (entity, legacy_id) DO UPDATE
             SET id = EXCLUDED.id, written = EXCLUDED.written, imported_at = now()",
        Entity::Upload.name(),
        key,
        media.get(),
        written,
    )
    .execute(conn)
    .await?;
    import.uploads.insert(key, Brought { media, holder });
    Ok(())
}

/// Stops remembering files.
async fn forget(import: &mut Import<'_>, keys: &[i64]) -> anyhow::Result<()> {
    for key in keys {
        import.uploads.remove(key);
    }
    import.forget(Entity::Upload, keys).await
}

/// The files an item holds.
#[derive(Debug, Clone, Copy, Default)]
struct Files {
    count: usize,
    /// The next one's position.
    next: i16,
    /// How many of them no run recorded: someone attached them in una-rs,
    /// or a run of before ended between storing one and recording it.
    own: usize,
}

/// A media row that exists under the id a file would get.
#[derive(Debug, Clone)]
struct Existing {
    /// The item it is attached to.
    content: Option<Id>,
    name: String,
    /// Whether a run recorded it, and as which of UNA's files (a storage
    /// and an id) where the record says.
    recorded: bool,
    files: Vec<(String, i64)>,
}

impl Existing {
    /// Whether the row is this file's. Two files of one storage stored in
    /// the same second with ids 64,000 apart get one id; the row is then
    /// the first one's, as its record says. A row no run recorded is told
    /// by its name.
    fn is(&self, wanted: &Wanted, stored: &Stored) -> bool {
        if self
            .files
            .iter()
            .any(|(storage, file)| storage == wanted.storage && *file == wanted.file)
        {
            return true;
        }
        self.files.is_empty() && self.name == una_media::imported_name(&stored.name)
    }
}

/// What una-rs holds of a batch's items and files before any is brought.
#[derive(Default)]
pub(crate) struct Held {
    items: HashMap<Id, Files>,
    /// The media rows that exist under the ids the batch's files would
    /// get or were given.
    media: HashMap<Id, Existing>,
}

impl Held {
    /// Two queries for the batch, and none when it names no file.
    pub(crate) async fn load(
        import: &Import<'_>,
        items: &[Id],
        refs: &Refs,
    ) -> anyhow::Result<Self> {
        let mut held = Self::default();
        // The files as they would be stored, and as earlier runs stored
        // them: an item's files and a post's cover.
        let mut candidates: Vec<i64> = refs
            .all()
            .filter_map(|w| Some(w.id(refs.stored.get(&(w.storage, w.file))?).get()))
            .collect();
        candidates.extend(
            refs.wanted
                .values()
                .flatten()
                .filter_map(|w| import.uploads.get(&w.key()))
                .map(|b| b.media.get()),
        );
        candidates.extend(
            refs.covers
                .iter()
                .filter_map(|(item, w)| import.uploads.get(&w.kind.key(*item)))
                .map(|b| b.media.get()),
        );
        held.existing(import, &candidates).await?;
        if items.is_empty() || refs.is_empty() {
            return Ok(held);
        }
        let ids: Vec<i64> = items.iter().map(|id| id.get()).collect();
        for row in sqlx::query!(
            r#"SELECT m.content_id AS "content_id!: Id", count(*) AS "count!",
                      COALESCE(max(m.position), -1)::smallint AS "last!",
                      count(*) FILTER (WHERE NOT EXISTS (
                          SELECT 1 FROM import_ids i WHERE i.id = m.id AND i.entity = $2)) AS "own!"
               FROM media m WHERE m.content_id = ANY($1) GROUP BY m.content_id"#,
            &ids,
            Entity::Upload.name(),
        )
        .fetch_all(import.state.db().rw())
        .await?
        {
            let files = Files {
                count: row.count as usize,
                next: row.last.saturating_add(1),
                own: row.own as usize,
            };
            held.items.insert(row.content_id, files);
        }
        Ok(held)
    }

    async fn existing(&mut self, import: &Import<'_>, candidates: &[i64]) -> anyhow::Result<()> {
        if candidates.is_empty() {
            return Ok(());
        }
        for row in sqlx::query!(
            r#"SELECT m.id AS "id: Id", m.content_id AS "content_id: Id", m.original_name,
                      i.legacy_id AS "key?", i.written->>'storage' AS "storage?",
                      (i.written->>'file')::bigint AS "file?"
               FROM media m LEFT JOIN import_ids i ON i.entity = $2 AND i.id = m.id
               WHERE m.id = ANY($1)"#,
            candidates,
            Entity::Upload.name(),
        )
        .fetch_all(import.state.db().rw())
        .await?
        {
            let existing = self.media.entry(row.id).or_insert_with(|| Existing {
                content: row.content_id,
                name: row.original_name,
                recorded: false,
                files: Vec::new(),
            });
            if row.key.is_some() {
                existing.recorded = true;
                existing.files.extend(row.storage.zip(row.file));
            }
        }
        Ok(())
    }

    /// Notes that a file an item holds, which no run had recorded, is
    /// being recorded: it is no longer one someone attached here.
    fn recorded(&mut self, item: Id, content: Option<Id>) {
        if content.is_some()
            && let Some(files) = self.items.get_mut(&item)
        {
            files.own = files.own.saturating_sub(1);
        }
    }

    /// Notes a row this run is about to write or take up.
    fn put(&mut self, id: Id, content: Option<Id>, wanted: &Wanted, stored: &Stored) {
        let existing = Existing {
            content,
            name: una_media::imported_name(&stored.name),
            recorded: true,
            files: vec![(wanted.storage.to_owned(), wanted.file)],
        };
        self.media.insert(id, existing);
    }
}

/// An imported item that takes files.
pub(crate) struct Target {
    pub(crate) legacy: i64,
    pub(crate) id: Id,
    /// The author's account and profile, whose uploads the files become.
    pub(crate) account: Id,
    pub(crate) owner: Id,
    /// The author's profile in UNA.
    pub(crate) author: i64,
    /// The most files una-rs lets the item hold.
    pub(crate) max: usize,
}

/// What is to be done about a file once its bytes are where they belong.
enum Step {
    /// Read and put in the store: its row is to be written. A run that
    /// fails before the row is written leaves the object, under the key
    /// the file's id gives it, where the next run puts it again.
    New(ImportedObject),
    /// Its row exists and holds nothing: let go by a full run, or stored
    /// by a run that didn't get to attach it. It is attached and kept.
    Adopt,
    /// Its row is where it belongs and no run recorded it.
    Record,
}

/// A file to write the rows of.
struct Planned {
    wanted: Wanted,
    key: i64,
    id: Id,
    name: String,
    added: i64,
    position: i16,
    step: Step,
}

/// The files of an item to write the rows of, read and stored already.
#[derive(Default)]
pub(crate) struct Plan {
    files: Vec<Planned>,
    /// How many files the item holds once they are written.
    pub(crate) holds: usize,
}

impl Plan {
    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// Whether an item's files are as the importer left them: it holds every
/// file brought for it that UNA still names, and none the importer didn't
/// bring. Otherwise someone attached or removed one in una-rs, and the
/// files are theirs from then on.
fn untouched(import: &Import<'_>, target: &Target, refs: &Refs, held: &Held) -> bool {
    let files = refs.wanted.get(&target.legacy).into_iter().flatten();
    let cover = refs.covers.get(&target.legacy);
    // Files a run of before stored and didn't record are the importer's
    // too.
    let unrecorded = files
        .clone()
        .map(|w| (w, w.key()))
        .chain(cover.map(|w| (w, w.kind.key(target.legacy))))
        .filter(|(_, key)| !import.uploads.contains_key(key))
        .filter_map(|(w, _)| {
            let stored = refs.stored.get(&(w.storage, w.file))?;
            let existing = held.media.get(&w.id(stored))?;
            Some(
                !existing.recorded && existing.content == Some(target.id) && existing.is(w, stored),
            )
        })
        .filter(|unrecorded| *unrecorded)
        .count();
    if held
        .items
        .get(&target.id)
        .is_some_and(|files| files.own > unrecorded)
    {
        return false;
    }
    files
        .filter_map(|w| import.uploads.get(&w.key()))
        .all(|brought| {
            // Another item's: a file is the first one's that named it. The
            // item's own: detached, moved or gone, it was removed here.
            brought.holder != target.id
                || held.media.get(&brought.media).and_then(|e| e.content) == Some(target.id)
        })
}

/// Whether two of UNA's profiles are one member's: the same profile, or
/// two of one account.
fn same_member(import: &Import<'_>, one: i64, other: i64) -> bool {
    let account = |profile: i64| import.profile_accounts.get(&profile).filter(|a| **a > 0);
    one == other || (account(one).is_some() && account(one) == account(other))
}

/// Reads and stores the files UNA ties to an item that weren't brought
/// before, in UNA's order after the ones it holds, up to its limit, while
/// its files are as the importer left them. No transaction is open
/// meanwhile: [`record`] writes the rows.
pub(crate) async fn prepare(
    import: &mut Import<'_>,
    target: &Target,
    refs: &Refs,
    held: &mut Held,
) -> anyhow::Result<Plan> {
    let mut holds = held.items.get(&target.id).copied().unwrap_or_default();
    let mut plan = Plan::default();
    let files = refs
        .wanted
        .get(&target.legacy)
        .map_or(&[][..], Vec::as_slice);
    let untouched = untouched(import, target, refs, held);
    for wanted in files {
        let name = wanted.kind.name();
        let key = wanted.key();
        let stored = refs.stored.get(&(wanted.storage, wanted.file));
        // UNA shows an editor's picture only through a link it signed, so
        // an id in a text proves nothing: the picture is brought for the
        // member who uploaded it and for no one else.
        if wanted.kind == Kind::EmbeddedPicture
            && stored.is_some_and(|stored| !same_member(import, stored.profile, target.author))
        {
            skip(import, name, "other_member");
            continue;
        }
        if let Some(brought) = import.uploads.get(&key) {
            // Brought already, and left as it is here: removed too. Named
            // by two items, it is the first one's, and UNA still has it
            // for as long as that one names it.
            if brought.holder == target.id {
                import.seen.insert(key);
                import.report.counts(name).read += 1;
            } else {
                skip(import, name, "in_another_item");
            }
            continue;
        }
        import.seen.insert(key);
        if !untouched {
            skip(import, name, "changed_here");
            continue;
        }
        let Some(stored) = stored else {
            let reason = if import.files.is_some() {
                "no_stored_file"
            } else {
                "no_files_dir"
            };
            skip(import, name, reason);
            continue;
        };
        let Some((id, step)) = step_of(import, held, target, wanted, stored, holds).await? else {
            continue;
        };
        if !matches!(step, Step::Record) {
            holds.count += 1;
        }
        held.put(id, Some(target.id), wanted, stored);
        plan.files.push(Planned {
            wanted: *wanted,
            key,
            id,
            name: stored.name.clone(),
            added: stored.added,
            position: holds.next,
            step,
        });
        holds.next = holds.next.saturating_add(1);
    }
    held.items.insert(target.id, holds);
    plan.holds = holds.count;
    Ok(plan)
}

/// What to do with a file UNA ties to an item, and its id; `None` when it
/// isn't brought. A new one is read and stored.
async fn step_of(
    import: &mut Import<'_>,
    held: &Held,
    target: &Target,
    wanted: &Wanted,
    stored: &Stored,
    holds: Files,
) -> anyhow::Result<Option<(Id, Step)>> {
    let name = wanted.kind.name();
    let id = wanted.id(stored);
    let step = match held.media.get(&id) {
        Some(existing) if !existing.is(wanted, stored) => {
            skip(import, name, "id_taken");
            return Ok(None);
        }
        Some(existing) => match existing.content {
            Some(item) if item == target.id => Step::Record,
            Some(_) => {
                skip(import, name, "in_another_item");
                return Ok(None);
            }
            None if holds.count >= target.max => {
                skip(import, name, "over_limit");
                return Ok(None);
            }
            None => Step::Adopt,
        },
        None if holds.count >= target.max => {
            skip(import, name, "over_limit");
            return Ok(None);
        }
        None => {
            let bytes = match media::read(import, wanted.storage, Some(stored)).await {
                Ok(bytes) => bytes,
                Err(reason) => {
                    skip(import, name, reason);
                    return Ok(None);
                }
            };
            match una_media::store_imported(import.state, id, bytes).await? {
                Some(object) => Step::New(object),
                None => {
                    skip(import, name, "unsupported_type");
                    return Ok(None);
                }
            }
        }
    };
    Ok(Some((id, step)))
}

/// Writes one planned file's rows: its own, and what the importer
/// remembers of it, in the caller's transaction.
async fn write(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    planned: &Planned,
    account: Id,
    owner: Id,
    content: Option<Id>,
    holder: Id,
) -> anyhow::Result<()> {
    match &planned.step {
        Step::New(object) => {
            let file = ImportedFile {
                id: planned.id,
                account_id: account,
                owner_id: owner,
                original_name: &planned.name,
                content_id: content,
                position: planned.position,
                created_at: time(planned.added),
            };
            una_media::record_imported(&mut *conn, import.state, &file, object).await?;
        }
        Step::Adopt => {
            // Kept again: a row that was let go was about to be deleted.
            let adopted = sqlx::query!(
                "UPDATE media SET content_id = $2, position = $3, expires_at = NULL WHERE id = $1",
                planned.id.get(),
                content.map(Id::get),
                planned.position,
            )
            .execute(&mut *conn)
            .await?;
            // The uploads' cleanup may have deleted it since it was seen.
            // Recorded now, the file would count as brought with nothing
            // stored: the run stops with the item's rows unwritten, and
            // the next one finds no row and stores the file again.
            anyhow::ensure!(
                adopted.rows_affected() == 1,
                "the stored copy of {} file {} ({}) was removed while it was being taken up; run the import again",
                planned.wanted.storage,
                planned.wanted.file,
                planned.id,
            );
        }
        Step::Record => {}
    }
    remember(
        import,
        conn,
        planned.key,
        planned.id,
        holder,
        &planned.wanted,
    )
    .await?;
    let counts = import.report.counts(planned.wanted.kind.name());
    counts.read += 1;
    counts.imported += 1;
    Ok(())
}

/// Writes the rows of an item's planned files, in the caller's
/// transaction.
pub(crate) async fn record(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    target: &Target,
    plan: &Plan,
) -> anyhow::Result<()> {
    for planned in &plan.files {
        let (account, owner) = (target.account, target.owner);
        write(
            import,
            conn,
            planned,
            account,
            owner,
            Some(target.id),
            target.id,
        )
        .await?;
    }
    Ok(())
}

/// A place for one picture: a profile's avatar or cover, or a post's
/// cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Avatar,
    ProfileCover,
    PostCover,
    EventCover,
}

impl Slot {
    fn kind(self) -> Kind {
        match self {
            Self::Avatar => Kind::ProfilePicture,
            Self::ProfileCover => Kind::ProfileCover,
            Self::PostCover => Kind::PostCover,
            Self::EventCover => Kind::EventCover,
        }
    }

    /// Whether the slot is an item's, whose picture the item holds.
    fn of_item(self) -> bool {
        matches!(self, Self::PostCover | Self::EventCover)
    }

    async fn set(self, conn: &mut PgConnection, owner: Id, media: Id) -> anyhow::Result<()> {
        // `updated_at` stays: for an imported row it is UNA's time of
        // change, which the next run compares.
        match self {
            Self::Avatar => sqlx::query!(
                "UPDATE profiles SET avatar_media_id = $2 WHERE id = $1",
                owner.get(),
                media.get(),
            ),
            Self::ProfileCover => sqlx::query!(
                "UPDATE profiles SET cover_media_id = $2 WHERE id = $1",
                owner.get(),
                media.get(),
            ),
            Self::PostCover => sqlx::query!(
                "UPDATE posts SET cover_media_id = $2 WHERE id = $1",
                owner.get(),
                media.get(),
            ),
            Self::EventCover => sqlx::query!(
                "UPDATE events SET cover_media_id = $2 WHERE id = $1",
                owner.get(),
                media.get(),
            ),
        }
        .execute(conn)
        .await?;
        Ok(())
    }

    /// Clears the slots that still show the picture the importer set
    /// (`owners` and `media`, pair by pair), in one statement. Returns the
    /// pairs it cleared.
    async fn clear(
        self,
        conn: &mut PgConnection,
        owners: &[i64],
        media: &[i64],
    ) -> anyhow::Result<Vec<(i64, i64)>> {
        Ok(match self {
            Self::Avatar => sqlx::query!(
                r#"UPDATE profiles p SET avatar_media_id = NULL
                   FROM UNNEST($1::bigint[], $2::bigint[]) AS u (owner, media)
                   WHERE p.id = u.owner AND p.avatar_media_id = u.media
                   RETURNING p.id, u.media AS "media!""#,
                owners,
                media,
            )
            .fetch_all(conn)
            .await?
            .into_iter()
            .map(|r| (r.id, r.media))
            .collect(),
            Self::ProfileCover => sqlx::query!(
                r#"UPDATE profiles p SET cover_media_id = NULL
                   FROM UNNEST($1::bigint[], $2::bigint[]) AS u (owner, media)
                   WHERE p.id = u.owner AND p.cover_media_id = u.media
                   RETURNING p.id, u.media AS "media!""#,
                owners,
                media,
            )
            .fetch_all(conn)
            .await?
            .into_iter()
            .map(|r| (r.id, r.media))
            .collect(),
            Self::PostCover => sqlx::query!(
                r#"UPDATE posts p SET cover_media_id = NULL
                   FROM UNNEST($1::bigint[], $2::bigint[]) AS u (owner, media)
                   WHERE p.id = u.owner AND p.cover_media_id = u.media
                   RETURNING p.id, u.media AS "media!""#,
                owners,
                media,
            )
            .fetch_all(conn)
            .await?
            .into_iter()
            .map(|r| (r.id, r.media))
            .collect(),
            Self::EventCover => sqlx::query!(
                r#"UPDATE events e SET cover_media_id = NULL
                   FROM UNNEST($1::bigint[], $2::bigint[]) AS u (owner, media)
                   WHERE e.id = u.owner AND e.cover_media_id = u.media
                   RETURNING e.id, u.media AS "media!""#,
                owners,
                media,
            )
            .fetch_all(conn)
            .await?
            .into_iter()
            .map(|r| (r.id, r.media))
            .collect(),
        })
    }

    /// Lets go of pictures slots no longer show (`(owner, media)` pairs),
    /// as the API does: a profile's expires unless something still shows
    /// it, a post's is detached from the post. Either is then removed with
    /// its copies by the uploads' cleanup.
    async fn release(self, conn: &mut PgConnection, pairs: &[(i64, i64)]) -> anyhow::Result<()> {
        if pairs.is_empty() {
            return Ok(());
        }
        let (owners, media): (Vec<i64>, Vec<i64>) = pairs.iter().copied().unzip();
        match self {
            Self::Avatar | Self::ProfileCover => {
                let media: Vec<Id> = media.into_iter().map(Id::from_raw).collect();
                una_media::release_pictures(conn, &media).await?;
            }
            Self::PostCover | Self::EventCover => {
                sqlx::query!(
                    "UPDATE media m SET content_id = NULL, expires_at = now() + interval '1 hour'
                     FROM UNNEST($1::bigint[], $2::bigint[]) AS u (owner, media)
                     WHERE m.id = u.media AND m.content_id = u.owner",
                    &owners,
                    &media,
                )
                .execute(conn)
                .await?;
            }
        }
        Ok(())
    }
}

/// Whose slot it is: a profile, or a post with its author.
struct Owner {
    /// The legacy id the importer remembers the slot by.
    legacy: i64,
    id: Id,
    account: Id,
    /// The profile the file belongs to: the profile itself, or the post's
    /// author.
    profile: Id,
    /// The slot as it is in una-rs.
    current: Option<Id>,
}

/// A slot's picture to write the rows of.
struct SlotPlan {
    slot: Slot,
    file: Planned,
    /// Whether the slot is to be set: it shows the picture already when
    /// only the record is missing.
    set: bool,
    /// The picture it replaces.
    old: Option<Id>,
}

/// Reads and stores UNA's picture for a slot while the slot is the
/// importer's to fill: as the importer left it. One someone changed or
/// cleared in una-rs stays; the same file as last time is read no more;
/// another one replaces it. [`fill`] writes the rows.
async fn prepare_slot(
    import: &mut Import<'_>,
    slot: Slot,
    owner: &Owner,
    wanted: &Wanted,
    stored: Option<&Stored>,
    held: &mut Held,
    max: Option<usize>,
) -> anyhow::Result<Option<SlotPlan>> {
    let name = slot.kind().name();
    let key = slot.kind().key(owner.legacy);
    let remembered = import.uploads.get(&key).map(|b| b.media);
    let id = stored.map(|stored| wanted.id(stored));
    if id.is_some() && id == remembered {
        import.report.counts(name).read += 1;
        return Ok(None);
    }
    let content = slot.of_item().then_some(owner.id);
    let planned = |id: Id, stored: &Stored, position: i16, step: Step| Planned {
        wanted: *wanted,
        key,
        id,
        name: stored.name.clone(),
        added: stored.added,
        position,
        step,
    };
    // The slot shows this very file and nothing says the importer set it:
    // a run of before ended in between. It is the importer's.
    if let (Some(stored), Some(id)) = (stored, id)
        && remembered.is_none()
        && owner.current == Some(id)
        && held
            .media
            .get(&id)
            .is_some_and(|e| !e.recorded && e.is(wanted, stored))
    {
        held.recorded(owner.id, content);
        held.put(id, content, wanted, stored);
        return Ok(Some(SlotPlan {
            slot,
            file: planned(id, stored, 0, Step::Record),
            set: false,
            old: None,
        }));
    }
    if owner.current != remembered {
        skip(import, name, "changed_here");
        return Ok(None);
    }
    let (Some(stored), Some(id)) = (stored, id) else {
        let reason = if import.files.is_some() {
            "no_stored_file"
        } else {
            "no_files_dir"
        };
        skip(import, name, reason);
        return Ok(None);
    };
    let mut holds = held.items.get(&owner.id).copied().unwrap_or_default();
    // A cover that replaces one takes its place.
    let full = remembered.is_none() && max.is_some_and(|max| holds.count >= max);
    let file = SlotFile {
        name,
        wanted,
        stored,
        id,
        content,
        full,
    };
    let Some(step) = slot_step(import, held, &file, &mut holds).await? else {
        return Ok(None);
    };
    let position = holds.next;
    if content.is_some() {
        // The cover it replaces leaves the post as this one joins it.
        if !matches!(step, Step::Record) && remembered.is_none() {
            holds.count += 1;
        }
        holds.next = holds.next.saturating_add(1);
        held.items.insert(owner.id, holds);
    }
    held.put(id, content, wanted, stored);
    Ok(Some(SlotPlan {
        slot,
        file: planned(id, stored, position, step),
        set: true,
        old: remembered,
    }))
}

/// A slot's picture, its id, the item it belongs to (a post's cover) and
/// whether the item is full.
struct SlotFile<'w> {
    name: &'static str,
    wanted: &'w Wanted,
    stored: &'w Stored,
    id: Id,
    content: Option<Id>,
    full: bool,
}

/// What to do with a slot's picture; `None` when it isn't brought. A new
/// one is read, checked to be a picture and stored.
async fn slot_step(
    import: &mut Import<'_>,
    held: &Held,
    file: &SlotFile<'_>,
    holds: &mut Files,
) -> anyhow::Result<Option<Step>> {
    let SlotFile {
        name,
        wanted,
        stored,
        id,
        content,
        full,
    } = *file;
    Ok(Some(match held.media.get(&id) {
        Some(existing) if !existing.is(wanted, stored) => {
            skip(import, name, "id_taken");
            return Ok(None);
        }
        // A post's cover the post holds already.
        Some(existing) if content.is_some() && existing.content == content => {
            if !existing.recorded {
                holds.own = holds.own.saturating_sub(1);
            }
            Step::Record
        }
        Some(existing) if existing.content.is_some() => {
            skip(import, name, "in_another_item");
            return Ok(None);
        }
        // A profile's picture, or a cover that was let go.
        Some(_) if full => {
            skip(import, name, "over_limit");
            return Ok(None);
        }
        Some(_) => Step::Adopt,
        None if full => {
            skip(import, name, "over_limit");
            return Ok(None);
        }
        None => {
            let bytes = match media::read(import, wanted.storage, Some(stored)).await {
                Ok(bytes) => bytes,
                Err(reason) => {
                    skip(import, name, reason);
                    return Ok(None);
                }
            };
            match una_media::sniff(&bytes) {
                Some((MediaKind::Image, _)) => {}
                Some(_) => {
                    skip(import, name, "not_an_image");
                    return Ok(None);
                }
                None => {
                    skip(import, name, "unsupported_type");
                    return Ok(None);
                }
            }
            match una_media::store_imported(import.state, id, bytes).await? {
                Some(object) => Step::New(object),
                None => {
                    skip(import, name, "unsupported_type");
                    return Ok(None);
                }
            }
        }
    }))
}

/// Writes a slot's planned picture: its rows, the slot, and the picture it
/// replaces let go, in the caller's transaction.
async fn fill(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    owner: &Owner,
    plan: &SlotPlan,
) -> anyhow::Result<()> {
    let slot = plan.slot;
    let content = slot.of_item().then_some(owner.id);
    let (account, profile) = (owner.account, owner.profile);
    write(
        import, conn, &plan.file, account, profile, content, owner.id,
    )
    .await?;
    if plan.set {
        slot.set(conn, owner.id, plan.file.id).await?;
    }
    if let Some(old) = plan.old.filter(|old| *old != plan.file.id) {
        slot.release(conn, &[(owner.id.get(), old.get())]).await?;
    }
    Ok(())
}

/// UNA's profile modules: `sys_profiles.type`, the data table and the
/// storage its `picture` and `cover` are files of.
const PROFILES: [(&str, &str, &str); 3] = [
    ("bx_persons", "bx_persons_data", "bx_persons_pictures"),
    (
        "bx_organizations",
        "bx_organizations_data",
        "bx_organizations_pics",
    ),
    ("bx_groups", "bx_groups_data", "bx_groups_pics"),
];

/// Profiles' pictures and covers. Every profile that has one is looked at
/// on every run, as profiles are; a file is read only when it is to be
/// brought.
pub(crate) async fn profile_pictures(import: &mut Import<'_>) -> anyhow::Result<()> {
    for (module, data, storage) in PROFILES {
        // The tables come from the list above; the values are bound.
        let sql = format!(
            "SELECT p.id AS profile, d.picture, d.cover FROM sys_profiles p JOIN {data} d ON d.id = p.content_id
             WHERE p.type = ? AND p.id > ? AND (d.picture > 0 OR d.cover > 0) ORDER BY p.id LIMIT ?"
        );
        let mut after = 0_i64;
        loop {
            let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(module)
                .bind(after)
                .bind(BATCH)
                .fetch_all(&import.source)
                .await;
            let rows = rows_if_installed(rows)?;
            let Some(last) = rows.last().map(|r| int(r, "profile")) else {
                break;
            };
            after = last;
            profile_batch(import, storage, &rows).await?;
        }
    }
    Ok(())
}

/// A profile's two pictures, by twice its id and a bit.
const PICTURE_SLOTS: [(Slot, &str, i64); 2] = [
    (Slot::Avatar, "picture", 0),
    (Slot::ProfileCover, "cover", 1),
];

/// A profile's pictures as they are in una-rs.
struct HeldPictures {
    account: Id,
    avatar: Option<Id>,
    cover: Option<Id>,
    /// Deleted in una-rs, alone or with its account. A group outlives the
    /// account that made it.
    deleted: bool,
}

async fn held_pictures(
    pool: &sqlx::PgPool,
    profiles: &[i64],
) -> anyhow::Result<HashMap<Id, HeldPictures>> {
    Ok(sqlx::query!(
        r#"SELECT p.id AS "id: Id", p.account_id AS "account: Id",
                  p.avatar_media_id AS "avatar: Id", p.cover_media_id AS "cover: Id",
                  (p.status = 'deleted' OR (p.kind <> 'group' AND a.status = 'deleted')) AS "deleted!"
           FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.id = ANY($1)"#,
        profiles,
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|r| {
        let pictures = HeldPictures {
            account: r.account,
            avatar: r.avatar,
            cover: r.cover,
            deleted: r.deleted,
        };
        (r.id, pictures)
    })
    .collect())
}

/// A batch of profiles' pictures: read and stored, then each written in a
/// transaction of its own.
async fn profile_batch(
    import: &mut Import<'_>,
    storage: &'static str,
    rows: &[sqlx::mysql::MySqlRow],
) -> anyhow::Result<()> {
    let pool = import.state.db().rw();
    let mut refs = Refs::default();
    for row in rows {
        for (slot, column, bit) in PICTURE_SLOTS {
            let file = int(row, column);
            if file > 0 {
                refs.covers.insert(
                    int(row, "profile") * 2 + bit,
                    Wanted {
                        kind: slot.kind(),
                        storage,
                        file,
                    },
                );
            }
        }
    }
    let mut candidates: Vec<i64> = Vec::new();
    for (key, wanted) in &refs.covers {
        let key = wanted.kind.key(key / 2);
        if import.full {
            import.seen.insert(key);
        }
        candidates.extend(import.uploads.get(&key).map(|b| b.media.get()));
    }
    let ids: Vec<i64> = refs.covers.values().map(|w| w.file).collect();
    for (id, row) in stored(import, storage, &ids).await? {
        refs.stored.insert((storage, id), row);
    }
    let profiles: Vec<i64> = rows
        .iter()
        .filter_map(|r| import.id(Entity::Profile, int(r, "profile")))
        .map(Id::get)
        .collect();
    let held = held_pictures(pool, &profiles).await?;
    let mut existing = Held::default();
    candidates.extend(
        refs.covers
            .values()
            .filter_map(|w| Some(w.id(refs.stored.get(&(w.storage, w.file))?).get())),
    );
    existing.existing(import, &candidates).await?;
    for row in rows {
        let legacy = int(row, "profile");
        let profile = import
            .id(Entity::Profile, legacy)
            .and_then(|id| Some((id, held.get(&id)?)));
        for (slot, _, bit) in PICTURE_SLOTS {
            let Some(wanted) = refs.covers.get(&(legacy * 2 + bit)) else {
                continue;
            };
            let Some((id, pictures)) = profile else {
                skip(import, wanted.kind.name(), "no_profile");
                continue;
            };
            // Its deletion let its pictures go; one set now would stay.
            if pictures.deleted {
                skip(import, wanted.kind.name(), "deleted_in_una_rs");
                continue;
            }
            let owner = Owner {
                legacy,
                id,
                account: pictures.account,
                profile: id,
                current: if slot == Slot::Avatar {
                    pictures.avatar
                } else {
                    pictures.cover
                },
            };
            let stored = refs.stored.get(&(wanted.storage, wanted.file));
            let plan =
                prepare_slot(import, slot, &owner, wanted, stored, &mut existing, None).await?;
            if let Some(plan) = plan {
                let mut tx = pool.begin().await?;
                fill(import, &mut tx, &owner, &plan).await?;
                tx.commit().await?;
            }
        }
    }
    Ok(())
}

/// A module whose items carry files as UNA's text modules do: a `thumb`
/// and ghosts, or as its events do: a cover and a picture.
struct Family {
    item: Entity,
    attachment: Kind,
    /// Reads rows changed since a time, after an id: `id`, `changed`,
    /// `author`, `thumb`, `picture` and `text`.
    sql: &'static str,
    mark: &'static str,
    /// The storage `thumb` and `picture` are files of.
    covers: &'static str,
    /// The slot of una-rs's items of the kind that `thumb` fills; without
    /// one, UNA's is the first attachment.
    cover: Option<Slot>,
    /// The storages whose ghosts UNA lists under an item, in its order.
    ghosts: &'static [&'static str],
}

const FAMILIES: [Family; 3] = [
    Family {
        item: Entity::Post,
        attachment: Kind::PostAttachment,
        sql: "SELECT id, changed, author, thumb, 0 AS picture, text FROM bx_posts_posts
              WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        mark: "post_files:changed",
        covers: "bx_posts_covers",
        cover: Some(Slot::PostCover),
        ghosts: &[
            "bx_posts_photos",
            "bx_posts_videos",
            "bx_posts_sounds",
            "bx_posts_files",
        ],
    },
    Family {
        item: Entity::Discussion,
        attachment: Kind::DiscussionAttachment,
        sql: "SELECT id, changed, author, thumb, 0 AS picture, text FROM bx_forum_discussions
              WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        mark: "discussion_files:changed",
        covers: "bx_forum_covers",
        cover: None,
        // `bx_forum_files_cmts` keeps comments' files in the same table;
        // a ghost's `object` tells them apart.
        ghosts: &["bx_forum_photos", "bx_forum_videos", "bx_forum_files"],
    },
    // An event's cover is its cover, and its picture (a profile's, in UNA)
    // its first attachment.
    Family {
        item: Entity::Event,
        attachment: Kind::EventPicture,
        sql: "SELECT id, changed, author, cover AS thumb, picture, event_desc AS text FROM bx_events_data
              WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        mark: "event_files:changed",
        covers: EVENTS,
        cover: Some(Slot::EventCover),
        ghosts: &[],
    },
];

/// The storages of timeline posts' photos, videos and files, each with a
/// `<storage>2events` table naming the posts.
const FEED: [&str; 3] = [
    "bx_timeline_photos",
    "bx_timeline_videos",
    "bx_timeline_files",
];

/// An imported item as its files need it: its author, and a post's cover.
/// One deleted in una-rs takes no files.
pub(crate) struct Item {
    pub(crate) owner: Id,
    pub(crate) account: Id,
    cover: Option<Id>,
}

/// The imported items among `ids` that aren't deleted, in one query.
pub(crate) async fn items(import: &Import<'_>, ids: &[Id]) -> anyhow::Result<HashMap<Id, Item>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    Ok(sqlx::query!(
        r#"SELECT c.id AS "id!: Id", c.author_id AS "owner!: Id", p.account_id AS "account!: Id",
                  COALESCE(po.cover_media_id, ev.cover_media_id) AS "cover: Id"
           FROM content c JOIN profiles p ON p.id = c.author_id LEFT JOIN posts po ON po.id = c.id
           LEFT JOIN events ev ON ev.id = c.id
           WHERE c.id = ANY($1) AND c.state <> 'deleted'"#,
        &ids,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .map(|r| {
        let item = Item {
            owner: r.owner,
            account: r.account,
            cover: r.cover,
        };
        (r.id, item)
    })
    .collect())
}

/// The covers and attachments of posts and of discussions, for the items
/// UNA changed since the last run that had the files directory. A run
/// without it counts what it would bring and comes back to it.
pub(crate) async fn item_files(import: &mut Import<'_>) -> anyhow::Result<()> {
    for family in &FAMILIES {
        let max = family_max(import, family);
        let own: Vec<&'static str> = std::iter::once(family.covers)
            .chain(family.ghosts.iter().copied())
            .collect();
        let since = import.mark(family.mark).await?;
        let mut newest = since;
        let mut after = 0_i64;
        loop {
            let rows = match sqlx::query(family.sql)
                .bind(since)
                .bind(after)
                .bind(BATCH)
                .fetch_all(&import.source)
                .await
            {
                Ok(rows) => rows,
                // A site without the module (events are one a site may
                // lack).
                Err(e) if missing_table(&e) => break,
                Err(e) => return Err(e.into()),
            };
            let Some(last) = rows.last().map(|r| int(r, "id")) else {
                break;
            };
            after = last;
            for row in &rows {
                newest = newest.max(int(row, "changed"));
            }
            family_batch(import, family, max, &own, &rows).await?;
        }
        if import.files.is_some() {
            import.set_mark(family.mark, newest).await?;
        }
    }
    Ok(())
}

/// How many files an item of the family may hold.
fn family_max(import: &Import<'_>, family: &Family) -> usize {
    match family.item {
        Entity::Post => {
            import
                .state
                .settings()
                .get::<una_posts::PostsSettings>()
                .max_attachments as usize
        }
        Entity::Event => {
            import
                .state
                .settings()
                .get::<una_events::EventsSettings>()
                .max_attachments as usize
        }
        _ => una_discussions::MAX_ATTACHMENTS,
    }
}

/// A batch of a family's items: their files read and stored, then each
/// item's rows written in a transaction of its own.
async fn family_batch(
    import: &mut Import<'_>,
    family: &Family,
    max: usize,
    own: &[&'static str],
    rows: &[sqlx::mysql::MySqlRow],
) -> anyhow::Result<()> {
    // Each item with the profile UNA takes for its owner: its
    // author, the one behind an anonymous post too.
    let owners: Vec<(i64, i64)> = rows
        .iter()
        .map(|r| (int(r, "id"), int(r, "author").abs()))
        .collect();
    let mut refs = family_refs(family, rows);
    refs.ghosts(import, family.attachment, family.ghosts, &owners)
        .await?;
    let bodies: Vec<(i64, String)> = rows
        .iter()
        .map(|r| (int(r, "id"), text(r, "text")))
        .collect();
    refs.embedded(import, &bodies, own).await?;
    if refs.is_empty() {
        return Ok(());
    }
    refs.settle(import).await?;
    let ids: Vec<Id> = owners
        .iter()
        .filter_map(|(legacy, _)| import.id(family.item, *legacy))
        .collect();
    let targets = items(import, &ids).await?;
    let mut held = Held::load(import, &ids, &refs).await?;
    for (legacy, author) in owners {
        if !refs.has(legacy) {
            continue;
        }
        let Some(id) = import.id(family.item, legacy) else {
            refs.skip_item(import, legacy, "no_item");
            continue;
        };
        // Deleted in una-rs: its files stay as they are.
        let Some(item) = targets.get(&id) else {
            refs.keep(import, legacy, id);
            refs.skip_item(import, legacy, "deleted_in_una_rs");
            continue;
        };
        let target = Target {
            legacy,
            id,
            account: item.account,
            owner: item.owner,
            author,
            max,
        };
        item_rows(import, family, &refs, &mut held, item, &target).await?;
    }
    Ok(())
}

/// The covers, pictures and first attachments UNA's rows name.
fn family_refs(family: &Family, rows: &[sqlx::mysql::MySqlRow]) -> Refs {
    let mut refs = Refs::default();
    for row in rows {
        let thumb = int(row, "thumb");
        if thumb > 0 {
            if let Some(slot) = family.cover {
                let cover = Wanted {
                    kind: slot.kind(),
                    storage: family.covers,
                    file: thumb,
                };
                refs.covers.insert(int(row, "id"), cover);
            } else {
                let first = Wanted {
                    kind: family.attachment,
                    storage: family.covers,
                    file: thumb,
                };
                refs.push(int(row, "id"), first);
            }
        }
        let picture = int(row, "picture");
        if picture > 0 {
            let first = Wanted {
                kind: family.attachment,
                storage: family.covers,
                file: picture,
            };
            refs.push(int(row, "id"), first);
        }
    }
    refs
}

/// An item's cover and attachments: read and stored, then their rows
/// written.
async fn item_rows(
    import: &mut Import<'_>,
    family: &Family,
    refs: &Refs,
    held: &mut Held,
    item: &Item,
    target: &Target,
) -> anyhow::Result<()> {
    let Target {
        legacy, id, max, ..
    } = *target;
    let owner = Owner {
        legacy,
        id,
        account: item.account,
        profile: item.owner,
        current: item.cover,
    };
    let cover = match (refs.covers.get(&legacy), family.cover) {
        (Some(cover), Some(slot)) => {
            let stored = refs.stored.get(&(cover.storage, cover.file));
            prepare_slot(import, slot, &owner, cover, stored, held, Some(max)).await?
        }
        _ => None,
    };
    let plan = prepare(import, target, refs, held).await?;
    if cover.is_none() && plan.is_empty() {
        return Ok(());
    }
    // The files are read and stored: the transaction is the
    // rows'.
    let mut tx = import.state.db().rw().begin().await?;
    if let Some(cover) = &cover {
        fill(import, &mut tx, &owner, cover).await?;
    }
    record(import, &mut tx, target, &plan).await?;
    tx.commit().await?;
    Ok(())
}

/// What a batch of timeline posts refers to: the files its link tables
/// name, and the pictures in each post's text (`events` are legacy ids
/// with the text as UNA stored it). UNA writes a link only for a file the
/// post's author uploaded, so the tables are taken at their word.
pub(crate) async fn feed_refs(
    import: &mut Import<'_>,
    events: &[(i64, String)],
) -> anyhow::Result<Refs> {
    let mut refs = Refs::default();
    let legacy: Vec<i64> = events.iter().map(|(id, _)| *id).collect();
    refs.links(import, Kind::FeedPostAttachment, &FEED, &legacy)
        .await?;
    refs.embedded(import, events, &[]).await?;
    if !refs.is_empty() {
        refs.settle(import).await?;
    }
    Ok(refs)
}

/// The items among `holders` whose files someone changed in una-rs: one
/// that holds a file no run recorded, or no longer holds one that was
/// brought for it.
async fn changed_here(import: &Import<'_>, holders: &HashSet<Id>) -> anyhow::Result<HashSet<Id>> {
    let pool = import.state.db().rw();
    let mut changed: HashSet<Id> = HashSet::new();
    let ids: Vec<i64> = holders.iter().map(|id| id.get()).collect();
    for ids in ids.chunks(5_000) {
        changed.extend(
            sqlx::query_scalar!(
                r#"SELECT DISTINCT m.content_id AS "id!: Id" FROM media m
                   WHERE m.content_id = ANY($1)
                     AND NOT EXISTS (SELECT 1 FROM import_ids i WHERE i.id = m.id AND i.entity = $2)"#,
                ids,
                Entity::Upload.name(),
            )
            .fetch_all(pool)
            .await?,
        );
    }
    // Every file brought for one of them, with where it is now.
    let brought: Vec<(i64, Id)> = import
        .uploads
        .values()
        .filter(|b| holders.contains(&b.holder))
        .map(|b| (b.media.get(), b.holder))
        .collect();
    for brought in brought.chunks(5_000) {
        let media: Vec<i64> = brought.iter().map(|b| b.0).collect();
        let now: HashMap<i64, Option<i64>> = sqlx::query!(
            "SELECT id, content_id FROM media WHERE id = ANY($1)",
            &media
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|r| (r.id, r.content_id))
        .collect();
        for (media, holder) in brought {
            if now.get(media).copied().flatten() != Some(holder.get()) {
                changed.insert(*holder);
            }
        }
    }
    Ok(changed)
}

/// On a full run, removes the files UNA no longer has where they still
/// are as the importer left them: a profile's picture or a post's cover
/// that is still the one it set, and the attachments of items whose files
/// nobody changed in una-rs. A picture or cover someone changed or
/// removed, and an item someone attached a file to or removed one from,
/// keep what they have and what the importer remembers of it, so they
/// stay their member's on the runs to come: forgotten, the next picture
/// UNA got would be set over a member's removal. `removed` counts what
/// was cleared or detached.
pub(crate) async fn remove_dropped(import: &mut Import<'_>) -> anyhow::Result<()> {
    if !import.full {
        return Ok(());
    }
    let state = import.state;
    let pool = state.db().rw();
    // What was brought and UNA no longer names, by kind.
    let mut gone: HashMap<Kind, Vec<(i64, Brought)>> = HashMap::new();
    for (key, brought) in &import.uploads {
        if !import.seen.contains(key)
            && let Some(kind) = Kind::of(*key)
            // A message's files are the messages' to follow.
            && !kind.of_messages()
        {
            gone.entry(kind).or_default().push((*key, *brought));
        }
    }
    for slot in [
        Slot::Avatar,
        Slot::ProfileCover,
        Slot::PostCover,
        Slot::EventCover,
    ] {
        let kind = slot.kind();
        for chunk in gone
            .remove(&kind)
            .unwrap_or_default()
            .chunks(BATCH as usize)
        {
            let owners: Vec<i64> = chunk.iter().map(|(_, b)| b.holder.get()).collect();
            let media: Vec<i64> = chunk.iter().map(|(_, b)| b.media.get()).collect();
            let mut tx = pool.begin().await?;
            // Cleared only where it is still the picture the importer set.
            let cleared = slot.clear(&mut tx, &owners, &media).await?;
            slot.release(&mut tx, &cleared).await?;
            tx.commit().await?;
            import.report.counts(kind.name()).removed += cleared.len() as u64;
            let cleared: HashSet<(i64, i64)> = cleared.into_iter().collect();
            let keys: Vec<i64> = chunk
                .iter()
                .filter(|(_, b)| cleared.contains(&(b.holder.get(), b.media.get())))
                .map(|(key, _)| *key)
                .collect();
            forget(import, &keys).await?;
        }
    }
    let holders: HashSet<Id> = gone.values().flatten().map(|(_, b)| b.holder).collect();
    let changed = changed_here(import, &holders).await?;
    for (kind, gone) in gone {
        for chunk in gone.chunks(BATCH as usize) {
            // Detached as an edit detaches one, each from the item the
            // importer attached it to.
            let unchanged = || chunk.iter().filter(|(_, b)| !changed.contains(&b.holder));
            let keys: Vec<i64> = unchanged().map(|(key, _)| *key).collect();
            let media: Vec<i64> = unchanged().map(|(_, b)| b.media.get()).collect();
            let items: Vec<i64> = unchanged().map(|(_, b)| b.holder.get()).collect();
            let detached = sqlx::query!(
                "UPDATE media m SET content_id = NULL, expires_at = now() + interval '1 hour'
                 FROM UNNEST($1::bigint[], $2::bigint[]) AS u (media, item)
                 WHERE m.id = u.media AND m.content_id = u.item",
                &media,
                &items,
            )
            .execute(pool)
            .await?;
            import.report.counts(kind.name()).removed += detached.rows_affected();
            forget(import, &keys).await?;
        }
    }
    dropped_accounts_pictures(import).await
}

/// An account a full run deletes, as UNA no longer has it, takes the
/// pictures its member set in una-rs too: what UNA had is cleared by then,
/// and no event is published for the rest to follow.
async fn dropped_accounts_pictures(import: &Import<'_>) -> anyhow::Result<()> {
    let mut tx = import.state.db().rw().begin().await?;
    let gone = sqlx::query_scalar!(
        r#"SELECT p.id AS "id: Id" FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE a.status = 'deleted' AND p.kind <> 'group'
             AND (p.avatar_media_id IS NOT NULL OR p.cover_media_id IS NOT NULL)"#,
    )
    .fetch_all(&mut *tx)
    .await?;
    una_media::forget_pictures(&mut tx, &gone).await?;
    tx.commit().await?;
    Ok(())
}

/// What UNA has of each kind of file, a count per table: every reference
/// is brought, or skipped with a reason. A site without one of the tables
/// has none there. A ghost counts when its uploader is the item's owner,
/// as UNA lists it. Pictures in the text have no rows to count.
const SOURCE_TOTALS: [(Kind, &str); 17] = [
    (
        Kind::ProfilePicture,
        "SELECT COUNT(*) FROM sys_profiles p JOIN bx_persons_data d ON d.id = p.content_id
         WHERE p.type = 'bx_persons' AND d.picture > 0",
    ),
    (
        Kind::ProfilePicture,
        "SELECT COUNT(*) FROM sys_profiles p JOIN bx_organizations_data d ON d.id = p.content_id
         WHERE p.type = 'bx_organizations' AND d.picture > 0",
    ),
    (
        Kind::ProfilePicture,
        "SELECT COUNT(*) FROM sys_profiles p JOIN bx_groups_data d ON d.id = p.content_id
         WHERE p.type = 'bx_groups' AND d.picture > 0",
    ),
    (
        Kind::ProfileCover,
        "SELECT COUNT(*) FROM sys_profiles p JOIN bx_persons_data d ON d.id = p.content_id
         WHERE p.type = 'bx_persons' AND d.cover > 0",
    ),
    (
        Kind::ProfileCover,
        "SELECT COUNT(*) FROM sys_profiles p JOIN bx_organizations_data d ON d.id = p.content_id
         WHERE p.type = 'bx_organizations' AND d.cover > 0",
    ),
    (
        Kind::ProfileCover,
        "SELECT COUNT(*) FROM sys_profiles p JOIN bx_groups_data d ON d.id = p.content_id
         WHERE p.type = 'bx_groups' AND d.cover > 0",
    ),
    (
        Kind::PostCover,
        "SELECT COUNT(*) FROM bx_posts_posts WHERE thumb > 0",
    ),
    (
        Kind::PostAttachment,
        "SELECT COUNT(*) FROM bx_posts_posts p
         JOIN sys_storage_ghosts g ON g.profile_id = ABS(p.author) AND g.content_id = p.id
         WHERE g.object IN ('bx_posts_photos', 'bx_posts_videos', 'bx_posts_sounds', 'bx_posts_files')",
    ),
    (
        Kind::DiscussionAttachment,
        "SELECT COUNT(*) FROM bx_forum_discussions WHERE thumb > 0",
    ),
    (
        Kind::DiscussionAttachment,
        "SELECT COUNT(*) FROM bx_forum_discussions d
         JOIN sys_storage_ghosts g ON g.profile_id = ABS(d.author) AND g.content_id = d.id
         WHERE g.object IN ('bx_forum_photos', 'bx_forum_videos', 'bx_forum_files')",
    ),
    (
        Kind::FeedPostAttachment,
        "SELECT COUNT(*) FROM bx_timeline_photos2events l JOIN bx_timeline_events e ON e.id = l.event_id
         WHERE e.type = 'timeline_common_post'",
    ),
    (
        Kind::FeedPostAttachment,
        "SELECT COUNT(*) FROM bx_timeline_videos2events l JOIN bx_timeline_events e ON e.id = l.event_id
         WHERE e.type = 'timeline_common_post'",
    ),
    (
        Kind::FeedPostAttachment,
        "SELECT COUNT(*) FROM bx_timeline_files2events l JOIN bx_timeline_events e ON e.id = l.event_id
         WHERE e.type = 'timeline_common_post'",
    ),
    (
        Kind::EventCover,
        "SELECT COUNT(*) FROM bx_events_data WHERE cover > 0",
    ),
    (
        Kind::EventPicture,
        "SELECT COUNT(*) FROM bx_events_data WHERE picture > 0",
    ),
    // Each file of a message that is there.
    (
        Kind::MessageFile,
        "SELECT COUNT(*) FROM bx_messenger_files f JOIN bx_messenger_jots j ON j.id = f.jot_id",
    ),
    // The files UNA lists under a conversation: its author's ghosts.
    (
        Kind::ConvoFile,
        "SELECT COUNT(*) FROM bx_convos_conversations c
         JOIN sys_storage_ghosts g ON g.profile_id = c.author AND g.content_id = c.id
         WHERE g.object = 'bx_convos_files'",
    ),
];

/// A file of a message, read and stored: [`record_message_file`] writes
/// its rows in the message's transaction.
pub(crate) struct MessageFile {
    /// The message that holds it, here.
    pub(crate) message: Id,
    planned: Planned,
    account: Id,
    owner: Id,
}

/// Reads and stores the files of a batch of messages that weren't brought
/// before. `files` are each a message here, the legacy profile of its
/// author and a file of `storage`, in the order the message shows them.
/// A file is brought only for the member who uploaded it, as a message's
/// author: UNA's link from a file to a message proves nothing else. Its
/// row holds no item, as a message's uploads don't (`message_media` lists
/// them), and is served to the conversation's members with the message.
/// One query for the storage rows and one for what una-rs holds of them,
/// however many files; the bytes are read and stored with no transaction
/// open.
pub(crate) async fn message_files(
    import: &mut Import<'_>,
    kind: Kind,
    storage: &'static str,
    files: &[(Id, i64, i64)],
) -> anyhow::Result<Vec<MessageFile>> {
    let name = kind.name();
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = files.iter().map(|f| f.2).collect();
    let stored = stored(import, storage, &ids).await?;
    let wanted = |file: i64| Wanted {
        kind,
        storage,
        file,
    };
    let mut candidates: Vec<i64> = files
        .iter()
        .filter_map(|(_, _, file)| Some(wanted(*file).id(stored.get(file)?).get()))
        .collect();
    candidates.extend(
        files
            .iter()
            .filter_map(|(_, _, file)| import.uploads.get(&wanted(*file).key()))
            .map(|b| b.media.get()),
    );
    let mut held = Held::default();
    held.existing(import, &candidates).await?;
    let holders = holders(import, &held).await?;
    let mut brought = Vec::new();
    let mut positions: HashMap<Id, i16> = HashMap::new();
    for (message, author, file) in files {
        let wanted = wanted(*file);
        let key = wanted.key();
        if import.uploads.contains_key(&key) {
            // Brought already, and the message's to follow.
            import.report.counts(name).read += 1;
            continue;
        }
        let Some(file) = stored.get(file) else {
            let reason = if import.files.is_some() {
                "no_stored_file"
            } else {
                "no_files_dir"
            };
            skip(import, name, reason);
            continue;
        };
        if !same_member(import, file.profile, *author) {
            skip(import, name, "other_member");
            continue;
        }
        let (Some(account), Some(owner)) = (
            crate::media::account_of(import, file.profile),
            import.id(Entity::Profile, file.profile),
        ) else {
            skip(import, name, "no_profile");
            continue;
        };
        let Some((id, step)) =
            message_step(import, &held, &holders, *message, &wanted, file).await?
        else {
            continue;
        };
        held.put(id, None, &wanted, file);
        let position = positions.entry(*message).or_default();
        brought.push(MessageFile {
            message: *message,
            planned: Planned {
                wanted,
                key,
                id,
                name: file.name.clone(),
                added: file.added,
                position: *position,
                step,
            },
            account,
            owner,
        });
        *position = position.saturating_add(1);
    }
    Ok(brought)
}

/// The messages that hold files already, for a file a run stored and
/// attached but didn't record.
async fn holders(import: &Import<'_>, held: &Held) -> anyhow::Result<HashMap<Id, Id>> {
    let unrecorded: Vec<i64> = held
        .media
        .iter()
        .filter(|(_, e)| !e.recorded && e.content.is_none())
        .map(|(id, _)| id.get())
        .collect();
    Ok(if unrecorded.is_empty() {
        HashMap::new()
    } else {
        sqlx::query!(
            r#"SELECT media_id AS "media: Id", message_id AS "message: Id" FROM message_media
               WHERE media_id = ANY($1)"#,
            &unrecorded,
        )
        .fetch_all(import.state.db().rw())
        .await?
        .into_iter()
        .map(|r| (r.media, r.message))
        .collect()
    })
}

/// What to do with a message's file, and its id; `None` when it isn't
/// brought. A new one is read and stored.
async fn message_step(
    import: &mut Import<'_>,
    held: &Held,
    holders: &HashMap<Id, Id>,
    message: Id,
    wanted: &Wanted,
    file: &Stored,
) -> anyhow::Result<Option<(Id, Step)>> {
    let name = wanted.kind.name();
    let storage = wanted.storage;
    let id = wanted.id(file);
    let step = match held.media.get(&id) {
        Some(existing) if !existing.is(wanted, file) => {
            skip(import, name, "id_taken");
            return Ok(None);
        }
        Some(existing) if existing.recorded || existing.content.is_some() => {
            skip(import, name, "in_another_item");
            return Ok(None);
        }
        // Stored and attached by a run that didn't record it.
        Some(_) if holders.get(&id) == Some(&message) => Step::Record,
        Some(_) if holders.contains_key(&id) => {
            skip(import, name, "in_another_item");
            return Ok(None);
        }
        // Stored by a run that stopped before it was recorded.
        Some(_) => Step::Adopt,
        None => {
            let bytes = match media::read(import, storage, Some(file)).await {
                Ok(bytes) => bytes,
                Err(reason) => {
                    skip(import, name, reason);
                    return Ok(None);
                }
            };
            match una_media::store_imported(import.state, id, bytes).await? {
                Some(object) => Step::New(object),
                None => {
                    skip(import, name, "unsupported_type");
                    return Ok(None);
                }
            }
        }
    };
    Ok(Some((id, step)))
}

/// Writes a batch of messages' files: their rows, what the importer
/// remembers of them (the message holds each) and their places among the
/// messages' uploads, in the caller's transaction, after the messages'
/// rows. A fixed number of statements however many files.
pub(crate) async fn record_message_files(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    files: &[&MessageFile],
) -> anyhow::Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let new: Vec<(ImportedFile<'_>, &ImportedObject)> = files
        .iter()
        .filter_map(|f| match &f.planned.step {
            Step::New(object) => Some((
                ImportedFile {
                    id: f.planned.id,
                    account_id: f.account,
                    owner_id: f.owner,
                    original_name: &f.planned.name,
                    content_id: None,
                    position: f.planned.position,
                    created_at: time(f.planned.added),
                },
                object,
            )),
            _ => None,
        })
        .collect();
    una_media::record_imported_all(&mut *conn, import.state, &new).await?;
    adopt_message_files(&mut *conn, files).await?;
    let keys: Vec<i64> = files.iter().map(|f| f.planned.key).collect();
    let media: Vec<i64> = files.iter().map(|f| f.planned.id.get()).collect();
    let messages: Vec<i64> = files.iter().map(|f| f.message.get()).collect();
    let positions: Vec<i16> = files.iter().map(|f| f.planned.position).collect();
    let written: Vec<String> = files
        .iter()
        .map(|f| {
            serde_json::json!({
                "holder": f.message.get().to_string(),
                "storage": f.planned.wanted.storage,
                "file": f.planned.wanted.file,
            })
            .to_string()
        })
        .collect();
    sqlx::query!(
        "INSERT INTO import_ids (entity, legacy_id, id, written)
         SELECT $1, u.key, u.id, u.written::jsonb
         FROM UNNEST($2::bigint[], $3::bigint[], $4::text[]) AS u (key, id, written)
         ON CONFLICT (entity, legacy_id) DO UPDATE
             SET id = EXCLUDED.id, written = EXCLUDED.written, imported_at = now()",
        Entity::Upload.name(),
        &keys,
        &media,
        &written,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO message_media (message_id, media_id, position)
         SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::smallint[])
         ON CONFLICT DO NOTHING",
        &messages,
        &media,
        &positions,
    )
    .execute(conn)
    .await?;
    for file in files {
        import.uploads.insert(
            file.planned.key,
            Brought {
                media: file.planned.id,
                holder: file.message,
            },
        );
        let counts = import.report.counts(file.planned.wanted.kind.name());
        counts.read += 1;
        counts.imported += 1;
    }
    Ok(())
}

/// Takes up the stored rows of files that were let go.
async fn adopt_message_files(
    conn: &mut PgConnection,
    files: &[&MessageFile],
) -> anyhow::Result<()> {
    // Kept again: a row that was let go was about to be deleted.
    let adopted: Vec<&&MessageFile> = files
        .iter()
        .filter(|f| matches!(f.planned.step, Step::Adopt))
        .collect();
    if !adopted.is_empty() {
        let ids: Vec<i64> = adopted.iter().map(|f| f.planned.id.get()).collect();
        let positions: Vec<i16> = adopted.iter().map(|f| f.planned.position).collect();
        let done = sqlx::query!(
            "UPDATE media m SET content_id = NULL, position = u.position, expires_at = NULL
             FROM UNNEST($1::bigint[], $2::smallint[]) AS u (id, position) WHERE m.id = u.id",
            &ids,
            &positions,
        )
        .execute(&mut *conn)
        .await?;
        // The uploads' cleanup may have deleted one since it was seen.
        anyhow::ensure!(
            done.rows_affected() == ids.len() as u64,
            "a stored copy of a message's file was removed while it was being taken up; run the import again"
        );
    }
    Ok(())
}

/// Lets go of the files of messages the importer removes: they expire as
/// a deleted message's do, and are forgotten.
pub(crate) async fn release_message_files(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    messages: &HashSet<Id>,
) -> anyhow::Result<()> {
    if messages.is_empty() {
        return Ok(());
    }
    let gone: Vec<(i64, Id)> = import
        .uploads
        .iter()
        .filter(|(key, b)| {
            messages.contains(&b.holder) && Kind::of(**key).is_some_and(Kind::of_messages)
        })
        .map(|(key, b)| (*key, b.media))
        .collect();
    if gone.is_empty() {
        return Ok(());
    }
    let media: Vec<Id> = gone.iter().map(|g| g.1).collect();
    una_media::release_pictures(&mut *conn, &media).await?;
    let keys: Vec<i64> = gone.iter().map(|g| g.0).collect();
    for key in &keys {
        import.uploads.remove(key);
    }
    import.forget_in(conn, Entity::Upload, &keys).await
}

/// Fills in each kind's source and una-rs totals.
pub(crate) async fn totals(import: &mut Import<'_>) -> anyhow::Result<()> {
    for kind in Kind::ALL {
        let mut source = 0_i64;
        for (_, sql) in SOURCE_TOTALS.iter().filter(|(k, _)| *k == kind) {
            source += count_if_installed(&import.source, sql).await?;
        }
        let (from, to) = kind.keys();
        let imported = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM import_ids WHERE entity = $1 AND legacy_id >= $2 AND legacy_id < $3"#,
            Entity::Upload.name(),
            from,
            to,
        )
        .fetch_one(import.state.db().rw())
        .await?;
        // The files of a module a site may lack: absent from the report
        // when there are none on either side.
        let optional = matches!(
            kind,
            Kind::EventCover | Kind::EventPicture | Kind::MessageFile | Kind::ConvoFile
        );
        if optional
            && source == 0
            && imported == 0
            && !import.report.entities.contains_key(kind.name())
        {
            continue;
        }
        let counts = import.report.counts(kind.name());
        counts.source_total = source;
        counts.imported_total = imported;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(object: &str, remote: &str) -> Picture {
        Picture::Stored {
            object: object.to_owned(),
            remote: remote.to_owned(),
        }
    }

    /// The addresses UNA writes into a body: the editor's transcoder link
    /// with the file's id (`&` escaped, as the editor stores it), and a
    /// stored file's own address with permalinks on and off.
    #[test]
    fn unas_addresses_name_their_files() {
        let body = r#"<p>Fog.</p><img src="https://una.example/image_transcoder.php?o=sys_images_editor&amp;h=41&amp;dpx=2&amp;t=1750000000&amp;s=abc">
            <IMG width="10" SRC='https://una.example/s/bx_posts_photos/q7kc2mx9.png'>
            <img alt="src=x" src=/storage.php?o=sys_images_editor&f=zz81.jpg&t=tok />
            <img src="https://una.example/image_transcoder.php?o=sys_images_editor&h=7@2x">
            <img src="https://elsewhere.example/cat.gif"><img data-src="x"><imgx src="y">
            <img src="https://una.example/image_transcoder.php?o=bx_posts_view_photos&h=3">
            <img src="https://una.example/image_transcoder.php?o=sys_images_editor&h=../../x">"#;
        assert_eq!(
            pictures(body),
            vec![
                Picture::Transcoded {
                    object: "sys_images_editor".into(),
                    file: 41
                },
                stored("bx_posts_photos", "q7kc2mx9"),
                stored("sys_images_editor", "zz81"),
                Picture::Transcoded {
                    object: "sys_images_editor".into(),
                    file: 7
                },
                Picture::Elsewhere,
                Picture::Transcoded {
                    object: "bx_posts_view_photos".into(),
                    file: 3
                },
                Picture::Other,
            ]
        );
    }

    /// Every storage files are read from has its place among the ones ids
    /// are made of, and a kind's key says which kind it is.
    #[test]
    fn storages_and_kinds_have_their_places() {
        let used = PROFILES
            .iter()
            .map(|p| p.2)
            .chain(FAMILIES.iter().map(|f| f.covers))
            .chain(FAMILIES.iter().flat_map(|f| f.ghosts.iter().copied()))
            .chain(FEED)
            .chain([EDITOR]);
        for storage in used {
            assert!(STORAGES.contains(&storage), "{storage}");
        }
        assert!(STORAGES.len() <= 64);
        for kind in Kind::ALL {
            let file = Wanted {
                kind,
                storage: EDITOR,
                file: 7,
            };
            assert_eq!(Kind::of(file.key()), Some(kind));
            assert_eq!(Kind::of(kind.key(1_234_567)), Some(kind));
            let (from, to) = kind.keys();
            assert!((from..to).contains(&file.key()));
        }
        let photo = |storage, file| Wanted {
            kind: Kind::PostAttachment,
            storage,
            file,
        };
        assert_ne!(
            photo("bx_posts_photos", 5).key(),
            photo("bx_posts_files", 5).key()
        );
        assert_ne!(
            photo("bx_posts_photos", 5).key(),
            photo("bx_posts_photos", 6).key()
        );
        assert_eq!(Kind::of(-1), None);
    }

    /// A `>` inside a quoted attribute doesn't end the tag: the picture
    /// after it is still read.
    #[test]
    fn a_tag_ends_outside_its_quotes() {
        let body = r#"<img alt="a > b" title='x>y' src="/s/sys_images_editor/abc.png"><img alt=it's src="/s/sys_images_editor/def.png"> text <img src="https://una.example/image_transcoder.php?o=sys_images_editor&h=9" alt=">""#;
        assert_eq!(
            pictures(body),
            vec![
                stored("sys_images_editor", "abc"),
                stored("sys_images_editor", "def"),
                Picture::Transcoded {
                    object: "sys_images_editor".into(),
                    file: 9
                },
            ]
        );
        assert_eq!(tag_end(r#" src="a>b" x>"#), 12);
        assert_eq!(tag_end(" src=a>b"), 6);
        assert_eq!(tag_end(r#" alt=">"#), 7);
    }

    /// Nothing in an address becomes a table's name or a path unchecked.
    #[test]
    fn odd_addresses_name_nothing() {
        for src in [
            "",
            "s/x/",
            "/s/bx_posts_photos/../../etc/passwd",
            "https://una.example/s/bx posts/abc.png",
            "https://una.example/s/bx_posts_photos`; DROP/abc.png",
            "data:image/png;base64,AAAA",
        ] {
            assert_eq!(address(src), Picture::Elsewhere, "{src}");
        }
        assert_eq!(
            address("storage.php?o=bx_posts_photos&f=../x"),
            Picture::Other
        );
        assert_eq!(address("storage.php?o=a-b&f=abc.png"), Picture::Other);
        assert_eq!(
            address("/s/sys_images_editor/abc.png?t=1#x"),
            stored("sys_images_editor", "abc")
        );
    }
}
