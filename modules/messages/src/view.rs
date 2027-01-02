//! Conversations and messages as a viewer sees them, rendered a page or a
//! batch at a time with a fixed number of queries.

use std::collections::HashMap;

use crate::{MessagesSettings, permissions};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use una_acl::Acl;
use una_core::{Error, Id, Result};
use una_identity::{Profile, Viewer};
use una_kernel::AppState;
use una_media::Media;
use utoipa::ToSchema;

/// Members a conversation shows, the viewer included.
const SHOWN_MEMBERS: usize = 10;
/// Characters of a last message or a replied-to message shown.
const EXCERPT: usize = 140;
/// Unread messages counted at most.
pub(crate) const UNREAD_CAP: i64 = 99;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "conversation_kind", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ConversationKind {
    /// Between two profiles; one per pair.
    Direct,
    /// Named, with an owner who adds and removes members.
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "conversation_role", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ConversationRole {
    Owner,
    Member,
}

/// The newest message, in short.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ConversationLastMessage {
    pub id: Id,
    /// `null` once the author's profile is gone.
    pub author_id: Option<Id>,
    /// A plain excerpt of up to 140 characters; empty when deleted.
    pub text: String,
    pub created_at: DateTime<Utc>,
    pub deleted: bool,
}

/// Why the viewer may not write in a conversation: the problem `code`
/// `sendMessage` would answer, so a client says it before a write fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationSendRefusal {
    /// A talk of a group whose posts are its admins', and the viewer isn't
    /// one of them.
    AdminsOnly,
    /// A direct conversation whose other member the viewer blocks.
    Blocked,
    /// A direct conversation whose other member doesn't take the viewer's
    /// messages (blocks them, which isn't said).
    ContactRestricted,
}

impl ConversationSendRefusal {
    fn of(code: &str) -> Option<Self> {
        match code {
            "admins_only" => Some(Self::AdminsOnly),
            "blocked" => Some(Self::Blocked),
            "contact_restricted" => Some(Self::ContactRestricted),
            _ => None,
        }
    }
}

/// The viewer's own side of a conversation.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ConversationViewer {
    pub role: ConversationRole,
    pub muted: bool,
    pub starred: bool,
    /// The newest message the viewer has read.
    pub last_read_message_id: Option<Id>,
    /// The newest message the viewer cleared (`clearConversation`): their
    /// history starts after it, and a client drops what it holds up to it.
    /// `null` when they never cleared it.
    pub cleared_message_id: Option<Id>,
    /// Whether `sendMessage` would take the viewer's message, as far as the
    /// conversation says (a quota or a role without `messages.send` aside).
    pub can_send: bool,
    /// Why not, when `can_send` is false: the code `sendMessage` would
    /// answer. `null` when the viewer may write.
    pub send_refusal: Option<ConversationSendRefusal>,
}

/// What a talk of a group or an event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ConversationContextKind {
    /// A group (a profile of kind `group`): its active members are the
    /// talk's.
    Group,
    /// An event: its organizer and those who answered it are the talk's.
    Event,
}

/// The group or event a talk belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct ConversationContext {
    pub kind: ConversationContextKind,
    /// The group's profile id, or the event's.
    pub id: Id,
}

/// A conversation as one of its members sees it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Conversation {
    pub id: Id,
    pub kind: ConversationKind,
    /// Groups only; `null` until the owner names it.
    pub title: Option<String>,
    /// Up to 10 current members, the viewer last.
    pub members: Vec<Profile>,
    pub member_count: i64,
    pub last_message: Option<ConversationLastMessage>,
    /// Messages others wrote after the viewer's read marker, at most 99.
    pub unread: i64,
    /// Of those, the ones that mention the viewer, at most 99.
    pub mentions: i64,
    /// The group or event whose talk this is: its members follow the
    /// group's or the event's, and nobody adds, removes or renames them.
    /// `null` for a conversation of its own.
    pub context: Option<ConversationContext>,
    /// In a direct conversation, the newest message the other member has
    /// read (their `last_read_message_id`), so a client says "Seen" under
    /// the viewer's messages up to it; `messages.read` tells of each move.
    /// `null` in groups and talks, and before they read anything.
    pub other_read_message_id: Option<Id>,
    pub viewer: ConversationViewer,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// A digest of the conversation as the viewer sees it; send it back in
    /// sync holds as type `conversation`.
    pub version: String,
}

