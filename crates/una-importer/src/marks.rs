//! What members did to content and to each other, where it has no id of
//! its own: reactions and likes, votes up and down, favorites, the bans of
//! groups, mutes, follows and friendships. And the open reports, which
//! have ids.
//!
//! # What becomes what
//!
//! UNA keeps three things a member may do to an item, each in a table of
//! its own per module, and una-rs two:
//!
//! - **Votes** (`*_votes_track`) are likes: a value of 1, nothing else.
//!   una-rs has no like apart from the reaction `like`, so a like is that.
//! - **Reactions** (`*_reactions_track`) are reactions; UNA's names become
//!   una-rs's (`map::reaction`), and a name una-rs has no kind for (one a
//!   site added, an emoji picked freely) is a `like`, counted as
//!   `unknown_made_like`.
//! - **Scores** (`*_scores_track`, `up` or `down`) are una-rs's votes, 1
//!   and -1.
//!
//! una-rs holds one reaction of a profile on an item. Where UNA has a like
//! and a reaction of one member on one item, or several reactions (UNA lets
//! a site allow five), the reaction stands before the like and the later
//! one before the earlier, as UNA's own button shows the latest; the rows
//! left out are counted `one_per_member`. So someone who liked or reacted
//! in UNA sees their mark here, and an item's count is the people who
//! marked it: UNA's two counters, of likes and of reactions, are one here,
//! less by those who gave both.
//!
//! Marks on timeline posts are UNA's timeline tables', which name the
//! event: a timeline post is the event, and the event of a module's item
//! (which UNA uses only where the module's own likes or scores are switched
//! off) is that item. Marks on comments are `sys_cmts_*_track`, which name
//! `sys_cmts_ids`, UNA's ids of comments across modules.
//!
//! **Favorites** (`*_favorites_track`) are favorites; UNA's lists of them
//! aren't kept, and something in two lists is one favorite.
//!
//! UNA has no block between two members. `sys_profiles_conn_bans` is a
//! context shutting a profile out: a **group's ban** is the member's
//! `banned` row in `group_members`, and the group's items leave the
//! member's home feed, as they do when a group bans someone here. A job's
//! ban is a module's una-rs doesn't have (`not_imported_module`). A row
//! whose first party is a person or an organization does nothing in UNA
//! (groups and jobs make and check bans; the connections endpoint lets a
//! member write one of their own, to no effect), so it isn't brought:
//! `not_enforced_in_una`. `bx_timeline_mute` is a **mute**: the same thing
//! in both, posts of someone left out of one's feeds.
//!
//! **Follows** (`sys_profiles_conn_subscriptions`) and **friendships**
//! (`sys_profiles_conn_friends`: a row each way once accepted, one while
//! asked) are the same here; a friendship is one row for the two. None is
//! brought between two profiles of whom one blocks the other in una-rs
//! (`blocked`).
//!
//! # Following UNA, until someone here decides otherwise
//!
//! These rows have no ids, so what the importer wrote is remembered apart:
//! a row of `import_ids` per pair (who, and on what), under the kind's
//! name, keyed by the legacy ids of the two, with the UNA row that the mark
//! was written from and the time it was written with (`written`: the
//! source's code, the row's id, its date). una-rs stamps a mark with the
//! moment someone makes or changes it, and the importer with UNA's date, so
//! a mark is still the importer's exactly while its time is the remembered
//! one. A mark an earlier version wrote from a row without a date has the
//! moment of that import: it is taken up when it says what UNA's row does,
//! and remembered with the time it holds. Then:
//!
//! - a mark that is still the importer's follows UNA: a changed reaction
//!   changes, and it is removed when UNA's row is gone;
//! - a mark someone changed or removed here stays as they left it, on
//!   every kind of run, and so does one they made here: it was never the
//!   importer's (`changed_in_una_rs`);
//! - a mark on something deleted here isn't brought (`deleted_in_una_rs`).
//!
//! A write says what it expects to find (the time that was read, or no
//! row), so a mark someone makes or changes while a batch is under way is
//! theirs and isn't written over. And UNA still has a row when a row with
//! that id is there *with the date and the member that were written*: an
//! older MySQL gives the ids of deleted rows out again after a restart.
//!
//! That costs a row of about 170 bytes with its two index entries for each
//! mark, about what the mark itself takes; the rows can be deleted once
//! UNA is switched off (`docs/upgrade.md`). They are read and written a
//! batch at a time, by their keys, and never held in memory.
//!
//! Reactions, votes, favorites, follows and friendships are read once, by
//! the id of UNA's row, and what UNA no longer has of them is looked for
//! on a full run. Bans and mutes are read whole on every run, and what UNA
//! lifted is lifted on every run (see `ties`).
//!
//! Nothing here announces anything: no notification, no email. An item's
//! counters are made equal to its rows in the transaction that writes a
//! batch's marks, so a run that stops leaves none behind.

use std::collections::{HashMap, HashSet};

use sqlx::mysql::MySqlRow;
use sqlx::{PgConnection, PgPool};
use una_content::html::sanitize;
use una_core::Id;

use crate::map::{self, Entity};
use crate::source::{clip, int, missing, text};
use crate::{BATCH, Import, content};

/// Records read at once when looking for what UNA no longer has.
const SWEEP: i64 = 5_000;
/// Ids asked of UNA in one query.
const ASKED: usize = 500;
const MICROS: i64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Reaction,
    Vote,
    Favorite,
    Ban,
    Mute,
    Follow,
    Friend,
    FriendRequest,
    /// An answer to an event: UNA's fan of it, `going`.
    Rsvp,
}

const KINDS: [Kind; 9] = [
    Kind::Reaction,
    Kind::Vote,
    Kind::Favorite,
    Kind::Ban,
    Kind::Mute,
    Kind::Follow,
    Kind::Friend,
    Kind::FriendRequest,
    Kind::Rsvp,
];

impl Kind {
    /// Its name in the report, and the `import_ids` entity its records
    /// are under.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Reaction => "reaction",
            Self::Vote => "vote",
            Self::Favorite => "favorite",
            Self::Ban => "group_ban",
            Self::Mute => "mute",
            Self::Follow => "follow",
            Self::Friend => "friend",
            Self::FriendRequest => "friend_request",
            Self::Rsvp => "event_rsvp",
        }
    }

    /// Whether it is a mark on content, whose counters are recounted.
    const fn on_content(self) -> bool {
        matches!(self, Self::Reaction | Self::Vote | Self::Favorite)
    }

    /// Whether it is on an item: none is brought onto one deleted here.
    const fn on_item(self) -> bool {
        self.on_content() || matches!(self, Self::Rsvp)
    }

    /// Whether its tables are read whole on every run (see `ties`).
    const fn read_whole(self) -> bool {
        matches!(self, Self::Ban | Self::Mute | Self::Rsvp)
    }

    /// Whether it ties two profiles that a block between them forbids.
    const fn between_people(self) -> bool {
        matches!(self, Self::Follow | Self::Friend | Self::FriendRequest)
    }

    /// Why a row is left out when another row of UNA's is the pair's.
    const fn spare(self) -> &'static str {
        match self {
            // A friendship is a row each way in UNA and one here.
            Self::Friend => "other_side",
            _ => "one_per_member",
        }
    }
}

/// What a source's rows are about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum On {
    /// An item of a module, by its id.
    Item(Entity),
    /// A timeline event: a timeline post, or the event of a module's item.
    Event,
    /// A comment, by its `sys_cmts_ids` id.
    Comment,
    /// A profile: the first party of a connection.
    Profile,
}

/// What a source's rows say besides who and what.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    Like,
    Reaction,
    Score,
    /// Whether UNA's fan is one (`mutual`): an event's member, or someone
    /// asking to be.
    Fan,
    Nothing,
}

/// A UNA table of marks.
#[derive(Debug)]
struct Source {
    /// What its rows are remembered by: never given to another table.
    code: i64,
    kind: Kind,
    table: &'static str,
    on: On,
    says: Says,
}

const fn source(code: i64, kind: Kind, table: &'static str, on: On, says: Says) -> Source {
    Source {
        code,
        kind,
        table,
        on,
        says,
    }
}

/// Every table read, in the order they are: of a kind, the sources whose
/// marks stand before the others' come first.
#[rustfmt::skip]
const SOURCES: [Source; 43] = [
    source(1, Kind::Reaction, "bx_posts_reactions_track", On::Item(Entity::Post), Says::Reaction),
    source(2, Kind::Reaction, "bx_forum_reactions_track", On::Item(Entity::Discussion), Says::Reaction),
    source(3, Kind::Reaction, "bx_photos_reactions_track", On::Item(Entity::Photo), Says::Reaction),
    source(4, Kind::Reaction, "bx_videos_reactions_track", On::Item(Entity::Video), Says::Reaction),
    source(5, Kind::Reaction, "bx_files_reactions_track", On::Item(Entity::File), Says::Reaction),
    source(6, Kind::Reaction, "bx_albums_reactions_track", On::Item(Entity::Album), Says::Reaction),
    source(7, Kind::Reaction, "bx_timeline_reactions_track", On::Event, Says::Reaction),
    source(8, Kind::Reaction, "sys_cmts_reactions_track", On::Comment, Says::Reaction),
    source(9, Kind::Reaction, "bx_events_reactions_track", On::Item(Entity::Event), Says::Reaction),
    source(11, Kind::Reaction, "bx_posts_votes_track", On::Item(Entity::Post), Says::Like),
    source(12, Kind::Reaction, "bx_forum_votes_track", On::Item(Entity::Discussion), Says::Like),
    source(13, Kind::Reaction, "bx_photos_votes_track", On::Item(Entity::Photo), Says::Like),
    source(14, Kind::Reaction, "bx_videos_votes_track", On::Item(Entity::Video), Says::Like),
    source(15, Kind::Reaction, "bx_files_votes_track", On::Item(Entity::File), Says::Like),
    source(16, Kind::Reaction, "bx_albums_votes_track", On::Item(Entity::Album), Says::Like),
    source(17, Kind::Reaction, "bx_albums_votes_media_track", On::Item(Entity::AlbumMedia), Says::Like),
    source(18, Kind::Reaction, "bx_timeline_votes_track", On::Event, Says::Like),
    source(19, Kind::Reaction, "sys_cmts_votes_track", On::Comment, Says::Like),
    source(20, Kind::Reaction, "bx_events_votes_track", On::Item(Entity::Event), Says::Like),
    source(21, Kind::Vote, "bx_posts_scores_track", On::Item(Entity::Post), Says::Score),
    source(22, Kind::Vote, "bx_forum_scores_track", On::Item(Entity::Discussion), Says::Score),
    source(23, Kind::Vote, "bx_photos_scores_track", On::Item(Entity::Photo), Says::Score),
    source(24, Kind::Vote, "bx_videos_scores_track", On::Item(Entity::Video), Says::Score),
    source(25, Kind::Vote, "bx_files_scores_track", On::Item(Entity::File), Says::Score),
    source(26, Kind::Vote, "bx_albums_scores_track", On::Item(Entity::Album), Says::Score),
    source(27, Kind::Vote, "bx_albums_scores_media_track", On::Item(Entity::AlbumMedia), Says::Score),
    source(28, Kind::Vote, "bx_timeline_scores_track", On::Event, Says::Score),
    source(29, Kind::Vote, "sys_cmts_scores_track", On::Comment, Says::Score),
    source(30, Kind::Vote, "bx_events_scores_track", On::Item(Entity::Event), Says::Score),
    source(31, Kind::Favorite, "bx_posts_favorites_track", On::Item(Entity::Post), Says::Nothing),
    source(32, Kind::Favorite, "bx_forum_favorites_track", On::Item(Entity::Discussion), Says::Nothing),
    source(33, Kind::Favorite, "bx_photos_favorites_track", On::Item(Entity::Photo), Says::Nothing),
    source(34, Kind::Favorite, "bx_videos_favorites_track", On::Item(Entity::Video), Says::Nothing),
    source(35, Kind::Favorite, "bx_files_favorites_track", On::Item(Entity::File), Says::Nothing),
    source(36, Kind::Favorite, "bx_albums_favorites_track", On::Item(Entity::Album), Says::Nothing),
    source(37, Kind::Favorite, "bx_albums_favorites_media_track", On::Item(Entity::AlbumMedia), Says::Nothing),
    source(38, Kind::Favorite, "bx_events_favorites_track", On::Item(Entity::Event), Says::Nothing),
    source(41, Kind::Ban, "sys_profiles_conn_bans", On::Profile, Says::Nothing),
    // 42 was the bans of persons, as blocks: not brought any more.
    source(43, Kind::Mute, "bx_timeline_mute", On::Profile, Says::Nothing),
    source(51, Kind::Follow, "sys_profiles_conn_subscriptions", On::Profile, Says::Nothing),
    source(52, Kind::Friend, "sys_profiles_conn_friends", On::Profile, Says::Nothing),
    source(53, Kind::FriendRequest, "sys_profiles_conn_friends", On::Profile, Says::Nothing),
    // The member's side of a fan of an event: the row whose content is the
    // event's profile.
    source(61, Kind::Rsvp, "bx_events_fans", On::Item(Entity::Event), Says::Fan),
];

