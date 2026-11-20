//! How UNA's values become una-rs values. Pure functions, unit-tested.

use std::collections::BTreeSet;

use una_content::{Audience, ContentState, Moderation};
use una_core::Id;
use una_core::id::IMPORT_NODES;
use una_identity::FieldAudience;

/// What a legacy id belongs to, and where its una-rs ids are.
///
/// # Where imported ids are
///
/// An id is a millisecond, a node and a sequence (`una_core::id`). Imports
/// have the nodes from `IMPORT_NODES` up, 32 of them, and an imported row's
/// millisecond is within the second its UNA row was made in, so a node has
/// 1,000 milliseconds of 4,096 sequences for the rows of one second:
/// 4,096,000 ids.
///
/// A node is shared out in eight **lanes** of 512,000 ids a second. An id
/// made by [`Entity::id`] has the millisecond `legacy % 1000` and the
/// sequence `(legacy + lane) % 4096`; 1,000 and 4,096 are both multiples of
/// 8, so the sequence less the millisecond is the lane, modulo 8, whatever
/// the legacy id: two lanes of a node never make the same id. Within a
/// lane, two rows of one second share an id only when their legacy ids are
/// 512,000 apart (the least common multiple of 1,000 and 4,096).
///
/// The first 31 entities have lane 0 of a node each, in the order they
/// were added, which is the formula they always had: their ids are what
/// they were. `Upload` has all of the last node, shared out differently
/// (see [`Entity::id_in`]), so that node has no lanes. Entities after it
/// take lane 1 of the first node, lane 1 of the second, and so on through
/// the 31 nodes, then lane 2: room for 217 more, each with as many ids a
/// second as the first ones. An entity whose rows come from several UNA
/// tables with overlapping ids shares its lane out among them in parts
/// ([`Entity::id_of`]).
///
/// Ids only have to be unique within the una-rs table they are a key of
/// ([`Entity::table`]), and several entities write to `content` and to
/// `activities`. No two entities share a lane, so no two make the same id,
/// in one table or across them; `no_two_entities_make_the_same_id` checks
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Entity {
    Account,
    Profile,
    PostCategory,
    Post,
    ForumCategory,
    Discussion,
    PostComment,
    ForumComment,
    PostActivity,
    DiscussionActivity,
    FeedPost,
    FeedPostActivity,
    Repost,
    Poll,
    PollOption,
    Invite,
    InviteRequest,
    Photo,
    Video,
    File,
    Album,
    AlbumMedia,
    PhotoComment,
    VideoComment,
    FileComment,
    AlbumComment,
    AlbumMediaComment,
    PhotoActivity,
    VideoActivity,
    FileActivity,
    AlbumActivity,
    /// A file of a profile or an item: a picture, a cover or an attachment
    /// (see `attachments`, whose kinds of file share this entity). The
    /// last node id imports have is its.
    Upload,
    /// A comment on a timeline post (`bx_timeline_comments`).
    FeedComment,
    /// An open report (`*_reports_track`): its tables share the lane in
    /// parts (see `marks`).
    Report,
    /// An event (`bx_events_data`), an item here (see `events`).
    Event,
    /// A comment on an event (`bx_events_cmts`).
    EventComment,
    /// An event's `posted` activity.
    EventActivity,
    /// A talk of UNA's messenger (`bx_messenger_lots`), a conversation
    /// here (see `messages`).
    Talk,
    /// A message of a talk (`bx_messenger_jots`). Its records aren't held
    /// in memory: a site has more of them than of anything else.
    Jot,
    /// A conversation of UNA's conversations module
    /// (`bx_convos_conversations`).
    Convo,
    /// A message of a conversation: its opening text and its replies
    /// (`bx_convos_cmts`), in two parts of the lane. Not held in memory
    /// either.
    ConvoMessage,
    /// A page the site made in UNA's Studio (`sys_objects_page` of module
    /// `custom`), with its blocks (see `layout`).
    Page,
    /// A menu item the site added in UNA's Studio (`sys_menu_items` of
    /// module `custom`).
    MenuItem,
}

/// The nodes that are shared out in lanes: all but the last, which is
/// `Upload`'s whole.
const LANED_NODES: usize = 31;
/// Lanes of a node.
const LANES: usize = 8;
/// Ids a lane has for the rows of one second.
const LANE_IDS: i64 = 512_000;