/// The message a message replies to, in short.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MessageReply {
    pub id: Id,
    pub author_id: Option<Id>,
    /// A plain excerpt of up to 140 characters; empty when deleted.
    pub text: String,
}

/// One emoji's reactions to a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MessageReaction {
    /// One of the site's reactions (`listMessageReactions`), spelled as
    /// the site spells it now, or one it offered when the reaction was
    /// made. Reactions that differ only by a variation selector (U+FE0F)
    /// are one emoji.
    pub emoji: String,
    /// Members who reacted with it, less those the viewer doesn't see.
    pub count: i64,
    /// Whether the viewer is one of them.
    pub mine: bool,
}

/// A profile a message mentions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MessageMention {
    pub profile_id: Id,
    /// What the message says for it, after the `@` (a handle, lowercased,
    /// or a name an imported message used): a client links `@` and it in
    /// the message's text to the profile, without regard to case.
    pub text: String,
}

/// What the viewer may do with a message, and has.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MessageViewer {
    pub can_edit: bool,
    pub can_delete: bool,
    /// Whether the viewer saved it (`saveMessage`).
    pub saved: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Message {
    pub id: Id,
    pub conversation_id: Id,
    /// `null` once the author's profile is gone.
    pub author: Option<Profile>,
    /// Sanitized rich text; empty when deleted.
    pub body_html: String,
    /// The words of `body_html`, lines separated by `\n`.
    pub text: String,
    /// `null` when it replies to nothing, or when deleted.
    pub reply_to: Option<MessageReply>,
    /// Empty when deleted.
    pub media: Vec<Media>,
    /// Each emoji members reacted with, the first used first. In a group
    /// conversation, reactions of profiles the viewer blocks aren't
    /// counted. Empty when deleted, or when nobody reacted.
    pub reactions: Vec<MessageReaction>,
    /// The members it mentions, as it was written: those its author could
    /// mention then (current members, nobody either blocks). Empty when
    /// deleted, or when it mentions nobody.
    pub mentions: Vec<MessageMention>,
    pub created_at: DateTime<Utc>,
    pub edited_at: Option<DateTime<Utc>>,
    pub deleted: bool,
    pub viewer: MessageViewer,
}

/// A conversation and one member's row, as both list queries read it.
pub(crate) struct Row {
    pub(crate) profile_id: Id,
    pub(crate) id: Id,
    pub(crate) kind: ConversationKind,
    pub(crate) title: Option<String>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) updated_at: DateTime<Utc>,
    pub(crate) role: ConversationRole,
    pub(crate) muted: bool,
    pub(crate) starred: bool,
    pub(crate) last_read_message_id: Option<Id>,
    pub(crate) cleared_message_id: Option<Id>,
    pub(crate) hidden: bool,
    pub(crate) group_id: Option<Id>,
    pub(crate) event_id: Option<Id>,
    /// The keyset position.
    pub(crate) sort_at: DateTime<Utc>,
    pub(crate) lm_id: Option<Id>,
    pub(crate) lm_author_id: Option<Id>,
    pub(crate) lm_text: Option<String>,
    pub(crate) lm_created_at: Option<DateTime<Utc>>,
    pub(crate) lm_deleted: Option<bool>,
    pub(crate) unread: i64,
    pub(crate) mentions: i64,
    /// Why the member may not write, as a problem code; `None` when they may.
    pub(crate) send_refusal: Option<String>,
    /// A direct conversation's other member's read marker.
    pub(crate) other_read_message_id: Option<Id>,
}

