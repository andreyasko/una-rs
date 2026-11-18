//! How UNA's values become una-rs values. Pure functions, unit-tested.

use una_content::{Audience, ContentState, Moderation};
use una_core::Id;
use una_core::id::IMPORT_NODES;
use una_identity::FieldAudience;

/// What a legacy id belongs to. Each entity gets its own node id, so ids
/// derived from creation time never collide across entities.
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
}

impl Entity {
    // New entities go last: an entity's place is its node id. With `Upload`
    // every node id imports have (480 to 511) is taken: a further kind of
    // row is kept under an entity that exists, told apart by its keys as
    // the kinds of file are (`attachments::Kind`), or needs a wider id.
    pub const ALL: [Self; 32] = [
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
        }
    }

    fn node(self) -> u16 {
        IMPORT_NODES + Self::ALL.iter().position(|e| *e == self).unwrap_or(0) as u16
    }

    /// The una-rs id of legacy row `legacy` created at `unix_secs`: the same
    /// on every run, ordered by creation time like generated ids.
    pub fn id(self, legacy: i64, unix_secs: i64) -> Id {
        // A second's worth of milliseconds spreads rows created in the
        // same second; the low bits of the legacy id fill the sequence.
        let ms = unix_secs.max(0) * 1000 + (legacy.rem_euclid(1000));
        Id::compose(ms, self.node(), (legacy.rem_euclid(4096)) as u16)
    }

    /// The una-rs id of a file an entity reads from one of several UNA
    /// storage tables, whose ids overlap: `part` (under 64) says which. A
    /// second's milliseconds and sequences are shared out among the parts,
    /// 64,000 ids each, so two parts never make the same id, and two files
    /// of one part only if they were stored in the same second with ids
    /// 64,000 apart.
    pub fn id_in(self, part: u8, legacy: i64, unix_secs: i64) -> Id {
        const PARTS: i64 = 64;
        const SEQUENCES: i64 = 4096;
        const PER_PART: i64 = 1000 * SEQUENCES / PARTS;
        let slot = i64::from(part) % PARTS * PER_PART + legacy.rem_euclid(PER_PART);
        let ms = unix_secs.max(0) * 1000 + slot / SEQUENCES;
        Id::compose(ms, self.node(), (slot % SEQUENCES) as u16)
    }
}

/// UNA's `allow_view_to` / `object_privacy_view`. Negative values are a
/// group's profile id: the item was posted into that group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Privacy {
    Known(Audience),
    InGroup(i64),
    /// Selected friends, relations, custom lists: no equivalent yet, so
    /// the item is kept to its author.
    Unsupported,
}

pub fn privacy(raw: &str) -> Privacy {
    let raw = raw.trim();
    match raw {
        "3" | "" => Privacy::Known(Audience::Public),
        "4" => Privacy::Known(Audience::Members),
        "5" => Privacy::Known(Audience::Friends),
        "1" | "2" => Privacy::Known(Audience::Private),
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

/// una-rs roles for a UNA membership level.
pub fn level_role(level: i64) -> Option<&'static str> {
    match level {
        7 => Some("moderator"),
        8 => Some("admin"),
        9 => Some("premium"),
        _ => None,
    }
}

/// Roles allowed by a `visible_for_levels` bitmask (bit `level - 1`);
/// `None` when every level is allowed.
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
            7 => add("moderator"),
            8 => add("admin"),
            9 => add("premium"),
            _ => {}
        }
    }
    Some(roles)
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

    #[test]
    fn every_entity_has_a_node_of_its_own() {
        let nodes: std::collections::HashSet<u16> = Entity::ALL.iter().map(|e| e.node()).collect();
        assert_eq!(nodes.len(), Entity::ALL.len());
        assert!(
            Entity::ALL
                .iter()
                .all(|e| e.node() <= una_core::id::MAX_NODE),
            "only {} import nodes exist",
            una_core::id::MAX_NODE - IMPORT_NODES + 1
        );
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
        assert_eq!(privacy("6"), Privacy::Unsupported);
        assert_eq!(privacy("99"), Privacy::Unsupported);
        assert_eq!(group_visibility("c"), "closed");
        assert_eq!(group_visibility("s"), "secret");
        assert_eq!(audience_in_group("closed"), Audience::Context);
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