impl Entity {
    // New entities go last: an entity's place here is its node and lane
    // (see the type's documentation), and an entity that moved would make
    // other ids for the rows it already brought.
    pub const ALL: [Self; 43] = [
        Self::Account,
        Self::Profile,
        Self::PostCategory,
        Self::Post,
        Self::ForumCategory,
        Self::Discussion,
        Self::PostComment,
        Self::ForumComment,
        Self::PostActivity,
        Self::DiscussionActivity,
        Self::FeedPost,
        Self::FeedPostActivity,
        Self::Repost,
        Self::Poll,
        Self::PollOption,
        Self::Invite,
        Self::InviteRequest,
        Self::Photo,
        Self::Video,
        Self::File,
        Self::Album,
        Self::AlbumMedia,
        Self::PhotoComment,
        Self::VideoComment,
        Self::FileComment,
        Self::AlbumComment,
        Self::AlbumMediaComment,
        Self::PhotoActivity,
        Self::VideoActivity,
        Self::FileActivity,
        Self::AlbumActivity,
        Self::Upload,
        Self::FeedComment,
        Self::Report,
        Self::Event,
        Self::EventComment,
        Self::EventActivity,
        Self::Talk,
        Self::Jot,
        Self::Convo,
        Self::ConvoMessage,
        Self::Page,
        Self::MenuItem,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::Profile => "profile",
            Self::PostCategory => "post_category",
            Self::Post => "post",
            Self::ForumCategory => "forum_category",
            Self::Discussion => "discussion",
            Self::PostComment => "post_comment",
            Self::ForumComment => "forum_comment",
            Self::PostActivity => "post_activity",
            Self::DiscussionActivity => "discussion_activity",
            Self::FeedPost => "feed_post",
            Self::FeedPostActivity => "feed_post_activity",
            Self::Repost => "repost",
            Self::Poll => "poll",
            Self::PollOption => "poll_option",
            Self::Invite => "invite",
            Self::InviteRequest => "invite_request",
            Self::Photo => "photo",
            Self::Video => "video",
            Self::File => "file",
            Self::Album => "album",
            Self::AlbumMedia => "album_media",
            Self::PhotoComment => "photo_comment",
            Self::VideoComment => "video_comment",
            Self::FileComment => "file_comment",
            Self::AlbumComment => "album_comment",
            Self::AlbumMediaComment => "album_media_comment",
            Self::PhotoActivity => "photo_activity",
            Self::VideoActivity => "video_activity",
            Self::FileActivity => "file_activity",
            Self::AlbumActivity => "album_activity",
            Self::Upload => "upload",
            Self::FeedComment => "feed_comment",
            Self::Report => "report",
            Self::Event => "event",
            Self::EventComment => "event_comment",
            Self::EventActivity => "event_activity",
            Self::Talk => "talk",
            Self::Jot => "jot",
            Self::Convo => "convo",
            Self::ConvoMessage => "convo_message",
            Self::Page => "page",
            Self::MenuItem => "menu_item",
        }
    }

    /// Whether a run holds where this entity's rows went in memory, read
    /// at its start. The files of profiles and items are kept apart, with
    /// what holds each, and messages are looked up a batch at a time:
    /// there can be millions. Pages and menu items are read with what was
    /// written of them, by the step that brings them.
    pub fn held_in_memory(self) -> bool {
        !matches!(
            self,
            Self::Upload | Self::Jot | Self::ConvoMessage | Self::Page | Self::MenuItem
        )
    }

    /// The una-rs table this entity's ids are the key of: where two ids
    /// must not be the same.
    pub fn table(self) -> &'static str {
        match self {
            Self::Account => "accounts",
            Self::Profile => "profiles",
            Self::PostCategory => "post_categories",
            Self::ForumCategory => "discussion_categories",
            Self::Post
            | Self::Discussion
            | Self::FeedPost
            | Self::Photo
            | Self::Video
            | Self::File
            | Self::Album
            | Self::AlbumMedia
            | Self::PostComment
            | Self::ForumComment
            | Self::PhotoComment
            | Self::VideoComment
            | Self::FileComment
            | Self::AlbumComment
            | Self::AlbumMediaComment
            | Self::FeedComment
            | Self::Event
            | Self::EventComment => "content",
            Self::PostActivity
            | Self::DiscussionActivity
            | Self::FeedPostActivity
            | Self::Repost
            | Self::PhotoActivity
            | Self::VideoActivity
            | Self::FileActivity
            | Self::AlbumActivity
            | Self::EventActivity => "activities",
            Self::Poll => "polls",
            Self::PollOption => "poll_options",
            Self::Invite => "invites",
            Self::InviteRequest => "invite_requests",
            Self::Upload => "media",
            Self::Report => "reports",
            Self::Talk | Self::Convo => "conversations",
            Self::Jot | Self::ConvoMessage => "messages",
            Self::Page => "pages",
            Self::MenuItem => "menu_items",
        }
    }

    fn position(self) -> usize {
        Self::ALL.iter().position(|e| *e == self).unwrap_or(0)
    }

    /// The node and the lane of it this entity's ids are in. `Upload`'s
    /// node has no lanes; it is said to have lane 0 of it.
    fn place(self) -> (u16, i64) {
        let position = self.position();
        let (node, lane) = if position <= LANED_NODES {
            (position, 0)
        } else {
            let later = position - LANED_NODES - 1;
            (later % LANED_NODES, 1 + later / LANED_NODES)
        };
        (IMPORT_NODES + node as u16, lane as i64)
    }

    #[cfg(test)]
    fn node(self) -> u16 {
        self.place().0
    }

    /// The id at place `slot` (under `LANE_IDS`) of this entity's lane, in
    /// the second `unix_secs`.
    fn lane_id(self, slot: i64, unix_secs: i64) -> Id {
        let (node, lane) = self.place();
        // Ids count from 2000, and a row dated before that (no date at
        // all, mostly) has the millisecond 0 whatever its legacy id: the
        // first entities' ids are so, and stay so. The later ones keep
        // out of that millisecond by taking 2000's second second.
        let secs = if lane > 0 {
            unix_secs.max(una_core::id::EPOCH_MS / 1000 + 1)
        } else {
            unix_secs.max(0)
        };
        // A second's worth of milliseconds spreads rows created in the
        // same second; the sequence takes the rest, moved on by the lane.
        let ms = secs * 1000 + slot % 1000;
        Id::compose(ms, node, ((slot + lane) % 4096) as u16)
    }

    /// The una-rs id of legacy row `legacy` created at `unix_secs`: the same
    /// on every run, ordered by creation time like generated ids.
    pub fn id(self, legacy: i64, unix_secs: i64) -> Id {
        self.lane_id(legacy.rem_euclid(LANE_IDS), unix_secs)
    }

    /// The una-rs id of a row an entity reads from one of several UNA
    /// tables, whose ids overlap: `part` (under `parts`) says which. The
    /// lane's ids of a second are shared out among the parts, so two parts
    /// never make the same id, and two rows of one part only if they were
    /// made in the same second with ids `512,000 / parts` apart.
    pub fn id_of(self, part: u8, parts: u8, legacy: i64, unix_secs: i64) -> Id {
        let parts = i64::from(parts.max(1));
        let per_part = LANE_IDS / parts;
        let slot = i64::from(part) % parts * per_part + legacy.rem_euclid(per_part);
        self.lane_id(slot, unix_secs)
    }

    /// The una-rs id of a file `Upload` reads from one of several UNA
    /// storage tables, whose ids overlap: `part` (under 64) says which.
    /// `Upload` has a node to itself, and all of a second's milliseconds
    /// and sequences are shared out among the parts, 64,000 ids each, so
    /// two parts never make the same id, and two files of one part only if
    /// they were stored in the same second with ids 64,000 apart. Only for
    /// `Upload`: on a node with lanes these ids would cross them.
    pub fn id_in(self, part: u8, legacy: i64, unix_secs: i64) -> Id {
        const PARTS: i64 = 64;
        const SEQUENCES: i64 = 4096;
        const PER_PART: i64 = 1000 * SEQUENCES / PARTS;
        debug_assert!(self == Self::Upload, "id_in is Upload's");
        let slot = i64::from(part) % PARTS * PER_PART + legacy.rem_euclid(PER_PART);
        let ms = unix_secs.max(0) * 1000 + slot / SEQUENCES;
        Id::compose(ms, self.place().0, (slot % SEQUENCES) as u16)
    }
}