/// The rows of each `(profile, conversation)` pair whose profile is a
/// current member, hidden or not. One query however many pairs. In a
/// group conversation, the last message and the unread count leave out
/// messages by profiles the member blocks.
///
/// The last message is looked for among the conversation's newest 200
/// only, so a page of conversations costs the same however much someone
/// the member blocks wrote last: past those, the conversation shows no
/// last message and keeps its place by `last_message_at`. A column of the
/// last message each member may see would answer exactly, at the price of
/// a migration and a write per member and message; 200 messages in a row
/// by people one blocks is rare enough not to pay it.
pub(crate) async fn rows_for(state: &AppState, pairs: &[(Id, Id)]) -> Result<Vec<Row>> {
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    let profiles: Vec<i64> = pairs.iter().map(|p| p.0.get()).collect();
    let conversations: Vec<i64> = pairs.iter().map(|p| p.1.get()).collect();
    Ok(sqlx::query_as!(
        Row,
        r#"SELECT m.profile_id AS "profile_id!: Id", c.id AS "id!: Id", c.kind AS "kind!: ConversationKind",
                  c.title, c.created_at AS "created_at!", c.updated_at AS "updated_at!",
                  m.role AS "role!: ConversationRole", m.muted AS "muted!", m.starred AS "starred!",
                  m.last_read_message_id AS "last_read_message_id: Id",
                  m.cleared_message_id AS "cleared_message_id: Id", m.hidden_at IS NOT NULL AS "hidden!",
                  c.group_id AS "group_id: Id", c.event_id AS "event_id: Id",
                  m.last_message_at AS "sort_at!",
                  lm.id AS "lm_id?: Id", lm.author_id AS "lm_author_id?: Id", lm.body_text AS "lm_text?",
                  lm.created_at AS "lm_created_at?", lm.deleted_at IS NOT NULL AS "lm_deleted?",
                  u.n AS "unread!", mn.n AS "mentions!",
                  CASE WHEN c.kind = 'direct' AND EXISTS (SELECT 1 FROM blocks b
                                                         WHERE b.blocker_id = m.profile_id AND b.blocked_id = o.profile_id)
                         THEN 'blocked'
                       WHEN c.kind = 'direct' AND EXISTS (SELECT 1 FROM blocks b
                                                         WHERE b.blocker_id = o.profile_id AND b.blocked_id = m.profile_id)
                         THEN 'contact_restricted'
                       WHEN NOT coalesce(messages_context_writer(c.id, m.profile_id), false) THEN 'admins_only'
                  END AS "send_refusal?",
                  o.last_read_message_id AS "other_read_message_id?: Id"
           FROM unnest($1::bigint[], $2::bigint[]) AS p (profile_id, conversation_id)
           JOIN conversation_members m
             ON m.conversation_id = p.conversation_id AND m.profile_id = p.profile_id AND m.left_at IS NULL
           JOIN conversations c ON c.id = m.conversation_id
                                AND ((c.group_id IS NULL AND c.event_id IS NULL) OR coalesce(messages_context_member(c.id, m.profile_id), false))
           -- A direct conversation's other member.
           LEFT JOIN conversation_members o
             ON c.kind = 'direct' AND o.conversation_id = c.id
            AND o.profile_id = CASE WHEN c.direct_low = m.profile_id THEN c.direct_high ELSE c.direct_low END
           LEFT JOIN LATERAL (
               SELECT r.id, r.author_id, r.body_text, r.created_at, r.deleted_at FROM (
                   SELECT x.id, x.author_id, x.body_text, x.created_at, x.deleted_at FROM messages x
                   WHERE x.conversation_id = c.id AND x.id <= c.last_message_id
                     AND x.id > coalesce(m.cleared_message_id, 0)
                   ORDER BY x.id DESC LIMIT 200
               ) r
               WHERE c.kind = 'direct' OR NOT EXISTS (SELECT 1 FROM blocks b
                                                     WHERE b.blocker_id = m.profile_id AND b.blocked_id = r.author_id)
               ORDER BY r.id DESC LIMIT 1
           ) lm ON true
           CROSS JOIN LATERAL (
               SELECT count(*) AS n FROM (
                   SELECT 1 FROM messages x
                   WHERE m.last_other_message_id > coalesce(m.last_read_message_id, 0)
                     AND x.conversation_id = m.conversation_id AND x.id > coalesce(m.last_read_message_id, 0)
                     AND x.author_id IS DISTINCT FROM m.profile_id AND x.deleted_at IS NULL
                     AND (c.kind = 'direct' OR NOT EXISTS (SELECT 1 FROM blocks b
                                                          WHERE b.blocker_id = m.profile_id AND b.blocked_id = x.author_id))
                   ORDER BY x.id LIMIT 99
               ) y
           ) u
           CROSS JOIN LATERAL (
               SELECT count(*) AS n FROM (
                   SELECT 1 FROM message_mentions mm JOIN messages x ON x.id = mm.message_id
                   WHERE mm.profile_id = m.profile_id AND mm.conversation_id = m.conversation_id
                     AND mm.message_id > coalesce(m.last_read_message_id, 0) AND x.deleted_at IS NULL
                     AND NOT EXISTS (SELECT 1 FROM blocks b
                                     WHERE b.blocker_id = m.profile_id AND b.blocked_id = x.author_id)
                   ORDER BY mm.message_id LIMIT 99
               ) y
           ) mn"#,
        &profiles,
        &conversations,
    )
    .fetch_all(state.db().rw())
    .await?)
}