impl Source {
    /// Which of two marks of one member on one thing stands: a reaction
    /// before a like.
    const fn rank(&self) -> u8 {
        match self.says {
            Says::Reaction => 1,
            _ => 0,
        }
    }

    /// The columns every row is read by, and where from, ending in an
    /// open `WHERE`. The names are this file's.
    fn rows(&self) -> (String, String) {
        let table = self.table;
        let says = match self.says {
            Says::Reaction => ", t.reaction AS said",
            Says::Score => ", t.type AS said",
            Says::Fan => ", t.mutual AS said",
            Says::Like | Says::Nothing => "",
        };
        match (self.on, self.kind) {
            // A fan is of the event's profile; the event is its data row.
            (On::Item(_), Kind::Rsvp) => (
                format!("t.id, p.content_id AS object_id, t.initiator AS author_id, t.added AS date{says}"),
                format!("{table} t JOIN sys_profiles p ON p.id = t.content AND p.type = 'bx_events' WHERE 1 = 1"),
            ),
            (On::Item(_) | On::Event, _) => (
                format!("t.id, t.object_id, t.author_id, t.date{says}"),
                format!("{table} t WHERE 1 = 1"),
            ),
            (On::Comment, _) => (
                format!("t.id, t.object_id, t.author_id, t.date{says}, i.system_id, i.cmt_id"),
                format!("{table} t LEFT JOIN sys_cmts_ids i ON i.id = t.object_id WHERE 1 = 1"),
            ),
            // Whose ban it is: a group's, or a row that does nothing.
            (On::Profile, Kind::Ban) => (
                "t.id, t.initiator AS object_id, t.content AS author_id, t.added AS date, p.type AS said"
                    .to_owned(),
                format!("{table} t LEFT JOIN sys_profiles p ON p.id = t.initiator WHERE 1 = 1"),
            ),
            (On::Profile, kind) => {
                // A friendship is a row each way, both mutual; a request
                // is one row that isn't.
                let which = match kind {
                    Kind::Friend => "t.mutual <> 0",
                    Kind::FriendRequest => "t.mutual = 0",
                    _ => "1 = 1",
                };
                (
                    "t.id, t.initiator AS object_id, t.content AS author_id, t.added AS date".to_owned(),
                    format!("{table} t WHERE {which}"),
                )
            }
        }
    }

    /// Its rows after `id`, a batch of them; the values are bound.
    fn select(&self) -> String {
        let (columns, from) = self.rows();
        format!("SELECT {columns} FROM {from} AND t.id > ? ORDER BY t.id LIMIT ?")
    }

    /// Its rows of `n` ids.
    fn among(&self, n: usize) -> String {
        let (columns, from) = self.rows();
        format!(
            "SELECT {columns} FROM {from} AND t.id IN ({})",
            vec!["?"; n].join(", ")
        )
    }

    /// How many rows it has.
    fn count(&self) -> String {
        format!("SELECT COUNT(*) FROM {}", self.rows().1)
    }
}

/// The sources of a kind, in the order they are read.
fn sources(kind: Kind) -> impl Iterator<Item = &'static Source> {
    SOURCES.iter().filter(move |s| s.kind == kind)
}

fn source_of(code: i64) -> Option<&'static Source> {
    SOURCES.iter().find(|s| s.code == code)
}

/// What the importer remembers of a mark it wrote: the UNA row it was
/// written from, that row's date as the importer reads it (seconds), and
/// the time the mark held when it was remembered (microseconds). The two
/// times are one but for a mark an earlier version wrote from a row
/// without a date, which it stamped with the moment of the import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Written {
    source: i64,
    track: i64,
    at: i64,
    stamp: i64,
}

impl Written {
    /// A mark written from a row, with the row's date.
    const fn of(source: i64, track: i64, at: i64) -> Self {
        Self {
            source,
            track,
            at,
            stamp: at * MICROS,
        }
    }

    fn read(written: Option<&serde_json::Value>) -> Option<Self> {
        let parts = written?.as_array()?;
        let at = parts.get(2)?.as_i64()?;
        Some(Self {
            source: parts.first()?.as_i64()?,
            track: parts.get(1)?.as_i64()?,
            at,
            stamp: parts
                .get(3)
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(at * MICROS),
        })
    }

    fn json(self) -> String {
        format!(
            "[{},{},{},{}]",
            self.source, self.track, self.at, self.stamp
        )
    }
}

/// A mark as una-rs holds it: what it says, and its time in microseconds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    says: String,
    at: i64,
}

/// What to do with a UNA row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Write the mark and remember it.
    Write,
    /// The mark is there as UNA has it and isn't remembered (an earlier
    /// version brought it): remember it.
    Adopt,
    /// It is there as it was written.
    Same,
    /// It was written from this row and someone changed or removed it
    /// here: theirs now.
    Theirs,
    Skip(&'static str),
}

/// A UNA row, for `decide`.
#[derive(Debug, Clone, Copy)]
struct Seen<'a> {
    source: i64,
    rank: u8,
    track: i64,
    says: &'a str,
    at: i64,
    /// Whether UNA's row has a date of its own.
    dated: bool,
    /// Why this row gives way when another of UNA's is the pair's.
    spare: &'static str,
}

impl Seen<'_> {
    /// Whether the mark una-rs holds is this row's as an earlier version
    /// wrote it: what it says, with UNA's date. A row without a date was
    /// written with the moment of that import, which nothing here knows:
    /// the same thing held is taken for it.
    fn written_as(&self, held: &Held) -> bool {
        held.says == self.says && (held.at == self.at * MICROS || !self.dated)
    }
}

/// What a UNA row of a mark does to the mark una-rs holds for its pair.
/// `remembered` is what the importer wrote for the pair with the rank of
/// the source it came from, and `lost` says UNA no longer has that row.
fn decide(
    seen: Seen<'_>,
    remembered: Option<(Written, u8)>,
    lost: bool,
    held: Option<&Held>,
) -> Step {
    let Some((written, rank)) = remembered else {
        return match held {
            None => Step::Write,
            Some(held) if seen.written_as(held) => Step::Adopt,
            // Their own mark, made here.
            Some(_) => Step::Skip("changed_in_una_rs"),
        };
    };
    // Still the importer's: the time is the one it was written with.
    let ours = held.is_some_and(|held| held.at == written.stamp);
    // The row it was written from; an id alone may be a later row's.
    if (written.source, written.track, written.at) == (seen.source, seen.track, seen.at) {
        return match held {
            Some(held) if ours && held.says == seen.says => Step::Same,
            Some(_) if ours => Step::Write,
            _ => Step::Theirs,
        };
    }
    // Another row of UNA's for the same pair. The pair is the member's
    // once they changed or removed what was written, whatever UNA has.
    if !ours {
        return Step::Skip("changed_in_una_rs");
    }
    // Else one of the two stands.
    if lost || (seen.rank, seen.at, seen.track) > (rank, written.at, written.track) {
        match held {
            // The mark says what this row does already (the two rows of a
            // friendship): it is this row's from now on, without a write.
            Some(held) if seen.written_as(held) => Step::Adopt,
            _ => Step::Write,
        }
    } else {
        Step::Skip(seen.spare)
    }
}

/// The key a pair is remembered by: what the mark is on (its entity and
/// legacy id) and whose it is. `None` for ids too large to share a key,
/// which UNA's 32-bit ids aren't in practice.
fn key(entity: Entity, on: i64, by: i64) -> Option<i64> {
    const LIMIT: i64 = 1 << 28;
    let entity = Entity::ALL.iter().position(|e| *e == entity)? as i64;
    ((0..LIMIT).contains(&on) && (0..LIMIT).contains(&by) && entity < 128)
        .then_some(entity << 56 | on << 28 | by)
}

/// The legacy id of the profile in a key (the second of the pair).
const fn key_by(key: i64) -> i64 {
    key & ((1 << 28) - 1)
}

/// The legacy id of what a key's mark is on (the first of the pair).
const fn key_on(key: i64) -> i64 {
    (key >> 28) & ((1 << 28) - 1)
}

/// A UNA row that can be a mark here.
#[derive(Debug)]
struct Mark {
    track: i64,
    key: i64,
    /// What it is on, or the first party of a connection.
    on: Id,
    /// Whose it is, or the second party.
    by: Id,
    says: String,
    at: i64,
    /// Whether UNA's row has a date of its own.
    dated: bool,
}

/// UNA's comment systems: which entity's comments a `sys_cmts_ids` row is
/// one of, and the system of each table.
#[derive(Debug, Default)]
pub(crate) struct CommentSystems {
    by_id: HashMap<i64, Entity>,
    by_table: HashMap<&'static str, i64>,
    /// `sys_cmts_ids` has a comment's moderation state.
    pub(crate) moderated: bool,
}

/// The comment tables the importer reads, with their entities.
pub(crate) const COMMENTS: [(Entity, &str); 9] = [
    (Entity::PostComment, "bx_posts_cmts"),
    (Entity::ForumComment, "bx_forum_cmts"),
    (Entity::PhotoComment, "bx_photos_cmts"),
    (Entity::VideoComment, "bx_videos_cmts"),
    (Entity::FileComment, "bx_files_cmts"),
    (Entity::AlbumComment, "bx_albums_cmts"),
    (Entity::AlbumMediaComment, "bx_albums_cmts_media"),
    (Entity::FeedComment, "bx_timeline_comments"),
    (Entity::EventComment, "bx_events_cmts"),
];

impl CommentSystems {
    /// The `sys_objects_cmts` id of a comments table.
    pub(crate) fn of_table(&self, table: &str) -> Option<i64> {
        self.by_table.get(table).copied()
    }
}

/// UNA's comment systems, read once. A UNA without the tables has none:
/// its comments come without a moderation state and without marks.
pub(crate) async fn comment_systems(import: &mut Import<'_>) -> anyhow::Result<()> {
    if import.comment_systems.is_some() {
        return Ok(());
    }
    let mut systems = CommentSystems::default();
    match sqlx::query("SELECT ID, `Table` FROM sys_objects_cmts")
        .fetch_all(&import.source)
        .await
    {
        Ok(rows) => {
            for row in &rows {
                let table = text(row, "Table");
                if let Some((entity, table)) = COMMENTS.iter().find(|(_, t)| *t == table) {
                    systems.by_id.insert(int(row, "ID"), *entity);
                    systems.by_table.insert(table, int(row, "ID"));
                }
            }
        }
        Err(e) if missing(&e) => {}
        Err(e) => return Err(e.into()),
    }
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT CAST(column_name AS CHAR) FROM information_schema.columns
         WHERE table_schema = DATABASE() AND table_name = 'sys_cmts_ids'",
    )
    .fetch_all(&import.source)
    .await?;
    let has = |name: &str| columns.iter().any(|c| c.eq_ignore_ascii_case(name));
    systems.moderated = has("status_admin") && has("system_id") && has("cmt_id");
    import.comment_systems = Some(systems);
    Ok(())
}