// The lanes fit: every entity has a node imports own.
const _: () = assert!(Entity::ALL.len() <= LANED_NODES + 1 + LANED_NODES * (LANES - 1));

/// UNA's `allow_view_to` / `object_privacy_view`. Negative values are a
/// group's profile id: the item was posted into that group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Privacy {
    Known(Audience),
    InGroup(i64),
    /// Specific friends (6) or specific membership levels (9): the item is
    /// `selected`, with the picks UNA kept for it (`picks`).
    Picked,
    /// Relations and specific relations (7, 8; una-rs has no relations), a
    /// custom group (99, which UNA itself shows to nobody but the author
    /// and admins), and anything unknown: kept to its author.
    Unsupported,
}

pub fn privacy(raw: &str) -> Privacy {
    let raw = raw.trim();
    match raw {
        "3" | "" => Privacy::Known(Audience::Public),
        "4" => Privacy::Known(Audience::Members),
        "5" => Privacy::Known(Audience::Friends),
        "1" | "2" => Privacy::Known(Audience::Private),
        "6" | "9" => Privacy::Picked,
        _ => match raw.parse::<i64>() {
            Ok(n) if n < 0 => Privacy::InGroup(-n),
            _ => Privacy::Unsupported,
        },
    }
}

/// What a source row holds in a column, as far as privacy needs to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held<'a> {
    /// The table has no such column: this UNA doesn't have the setting.
    NoColumn,
    /// NULL, or a type that is neither text nor a whole number.
    Unreadable,
    /// Text, or a whole number as its decimal text.
    Value(&'a str),
}

/// A person's or organization's `allow_view_to` or `allow_contact_to` as
/// the profile's audience, and what to note when it isn't UNA's exactly.
/// Never wider than UNA had it: selected friends, relations, membership
/// levels, custom lists, an organization's secret and anything else it
/// doesn't know leave the profile to its owner; an organization closed to
/// all but its fans is for its friends.
///
/// A value that is missing, empty or unreadable is private too, as UNA
/// itself refuses a viewer when the setting isn't a group it knows
/// (`BxDolPrivacy::check`): only `3` is public. A table without the column
/// has no such setting, and what it would guard is open.
pub fn profile_audience(
    held: Held<'_>,
    organization: bool,
) -> (FieldAudience, Option<&'static str>) {
    const NARROWED: Option<&str> = Some("privacy_made_private");
    let raw = match held {
        Held::NoColumn => return (FieldAudience::Public, None),
        Held::Unreadable => return (FieldAudience::Private, NARROWED),
        Held::Value(raw) => raw.trim(),
    };
    match raw {
        "3" => (FieldAudience::Public, None),
        "4" => (FieldAudience::Members, None),
        "5" => (FieldAudience::Friends, None),
        "1" | "2" => (FieldAudience::Private, None),
        "c" if organization => (FieldAudience::Friends, Some("closed_made_friends")),
        _ => (FieldAudience::Private, NARROWED),
    }
}