/// One query for the members shown, the profiles kept in memory.
pub(crate) async fn render(state: &AppState, rows: Vec<Row>) -> Result<Vec<Conversation>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let mut ids: Vec<i64> = rows.iter().map(|r| r.id.get()).collect();
    ids.sort_unstable();
    ids.dedup();
    let mut viewers: Vec<i64> = rows.iter().map(|r| r.profile_id.get()).collect();
    viewers.sort_unstable();
    viewers.dedup();
    // The first members to join, and each viewer wherever they are.
    let members = sqlx::query!(
        r#"SELECT conversation_id AS "conversation_id!: Id", profile_id AS "profile_id!: Id", n AS "n!"
           FROM (SELECT conversation_id, profile_id, count(*) OVER (PARTITION BY conversation_id) AS n,
                        row_number() OVER (PARTITION BY conversation_id ORDER BY joined_at, profile_id) AS rn
                 FROM conversation_members WHERE conversation_id = ANY($1) AND left_at IS NULL) t
           WHERE rn <= $3 OR profile_id = ANY($2)
           ORDER BY conversation_id, rn"#,
        &ids,
        &viewers,
        SHOWN_MEMBERS as i64,
    )
    .fetch_all(state.db().rw())
    .await?;
    let mut by_conversation: HashMap<Id, (i64, Vec<Id>)> = HashMap::new();
    for m in &members {
        let entry = by_conversation
            .entry(m.conversation_id)
            .or_insert((m.n, Vec::new()));
        entry.1.push(m.profile_id);
    }
    let mut profile_ids: Vec<Id> = members.iter().map(|m| m.profile_id).collect();
    profile_ids.sort_unstable();
    profile_ids.dedup();
    let profiles: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(state, &profile_ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();

    rows.into_iter()
        .map(|row| {
            let (count, all) = by_conversation.get(&row.id).cloned().unwrap_or_default();
            let mut shown: Vec<Profile> = all
                .iter()
                .filter(|id| **id != row.profile_id)
                .filter_map(|id| profiles.get(id).cloned())
                .take(SHOWN_MEMBERS - 1)
                .collect();
            shown.extend(profiles.get(&row.profile_id).cloned());
            conversation(row, shown, count)
        })
        .collect()
}

fn conversation(row: Row, members: Vec<Profile>, member_count: i64) -> Result<Conversation> {
    let last_message = match (row.lm_id, row.lm_created_at) {
        (Some(id), Some(created_at)) => {
            let deleted = row.lm_deleted.unwrap_or(false);
            Some(ConversationLastMessage {
                id,
                author_id: row.lm_author_id,
                text: if deleted {
                    String::new()
                } else {
                    excerpt(row.lm_text.as_deref().unwrap_or_default())
                },
                created_at,
                deleted,
            })
        }
        _ => None,
    };
    let mut conversation = Conversation {
        id: row.id,
        kind: row.kind,
        title: row.title,
        members,
        member_count,
        last_message,
        unread: row.unread.min(UNREAD_CAP),
        mentions: row.mentions.min(UNREAD_CAP),
        context: match (row.group_id, row.event_id) {
            (Some(id), _) => Some(ConversationContext {
                kind: ConversationContextKind::Group,
                id,
            }),
            (None, Some(id)) => Some(ConversationContext {
                kind: ConversationContextKind::Event,
                id,
            }),
            (None, None) => None,
        },
        other_read_message_id: match row.kind {
            ConversationKind::Direct => row.other_read_message_id,
            ConversationKind::Group => None,
        },
        viewer: ConversationViewer {
            role: row.role,
            muted: row.muted,
            starred: row.starred,
            last_read_message_id: row.last_read_message_id,
            cleared_message_id: row.cleared_message_id,
            can_send: row.send_refusal.is_none(),
            send_refusal: row
                .send_refusal
                .as_deref()
                .and_then(ConversationSendRefusal::of),
        },
        created_at: row.created_at,
        updated_at: row.updated_at,
        version: String::new(),
    };
    let value = serde_json::to_value(&conversation).map_err(anyhow::Error::from)?;
    conversation.version = una_realtime::version_of(&value);
    Ok(conversation)
}