/// What a timeline event is, as far as marks and comments on it go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    /// An item una-rs can hold, by entity and legacy id.
    Of(Entity, i64),
    /// A repost: an activity here, which holds nothing.
    Repost,
    /// An event of something else, or none.
    Other,
}

/// What the timeline events `ids` are. A timeline post is its event; the
/// event of a module's item is that item, as UNA shows the item's own
/// comments and marks under it.
pub(crate) async fn events(
    import: &Import<'_>,
    ids: &[i64],
) -> anyhow::Result<HashMap<i64, Event>> {
    let mut found = HashMap::new();
    let mut unknown: HashSet<i64> = HashSet::new();
    for id in ids {
        if import.id(Entity::FeedPost, *id).is_some() {
            found.insert(*id, Event::Of(Entity::FeedPost, *id));
        } else {
            unknown.insert(*id);
        }
    }
    let unknown: Vec<i64> = unknown.into_iter().collect();
    for chunk in unknown.chunks(ASKED) {
        let sql = format!(
            "SELECT id, type, action, object_id FROM bx_timeline_events WHERE id IN ({})",
            vec!["?"; chunk.len()].join(", ")
        );
        // Only placeholders are interpolated; the ids are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for id in chunk {
            query = query.bind(id);
        }
        for row in query.fetch_all(&import.source).await? {
            let entity = match (text(&row, "type").as_str(), text(&row, "action").as_str()) {
                ("bx_posts", "added") => Some(Entity::Post),
                ("bx_forum", "added") => Some(Entity::Discussion),
                ("bx_photos", "added") => Some(Entity::Photo),
                ("bx_videos", "added") => Some(Entity::Video),
                ("bx_files", "added") => Some(Entity::File),
                ("bx_albums", "added") => Some(Entity::Album),
                ("bx_events", "added") => Some(Entity::Event),
                ("timeline_common_post", _) => Some(Entity::FeedPost),
                ("timeline_common_repost", _) => {
                    found.insert(int(&row, "id"), Event::Repost);
                    continue;
                }
                _ => None,
            };
            let event = match entity {
                // A timeline post that wasn't imported is no item's.
                Some(Entity::FeedPost) | None => Event::Other,
                Some(entity) => Event::Of(entity, int(&row, "object_id")),
            };
            found.insert(int(&row, "id"), event);
        }
    }
    Ok(found)
}

/// What a batch of a source's rows is on, row by row: the entity and
/// legacy id, or why there is none.
async fn targets(
    import: &mut Import<'_>,
    on: On,
    rows: &[MySqlRow],
) -> anyhow::Result<Vec<Result<(Entity, i64), &'static str>>> {
    Ok(match on {
        On::Item(entity) => rows
            .iter()
            .map(|r| Ok((entity, int(r, "object_id"))))
            .collect(),
        On::Profile => rows
            .iter()
            .map(|r| Ok((Entity::Profile, int(r, "object_id"))))
            .collect(),
        On::Event => {
            let ids: Vec<i64> = rows.iter().map(|r| int(r, "object_id")).collect();
            let events = events(import, &ids).await?;
            ids.iter()
                .map(|id| match events.get(id) {
                    Some(Event::Of(entity, legacy)) => Ok((*entity, *legacy)),
                    Some(Event::Repost) => Err("on_a_repost"),
                    Some(Event::Other) | None => Err("no_target"),
                })
                .collect()
        }
        On::Comment => {
            comment_systems(import).await?;
            let systems = import.comment_systems.as_ref();
            rows.iter()
                .map(|r| {
                    systems
                        .and_then(|s| s.by_id.get(&int(r, "system_id")))
                        .map(|entity| (*entity, int(r, "cmt_id")))
                        .ok_or("no_target")
                })
                .collect()
        }
    })
}

/// A source's row as a mark, or why it can't be one.
fn mark(
    import: &mut Import<'_>,
    source: &Source,
    row: &MySqlRow,
    target: Result<(Entity, i64), &'static str>,
) -> Result<Mark, &'static str> {
    let (entity, mut legacy) = target?;
    let connection = source.on == On::Profile;
    // A ban is a context's: a group's comes, and so would a job's, which
    // una-rs has no module for. A person's or an organization's does
    // nothing in UNA.
    if source.kind == Kind::Ban {
        ban_context(row)?;
    }
    // UNA's events are profiles, and items here: following one, or a tie
    // with one, has nothing to be.
    if connection
        && (import.event_profiles.contains_key(&legacy)
            || import.event_profiles.contains_key(&int(row, "author_id")))
    {
        return Err("event_profile");
    }
    let Some(mut on) = import.id(entity, legacy) else {
        return Err(if connection {
            "no_profile"
        } else {
            "no_target"
        });
    };
    let mut author = int(row, "author_id");
    let Some(mut by) = import.id(Entity::Profile, author) else {
        return Err(if connection {
            "no_profile"
        } else {
            "no_author"
        });
    };
    if connection && on == by {
        return Err("self");
    }
    match source.kind {
        // A group shuts a person or an organization out.
        Kind::Ban
            if !import.groups.contains_key(&legacy) || import.groups.contains_key(&author) =>
        {
            return Err("not_between_members");
        }
        // Nobody mutes a group, and a group mutes nobody.
        Kind::Mute
            if import.groups.contains_key(&legacy) || import.groups.contains_key(&author) =>
        {
            return Err("not_between_members");
        }
        // One row for the two, the smaller id first.
        Kind::Friend if on > by => {
            std::mem::swap(&mut on, &mut by);
            std::mem::swap(&mut legacy, &mut author);
        }
        _ => {}
    }
    let says = says(import, source, row)?;
    let key = key(entity, legacy, author).ok_or("id_out_of_range")?;
    // A row without a date is given the second its item was made in: the
    // same on every run.
    let date = int(row, "date");
    let at = if date > 0 {
        date
    } else {
        on.timestamp_ms() / 1000
    };
    Ok(Mark {
        track: int(row, "id"),
        key,
        on,
        by,
        says,
        at,
        dated: date > 0,
    })
}

fn ban_context(row: &MySqlRow) -> Result<(), &'static str> {
    match text(row, "said").as_str() {
        "bx_groups" => {}
        // The first party's profile is gone.
        "" => return Err("no_profile"),
        "bx_persons" | "bx_organizations" => return Err("not_enforced_in_una"),
        _ => return Err("not_imported_module"),
    }
    Ok(())
}

/// What a source's row says: a reaction, a score, an answer.
fn says(import: &mut Import<'_>, source: &Source, row: &MySqlRow) -> Result<String, &'static str> {
    Ok(match source.says {
        Says::Like => "like".to_owned(),
        Says::Nothing => String::new(),
        Says::Reaction => {
            let name = text(row, "said");
            let kind = map::reaction(&name);
            if kind == "like" && name != "like" {
                import.report.note(source.kind.name(), "unknown_made_like");
            }
            kind.to_owned()
        }
        Says::Score => match text(row, "said").as_str() {
            "up" => "1".to_owned(),
            "down" => "-1".to_owned(),
            _ => return Err("unknown_value"),
        },
        // A fan is going; one who asked to be and wasn't let in yet, where
        // the event asks to approve its members, isn't.
        Says::Fan if int(row, "said") == 0 => return Err("pending_in_una"),
        Says::Fan => "going".to_owned(),
    })
}

/// The marks una-rs holds for pairs, by pair.
async fn held(
    pool: &PgPool,
    kind: Kind,
    pairs: &[(Id, Id)],
) -> anyhow::Result<HashMap<(Id, Id), Held>> {
    if pairs.is_empty() {
        return Ok(HashMap::new());
    }
    let on: Vec<i64> = pairs.iter().map(|p| p.0.get()).collect();
    let by: Vec<i64> = pairs.iter().map(|p| p.1.get()).collect();
    macro_rules! rows {
        ($sql:literal) => {
            sqlx::query!($sql, &on, &by)
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| {
                    let held = Held {
                        says: r.says,
                        at: r.at,
                    };
                    ((Id::from_raw(r.a), Id::from_raw(r.b)), held)
                })
                .collect()
        };
    }
    Ok(match kind {
        Kind::Reaction => rows!(
            r#"SELECT m.target_id AS a, m.profile_id AS b, m.kind AS says,
                      (EXTRACT(EPOCH FROM m.created_at) * 1000000)::bigint AS "at!"
               FROM reactions m JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 ON m.target_id = u.a AND m.profile_id = u.b"#
        ),
        Kind::Vote => rows!(
            r#"SELECT m.target_id AS a, m.profile_id AS b, m.value::text AS "says!",
                      (EXTRACT(EPOCH FROM m.created_at) * 1000000)::bigint AS "at!"
               FROM votes m JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 ON m.target_id = u.a AND m.profile_id = u.b"#
        ),
        Kind::Favorite => rows!(
            r#"SELECT m.content_id AS a, m.profile_id AS b, '' AS "says!",
                      (EXTRACT(EPOCH FROM m.created_at) * 1000000)::bigint AS "at!"
               FROM favorites m JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 ON m.content_id = u.a AND m.profile_id = u.b"#
        ),
        Kind::Ban => rows!(
            r#"SELECT m.group_id AS a, m.profile_id AS b, '' AS "says!",
                      (EXTRACT(EPOCH FROM m.updated_at) * 1000000)::bigint AS "at!"
               FROM group_members m JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 ON m.group_id = u.a AND m.profile_id = u.b
               WHERE m.status = 'banned'"#
        ),
        Kind::Mute => rows!(
            r#"SELECT m.muter_id AS a, m.muted_id AS b, '' AS "says!",
                      (EXTRACT(EPOCH FROM m.created_at) * 1000000)::bigint AS "at!"
               FROM mutes m JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 ON m.muter_id = u.a AND m.muted_id = u.b"#
        ),
        Kind::Follow => rows!(
            r#"SELECT m.follower_id AS a, m.followee_id AS b, '' AS "says!",
                      (EXTRACT(EPOCH FROM m.created_at) * 1000000)::bigint AS "at!"
               FROM follows m JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 ON m.follower_id = u.a AND m.followee_id = u.b"#
        ),
        Kind::Friend => rows!(
            r#"SELECT m.a_id AS a, m.b_id AS b, '' AS "says!",
                      (EXTRACT(EPOCH FROM m.created_at) * 1000000)::bigint AS "at!"
               FROM friendships m JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 ON m.a_id = u.a AND m.b_id = u.b"#
        ),
        Kind::FriendRequest => rows!(
            r#"SELECT m.from_id AS a, m.to_id AS b, '' AS "says!",
                      (EXTRACT(EPOCH FROM m.created_at) * 1000000)::bigint AS "at!"
               FROM friend_requests m JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 ON m.from_id = u.a AND m.to_id = u.b"#
        ),
        // Changing an answer here keeps the time it was first given, and
        // UNA has no `maybe`: a `maybe` is the member's, so it is read a
        // microsecond off whatever time it has, which no record holds.
        Kind::Rsvp => rows!(
            r#"SELECT m.event_id AS a, m.profile_id AS b, m.status::text AS "says!",
                      ((EXTRACT(EPOCH FROM m.created_at) * 1000000)::bigint
                       + CASE WHEN m.status = 'going' THEN 0 ELSE 1 END) AS "at!"
               FROM event_attendees m JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 ON m.event_id = u.a AND m.profile_id = u.b"#
        ),
    })
}

/// A mark to write: what it says, UNA's time, and the time of the row it
/// replaces as that was read (microseconds), `None` when there was none.
#[derive(Debug, Clone)]
struct Writing {
    says: String,
    at: i64,
    was: Option<i64>,
}