/// The audience of a timeline post on `owner`'s timeline. UNA shows one
/// only to whoever may see the owner's profile too
/// (`BxTimelineModule::isAllowedView`), so it is never wider than the
/// profile is here. Members are anyone's; someone's followers or friends
/// are theirs, so a post on another's timeline that only the owner's
/// followers or friends may see is the author's alone (`own` is false).
pub fn under_owner(audience: Audience, owner: FieldAudience, own: bool) -> Audience {
    let rank = |a: Audience| match a {
        Audience::Public => 4,
        Audience::Members => 3,
        Audience::Followers => 2,
        Audience::Friends => 1,
        Audience::Context | Audience::Private | Audience::Selected => 0,
    };
    let owner = match owner {
        FieldAudience::Public => return audience,
        FieldAudience::Members => Audience::Members,
        FieldAudience::Followers if own => Audience::Followers,
        FieldAudience::Friends if own => Audience::Friends,
        FieldAudience::Followers | FieldAudience::Friends | FieldAudience::Private => {
            return Audience::Private;
        }
    };
    match audience {
        // A group's members are members.
        Audience::Context if owner == Audience::Members => Audience::Context,
        Audience::Context => Audience::Private,
        // Picked people are signed in, and picked friends are the owner's
        // friends and followers when the owner is the author; picked
        // roles under such an owner are left out (`picks`).
        Audience::Selected if owner == Audience::Members || own => Audience::Selected,
        Audience::Selected => Audience::Private,
        _ if rank(audience) <= rank(owner) => audience,
        _ => owner,
    }
}

/// The narrower of two audiences of one item: who may see it here and who
/// UNA lets. They nest: public, members, followers (the author's followers
/// and friends, as `una_content::visibility` reads it), friends, the
/// author. Members include a group's, and people picked (`selected`) are
/// among members and anyone, so against those UNA's picks are the
/// narrower, written with them; anything else that two audiences can't
/// both say is its author's alone.
pub fn narrower(here: Audience, una: Audience) -> Audience {
    let rank = |a: Audience| match a {
        Audience::Public => Some(4),
        Audience::Members => Some(3),
        Audience::Followers => Some(2),
        Audience::Friends => Some(1),
        Audience::Private => Some(0),
        Audience::Context | Audience::Selected => None,
    };
    if here == una {
        return here;
    }
    match (rank(here), rank(una)) {
        (Some(h), Some(u)) => {
            if h <= u {
                here
            } else {
                una
            }
        }
        // A group's members, or people picked here, are among members and
        // anyone.
        (None, Some(u)) if u >= 3 => here,
        // Members or anyone here, UNA's picks there: UNA's picks.
        (Some(h), None) if una == Audience::Selected && h >= 3 => una,
        (Some(0), None) => here,
        _ => Audience::Private,
    }
}

/// Group visibility from a group's own `allow_view_to`.
pub fn group_visibility(raw: &str) -> &'static str {
    match raw.trim() {
        "3" | "4" | "" => "public",
        "s" => "secret",
        _ => "closed",
    }
}

/// The audience of an item posted into a group: what the group lets its
/// content be seen as.
pub fn audience_in_group(visibility: &str) -> Audience {
    if visibility == "public" {
        Audience::Public
    } else {
        Audience::Context
    }
}

/// `status` and `status_admin` of UNA content.
pub fn content_state(status: &str, published: i64, now: i64) -> (ContentState, Option<i64>) {
    match status {
        "active" => (ContentState::Published, None),
        "hidden" => (ContentState::Hidden, None),
        "draft" => (ContentState::Draft, None),
        // `awaiting` meant scheduled, or media still processing.
        "awaiting" if published > now => (ContentState::Scheduled, Some(published)),
        "awaiting" => (ContentState::Published, None),
        _ => (ContentState::Hidden, None),
    }
}

/// `status` of UNA's photos, videos and files: videos wait for
/// transcoding (`awaiting`) or failed it.
pub fn file_state(status: &str) -> ContentState {
    match status {
        "active" => ContentState::Published,
        "awaiting" => ContentState::Processing,
        _ => ContentState::Hidden,
    }
}

pub fn moderation(status_admin: &str) -> Moderation {
    match status_admin {
        "pending" => Moderation::Pending,
        "hidden" => Moderation::Rejected,
        _ => Moderation::Approved,
    }
}

/// una-rs roles for a UNA membership level. Level 8, UNA's
/// "Administrator", is staff among members and opens no Studio (operators
/// do, `people::roles`): `moderator` here, as 7 is.
pub fn level_role(level: i64) -> Option<&'static str> {
    match level {
        7 | 8 => Some("moderator"),
        9 => Some("premium"),
        _ => None,
    }
}

/// Roles allowed by a `visible_for_levels` bitmask (bit `level - 1`);
/// `None` when every level is allowed. Level 8 stays `admin`: its members
/// are moderators here (`level_role`), so this is narrower than UNA, never
/// wider. For the same reason moderators are let in for level 7 only when
/// level 8 is let in too.
pub fn levels_to_roles(mask: i64) -> Option<Vec<String>> {
    if mask == 2_147_483_647 || mask < 0 {
        return None;
    }
    let mut roles: Vec<String> = Vec::new();
    let mut add = |role: &str| {
        if !roles.iter().any(|r| r == role) {
            roles.push(role.to_owned());
        }
    };
    for level in 1..=31 {
        if mask & (1 << (level - 1)) == 0 {
            continue;
        }
        match level {
            1 => add("guest"),
            2 | 3 => add("member"),
            4 => add("unconfirmed"),
            5 => add("pending"),
            6 => add("suspended"),
            7 if mask & (1 << 7) != 0 => add("moderator"),
            8 => add("admin"),
            9 => add("premium"),
            _ => {}
        }
    }
    Some(roles)
}