/// Up to [`EXCERPT`] characters on one line, cut at a word.
pub(crate) fn excerpt(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= EXCERPT {
        return line;
    }
    let cut: String = line.chars().take(EXCERPT - 1).collect();
    let trimmed = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{}…", trimmed.trim_end())
}

/// One conversation for one member.
pub(crate) async fn one(state: &AppState, profile: Id, id: Id) -> Result<Conversation> {
    let rows = rows_for(state, &[(profile, id)]).await?;
    render(state, rows)
        .await?
        .pop()
        .ok_or(Error::not_found("conversation"))
}

/// A message row with what it replies to.
pub(crate) struct MessageRow {
    pub(crate) id: Id,
    pub(crate) conversation_id: Id,
    pub(crate) author_id: Option<Id>,
    pub(crate) body_html: String,
    pub(crate) body_text: String,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) edited_at: Option<DateTime<Utc>>,
    pub(crate) deleted: bool,
    pub(crate) reply_id: Option<Id>,
    pub(crate) reply_author_id: Option<Id>,
    pub(crate) reply_text: Option<String>,
    pub(crate) reply_deleted: Option<bool>,
    /// What it replies to is by a profile the viewer blocks, in a group
    /// conversation: its words aren't shown.
    pub(crate) reply_hidden: bool,
    pub(crate) media_ids: Vec<i64>,
    pub(crate) reactions: sqlx::types::Json<Vec<MessageReaction>>,
    pub(crate) mentions: sqlx::types::Json<Vec<MessageMention>>,
    /// The viewer may delete it though it isn't theirs
    /// (`messages_may_delete`).
    pub(crate) owner: bool,
    /// The viewer saved it.
    pub(crate) saved: bool,
}

/// Messages as `viewer` sees them. One query for the media, the authors
/// kept in memory.
pub(crate) async fn render_messages(
    state: &AppState,
    viewer: &Viewer,
    rows: Vec<MessageRow>,
) -> Result<Vec<Message>> {
    let me = viewer.require_profile()?;
    let acl = state.ext::<Acl>();
    // As `editMessage` and `deleteMessage` ask of someone suspended.
    let edits = acl.may_change_own(&viewer.roles, permissions::SEND);
    let runs = acl.may_change_own(&viewer.roles, permissions::START);
    let media_ids: Vec<Id> = rows
        .iter()
        .flat_map(|r| r.media_ids.iter().copied().map(Id::from_raw))
        .collect();
    let mut stored = una_media::stored_by_ids(state, &media_ids).await?;
    let mut authors: Vec<Id> = rows.iter().filter_map(|r| r.author_id).collect();
    authors.sort_unstable();
    authors.dedup();
    let profiles: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(state, &authors)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let settings = state.settings().get::<MessagesSettings>();
    let spelled = |mut reaction: MessageReaction| {
        if let Some(emoji) = crate::reaction_of(&settings.reactions, &reaction.emoji) {
            reaction.emoji = emoji.to_owned();
        }
        reaction
    };
    Ok(rows
        .into_iter()
        .map(|r| {
            let mine = r.author_id == Some(me);
            let reply_to = match (r.deleted, r.reply_id) {
                (false, Some(id)) => Some(MessageReply {
                    id,
                    author_id: r.reply_author_id,
                    text: if r.reply_deleted.unwrap_or(false) || r.reply_hidden {
                        String::new()
                    } else {
                        excerpt(r.reply_text.as_deref().unwrap_or_default())
                    },
                }),
                _ => None,
            };
            Message {
                id: r.id,
                conversation_id: r.conversation_id,
                author: r.author_id.and_then(|a| profiles.get(&a).cloned()),
                body_html: r.body_html,
                text: r.body_text,
                reply_to,
                media: if r.deleted {
                    Vec::new()
                } else {
                    una_media::sign(
                        state,
                        r.media_ids
                            .iter()
                            .filter_map(|m| stored.remove(&Id::from_raw(*m))),
                    )
                },
                reactions: if r.deleted {
                    Vec::new()
                } else {
                    r.reactions.0.into_iter().map(spelled).collect()
                },
                mentions: if r.deleted { Vec::new() } else { r.mentions.0 },
                created_at: r.created_at,
                edited_at: r.edited_at,
                deleted: r.deleted,
                viewer: MessageViewer {
                    can_edit: mine && edits && !r.deleted,
                    can_delete: (mine || r.owner && runs) && !r.deleted,
                    saved: r.saved,
                },
            }
        })
        .collect())
}