/// The marks of one write, column by column.
struct Columns {
    on: Vec<i64>,
    by: Vec<i64>,
    says: Vec<String>,
    at: Vec<i64>,
    was: Vec<Option<i64>>,
}

/// Runs one kind's write of `Columns`; answers the pairs written.
macro_rules! written {
    ($conn:expr, $c:expr, $sql:literal) => {
        Ok(sqlx::query!(
            $sql,
            &$c.on,
            &$c.by,
            &$c.says,
            &$c.at,
            &$c.was as &[Option<i64>]
        )
        .fetch_all(&mut *$conn)
        .await?
        .into_iter()
        .map(|r| (Id::from_raw(r.a), Id::from_raw(r.b)))
        .collect::<HashSet<(Id, Id)>>())
    };
}

/// Writes marks, each with UNA's time: new ones, and the importer's own
/// that UNA changed. Each write says what it expects to find, the row it
/// read or no row, and writes nothing over anything else: a mark someone
/// made or changed meanwhile is theirs. A pair whose item or profile is
/// gone from una-rs is left out too. Returns the pairs written.
async fn write(
    conn: &mut PgConnection,
    kind: Kind,
    marks: &HashMap<(Id, Id), Writing>,
) -> anyhow::Result<HashSet<(Id, Id)>> {
    if marks.is_empty() {
        return Ok(HashSet::new());
    }
    let on: Vec<i64> = marks.keys().map(|p| p.0.get()).collect();
    let by: Vec<i64> = marks.keys().map(|p| p.1.get()).collect();
    let says: Vec<String> = marks.values().map(|m| m.says.clone()).collect();
    let at: Vec<i64> = marks.values().map(|m| m.at).collect();
    let was: Vec<Option<i64>> = marks.values().map(|m| m.was).collect();
    let columns = Columns {
        on,
        by,
        says,
        at,
        was,
    };
    let done = match kind {
        Kind::Reaction => write_reactions(conn, &columns).await?,
        Kind::Vote => write_votes(conn, &columns).await?,
        Kind::Favorite => write_favorites(conn, &columns).await?,
        Kind::Ban => write_bans(conn, &columns).await?,
        Kind::Mute => write_mutes(conn, &columns).await?,
        Kind::Follow => write_follows(conn, &columns).await?,
        Kind::Friend => write_friends(conn, &columns).await?,
        Kind::FriendRequest => write_friend_requests(conn, &columns).await?,
        Kind::Rsvp => write_rsvps(conn, &columns).await?,
    };
    let on: Vec<i64> = done.iter().map(|p| p.0.get()).collect();
    let by: Vec<i64> = done.iter().map(|p| p.1.get()).collect();
    match kind {
        // The group's items leave the home feed of who it banned, as they
        // do when a group bans someone here (the timeline's `member_left`),
        // without the event: nobody is told.
        Kind::Ban if !done.is_empty() => {
            sqlx::query!(
                "DELETE FROM feed_inbox f USING UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 WHERE f.profile_id = u.b AND f.context_id = u.a AND f.reason = 'context'",
                &on,
                &by,
            )
            .execute(conn)
            .await?;
        }
        // Friends have no request between them.
        Kind::Friend if !done.is_empty() => {
            sqlx::query!(
                "DELETE FROM friend_requests f USING UNNEST($1::bigint[], $2::bigint[]) AS u (a, b)
                 WHERE (f.from_id = u.a AND f.to_id = u.b) OR (f.from_id = u.b AND f.to_id = u.a)",
                &on,
                &by,
            )
            .execute(conn)
            .await?;
        }
        _ => {}
    }
    Ok(done)
}

async fn write_reactions(
    conn: &mut PgConnection,
    c: &Columns,
) -> anyhow::Result<HashSet<(Id, Id)>> {
    written!(
        conn,
        c,
        r#"WITH u AS (SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[])
                                 AS u (a, b, says, at, was)),
               changed AS (
                   UPDATE reactions m SET kind = u.says, created_at = to_timestamp(u.at) FROM u
                   WHERE m.target_id = u.a AND m.profile_id = u.b
                     AND m.created_at = 'epoch'::timestamptz + u.was * interval '1 microsecond'
                   RETURNING m.target_id AS a, m.profile_id AS b),
               added AS (
                   INSERT INTO reactions (target_id, profile_id, kind, created_at)
                   SELECT u.a, u.b, u.says, to_timestamp(u.at)
                   FROM u JOIN content c ON c.id = u.a JOIN profiles p ON p.id = u.b
                   WHERE u.was IS NULL
                   ON CONFLICT (target_id, profile_id) DO NOTHING
                   RETURNING target_id AS a, profile_id AS b)
               SELECT a AS "a!", b AS "b!" FROM changed UNION ALL SELECT a, b FROM added"#
    )
}

async fn write_votes(conn: &mut PgConnection, c: &Columns) -> anyhow::Result<HashSet<(Id, Id)>> {
    written!(
        conn,
        c,
        r#"WITH u AS (SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[])
                                 AS u (a, b, says, at, was)),
               changed AS (
                   UPDATE votes m SET value = u.says::smallint, created_at = to_timestamp(u.at) FROM u
                   WHERE m.target_id = u.a AND m.profile_id = u.b
                     AND m.created_at = 'epoch'::timestamptz + u.was * interval '1 microsecond'
                   RETURNING m.target_id AS a, m.profile_id AS b),
               added AS (
                   INSERT INTO votes (target_id, profile_id, value, created_at)
                   SELECT u.a, u.b, u.says::smallint, to_timestamp(u.at)
                   FROM u JOIN content c ON c.id = u.a JOIN profiles p ON p.id = u.b
                   WHERE u.was IS NULL
                   ON CONFLICT (target_id, profile_id) DO NOTHING
                   RETURNING target_id AS a, profile_id AS b)
               SELECT a AS "a!", b AS "b!" FROM changed UNION ALL SELECT a, b FROM added"#
    )
}

async fn write_favorites(
    conn: &mut PgConnection,
    c: &Columns,
) -> anyhow::Result<HashSet<(Id, Id)>> {
    written!(
        conn,
        c,
        r#"WITH u AS (SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[])
                                 AS u (a, b, says, at, was)),
               changed AS (
                   UPDATE favorites m SET created_at = to_timestamp(u.at) FROM u
                   WHERE m.content_id = u.a AND m.profile_id = u.b
                     AND m.created_at = 'epoch'::timestamptz + u.was * interval '1 microsecond'
                   RETURNING m.content_id AS a, m.profile_id AS b),
               added AS (
                   INSERT INTO favorites (content_id, profile_id, created_at)
                   SELECT u.a, u.b, to_timestamp(u.at)
                   FROM u JOIN content c ON c.id = u.a JOIN profiles p ON p.id = u.b
                   WHERE u.was IS NULL
                   ON CONFLICT (profile_id, content_id) DO NOTHING
                   RETURNING content_id AS a, profile_id AS b)
               SELECT a AS "a!", b AS "b!" FROM changed UNION ALL SELECT a, b FROM added"#
    )
}

/// Whatever the profile was in the group, a member or someone
/// asking to be, it is banned now; an owner isn't, and a ban placed
/// here meanwhile is left. A ban without a role may be lifted by
/// any of the group's moderators.
async fn write_bans(conn: &mut PgConnection, c: &Columns) -> anyhow::Result<HashSet<(Id, Id)>> {
    written!(
        conn,
        c,
        r#"WITH u AS (SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[])
                                 AS u (a, b, says, at, was)),
               changed AS (
                   UPDATE group_members m SET updated_at = to_timestamp(u.at) FROM u
                   WHERE m.group_id = u.a AND m.profile_id = u.b AND m.status = 'banned'
                     AND m.updated_at = 'epoch'::timestamptz + u.was * interval '1 microsecond'
                   RETURNING m.group_id AS a, m.profile_id AS b),
               added AS (
                   INSERT INTO group_members (group_id, profile_id, role, status, created_at, updated_at)
                   SELECT u.a, u.b, 'member', 'banned', to_timestamp(u.at), to_timestamp(u.at)
                   FROM u JOIN groups g ON g.id = u.a JOIN profiles p ON p.id = u.b
                   WHERE u.was IS NULL
                   ON CONFLICT (group_id, profile_id) DO UPDATE
                       SET role = 'member', status = 'banned', banned_by_role = NULL, joined_at = NULL,
                           invited_by = NULL, updated_at = EXCLUDED.updated_at
                       WHERE group_members.role <> 'owner' AND group_members.status <> 'banned'
                   RETURNING group_id AS a, profile_id AS b)
               SELECT a AS "a!", b AS "b!" FROM changed UNION ALL SELECT a, b FROM added"#
    )
}

async fn write_mutes(conn: &mut PgConnection, c: &Columns) -> anyhow::Result<HashSet<(Id, Id)>> {
    written!(
        conn,
        c,
        r#"WITH u AS (SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[])
                                 AS u (a, b, says, at, was)),
               changed AS (
                   UPDATE mutes m SET created_at = to_timestamp(u.at) FROM u
                   WHERE m.muter_id = u.a AND m.muted_id = u.b
                     AND m.created_at = 'epoch'::timestamptz + u.was * interval '1 microsecond'
                   RETURNING m.muter_id AS a, m.muted_id AS b),
               added AS (
                   INSERT INTO mutes (muter_id, muted_id, created_at)
                   SELECT u.a, u.b, to_timestamp(u.at)
                   FROM u JOIN profiles p ON p.id = u.a JOIN profiles q ON q.id = u.b
                   WHERE u.was IS NULL
                   ON CONFLICT (muter_id, muted_id) DO NOTHING
                   RETURNING muter_id AS a, muted_id AS b)
               SELECT a AS "a!", b AS "b!" FROM changed UNION ALL SELECT a, b FROM added"#
    )
}

async fn write_follows(conn: &mut PgConnection, c: &Columns) -> anyhow::Result<HashSet<(Id, Id)>> {
    written!(
        conn,
        c,
        r#"WITH u AS (SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[])
                                 AS u (a, b, says, at, was)),
               changed AS (
                   UPDATE follows m SET created_at = to_timestamp(u.at) FROM u
                   WHERE m.follower_id = u.a AND m.followee_id = u.b
                     AND m.created_at = 'epoch'::timestamptz + u.was * interval '1 microsecond'
                   RETURNING m.follower_id AS a, m.followee_id AS b),
               added AS (
                   INSERT INTO follows (follower_id, followee_id, created_at)
                   SELECT u.a, u.b, to_timestamp(u.at)
                   FROM u JOIN profiles p ON p.id = u.a JOIN profiles q ON q.id = u.b
                   WHERE u.was IS NULL
                   ON CONFLICT (follower_id, followee_id) DO NOTHING
                   RETURNING follower_id AS a, followee_id AS b)
               SELECT a AS "a!", b AS "b!" FROM changed UNION ALL SELECT a, b FROM added"#
    )
}

async fn write_friends(conn: &mut PgConnection, c: &Columns) -> anyhow::Result<HashSet<(Id, Id)>> {
    written!(
        conn,
        c,
        r#"WITH u AS (SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[])
                                 AS u (a, b, says, at, was)),
               changed AS (
                   UPDATE friendships m SET created_at = to_timestamp(u.at) FROM u
                   WHERE m.a_id = u.a AND m.b_id = u.b
                     AND m.created_at = 'epoch'::timestamptz + u.was * interval '1 microsecond'
                   RETURNING m.a_id AS a, m.b_id AS b),
               added AS (
                   INSERT INTO friendships (a_id, b_id, created_at)
                   SELECT u.a, u.b, to_timestamp(u.at)
                   FROM u JOIN profiles p ON p.id = u.a JOIN profiles q ON q.id = u.b
                   WHERE u.was IS NULL
                   ON CONFLICT (a_id, b_id) DO NOTHING
                   RETURNING a_id AS a, b_id AS b)
               SELECT a AS "a!", b AS "b!" FROM changed UNION ALL SELECT a, b FROM added"#
    )
}