/// The roles that may see what a `visible_for_levels` mask lets UNA's
/// `levels` (the ids `sys_acl_levels` has) see, never more: `None` for
/// everyone, and whether that is narrower than UNA's.
///
/// A member in good standing here is a `member`, and moderators (levels 7
/// and 8) and premium members have their role besides (`people::roles`);
/// level 8 still lets in `admin` alone, narrower than UNA; an
/// unconfirmed, pending or suspended one has that role alone
/// (`una_acl::Standing::roles`), as UNA's levels 4, 5 and 6 are. So a
/// level UNA shuts out takes the roles its members would have here out of
/// what the mask lets in: a mask of standard members alone (3) shuts out
/// moderators (7), whose `member` role would let them in, and is left to
/// admins, as is a mask no role here is left for. A level without a role
/// here (a site's own) can't be let in by itself.
pub fn level_roles(mask: i64, levels: &[i64]) -> (Option<Vec<String>>, bool) {
    if mask == 2_147_483_647 || mask < 0 {
        return (None, false);
    }
    let allowed = |level: i64| (1..=31).contains(&level) && mask & (1 << (level - 1)) != 0;
    // The roles a member of `level` has here.
    let held = |level: i64| -> &'static [&'static str] {
        match level {
            1 => &["guest"],
            4 => &["unconfirmed"],
            5 => &["pending"],
            6 => &["suspended"],
            // Level 8's members are moderators here (`level_role`).
            7 | 8 => &["member", "moderator"],
            9 => &["member", "premium"],
            _ => &["member"],
        }
    };
    let mut roles: BTreeSet<&'static str> = BTreeSet::new();
    let mut narrowed = false;
    for level in levels.iter().copied().filter(|l| allowed(*l)) {
        match level {
            1 => roles.insert("guest"),
            2 | 3 => roles.insert("member"),
            4 => roles.insert("unconfirmed"),
            5 => roles.insert("pending"),
            6 => roles.insert("suspended"),
            7 => roles.insert("moderator"),
            8 => roles.insert("admin"),
            9 => roles.insert("premium"),
            _ => {
                narrowed = true;
                false
            }
        };
    }
    for level in levels.iter().copied().filter(|l| !allowed(*l)) {
        for role in held(level) {
            narrowed |= roles.remove(role);
        }
    }
    // Level 8 lets in admins alone: its members, moderators here, are
    // shut out unless level 7 lets them in.
    if levels.contains(&8) && allowed(8) && !roles.contains("moderator") {
        narrowed = true;
    }
    if roles.is_empty() {
        return (Some(vec!["admin".to_owned()]), true);
    }
    (
        Some(roles.into_iter().map(str::to_owned).collect()),
        narrowed,
    )
}

/// UNA's default reaction names, as una-rs names them.
pub fn reaction(name: &str) -> &'static str {
    match name {
        "love" => "love",
        "joy" => "laugh",
        "surprise" => "wow",
        "sadness" => "sad",
        "anger" => "angry",
        _ => "like",
    }
}

/// A slug from a language key such as `_bx_posts_cat_Animals_Pets`.
pub fn slug(key: &str, fallback: i64) -> String {
    let tail = key.rsplit("_cat_").next().unwrap_or(key);
    let mut slug = String::new();
    for c in tail.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(48).collect();
    if slug.is_empty() {
        format!("category-{fallback}")
    } else {
        slug
    }
}