/// Messages by id, as `viewer` sees them, in the order of `ids`; one
/// query however many. Who may read them is the caller's to check. In a
/// group conversation the words of a reply to a profile the viewer blocks
/// aren't shown, nor are reactions of profiles it blocks counted.
pub(crate) async fn rows_by_ids(
    state: &AppState,
    viewer: Id,
    ids: &[Id],
) -> Result<Vec<MessageRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let mut rows = sqlx::query_as!(
        MessageRow,
        // The message's own columns are marked non-null: how sqlx reads a
        // self-join's nullability depends on the plan Postgres picks.
        r#"SELECT m.id AS "id!: Id", m.conversation_id AS "conversation_id!: Id", m.author_id AS "author_id?: Id",
                  m.body_html AS "body_html!", m.body_text AS "body_text!", m.created_at AS "created_at!",
                  m.edited_at AS "edited_at?", m.deleted_at IS NOT NULL AS "deleted!",
                  r.id AS "reply_id?: Id", r.author_id AS "reply_author_id?: Id", r.body_text AS "reply_text?",
                  r.deleted_at IS NOT NULL AS "reply_deleted?",
                  (EXISTS (SELECT 1 FROM blocks b JOIN conversations c ON c.id = m.conversation_id
                           WHERE c.kind = 'group' AND b.blocker_id = $2 AND b.blocked_id = r.author_id)
                   OR EXISTS (SELECT 1 FROM conversation_members cm
                              WHERE cm.conversation_id = m.conversation_id AND cm.profile_id = $2
                                AND r.id <= cm.cleared_message_id))
                      AS "reply_hidden!",
                  ARRAY(SELECT media_id FROM message_media mm WHERE mm.message_id = m.id ORDER BY mm.position)
                      AS "media_ids!",
                  COALESCE((
                      SELECT jsonb_agg(jsonb_build_object('emoji', x.emoji, 'count', x.n, 'mine', x.mine)
                                       ORDER BY x.first, x.emoji)
                      FROM (SELECT min(mr.emoji) AS emoji, count(*) AS n, bool_or(mr.profile_id = $2) AS mine,
                                   min(mr.created_at) AS first
                            FROM message_reactions mr
                            WHERE mr.message_id = m.id
                              AND NOT EXISTS (SELECT 1 FROM blocks b JOIN conversations c ON c.id = m.conversation_id
                                              WHERE c.kind = 'group' AND b.blocker_id = $2
                                                AND b.blocked_id = mr.profile_id)
                            GROUP BY replace(mr.emoji, E'\uFE0F', '')) x
                  ), '[]'::jsonb) AS "reactions!: sqlx::types::Json<Vec<MessageReaction>>",
                  COALESCE((
                      SELECT jsonb_agg(jsonb_build_object('profile_id', mm.profile_id::text, 'text', mm.text)
                                       ORDER BY mm.text, mm.profile_id)
                      FROM message_mentions mm WHERE mm.message_id = m.id
                  ), '[]'::jsonb) AS "mentions!: sqlx::types::Json<Vec<MessageMention>>",
                  COALESCE(messages_may_delete(m.conversation_id, $2, m.author_id), false) AS "owner!",
                  EXISTS (SELECT 1 FROM message_saves s WHERE s.profile_id = $2 AND s.message_id = m.id)
                      AS "saved!"
           FROM messages m LEFT JOIN messages r ON r.id = m.reply_to_id
           WHERE m.id = ANY($1)"#,
        &raw,
        viewer.get(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let place: HashMap<Id, usize> = ids.iter().enumerate().map(|(n, id)| (*id, n)).collect();
    rows.sort_by_key(|r| place.get(&r.id).copied().unwrap_or(usize::MAX));
    Ok(rows)
}

/// One message, for whoever may read its conversation.
pub(crate) async fn load_message(state: &AppState, viewer: &Viewer, id: Id) -> Result<Message> {
    let rows = rows_by_ids(state, viewer.require_profile()?, &[id]).await?;
    render_messages(state, viewer, rows)
        .await?
        .pop()
        .ok_or(Error::not_found("message"))
}