/// No request between two who are friends here.
async fn write_friend_requests(
    conn: &mut PgConnection,
    c: &Columns,
) -> anyhow::Result<HashSet<(Id, Id)>> {
    written!(
        conn,
        c,
        r#"WITH u AS (SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[])
                                 AS u (a, b, says, at, was)),
               changed AS (
                   UPDATE friend_requests m SET created_at = to_timestamp(u.at) FROM u
                   WHERE m.from_id = u.a AND m.to_id = u.b
                     AND m.created_at = 'epoch'::timestamptz + u.was * interval '1 microsecond'
                   RETURNING m.from_id AS a, m.to_id AS b),
               added AS (
                   INSERT INTO friend_requests (from_id, to_id, created_at)
                   SELECT u.a, u.b, to_timestamp(u.at)
                   FROM u JOIN profiles p ON p.id = u.a JOIN profiles q ON q.id = u.b
                   WHERE u.was IS NULL
                     AND NOT EXISTS (SELECT 1 FROM friendships f
                                     WHERE f.a_id = LEAST(u.a, u.b) AND f.b_id = GREATEST(u.a, u.b))
                   ON CONFLICT (from_id, to_id) DO NOTHING
                   RETURNING from_id AS a, to_id AS b)
               SELECT a AS "a!", b AS "b!" FROM changed UNION ALL SELECT a, b FROM added"#
    )
}

/// An answer is `going`, as UNA's fans are; the event's count
/// follows the rows (`events_attendees_counted`).
async fn write_rsvps(conn: &mut PgConnection, c: &Columns) -> anyhow::Result<HashSet<(Id, Id)>> {
    written!(
        conn,
        c,
        r#"WITH u AS (SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[])
                                 AS u (a, b, says, at, was)),
               changed AS (
                   UPDATE event_attendees m SET created_at = to_timestamp(u.at) FROM u
                   WHERE m.event_id = u.a AND m.profile_id = u.b AND m.status = 'going'
                     AND m.created_at = 'epoch'::timestamptz + u.was * interval '1 microsecond'
                   RETURNING m.event_id AS a, m.profile_id AS b),
               added AS (
                   INSERT INTO event_attendees (event_id, profile_id, status, created_at)
                   SELECT u.a, u.b, 'going', to_timestamp(u.at)
                   FROM u JOIN events e ON e.id = u.a JOIN profiles p ON p.id = u.b
                   WHERE u.was IS NULL
                   ON CONFLICT (event_id, profile_id) DO NOTHING
                   RETURNING event_id AS a, profile_id AS b)
               SELECT a AS "a!", b AS "b!" FROM changed UNION ALL SELECT a, b FROM added"#
    )
}

/// Removes marks that still hold the time they were remembered with
/// (microseconds); returns how many went.
async fn remove(
    conn: &mut PgConnection,
    kind: Kind,
    marks: &[(Id, Id, i64)],
) -> anyhow::Result<u64> {
    if marks.is_empty() {
        return Ok(0);
    }
    let on: Vec<i64> = marks.iter().map(|m| m.0.get()).collect();
    let by: Vec<i64> = marks.iter().map(|m| m.1.get()).collect();
    let at: Vec<i64> = marks.iter().map(|m| m.2).collect();
    macro_rules! delete {
        ($sql:literal) => {
            sqlx::query!($sql, &on, &by, &at)
                .execute(conn)
                .await?
                .rows_affected()
        };
    }
    Ok(match kind {
        Kind::Reaction => delete!(
            "DELETE FROM reactions m USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (a, b, at)
             WHERE m.target_id = u.a AND m.profile_id = u.b AND m.created_at = 'epoch'::timestamptz + u.at * interval '1 microsecond'"
        ),
        Kind::Vote => delete!(
            "DELETE FROM votes m USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (a, b, at)
             WHERE m.target_id = u.a AND m.profile_id = u.b AND m.created_at = 'epoch'::timestamptz + u.at * interval '1 microsecond'"
        ),
        Kind::Favorite => delete!(
            "DELETE FROM favorites m USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (a, b, at)
             WHERE m.content_id = u.a AND m.profile_id = u.b AND m.created_at = 'epoch'::timestamptz + u.at * interval '1 microsecond'"
        ),
        Kind::Ban => delete!(
            "DELETE FROM group_members m USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (a, b, at)
             WHERE m.group_id = u.a AND m.profile_id = u.b AND m.status = 'banned'
               AND m.updated_at = 'epoch'::timestamptz + u.at * interval '1 microsecond'"
        ),
        Kind::Mute => delete!(
            "DELETE FROM mutes m USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (a, b, at)
             WHERE m.muter_id = u.a AND m.muted_id = u.b AND m.created_at = 'epoch'::timestamptz + u.at * interval '1 microsecond'"
        ),
        Kind::Follow => delete!(
            "DELETE FROM follows m USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (a, b, at)
             WHERE m.follower_id = u.a AND m.followee_id = u.b AND m.created_at = 'epoch'::timestamptz + u.at * interval '1 microsecond'"
        ),
        Kind::Friend => delete!(
            "DELETE FROM friendships m USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (a, b, at)
             WHERE m.a_id = u.a AND m.b_id = u.b AND m.created_at = 'epoch'::timestamptz + u.at * interval '1 microsecond'"
        ),
        Kind::FriendRequest => delete!(
            "DELETE FROM friend_requests m USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (a, b, at)
             WHERE m.from_id = u.a AND m.to_id = u.b AND m.created_at = 'epoch'::timestamptz + u.at * interval '1 microsecond'"
        ),
        Kind::Rsvp => delete!(
            "DELETE FROM event_attendees m USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (a, b, at)
             WHERE m.event_id = u.a AND m.profile_id = u.b AND m.status = 'going'
               AND m.created_at = 'epoch'::timestamptz + u.at * interval '1 microsecond'"
        ),
    })
}

/// An item's counters made equal to its rows after marks of a kind were
/// written or removed, in the same transaction.
async fn recount(conn: &mut PgConnection, kind: Kind, on: &[i64]) -> anyhow::Result<()> {
    if !kind.on_content() || on.is_empty() {
        return Ok(());
    }
    content::recount_stats(&mut *conn, on).await?;
    if kind == Kind::Reaction {
        content::recount_reactions(conn, on).await?;
    }
    Ok(())
}