/// A handle from a UNA profile URI such as `ava-jones`, or `None` if it
/// can't make one.
pub fn handle(uri: &str) -> Option<String> {
    let handle: String = uri
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '_' => c,
            'A'..='Z' => c.to_ascii_lowercase(),
            _ => '_',
        })
        .collect::<String>()
        .trim_matches('_')
        .chars()
        .take(30)
        .collect();
    (handle.len() >= 3).then_some(handle)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn ids_are_stable_ordered_and_distinct() {
        let a = Entity::Post.id(5, 1_789_000_000);
        assert_eq!(a, Entity::Post.id(5, 1_789_000_000));
        assert!(Entity::Post.id(6, 1_789_000_001) > a);
        assert_ne!(a, Entity::Discussion.id(5, 1_789_000_000));
        assert_ne!(a, Entity::Post.id(4101, 1_789_000_000));
        assert!(a.node() >= IMPORT_NODES);
        // Created at time `t`, the id sorts within that second.
        let ms = a.timestamp_ms();
        assert!((1_789_000_000_000..1_789_000_001_000).contains(&ms));
    }

    /// Files of an entity's several storage tables: the part tells two with
    /// one id and one time apart, and the id is the same on every run.
    #[test]
    fn files_of_two_storages_never_share_an_id() {
        let at = 1_789_000_000;
        let photo = Entity::Upload.id_in(0, 5, at);
        assert_eq!(photo, Entity::Upload.id_in(0, 5, at));
        let mut ids = std::collections::HashSet::new();
        for part in 0..64 {
            for legacy in [0, 5, 130, 1_005, 4_101, 9_999, 63_999] {
                let id = Entity::Upload.id_in(part, legacy, at);
                assert!(ids.insert(id), "part {part}, file {legacy}");
                // Within the second it was stored in, like any imported id.
                assert!((at * 1000..(at + 1) * 1000).contains(&id.timestamp_ms()));
                assert_eq!(id.node(), una_core::id::MAX_NODE);
            }
        }
        assert_ne!(photo, Entity::Upload.id_in(0, 5, at + 1));
    }

    /// Every entity has a lane of a node imports own, and no two have the
    /// same: the first 31 a node each, as they always had, `Upload` the
    /// last node whole, the later ones the further lanes.
    #[test]
    fn every_entity_has_a_place_of_its_own() {
        let places: std::collections::HashSet<(u16, i64)> =
            Entity::ALL.iter().map(|e| e.place()).collect();
        assert_eq!(places.len(), Entity::ALL.len());
        for (position, entity) in Entity::ALL.iter().enumerate() {
            let (node, lane) = entity.place();
            assert!((IMPORT_NODES..=una_core::id::MAX_NODE).contains(&node));
            assert!((0..LANES as i64).contains(&lane), "{entity:?}");
            if position <= LANED_NODES {
                assert_eq!((node, lane), (IMPORT_NODES + position as u16, 0));
            } else {
                // `Upload`'s node is used whole, so nothing else is on it.
                assert_ne!(node, Entity::Upload.node(), "{entity:?}");
                assert!(lane > 0, "{entity:?}");
            }
        }
        assert_eq!(Entity::Upload.node(), una_core::id::MAX_NODE);
        assert_eq!(Entity::FeedComment.place(), (IMPORT_NODES, 1));
        assert_eq!(Entity::Report.place(), (IMPORT_NODES + 1, 1));
    }

    /// The ids of the entities there were before lanes are what they were:
    /// the legacy id's last three digits in the millisecond and its low
    /// twelve bits in the sequence, on the entity's own node.
    #[test]
    fn the_first_entities_keep_their_ids() {
        for (position, entity) in Entity::ALL.iter().enumerate().take(LANED_NODES) {
            for legacy in [
                0, 1, 5, 999, 1_000, 4_095, 4_096, 511_999, 512_000, 7_654_321,
            ] {
                for at in [0, 1_500_000_000, 1_789_000_000] {
                    let was = Id::compose(
                        at * 1000 + legacy % 1000,
                        IMPORT_NODES + position as u16,
                        (legacy % 4096) as u16,
                    );
                    assert_eq!(entity.id(legacy, at), was, "{entity:?} {legacy}");
                }
            }
        }
    }

    /// No two entities make the same id, in one table or across tables:
    /// every id says which node and lane made it, and no two entities have
    /// the same. Rows of one entity share an id only a lane's (or a
    /// part's) width of legacy ids apart in one second.
    #[test]
    fn no_two_entities_make_the_same_id() {
        // Legacy ids around every boundary of the layout.
        let mut legacy: Vec<i64> = (0..40).collect();
        for edge in [1_000, 4_096, 32_000, 64_000] {
            legacy.extend(edge - 20..edge + 20);
        }
        // Up to a lane's width, where a second's ids start over.
        legacy.extend([123_456, 400_000]);
        legacy.extend(LANE_IDS - 20..LANE_IDS);
        // A row without a date among them (second 0): before the ids'
        // epoch every millisecond is the same one.
        let seconds = [0, 1_750_000_000, 1_750_000_001];
        let mut made: HashMap<Id, (Entity, u8, i64)> = HashMap::new();
        let mut make = |id: Id, entity: Entity, part: u8, legacy: i64, dated: bool| {
            if let Some(other) = made.insert(id, (entity, part, legacy)) {
                panic!(
                    "{entity:?} part {part} row {legacy} and {other:?} share an id (tables {} and {})",
                    entity.table(),
                    other.0.table()
                );
            }
            // Whatever made it can be told from the id alone.
            let (node, lane) = entity.place();
            assert_eq!(id.node(), node);
            if entity != Entity::Upload && (dated || lane > 0) {
                let ms = id.timestamp_ms().rem_euclid(1000);
                assert_eq!((i64::from(id.sequence()) - ms).rem_euclid(8), lane);
            }
        };
        for entity in Entity::ALL {
            for at in seconds {
                if entity == Entity::Upload {
                    for part in 0..64 {
                        for l in legacy.iter().filter(|l| **l < 64_000 && at > 0) {
                            make(entity.id_in(part, *l, at), entity, part, *l, true);
                        }
                    }
                    continue;
                }
                // Undated rows of the first entities are told apart by
                // their sequence alone, as they always were.
                let undated = at == 0 && entity.place().1 == 0;
                for l in legacy.iter().filter(|l| !undated || **l < 4_096 - 20) {
                    make(entity.id(*l, at), entity, 0, *l, at > 0);
                }
            }
        }
        // A lane in parts: the parts of one entity keep apart too.
        let mut parted = std::collections::HashSet::new();
        for part in 0..16 {
            for l in legacy.iter().filter(|l| **l < 32_000) {
                let id = Entity::Report.id_of(part, 16, *l, seconds[1]);
                assert!(parted.insert(id), "part {part}, row {l}");
                let ms = id.timestamp_ms().rem_euclid(1000);
                assert_eq!(id.node(), Entity::Report.node());
                assert_eq!((i64::from(id.sequence()) - ms).rem_euclid(8), 1);
                assert!((seconds[1] * 1000..(seconds[1] + 1) * 1000).contains(&id.timestamp_ms()));
            }
        }
        // Entities that write to one table are the case that matters;
        // there are several of them.
        let in_content = Entity::ALL.iter().filter(|e| e.table() == "content");
        assert!(in_content.count() > 10);
    }

    /// A profile's audience is UNA's or narrower, never wider, and nothing
    /// but `3` is public: an empty value, a NULL and one that can't be
    /// read are private, as UNA refuses them. Only a table without the
    /// column, which has no such setting, leaves the profile open.
    #[test]
    fn profile_privacy_maps_or_narrows() {
        use FieldAudience as A;
        const NARROWED: Option<&str> = Some("privacy_made_private");
        for org in [false, true] {
            let of = |raw| profile_audience(Held::Value(raw), org);
            assert_eq!(of("3"), (A::Public, None));
            assert_eq!(of(" 4 "), (A::Members, None));
            assert_eq!(of("5"), (A::Friends, None));
            assert_eq!(of("1"), (A::Private, None));
            assert_eq!(of("2"), (A::Private, None));
            for unknown in [
                "", "  ", "6", "7", "8", "9", "99", "ml3", "-12", "s", "0", "x", "33", "3.0",
            ] {
                assert_eq!(of(unknown), (A::Private, NARROWED), "{unknown:?}");
            }
            assert_eq!(
                profile_audience(Held::Unreadable, org),
                (A::Private, NARROWED)
            );
            assert_eq!(profile_audience(Held::NoColumn, org), (A::Public, None));
        }
        assert_eq!(
            profile_audience(Held::Value("c"), true),
            (A::Friends, Some("closed_made_friends"))
        );
        // Only organizations have fans to be closed to.
        assert_eq!(
            profile_audience(Held::Value("c"), false),
            (A::Private, NARROWED)
        );
    }

    #[test]
    fn privacy_maps_or_stays_private() {
        assert_eq!(privacy("3"), Privacy::Known(Audience::Public));
        assert_eq!(privacy("4"), Privacy::Known(Audience::Members));
        assert_eq!(privacy("2"), Privacy::Known(Audience::Private));
        assert_eq!(privacy("-12"), Privacy::InGroup(12));
        assert_eq!(privacy("6"), Privacy::Picked);
        assert_eq!(privacy("9"), Privacy::Picked);
        assert_eq!(privacy("7"), Privacy::Unsupported);
        assert_eq!(privacy("8"), Privacy::Unsupported);
        assert_eq!(privacy("99"), Privacy::Unsupported);
        assert_eq!(group_visibility("c"), "closed");
        assert_eq!(group_visibility("s"), "secret");
        assert_eq!(audience_in_group("closed"), Audience::Context);
    }

    /// A timeline post is never wider than the profile whose timeline it
    /// is on.
    #[test]
    fn a_post_is_seen_only_by_who_may_see_its_timeline() {
        use Audience as A;
        use FieldAudience as F;
        for own in [false, true] {
            assert_eq!(under_owner(A::Public, F::Public, own), A::Public);
            assert_eq!(under_owner(A::Friends, F::Public, own), A::Friends);
            assert_eq!(under_owner(A::Public, F::Members, own), A::Members);
            assert_eq!(under_owner(A::Friends, F::Members, own), A::Friends);
            assert_eq!(under_owner(A::Public, F::Private, own), A::Private);
        }
        // The author's own friends are the owner's.
        assert_eq!(under_owner(A::Public, F::Friends, true), A::Friends);
        assert_eq!(under_owner(A::Members, F::Followers, true), A::Followers);
        // Friends are within followers-and-friends (see
        // `the_narrower_audience_is_never_wider_than_either`).
        assert_eq!(under_owner(A::Friends, F::Followers, true), A::Friends);
        assert_eq!(under_owner(A::Followers, F::Friends, true), A::Friends);
        // Another's friends aren't.
        assert_eq!(under_owner(A::Public, F::Friends, false), A::Private);
        assert_eq!(under_owner(A::Friends, F::Followers, false), A::Private);
        assert_eq!(under_owner(A::Context, F::Members, false), A::Context);
        assert_eq!(under_owner(A::Context, F::Friends, true), A::Private);
    }

    #[test]
    fn the_narrower_audience_is_never_wider_than_either() {
        use Audience as A;
        assert_eq!(narrower(A::Public, A::Members), A::Members);
        assert_eq!(narrower(A::Friends, A::Public), A::Friends);
        assert_eq!(narrower(A::Members, A::Private), A::Private);
        assert_eq!(narrower(A::Context, A::Public), A::Context);
        assert_eq!(narrower(A::Context, A::Friends), A::Private);
        assert_eq!(narrower(A::Public, A::Context), A::Private);
        assert_eq!(narrower(A::Private, A::Context), A::Private);
        assert_eq!(narrower(A::Members, A::Selected), A::Selected);
        assert_eq!(narrower(A::Public, A::Selected), A::Selected);
        assert_eq!(narrower(A::Selected, A::Members), A::Selected);
        assert_eq!(narrower(A::Friends, A::Selected), A::Private);
        assert_eq!(narrower(A::Context, A::Selected), A::Private);
        // una-rs's followers audience is the author's followers and
        // friends (`una_content::visibility`: a follow or a friendship;
        // `una_identity::privacy::Relation::sees`: friends see what
        // followers do), so friends are within it and are the narrower.
        assert_eq!(narrower(A::Followers, A::Friends), A::Friends);
        assert_eq!(narrower(A::Friends, A::Followers), A::Friends);
    }

    #[test]
    fn states_split_publishing_from_review() {
        assert_eq!(
            content_state("awaiting", 2_000, 1_000),
            (ContentState::Scheduled, Some(2_000))
        );
        assert_eq!(
            content_state("awaiting", 500, 1_000).0,
            ContentState::Published
        );
        assert_eq!(moderation("pending"), Moderation::Pending);
        assert_eq!(moderation("active"), Moderation::Approved);
    }

    /// What a level mask lets in here is what UNA let in or less: a level
    /// shut out takes its members' roles out, and nothing left is admins'.
    #[test]
    fn level_masks_never_let_more_in() {
        let standard = [1, 2, 3, 4, 5, 6, 7, 8, 9];
        let roles = |mask, levels: &[i64]| level_roles(mask, levels);
        let some = |r: &[&str]| Some(r.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>());
        assert_eq!(roles(2_147_483_647, &standard), (None, false));
        // Members only: guests shut out.
        assert_eq!(
            roles(2_147_483_646, &standard),
            (
                some(&[
                    "admin",
                    "member",
                    "moderator",
                    "pending",
                    "premium",
                    "suspended",
                    "unconfirmed"
                ]),
                false
            )
        );
        // Everyone signed in but the suspended (level 6): standard members
        // keep it, the suspended, who hold that role alone here, don't.
        let not_suspended = 2_147_483_646 & !(1 << 5);
        let (allowed, narrowed) = roles(not_suspended, &standard);
        let allowed = allowed.unwrap();
        assert!(allowed.contains(&"member".to_owned()), "{allowed:?}");
        assert!(!allowed.contains(&"suspended".to_owned()), "{allowed:?}");
        assert!(!narrowed);
        // Moderators and admins (UNA's 192).
        assert_eq!(
            roles(192, &standard),
            (some(&["admin", "moderator"]), false)
        );
        assert_eq!(roles(1, &standard), (some(&["guest"]), false));
        // Standard members alone shut out moderators, admins and premium
        // members, who are members here too: nothing is left but admins.
        assert_eq!(roles(4, &standard), (some(&["admin"]), true));
        // A level of the site's own shut out, whose members are members
        // here: members can't be let in.
        let with_own = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        assert_eq!(
            roles(2_147_483_647 & !(1 << 9), &with_own),
            (
                some(&[
                    "admin",
                    "guest",
                    "moderator",
                    "pending",
                    "premium",
                    "suspended",
                    "unconfirmed"
                ]),
                true
            )
        );
        // A level of its own let in alone: no role here says it.
        assert_eq!(roles(1 << 9, &with_own), (some(&["admin"]), true));
    }

    /// UNA's level 8 opens no Studio: a moderator here, never an admin.
    /// In a mask it keeps letting in admins alone, and a mask that shuts
    /// it out lets no moderator in.
    #[test]
    fn level_8_is_a_moderator_and_masks_stay_narrow() {
        assert_eq!(level_role(7), Some("moderator"));
        assert_eq!(level_role(8), Some("moderator"));
        assert_eq!(level_role(9), Some("premium"));
        assert_eq!(level_role(6), None);
        let some = |r: &[&str]| Some(r.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>());
        // Level 8 alone, and 7 and 8 together.
        assert_eq!(levels_to_roles(1 << 7), some(&["admin"]));
        assert_eq!(
            levels_to_roles((1 << 6) | (1 << 7)),
            some(&["moderator", "admin"])
        );
        // Level 7 without 8: level 8's moderators were shut out.
        assert_eq!(levels_to_roles(1 << 6), some(&[]));
        let standard = [1, 2, 3, 4, 5, 6, 7, 8, 9];
        // Level 8 alone lets in admins, not the moderators its members are
        // here: narrowed.
        assert_eq!(level_roles(1 << 7, &standard), (some(&["admin"]), true));
        assert_eq!(
            level_roles((1 << 6) | (1 << 7), &standard),
            (some(&["admin", "moderator"]), false)
        );
        let (seven, narrowed) = level_roles(1 << 6, &standard);
        assert!(!seven.unwrap().contains(&"moderator".to_owned()));
        assert!(narrowed);
    }

    #[test]
    fn levels_and_names() {
        assert_eq!(levels_to_roles(2_147_483_647), None);
        // Levels 3 (standard) and 9 (premium).
        assert_eq!(
            levels_to_roles((1 << 2) | (1 << 8)),
            Some(vec!["member".into(), "premium".into()])
        );
        assert_eq!(slug("_bx_posts_cat_Animals_Pets", 1), "animals-pets");
        assert_eq!(slug("_x_cat_", 7), "category-7");
        assert_eq!(handle("ava-jones").as_deref(), Some("ava_jones"));
        assert_eq!(handle("x"), None);
        assert_eq!(reaction("joy"), "laugh");
    }
}