/// What is remembered of pairs, by key, and whether this run wrote it.
async fn remembered(
    import: &Import<'_>,
    kind: Kind,
    keys: &[i64],
) -> anyhow::Result<HashMap<i64, (Written, bool)>> {
    Ok(sqlx::query!(
        r#"SELECT legacy_id, written, imported_at >= $3 AS "fresh!" FROM import_ids
           WHERE entity = $1 AND legacy_id = ANY($2)"#,
        kind.name(),
        keys,
        import.began,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .filter_map(|r| Some((r.legacy_id, (Written::read(r.written.as_ref())?, r.fresh))))
    .collect())
}

/// Remembers what was written of pairs, in the transaction that writes
/// the marks.
async fn remember(
    conn: &mut PgConnection,
    kind: Kind,
    records: &HashMap<i64, (Id, Written)>,
) -> anyhow::Result<()> {
    if records.is_empty() {
        return Ok(());
    }
    let keys: Vec<i64> = records.keys().copied().collect();
    let ids: Vec<i64> = records.values().map(|r| r.0.get()).collect();
    let written: Vec<String> = records.values().map(|r| r.1.json()).collect();
    sqlx::query!(
        "INSERT INTO import_ids (entity, legacy_id, id, written)
         SELECT $1, u.key, u.id, u.written::jsonb
         FROM UNNEST($2::bigint[], $3::bigint[], $4::text[]) AS u (key, id, written)
         ON CONFLICT (entity, legacy_id) DO UPDATE
             SET id = EXCLUDED.id, written = EXCLUDED.written, imported_at = now()",
        kind.name(),
        &keys,
        &ids,
        &written,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// A row of a source as UNA has it now: the two parties and the date.
#[derive(Debug, Clone, Copy)]
struct There {
    object: i64,
    author: i64,
    date: i64,
}

/// The rows a source has of `tracks`, by id. `None` when the table isn't
/// there: nothing is known, and nothing is taken for gone.
async fn there(
    import: &Import<'_>,
    source: &Source,
    tracks: &[i64],
) -> anyhow::Result<Option<HashMap<i64, There>>> {
    let mut found = HashMap::new();
    for chunk in tracks.chunks(ASKED) {
        // The names are this file's; only placeholders are interpolated.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(source.among(chunk.len())));
        for track in chunk {
            query = query.bind(track);
        }
        match query.fetch_all(&import.source).await {
            Ok(rows) => found.extend(rows.iter().map(|r| {
                let row = There {
                    object: int(r, "object_id"),
                    author: int(r, "author_id"),
                    date: int(r, "date"),
                };
                (int(r, "id"), row)
            })),
            Err(e) if missing(&e) => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(Some(found))
}

/// Whether UNA still has the row a mark was written from: a row with that
/// id, of the same member and the same date. The id alone doesn't say so:
/// MySQL before 8.0 and MariaDB before 10.2.4 give the highest ids out
/// again after a restart, to whatever is written next.
fn still_there(source: &Source, row: Option<&There>, key: i64, written: Written) -> bool {
    let Some(row) = row else {
        return false;
    };
    let by = key_by(key);
    let member = match source.kind {
        // Either party's row is the friendship's.
        Kind::Friend => {
            (row.author == by && row.object == key_on(key))
                || (row.object == by && row.author == key_on(key))
        }
        _ => row.author == by,
    };
    // A row without a date was written with its item's.
    member && (row.date <= 0 || row.date == written.at)
}

/// Of the remembered rows `asked` (the key each is remembered by, and
/// what was written), those UNA no longer has, as (source, row id).
async fn lost(
    import: &Import<'_>,
    asked: &[(i64, Written)],
) -> anyhow::Result<HashSet<(i64, i64)>> {
    let mut by_source: HashMap<i64, Vec<i64>> = HashMap::new();
    for (_, written) in asked {
        by_source
            .entry(written.source)
            .or_default()
            .push(written.track);
    }
    let mut gone = HashSet::new();
    for (code, tracks) in by_source {
        // A source this version doesn't read any more is left alone.
        let Some(source) = source_of(code) else {
            continue;
        };
        let Some(rows) = there(import, source, &tracks).await? else {
            continue;
        };
        gone.extend(
            asked
                .iter()
                .filter(|(key, w)| {
                    w.source == code && !still_there(source, rows.get(&w.track), *key, *w)
                })
                .map(|(_, w)| (code, w.track)),
        );
    }
    Ok(gone)
}

/// What became of a row of a batch.
#[derive(Debug, Clone, Copy)]
enum Outcome {
    Imported,
    /// Brought before and changed here since: kept, and said.
    Kept,
    /// To be written: counted once the write says it was.
    Written,
    Skipped(&'static str),
}

/// A batch of a source's rows.
async fn batch(import: &mut Import<'_>, source: &Source, rows: &[MySqlRow]) -> anyhow::Result<()> {
    let pool = import.state.db().rw();
    let kind = source.kind;
    let name = kind.name();
    let targets = targets(import, source.on, rows).await?;
    let mut marks: Vec<Mark> = Vec::new();
    for (row, target) in rows.iter().zip(targets) {
        import.report.counts(name).read += 1;
        match mark(import, source, row, target) {
            Ok(mark) => marks.push(mark),
            Err(reason) => import.report.skip(name, reason),
        }
    }
    if marks.is_empty() {
        return Ok(());
    }
    let mut known = known(import, source, &marks).await?;
    let mut decided = Decided {
        outcomes: Vec::with_capacity(marks.len()),
        ..Decided::default()
    };
    for (index, mark) in marks.iter().enumerate() {
        let outcome = decide_mark(import, source, &mut known, &mut decided, index, mark);
        decided.outcomes.push(outcome);
    }
    if !decided.writes.is_empty() || !decided.records_new.is_empty() {
        write_batch(pool, kind, &marks, &mut decided).await?;
    }
    for outcome in decided.outcomes {
        match outcome {
            Outcome::Imported | Outcome::Written => import.report.counts(name).imported += 1,
            Outcome::Kept => {
                import.report.counts(name).imported += 1;
                import.report.note(name, "changed_in_una_rs");
            }
            Outcome::Skipped(reason) => import.report.skip(name, reason),
        }
    }
    Ok(())
}

/// What a batch reads before it decides about its marks.
struct Known {
    deleted: HashSet<Id>,
    /// The marks' profiles deleted here.
    left: HashSet<Id>,
    blocked: HashSet<(Id, Id)>,
    records: HashMap<i64, (Written, bool)>,
    gone: HashSet<(i64, i64)>,
    /// The marks as they were read, which a write expects to find, and as
    /// this batch makes them.
    read: HashMap<(Id, Id), Held>,
    here: HashMap<(Id, Id), Held>,
}

impl Known {
    /// Whether a mark is one that a deleted profile's deletion takes: what
    /// it marked, and its ties both ways. A mute is the muter's alone
    /// (`on`): others' of the profile stay.
    fn taken_with_a_profile(&self, kind: Kind, mark: &Mark) -> bool {
        self.left.contains(&mark.on) || (kind != Kind::Mute && self.left.contains(&mark.by))
    }
}

/// What a batch decided about its marks, and what it is to write.
#[derive(Default)]
struct Decided {
    outcomes: Vec<Outcome>,
    /// The row of this batch that a pair's mark is from, and the one its
    /// write is from.
    owner: HashMap<(Id, Id), usize>,
    writer: HashMap<(Id, Id), usize>,
    writes: HashMap<(Id, Id), Writing>,
    records_new: HashMap<i64, (Id, Written)>,
}

async fn known(import: &Import<'_>, source: &Source, marks: &[Mark]) -> anyhow::Result<Known> {
    let pool = import.state.db().rw();
    let kind = source.kind;
    // Marks on what someone deleted here aren't brought.
    let deleted: HashSet<Id> = if kind.on_item() {
        let on: Vec<i64> = marks.iter().map(|m| m.on.get()).collect();
        content::gone(import, &on).await?
    } else {
        HashSet::new()
    };
    let mut people: Vec<i64> = marks
        .iter()
        .flat_map(|m| [m.on.get(), m.by.get()])
        .collect();
    people.sort_unstable();
    people.dedup();
    let left = crate::people::gone(pool, &people).await?;
    // Nor is a tie between two of whom one blocks the other here.
    let mut blocked: HashSet<(Id, Id)> = HashSet::new();
    if kind.between_people() {
        for row in sqlx::query!(
            r#"SELECT blocker_id AS "a: Id", blocked_id AS "b: Id" FROM blocks
               WHERE blocker_id = ANY($1) AND blocked_id = ANY($1)"#,
            &people,
        )
        .fetch_all(pool)
        .await?
        {
            blocked.insert((row.a, row.b));
            blocked.insert((row.b, row.a));
        }
    }
    let keys: Vec<i64> = marks.iter().map(|m| m.key).collect();
    let pairs: Vec<(Id, Id)> = marks.iter().map(|m| (m.on, m.by)).collect();
    let records = remembered(import, kind, &keys).await?;
    // The marks as they were read, which a write expects to find, and as
    // this batch makes them.
    let read = held(pool, kind, &pairs).await?;
    let here = read.clone();
    // A mark gives way to a remembered one only while UNA has the row
    // that one came from. A full run has forgotten the others already.
    let mut gone: HashSet<(i64, i64)> = HashSet::new();
    if !import.full && !kind.read_whole() {
        let asked: Vec<(i64, Written)> = marks
            .iter()
            .filter_map(|m| {
                let (written, _) = records.get(&m.key)?;
                ((written.source, written.track) != (source.code, m.track))
                    .then_some((m.key, *written))
            })
            .collect();
        gone = lost(import, &asked).await?;
    }
    Ok(Known {
        deleted,
        left,
        blocked,
        records,
        gone,
        read,
        here,
    })
}

fn decide_mark(
    import: &mut Import<'_>,
    source: &Source,
    known: &mut Known,
    decided: &mut Decided,
    index: usize,
    mark: &Mark,
) -> Outcome {
    let kind = source.kind;
    let name = kind.name();
    let pair = (mark.on, mark.by);
    if known.deleted.contains(&mark.on) {
        return Outcome::Skipped("deleted_in_una_rs");
    }
    if known.blocked.contains(&pair) {
        return Outcome::Skipped("blocked");
    }
    let remembered = known.records.get(&mark.key).copied();
    let seen = Seen {
        source: source.code,
        rank: source.rank(),
        track: mark.track,
        says: &mark.says,
        at: mark.at,
        dated: mark.dated,
        spare: kind.spare(),
    };
    let step = decide(
        seen,
        remembered.map(|(w, _)| (w, source_of(w.source).map_or(0, Source::rank))),
        remembered.is_some_and(|(w, _)| known.gone.contains(&(w.source, w.track))),
        known.here.get(&pair),
    );
    // A profile deleted here marks nothing more, and nobody ties
    // themselves to it.
    if step == Step::Write && known.taken_with_a_profile(kind, mark) {
        return Outcome::Skipped("deleted_in_una_rs");
    }
    let mut now = Written::of(source.code, mark.track, mark.at);
    if matches!(step, Step::Write | Step::Adopt) {
        // It takes the place of another row of UNA's that this run
        // brought: that one is the member's mark left out. One an
        // earlier run brought was counted then.
        if let Some(earlier) = decided.owner.insert(pair, index) {
            if let Some(outcome) = decided.outcomes.get_mut(earlier) {
                *outcome = Outcome::Skipped(kind.spare());
            }
        } else if let Some((w, fresh)) = remembered
            && fresh
            && (w.source, w.track, w.at) != (now.source, now.track, now.at)
            && !known.gone.contains(&(w.source, w.track))
        {
            let counts = import.report.counts(name);
            counts.imported = counts.imported.saturating_sub(1);
            import.report.skip(name, kind.spare());
        }
    }
    match step {
        Step::Write => {
            decided.writer.insert(pair, index);
            let writing = Writing {
                says: mark.says.clone(),
                at: mark.at,
                was: known.read.get(&pair).map(|held| held.at),
            };
            decided.writes.insert(pair, writing);
            known.here.insert(
                pair,
                Held {
                    says: mark.says.clone(),
                    at: mark.at * MICROS,
                },
            );
            known.records.insert(mark.key, (now, true));
            decided.records_new.insert(mark.key, (mark.on, now));
            Outcome::Written
        }
        Step::Adopt => {
            // The time it holds, which may be another than UNA's.
            if let Some(held) = known.here.get(&pair) {
                now.stamp = held.at;
            }
            known.records.insert(mark.key, (now, true));
            decided.records_new.insert(mark.key, (mark.on, now));
            Outcome::Imported
        }
        Step::Same => Outcome::Imported,
        Step::Theirs => Outcome::Kept,
        Step::Skip(reason) => Outcome::Skipped(reason),
    }
}

async fn write_batch(
    pool: &PgPool,
    kind: Kind,
    marks: &[Mark],
    decided: &mut Decided,
) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    let done = write(&mut tx, kind, &decided.writes).await?;
    // A pair whose write found something else than was read is the
    // member's: nothing is remembered of it.
    for (pair, index) in &decided.writer {
        if !done.contains(pair)
            && let (Some(outcome), Some(mark)) =
                (decided.outcomes.get_mut(*index), marks.get(*index))
        {
            *outcome = Outcome::Skipped("changed_in_una_rs");
            decided.records_new.remove(&mark.key);
        }
    }
    remember(&mut tx, kind, &decided.records_new).await?;
    let on: Vec<i64> = done.iter().map(|pair| pair.0.get()).collect();
    recount(&mut tx, kind, &on).await?;
    tx.commit().await?;
    Ok(())
}

/// Reads a source's rows: those after the last one read, or all of them
/// on a full run and of a kind that is read whole. A UNA without the
/// table, or with an older one that lacks a column, has no such marks.
async fn pass(import: &mut Import<'_>, source: &Source) -> anyhow::Result<()> {
    let key = format!("{}:{}", source.kind.name(), source.table);
    let whole = source.kind.read_whole();
    let mut after = if whole { 0 } else { import.mark(&key).await? };
    let sql = source.select();
    loop {
        let rows = match sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(after)
            .bind(BATCH)
            .fetch_all(&import.source)
            .await
        {
            Ok(rows) => rows,
            Err(e) if missing(&e) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        batch(import, source, &rows).await?;
        after = last;
        // These are the largest tables there are: a run that stops goes
        // on from the last batch it finished.
        if !whole {
            import.set_mark(&key, after).await?;
        }
    }
    Ok(())
}

/// Goes through what is remembered of a kind and takes back the marks
/// whose UNA rows are gone, where they are still as they were written. A
/// mark someone changed or removed here stays theirs, and stays
/// remembered, so that nothing UNA does later to the pair touches it.
async fn sweep(import: &mut Import<'_>, kind: Kind) -> anyhow::Result<()> {
    let pool = import.state.db().rw();
    let name = kind.name();
    let mut after = i64::MIN;
    loop {
        let rows = sqlx::query!(
            "SELECT legacy_id, id, written FROM import_ids
             WHERE entity = $1 AND legacy_id > $2 ORDER BY legacy_id LIMIT $3",
            name,
            after,
            SWEEP,
        )
        .fetch_all(pool)
        .await?;
        let Some(last) = rows.last().map(|r| r.legacy_id) else {
            break;
        };
        after = last;
        let records: Vec<(i64, Id, Written)> = rows
            .iter()
            .filter_map(|r| {
                let written = Written::read(r.written.as_ref())?;
                Some((r.legacy_id, Id::from_raw(r.id), written))
            })
            .collect();
        let asked: Vec<(i64, Written)> = records.iter().map(|(key, _, w)| (*key, *w)).collect();
        let gone = lost(import, &asked).await?;
        let lost: Vec<(i64, Id, Option<Id>, Written)> = records
            .into_iter()
            .filter(|(_, _, w)| gone.contains(&(w.source, w.track)))
            .map(|(key, on, w)| (key, on, import.id(Entity::Profile, key_by(key)), w))
            .collect();
        if lost.is_empty() {
            continue;
        }
        let pairs: Vec<(Id, Id)> = lost
            .iter()
            .filter_map(|(_, on, by, _)| Some((*on, (*by)?)))
            .collect();
        let here = held(pool, kind, &pairs).await?;
        let mut taken: Vec<(Id, Id, i64)> = Vec::new();
        let mut forgotten: Vec<i64> = Vec::new();
        for (key, on, by, written) in &lost {
            match by {
                // The profile is no longer the importer's: nothing to follow.
                None => forgotten.push(*key),
                Some(by) => {
                    if here
                        .get(&(*on, *by))
                        .is_some_and(|held| held.at == written.stamp)
                    {
                        taken.push((*on, *by, written.stamp));
                        forgotten.push(*key);
                    }
                }
            }
        }
        if forgotten.is_empty() {
            continue;
        }
        let mut tx = pool.begin().await?;
        let removed = remove(&mut tx, kind, &taken).await?;
        sqlx::query!(
            "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
            name,
            &forgotten,
        )
        .execute(&mut *tx)
        .await?;
        let on: Vec<i64> = taken.iter().map(|t| t.0.get()).collect();
        recount(&mut tx, kind, &on).await?;
        tx.commit().await?;
        import.report.counts(name).removed += removed;
    }
    Ok(())
}

/// Bans and mutes. Their tables are read whole on every run, and what UNA
/// no longer has of them is taken back on every run: a ban placed in UNA
/// holds here after the next run of any kind, one lifted there is lifted
/// here, and a ban of someone a later run imports arrives with them.
///
/// That is a read of every row of `sys_profiles_conn_bans` and
/// `bx_timeline_mute` each run, a batch at a time: a row per ban a group
/// placed and per member someone muted, which a site counts in the
/// thousands where it counts reactions in the millions. A row that is
/// there as it was written costs no write.
pub(crate) async fn ties(import: &mut Import<'_>) -> anyhow::Result<()> {
    for kind in [Kind::Ban, Kind::Mute] {
        sweep(import, kind).await?;
        for source in sources(kind) {
            pass(import, source).await?;
        }
    }
    Ok(())
}

/// Follows, friendships and requests to be friends: read once, by the id
/// of UNA's row; what UNA no longer has is taken back on a full run, where
/// it is still as the importer wrote it. A follow made or ended here, and
/// a friendship, stay as they were left.
pub(crate) async fn graph(import: &mut Import<'_>) -> anyhow::Result<()> {
    for kind in [Kind::Follow, Kind::Friend, Kind::FriendRequest] {
        if import.full {
            sweep(import, kind).await?;
        }
        for source in sources(kind) {
            pass(import, source).await?;
        }
    }
    Ok(())
}

/// Answers to events: UNA's fans of them, read whole on every run as bans
/// are, so that one who joins or leaves an event in UNA, or whom it lets
/// in, is followed on the next run of any kind, where the answer is still
/// as the importer wrote it.
pub(crate) async fn rsvps(import: &mut Import<'_>) -> anyhow::Result<()> {
    sweep(import, Kind::Rsvp).await?;
    for source in sources(Kind::Rsvp) {
        pass(import, source).await?;
    }
    Ok(())
}

/// Reactions and likes, votes and favorites, on items and on comments.
pub(crate) async fn content(import: &mut Import<'_>) -> anyhow::Result<()> {
    for kind in [Kind::Reaction, Kind::Vote, Kind::Favorite] {
        if import.full {
            sweep(import, kind).await?;
        }
        for source in sources(kind) {
            pass(import, source).await?;
        }
    }
    Ok(())
}

/// A UNA table of reports.
struct Reports {
    /// Its part of `Entity::Report`'s ids, and of its legacy keys.
    part: u8,
    table: &'static str,
    on: On,
}

const REPORT_PARTS: u8 = 16;
const REPORTS: [Reports; 10] = [
    Reports {
        part: 0,
        table: "bx_posts_reports_track",
        on: On::Item(Entity::Post),
    },
    Reports {
        part: 1,
        table: "bx_forum_reports_track",
        on: On::Item(Entity::Discussion),
    },
    Reports {
        part: 2,
        table: "bx_photos_reports_track",
        on: On::Item(Entity::Photo),
    },
    Reports {
        part: 3,
        table: "bx_videos_reports_track",
        on: On::Item(Entity::Video),
    },
    Reports {
        part: 4,
        table: "bx_files_reports_track",
        on: On::Item(Entity::File),
    },
    Reports {
        part: 5,
        table: "bx_albums_reports_track",
        on: On::Item(Entity::Album),
    },
    Reports {
        part: 6,
        table: "bx_albums_reports_media_track",
        on: On::Item(Entity::AlbumMedia),
    },
    Reports {
        part: 7,
        table: "bx_timeline_reports_track",
        on: On::Event,
    },
    Reports {
        part: 8,
        table: "sys_cmts_reports_track",
        on: On::Comment,
    },
    Reports {
        part: 9,
        table: "bx_events_reports_track",
        on: On::Item(Entity::Event),
    },
];

impl Reports {
    /// The legacy key of one of its rows, apart from the other tables'.
    fn keyed(&self, track: i64) -> i64 {
        i64::from(self.part) * 10_000_000_000 + track
    }
}

/// UNA's report types as una-rs's reasons.
fn reason(kind: &str) -> &'static str {
    match kind {
        "spam" => "spam",
        "scam" | "fraud" => "illegal",
        "nude" => "sexual",
        _ => "other",
    }
}

/// Open reports: the ones UNA's moderators hadn't dealt with (status new
/// or in process). They come once, into the moderators' list, with no
/// notice to anyone; one a moderator here has dealt with stays dealt
/// with, and a full run takes back the open ones UNA has closed or lost.
pub(crate) async fn reports(import: &mut Import<'_>) -> anyhow::Result<()> {
    let pool = import.state.db().rw();
    for reports in &REPORTS {
        let key = format!("report:{}", reports.table);
        let mut after = import.mark(&key).await?;
        let from = match reports.on {
            On::Comment => format!(
                "t.id, t.object_id, t.author_id, t.date, t.type, t.text, t.status, i.system_id, i.cmt_id
                 FROM {} t LEFT JOIN sys_cmts_ids i ON i.id = t.object_id",
                reports.table
            ),
            _ => format!(
                "t.id, t.object_id, t.author_id, t.date, t.type, t.text, t.status FROM {} t",
                reports.table
            ),
        };
        // The names are this file's; the values are bound.
        let sql = format!("SELECT {from} WHERE t.id > ? ORDER BY t.id LIMIT ?");
        let mut there = true;
        loop {
            let rows = match sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(after)
                .bind(BATCH)
                .fetch_all(&import.source)
                .await
            {
                Ok(rows) => rows,
                Err(e) if missing(&e) => {
                    there = false;
                    break;
                }
                Err(e) => return Err(e.into()),
            };
            let Some(last) = rows.last().map(|r| int(r, "id")) else {
                break;
            };
            let targets = targets(import, reports.on, &rows).await?;
            let on: Vec<i64> = targets
                .iter()
                .filter_map(|t| t.ok().and_then(|(e, l)| import.id(e, l)))
                .map(Id::get)
                .collect();
            let by: Vec<i64> = rows
                .iter()
                .filter_map(|r| import.id(Entity::Profile, int(r, "author_id")))
                .map(Id::get)
                .collect();
            let gone = Gone {
                items: content::gone(import, &on).await?,
                reporters: crate::people::gone(pool, &by).await?,
            };
            let mut tx = pool.begin().await?;
            for (row, target) in rows.iter().zip(targets) {
                report(import, &mut tx, reports, row, target, &gone).await?;
            }
            // What the batch's reports are on is counted with them, those
            // brought before too: a run that stopped after writing them
            // left no counter wrong.
            content::recount_stats(&mut tx, &on).await?;
            tx.commit().await?;
            after = last;
        }
        import.set_mark(&key, after).await?;
        if import.full && there {
            closed_in_una(import, reports).await?;
        }
    }
    Ok(())
}

/// Of what a batch of reports is on and who made them, those deleted here.
struct Gone {
    items: HashSet<Id>,
    reporters: HashSet<Id>,
}

/// One open report of UNA's, brought once.
async fn report(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    reports: &Reports,
    row: &MySqlRow,
    target: Result<(Entity, i64), &'static str>,
    gone: &Gone,
) -> anyhow::Result<()> {
    let name = Entity::Report.name();
    import.report.counts(name).read += 1;
    let track = int(row, "id");
    if int(row, "status") >= 2 {
        import.report.skip(name, "handled_in_una");
        return Ok(());
    }
    let on = match target.map(|(entity, legacy)| import.id(entity, legacy)) {
        Ok(Some(on)) => on,
        Ok(None) => {
            import.report.skip(name, "no_target");
            return Ok(());
        }
        Err(reason) => {
            import.report.skip(name, reason);
            return Ok(());
        }
    };
    let Some(by) = import.id(Entity::Profile, int(row, "author_id")) else {
        import.report.skip(name, "no_author");
        return Ok(());
    };
    if gone.items.contains(&on) {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(());
    }
    let legacy = reports.keyed(track);
    if import.id(Entity::Report, legacy).is_some() {
        // Brought before: as a moderator here has left it.
        import.report.counts(name).imported += 1;
        return Ok(());
    }
    if gone.reporters.contains(&by) {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(());
    }
    let date = int(row, "date");
    let at = if date > 0 {
        date
    } else {
        on.timestamp_ms() / 1000
    };
    let id = Entity::Report.id_of(reports.part, REPORT_PARTS, track, at);
    let note = clip(sanitize(&text(row, "text")).text.trim(), 1_000);
    let inserted = sqlx::query!(
                    "INSERT INTO reports (id, subject_type, target_id, reporter_id, reason, note, created_at)
                     SELECT $1, 'content', c.id, p.id, $4::text::report_reason, $5, to_timestamp($6::bigint)
                     FROM content c, profiles p WHERE c.id = $2 AND p.id = $3
                     ON CONFLICT DO NOTHING RETURNING id",
                    id.get(),
                    on.get(),
                    by.get(),
                    reason(&text(row, "type")),
                    note,
                    at,
                )
                .fetch_optional(&mut *tx)
                .await?;
    if inserted.is_none() {
        // The member has reported it here, or twice in UNA:
        // another report of theirs is on it. Unless the one
        // there is this very one, which a run that stopped
        // wrote before it could remember it.
        let ours = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM reports WHERE id = $1) AS "there!""#,
            id.get(),
        )
        .fetch_one(&mut *tx)
        .await?;
        if !ours {
            import.report.skip(name, "already_reported");
            return Ok(());
        }
    }
    // Remembered with the row, so the two never disagree.
    import
        .remember_in(&mut *tx, Entity::Report, legacy, id)
        .await?;
    import.report.counts(name).imported += 1;
    Ok(())
}

/// On a full run: the imported reports UNA no longer has open are taken
/// back where they are still open here, and forgotten either way.
async fn closed_in_una(import: &mut Import<'_>, reports: &Reports) -> anyhow::Result<()> {
    let range = reports.keyed(0)..reports.keyed(0) + 10_000_000_000;
    let brought: Vec<(i64, Id)> = import
        .legacy_ids(Entity::Report)
        .into_iter()
        .filter(|(legacy, _)| range.contains(legacy))
        .collect();
    if brought.is_empty() {
        return Ok(());
    }
    // The table is this file's.
    let sql = format!(
        "SELECT CAST(id AS SIGNED) FROM {} WHERE status < 2",
        reports.table
    );
    let open: HashSet<i64> = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql))
        .fetch_all(&import.source)
        .await?
        .into_iter()
        .collect();
    let gone: Vec<(i64, Id)> = brought
        .into_iter()
        .filter(|(legacy, _)| !open.contains(&(legacy - range.start)))
        .collect();
    if gone.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = gone.iter().map(|g| g.1.get()).collect();
    // The reports go, are counted out of what they were on and are
    // forgotten in one transaction.
    let mut tx = import.state.db().rw().begin().await?;
    let removed = sqlx::query_scalar!(
        r#"DELETE FROM reports WHERE id = ANY($1) AND status = 'open' RETURNING target_id AS "id!""#,
        &ids,
    )
    .fetch_all(&mut *tx)
    .await?;
    content::recount_stats(&mut tx, &removed).await?;
    let legacy: Vec<i64> = gone.iter().map(|g| g.0).collect();
    import.forget_in(&mut tx, Entity::Report, &legacy).await?;
    tx.commit().await?;
    import.report.counts(Entity::Report.name()).removed += removed.len() as u64;
    Ok(())
}

/// How many rows a source query counts; 0 for a table this UNA lacks.
async fn count(import: &Import<'_>, sql: String) -> anyhow::Result<i64> {
    // `sql` is this crate's.
    match sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql))
        .fetch_one(&import.source)
        .await
    {
        Ok(n) => Ok(n),
        Err(e) if missing(&e) => Ok(0),
        Err(e) => Err(e.into()),
    }
}

/// What UNA has of this kind that una-rs has no place for, by what it is,
/// with the tables that are counted.
const NOT_IMPORTED: [(&str, &[&str]); 16] = [
    (
        "favorite_lists",
        &[
            "bx_posts_favorites_lists",
            "bx_forum_favorites_lists",
            "bx_photos_favorites_lists",
            "bx_videos_favorites_lists",
            "bx_files_favorites_lists",
            "bx_albums_favorites_lists",
            "bx_events_favorites_lists",
        ],
    ),
    // An event comes as its first time; the times it repeats at don't.
    ("event_repeats", &["bx_events_intervals"]),
    ("event_sessions", &["bx_events_sessions"]),
    (
        "event_questionnaires",
        &["bx_events_qnr_questions", "bx_events_qnr_answers"],
    ),
    ("event_tickets", &["bx_events_prices"]),
    ("event_check_ins", &["bx_events_check_in"]),
    ("event_invitations", &["bx_events_invites"]),
    // Fans an event made administrators or moderators: they answer, and
    // the event is its author's to edit.
    ("event_roles", &["bx_events_admins"]),
    ("moderator_notes", &["bx_events_cmts_notes"]),
    // una-rs's messages have no calls. Their reactions are the
    // messenger's emoji (`message_reactions`) and their saves its saved
    // jots (`saved_messages`); the votes of UNA's reaction object on jots,
    // which its messenger doesn't show, aren't brought.
    (
        "message_reaction_votes",
        &["bx_messenger_jots_rvotes_track"],
    ),
    ("calls", &["bx_messenger_jvc_track"]),
    ("comment_pictures", &["sys_cmts_images2entries"]),
    (
        "star_ratings",
        &["bx_photos_svotes_track", "bx_videos_svotes_track"],
    ),
    (
        "marks_on_profiles",
        &[
            "bx_persons_votes_track",
            "bx_persons_reactions_track",
            "bx_persons_scores_track",
            "bx_persons_favorites_track",
            "bx_organizations_votes_track",
            "bx_organizations_reactions_track",
            "bx_organizations_scores_track",
            "bx_organizations_favorites_track",
            "bx_groups_votes_track",
            "bx_groups_reactions_track",
            "bx_groups_scores_track",
            "bx_groups_favorites_track",
        ],
    ),
    (
        "comments_on_profiles",
        &["bx_persons_cmts", "bx_organizations_cmts", "bx_groups_cmts"],
    ),
    ("relations", &["sys_profiles_conn_relations"]),
];

/// The totals of each kind of mark, and the counts of what isn't imported.
pub(crate) async fn totals(import: &mut Import<'_>) -> anyhow::Result<()> {
    for kind in KINDS {
        let mut total = 0;
        for source in sources(kind) {
            total += count(import, source.count()).await?;
        }
        let remembered = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM import_ids WHERE entity = $1"#,
            kind.name(),
        )
        .fetch_one(import.state.db().rw())
        .await?;
        // A site without events has no answers to them, nor a row for them.
        if kind == Kind::Rsvp
            && total == 0
            && remembered == 0
            && !import.report.entities.contains_key(kind.name())
        {
            continue;
        }
        let counts = import.report.counts(kind.name());
        counts.source_total = total;
        counts.imported_total = remembered;
    }
    let mut total = 0;
    for reports in &REPORTS {
        total += count(import, format!("SELECT COUNT(*) FROM {}", reports.table)).await?;
    }
    import.report.counts(Entity::Report.name()).source_total = total;
    for (what, tables) in NOT_IMPORTED {
        let mut total = 0;
        for table in tables {
            total += count(import, format!("SELECT COUNT(*) FROM {table}")).await?;
        }
        if total > 0 {
            import.report.not_imported.insert(what, total as u64);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(source: i64, rank: u8, track: i64, says: &str, at: i64) -> Seen<'_> {
        Seen {
            source,
            rank,
            track,
            says,
            at,
            dated: true,
            spare: "one_per_member",
        }
    }

    fn held(says: &str, at: i64) -> Held {
        Held {
            says: says.to_owned(),
            at,
        }
    }

    const AT: i64 = 1_750_000_000;

    #[test]
    fn a_mark_follows_una_until_someone_changes_it_here() {
        let love = seen(1, 1, 5, "love", AT);
        let written = Written::of(1, 5, AT);
        // New to una-rs.
        assert_eq!(decide(love, None, false, None), Step::Write);
        // There as UNA has it and not remembered: an earlier version's.
        let same = held("love", AT * MICROS);
        assert_eq!(decide(love, None, false, Some(&same)), Step::Adopt);
        // Someone's own mark, made here: never the importer's.
        let own = held("love", AT * MICROS + 1);
        assert_eq!(
            decide(love, None, false, Some(&own)),
            Step::Skip("changed_in_una_rs")
        );
        // As it was written.
        assert_eq!(
            decide(love, Some((written, 1)), false, Some(&same)),
            Step::Same
        );
        // Changed here (una-rs stamps the change), or removed here.
        let changed = held("wow", (AT + 500) * MICROS + 7);
        assert_eq!(
            decide(love, Some((written, 1)), false, Some(&changed)),
            Step::Theirs
        );
        assert_eq!(decide(love, Some((written, 1)), false, None), Step::Theirs);
        // The same kind given again here is theirs too: the time says so.
        let again = held("love", (AT + 500) * MICROS);
        assert_eq!(
            decide(love, Some((written, 1)), false, Some(&again)),
            Step::Theirs
        );
        // A row without a date, which an earlier version wrote with the
        // moment of its import: the same thing held is taken up, whatever
        // its time, and so is nothing else.
        let undated = Seen {
            dated: false,
            ..love
        };
        let imported_then = held("love", (AT + 86_400) * MICROS + 123_456);
        assert_eq!(
            decide(undated, None, false, Some(&imported_then)),
            Step::Adopt
        );
        let other = held("wow", (AT + 86_400) * MICROS + 123_456);
        assert_eq!(
            decide(undated, None, false, Some(&other)),
            Step::Skip("changed_in_una_rs")
        );
        // Remembered with the time it holds, it is the importer's from
        // then on, and goes when someone changes it.
        let taken_up = Written {
            stamp: imported_then.at,
            ..written
        };
        assert_eq!(
            decide(undated, Some((taken_up, 1)), false, Some(&imported_then)),
            Step::Same
        );
        let then_changed = held("love", (AT + 90_000) * MICROS);
        assert_eq!(
            decide(undated, Some((taken_up, 1)), false, Some(&then_changed)),
            Step::Theirs
        );
        // A row with the same id and another date is another row: an id
        // UNA gave out again. It stands as the later one.
        let reused = seen(1, 1, 5, "wow", AT + 60);
        assert_eq!(
            decide(reused, Some((written, 1)), false, Some(&same)),
            Step::Write
        );
    }

    #[test]
    fn one_mark_of_a_member_stands() {
        let like = Written::of(11, 3, AT);
        let liked = held("like", AT * MICROS);
        // A reaction stands before a like, whichever is older.
        let love = seen(1, 1, 9, "love", AT - 100);
        assert_eq!(
            decide(love, Some((like, 0)), false, Some(&liked)),
            Step::Write
        );
        let reaction = Written::of(1, 9, AT - 100);
        let loved = held("love", (AT - 100) * MICROS);
        let a_like = seen(11, 0, 3, "like", AT);
        assert_eq!(
            decide(a_like, Some((reaction, 1)), false, Some(&loved)),
            Step::Skip("one_per_member")
        );
        // Unless UNA no longer has the reaction.
        assert_eq!(
            decide(a_like, Some((reaction, 1)), true, Some(&loved)),
            Step::Write
        );
        // A row that stands and says what the mark says already takes
        // the mark over without a write.
        let same_love = seen(1, 1, 10, "love", AT - 100);
        assert_eq!(
            decide(same_love, Some((reaction, 1)), false, Some(&loved)),
            Step::Adopt
        );
        // Of two reactions the later stands, and reading the earlier one
        // again changes nothing.
        let wow = seen(1, 1, 12, "wow", AT + 50);
        assert_eq!(
            decide(wow, Some((reaction, 1)), false, Some(&loved)),
            Step::Write
        );
        let later = Written::of(1, 12, AT + 50);
        let wowed = held("wow", (AT + 50) * MICROS);
        assert_eq!(
            decide(love, Some((later, 1)), false, Some(&wowed)),
            Step::Skip("one_per_member")
        );
        // A mark changed or removed here is the member's whatever UNA's
        // other rows are: a newer one, an older one, one UNA lost.
        let mine = held("sad", (AT + 900) * MICROS + 3);
        for row in [wow, a_like] {
            for lost in [false, true] {
                assert_eq!(
                    decide(row, Some((reaction, 1)), lost, Some(&mine)),
                    Step::Skip("changed_in_una_rs")
                );
                assert_eq!(
                    decide(row, Some((reaction, 1)), lost, None),
                    Step::Skip("changed_in_una_rs")
                );
            }
        }
    }

    /// UNA still has a row when one with its id, its member and its date
    /// is there: an id alone may be a later row's.
    #[test]
    fn a_row_is_known_by_more_than_its_id() {
        let written = Written::of(41, 7, AT);
        let ban = source_of(41).unwrap();
        let k = key(Entity::Profile, 8, 4).unwrap();
        let row = |object, author, date| There {
            object,
            author,
            date,
        };
        assert!(still_there(ban, Some(&row(8, 4, AT)), k, written));
        assert!(!still_there(ban, None, k, written));
        // The id given to another member's row, or to a later one.
        assert!(!still_there(ban, Some(&row(8, 5, AT)), k, written));
        assert!(!still_there(ban, Some(&row(8, 4, AT + 1)), k, written));
        // A row without a date was written with another.
        assert!(still_there(ban, Some(&row(8, 4, 0)), k, written));
        // A friendship is either party's row.
        let friend = source_of(52).unwrap();
        let k = key(Entity::Profile, 1, 2).unwrap();
        assert!(still_there(friend, Some(&row(1, 2, AT)), k, written));
        assert!(still_there(friend, Some(&row(2, 1, AT)), k, written));
        assert!(!still_there(friend, Some(&row(3, 1, AT)), k, written));
    }

    #[test]
    fn keys_tell_pairs_apart() {
        let a = key(Entity::Post, 5, 7).unwrap();
        assert_ne!(a, key(Entity::Post, 7, 5).unwrap());
        assert_ne!(a, key(Entity::Discussion, 5, 7).unwrap());
        assert_ne!(a, key(Entity::Post, 5, 8).unwrap());
        assert_eq!((key_on(a), key_by(a)), (5, 7));
        assert_eq!(
            key_by(key(Entity::FeedComment, 1, (1 << 28) - 1).unwrap()),
            (1 << 28) - 1
        );
        assert_eq!(key(Entity::Post, 1 << 28, 1), None);
        assert_eq!(key(Entity::Post, 1, -1), None);
        // What is remembered reads back.
        let written = Written::of(7, 123_456, AT);
        let json: serde_json::Value = serde_json::from_str(&written.json()).unwrap();
        assert_eq!(Written::read(Some(&json)), Some(written));
        let stamped = Written {
            stamp: AT * MICROS + 42,
            ..written
        };
        let json: serde_json::Value = serde_json::from_str(&stamped.json()).unwrap();
        assert_eq!(Written::read(Some(&json)), Some(stamped));
        // A record of three parts has the stamp of its date.
        let three: serde_json::Value = serde_json::from_str("[7,123456,1750000000]").unwrap();
        assert_eq!(Written::read(Some(&three)), Some(written));
    }

    #[test]
    fn every_source_has_a_code_of_its_own() {
        let codes: HashSet<i64> = SOURCES.iter().map(|s| s.code).collect();
        assert_eq!(codes.len(), SOURCES.len());
        // Reactions are read before likes: a member's reaction is written
        // once, not a like first.
        let ranks: Vec<u8> = sources(Kind::Reaction).map(Source::rank).collect();
        assert!(ranks.windows(2).all(|w| w[0] >= w[1]), "{ranks:?}");
        // Every kind is read from somewhere.
        for kind in KINDS {
            assert!(sources(kind).next().is_some(), "{kind:?}");
        }
    }
}
