//! Email and push notifications of new messages: the `messages.message`
//! kind, as UNA's messenger sent `got_jot_ntfs` through its notifications
//! module.
//!
//! - Each message notifies the conversation's other members who, when it's
//!   delivered, are still in it, haven't muted or hidden it, haven't read
//!   past it and don't block the author either way. It isn't shown in the
//!   app: the conversation's unread count is.
//! - A recipient has one standing notification per conversation
//!   (`group_key`) for as long as something in it is unseen
//!   (`una_notify::outgoing`). A message bumps it and writes nothing else:
//!   no row and no job of its own, the email job being queued once per
//!   hold and the push job once per burst.
//! - Reading the conversation to its end, or writing in it, deletes the
//!   recipient's notification in the same transaction, so nothing is kept
//!   of messages read as they come, the held email finds nothing and the
//!   waiting push isn't sent. A reader never waits for it: one a job holds
//!   at that moment is left to the describer, which calls it done.
//! - Pushes wait `push_delay_seconds` from the first message of a burst
//!   (UNA skipped the participants who were in the talk; una-rs has no
//!   presence, so one read meanwhile is skipped instead), and after a push
//!   no other goes out about the conversation for `push_quiet_seconds`
//!   unless the recipient has seen what was pushed. Emails wait the hold
//!   every notification email waits, and then `email_quiet_seconds` in the
//!   same way, so an unread busy conversation isn't an email every hold.
//! - What an email or push says is read when it's made ([`Messages`]): the
//!   newest message the recipient hasn't seen, as plain text cut to
//!   [`EXCERPT_CHARS`] (UNA's default), so an edit is what's quoted and a
//!   deleted message isn't. That message's id is the mark the notification
//!   announces through: the same message is never pushed twice nor emailed
//!   twice, so a message that is sent and deleted announces nothing, not
//!   the one before it again. The text is never kept in the notification
//!   nor in a job.
//!
//! Mentions (`messages.mention`, UNA's `got_mention_ntfs`) are standing
//! notifications of their own, one per recipient and conversation while a
//! message after their read marker mentions them, worded from the newest
//! such message, never the same one twice, ended by reading past it. They
//! go past mute, as a mention is what a member of a busy talk mutes the
//! rest for, and a mentioned member isn't sent `messages.message` for that
//! message too ([`MessageSent`]'s recipients leave them out).

use std::collections::HashMap;
use std::time::Duration;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_core::Id;
use una_kernel::{AppState, Envelope};
use una_notify::Note;
use una_notify::outgoing::{Describer, Digest, Said, Timing, Waiting, Wording, excerpt};
use utoipa::ToSchema;

use crate::MessagesSettings;
use crate::events::{MessageMentioned, MessageSent};
use crate::view::ConversationKind;

pub(crate) const KIND: &str = "messages.message";
pub(crate) const MENTION: &str = "messages.mention";

/// Characters of a message an email or push quotes: UNA's
/// `PARAM_PUSH_NOTIFICATIONS_DEFAULT_SYMBOLS_NUM`.
pub const EXCERPT_CHARS: usize = 190;

/// Unseen messages counted at most; more read as "99+".
const COUNTED: i64 = 100;

/// Names a group without a title is called by.
const NAMED: i64 = 3;

/// The `data` of a `messages.message` notification. The message's text is
/// never stored with it: it's read when the email or push is made.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MessageNote {
    /// The conversation with new messages.
    pub conversation_id: Id,
}

/// The notification a recipient has for `conversation` while it's unread.
pub(crate) fn group_key(conversation: Id) -> String {
    format!("{KIND}:{conversation}")
}

/// The `data` of a `messages.mention` notification: the message that
/// mentioned the recipient last. Its text is read when the email or push
/// is made.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MentionNote {
    pub conversation_id: Id,
    pub message_id: Id,
}

/// The mention notification a recipient has for `conversation` while a
/// message they haven't read mentions them.
pub(crate) fn mention_key(conversation: Id) -> String {
    format!("{MENTION}:{conversation}")
}

/// Notifies the members a message mentions anew who still get it now:
/// still members, the message still there and mentioning them, not read
/// past, and nobody blocking either way. Mute doesn't stop a mention.
pub(crate) async fn mentioned(
    state: &AppState,
    e: Envelope<MessageMentioned>,
) -> anyhow::Result<()> {
    let MessageMentioned {
        message_id,
        conversation_id,
        author_id,
        mentioned,
    } = e.event;
    if mentioned.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = mentioned.iter().map(|id| id.get()).collect();
    let still = sqlx::query_scalar!(
        r#"SELECT m.profile_id AS "id: Id" FROM conversation_members m
           JOIN messages x ON x.id = $3 AND x.conversation_id = m.conversation_id AND x.deleted_at IS NULL
           JOIN message_mentions mm ON mm.message_id = x.id AND mm.profile_id = m.profile_id
           WHERE m.conversation_id = $1 AND m.profile_id = ANY($2) AND m.profile_id <> $4
             AND m.left_at IS NULL AND coalesce(m.last_read_message_id, 0) < $3
             AND coalesce(messages_context_member(m.conversation_id, m.profile_id), false)
             AND NOT EXISTS (SELECT 1 FROM blocks b
                             WHERE (b.blocker_id = m.profile_id AND b.blocked_id = $4)
                                OR (b.blocked_id = m.profile_id AND b.blocker_id = $4))"#,
        conversation_id.get(),
        &ids,
        message_id.get(),
        author_id.get(),
    )
    .fetch_all(state.db().rw())
    .await?;
    let notes = still
        .into_iter()
        .map(|recipient| Note {
            data: json!(MentionNote {
                conversation_id,
                message_id
            }),
            ..Note::new(recipient, MENTION, author_id, mention_key(conversation_id))
        })
        .collect();
    una_notify::deliver_all(state, e.id, notes).await
}

/// Notifies the recipients of a message who still get it now: one query
/// says who, and each gets their standing notification bumped.
pub(crate) async fn sent(state: &AppState, e: Envelope<MessageSent>) -> anyhow::Result<()> {
    let MessageSent {
        message_id,
        conversation_id,
        author_id,
        recipients,
    } = e.event;
    if recipients.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = recipients.iter().map(|id| id.get()).collect();
    let still = sqlx::query_scalar!(
        r#"SELECT m.profile_id AS "id: Id" FROM conversation_members m
           JOIN messages x ON x.id = $3 AND x.conversation_id = m.conversation_id AND x.deleted_at IS NULL
           WHERE m.conversation_id = $1 AND m.profile_id = ANY($2) AND m.profile_id <> $4
             AND m.left_at IS NULL AND NOT m.muted AND m.hidden_at IS NULL
             AND coalesce(m.last_read_message_id, 0) < $3
             AND coalesce(messages_context_member(m.conversation_id, m.profile_id), false)
             AND NOT EXISTS (SELECT 1 FROM blocks b
                             WHERE (b.blocker_id = m.profile_id AND b.blocked_id = $4)
                                OR (b.blocked_id = m.profile_id AND b.blocker_id = $4))"#,
        conversation_id.get(),
        &ids,
        message_id.get(),
        author_id.get(),
    )
    .fetch_all(state.db().rw())
    .await?;
    let notes = still
        .into_iter()
        .map(|recipient| Note {
            data: json!(MessageNote { conversation_id }),
            ..Note::new(recipient, KIND, author_id, group_key(conversation_id))
        })
        .collect();
    una_notify::deliver_all(state, e.id, notes).await
}

/// Ends `profile`'s notification of `conversation` when nothing in it is
/// left unseen: it has read to the end, or written there. On `conn`, the
/// transaction that moved its read marker.
pub(crate) async fn caught_up(
    conn: &mut sqlx::PgConnection,
    conversation: Id,
    profile: Id,
) -> una_core::Result<()> {
    let unseen = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM conversation_members m JOIN messages x ON x.conversation_id = m.conversation_id
               WHERE m.conversation_id = $1 AND m.profile_id = $2
                 AND x.id > coalesce(m.last_read_message_id, 0)
                 AND x.author_id IS DISTINCT FROM $2 AND x.deleted_at IS NULL) AS "unseen!""#,
        conversation.get(),
        profile.get(),
    )
    .fetch_one(&mut *conn)
    .await?;
    if !unseen {
        una_notify::forget(&mut *conn, profile, &group_key(conversation)).await?;
        una_notify::forget(conn, profile, &mention_key(conversation)).await?;
    }
    Ok(())
}

/// Words `messages.message` when it goes out, and says whether it still
/// should.
pub(crate) struct Messages;

impl Describer for Messages {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn timing(&self, state: &AppState) -> Timing {
        let settings = state.settings().get::<MessagesSettings>();
        Timing {
            push_delay: Duration::from_secs(u64::from(settings.push_delay_seconds)),
            push_quiet: Duration::from_secs(u64::from(settings.push_quiet_seconds)),
            email_quiet: Duration::from_secs(u64::from(settings.email_quiet_seconds)),
        }
    }

    fn describe<'a>(
        &'a self,
        state: &'a AppState,
        recipient: Id,
        rows: &'a [Waiting],
        locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Vec<Said>>> {
        Box::pin(describe(state, recipient, rows, locale))
    }

    fn digest(&self) -> Option<Digest> {
        Some(Digest {
            template: "messages.notification.message.digest",
            path: "/messages",
        })
    }

    fn badge<'a>(
        &'a self,
        state: &'a AppState,
        recipient: Id,
    ) -> BoxFuture<'a, anyhow::Result<i64>> {
        Box::pin(async move {
            // As `GET /me/messages/unread-count` counts them, for every
            // profile of the account, as the badge's other part is.
            Ok(sqlx::query_scalar!(
                r#"SELECT count(*) AS "n!" FROM conversation_members m
                   JOIN profiles p ON p.id = m.profile_id
                   JOIN conversations c ON c.id = m.conversation_id
                   WHERE p.account_id = (SELECT account_id FROM profiles WHERE id = $1)
                     AND m.left_at IS NULL AND m.hidden_at IS NULL
                     AND m.last_other_message_id > coalesce(m.last_read_message_id, 0)
                     AND EXISTS (SELECT 1 FROM messages x
                                 WHERE x.conversation_id = m.conversation_id
                                   AND x.id > coalesce(m.last_read_message_id, 0)
                                   AND x.author_id IS DISTINCT FROM m.profile_id AND x.deleted_at IS NULL
                                   AND (c.kind = 'direct' OR NOT EXISTS (
                                       SELECT 1 FROM blocks b
                                       WHERE b.blocker_id = m.profile_id AND b.blocked_id = x.author_id)))"#,
                recipient.get(),
            )
            .fetch_one(state.db().rw())
            .await?)
        })
    }
}

/// What the recipient's member row and the newest message it hasn't seen
/// say of one conversation.
struct Unseen {
    kind: ConversationKind,
    title: Option<String>,
    left: bool,
    /// Muted, or hidden until the next message.
    silenced: bool,
    /// How far the recipient has read.
    seen: i64,
    /// The newest unseen message.
    newest: Option<Id>,
    author: Option<Id>,
    text: Option<String>,
    media: bool,
    count: i64,
}

impl Unseen {
    /// Whether it's called by its members: a direct conversation, or a
    /// group without a name.
    fn untitled(&self) -> bool {
        self.kind != ConversationKind::Group
            || self.title.as_deref().is_none_or(|t| t.trim().is_empty())
    }

    /// Whether anything goes out about it now.
    fn sends(&self) -> bool {
        !self.left && !self.silenced && self.count > 0 && self.newest.is_some()
    }
}

async fn describe(
    state: &AppState,
    recipient: Id,
    rows: &[Waiting],
    locale: &str,
) -> anyhow::Result<Vec<Said>> {
    let conversation_of = |row: &Waiting| -> Option<Id> {
        serde_json::from_value::<MessageNote>(row.data.clone())
            .ok()
            .map(|n| n.conversation_id)
    };
    let mut conversations: Vec<i64> = rows
        .iter()
        .filter_map(conversation_of)
        .map(Id::get)
        .collect();
    conversations.sort_unstable();
    conversations.dedup();
    if conversations.is_empty() {
        return Ok(vec![Said::Done; rows.len()]);
    }
    let found = load_unseen(state, recipient, &conversations).await?;
    let names = member_names(state, recipient, &found).await?;
    Ok(rows
        .iter()
        .map(|row| {
            let Some(conversation) = conversation_of(row) else {
                return Said::Done;
            };
            let Some(unseen) = found.get(&conversation) else {
                return Said::Done;
            };
            said(state, locale, conversation, unseen, &names)
        })
        .collect())
}

/// What is unseen in each of `conversations` for the recipient.
async fn load_unseen(
    state: &AppState,
    recipient: Id,
    conversations: &[i64],
) -> anyhow::Result<HashMap<Id, Unseen>> {
    // Messages the recipient hasn't seen: after its marker, by others, not
    // deleted, and not by anyone it blocks or who blocks it.
    let found = sqlx::query!(
        r#"SELECT c.id AS "id: Id", c.kind AS "kind: ConversationKind", c.title,
                  (m.left_at IS NOT NULL OR NOT coalesce(messages_context_member(c.id, $1), false)) AS "left!",
                  (m.muted OR m.hidden_at IS NOT NULL) AS "silenced!",
                  coalesce(m.last_read_message_id, 0) AS "seen!",
                  l.id AS "newest?: Id", l.author_id AS "author?: Id", l.body_text AS "text?",
                  EXISTS (SELECT 1 FROM message_media mm WHERE mm.message_id = l.id) AS "media!",
                  (SELECT count(*) FROM (
                       SELECT 1 FROM messages x
                       WHERE x.conversation_id = c.id AND x.id > coalesce(m.last_read_message_id, 0)
                         AND x.author_id IS DISTINCT FROM $1 AND x.deleted_at IS NULL
                         AND NOT EXISTS (SELECT 1 FROM blocks b
                                         WHERE (b.blocker_id = $1 AND b.blocked_id = x.author_id)
                                            OR (b.blocked_id = $1 AND b.blocker_id = x.author_id))
                       LIMIT $3) u) AS "count!"
           FROM conversations c
           JOIN conversation_members m ON m.conversation_id = c.id AND m.profile_id = $1
           LEFT JOIN LATERAL (
               SELECT x.id, x.author_id, x.body_text FROM messages x
               WHERE x.conversation_id = c.id AND x.id > coalesce(m.last_read_message_id, 0)
                 AND x.author_id IS DISTINCT FROM $1 AND x.deleted_at IS NULL
                 AND NOT EXISTS (SELECT 1 FROM blocks b
                                 WHERE (b.blocker_id = $1 AND b.blocked_id = x.author_id)
                                    OR (b.blocked_id = $1 AND b.blocker_id = x.author_id))
               ORDER BY x.id DESC LIMIT 1) l ON true
           WHERE c.id = ANY($2)"#,
        recipient.get(),
        conversations,
        COUNTED,
    )
    .fetch_all(state.db().rw())
    .await?;
    Ok(found
        .into_iter()
        .map(|r| {
            (
                r.id,
                Unseen {
                    kind: r.kind,
                    title: r.title,
                    left: r.left,
                    silenced: r.silenced,
                    seen: r.seen,
                    newest: r.newest,
                    author: r.author,
                    text: r.text,
                    media: r.media,
                    count: r.count,
                },
            )
        })
        .collect())
}

/// The members conversations without a name are called by, and the names
/// of those and of the newest messages' authors.
struct Names {
    members: HashMap<Id, Vec<Id>>,
    names: HashMap<Id, String>,
}

async fn member_names(
    state: &AppState,
    recipient: Id,
    found: &HashMap<Id, Unseen>,
) -> anyhow::Result<Names> {
    // The other members a conversation without a name is called by: read
    // only for those that go out and have none.
    let unnamed: Vec<i64> = found
        .iter()
        .filter(|(_, unseen)| unseen.sends() && unseen.untitled())
        .map(|(id, _)| id.get())
        .collect();
    let named = if unnamed.is_empty() {
        Vec::new()
    } else {
        sqlx::query!(
            r#"SELECT conversation_id AS "conversation_id!: Id", profile_id AS "profile_id!: Id" FROM (
                   SELECT conversation_id, profile_id,
                          row_number() OVER (PARTITION BY conversation_id ORDER BY joined_at, profile_id) AS n
                   FROM conversation_members
                   WHERE conversation_id = ANY($2) AND profile_id <> $1 AND left_at IS NULL) t
               WHERE n <= $3
               ORDER BY conversation_id, n"#,
            recipient.get(),
            &unnamed,
            NAMED,
        )
        .fetch_all(state.db().rw())
        .await?
    };
    let mut members: HashMap<Id, Vec<Id>> = HashMap::new();
    for row in &named {
        members
            .entry(row.conversation_id)
            .or_default()
            .push(row.profile_id);
    }
    let mut profile_ids: Vec<Id> = named.iter().map(|r| r.profile_id).collect();
    profile_ids.extend(
        found
            .values()
            .filter(|unseen| unseen.sends())
            .filter_map(|unseen| unseen.author),
    );
    let names: HashMap<Id, String> = una_identity::load_profiles_by_ids(state, &profile_ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p.display_name))
        .collect();
    Ok(Names { members, names })
}

/// What one conversation's notification says now.
fn said(state: &AppState, locale: &str, conversation: Id, unseen: &Unseen, names: &Names) -> Said {
    let Names { members, names } = names;
    let i18n = state.i18n();
    let fallback =
        |key: &str| i18n.translate(locale, &format!("messages.notification.message.{key}"), &[]);
    // Gone from it, or nothing left unseen: done with. Muted or
    // hidden: kept, with what it has announced, for when it isn't.
    if unseen.left || unseen.count == 0 {
        return Said::Done;
    }
    let Some(newest) = unseen.newest else {
        return Said::Done;
    };
    if unseen.silenced {
        return Said::Wait;
    }
    let title = if unseen.untitled() {
        members
            .get(&conversation)
            .into_iter()
            .flatten()
            .filter_map(|p| names.get(p).cloned())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        unseen
            .title
            .as_deref()
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let title = if title.trim().is_empty() {
        fallback("untitled")
    } else {
        title
    };
    let text = excerpt(unseen.text.as_deref().unwrap_or_default(), EXCERPT_CHARS);
    let text = if text.is_empty() && unseen.media {
        fallback("attachment")
    } else {
        text
    };
    let count = if unseen.count >= COUNTED {
        format!("{}+", COUNTED - 1)
    } else {
        unseen.count.to_string()
    };
    // A name always: an author whose profile is gone is "Someone".
    let actor = unseen
        .author
        .and_then(|a| names.get(&a).cloned())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| fallback("someone"));
    Said::Send(Wording {
        path: format!("/messages/{conversation}"),
        args: [
            ("actor", actor),
            ("others", "0".to_owned()),
            ("count", count),
            ("title", title),
            ("excerpt", text),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect(),
        mark: Some(newest.get()),
        seen: Some(unseen.seen),
    })
}

/// Words `messages.mention` when it goes out, and says whether it still
/// should: the newest message after the recipient's read marker that
/// mentions them, as for `messages.message`.
pub(crate) struct Mentions;

impl Describer for Mentions {
    fn kind(&self) -> &'static str {
        MENTION
    }

    fn timing(&self, state: &AppState) -> Timing {
        Messages.timing(state)
    }

    fn describe<'a>(
        &'a self,
        state: &'a AppState,
        recipient: Id,
        rows: &'a [Waiting],
        locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Vec<Said>>> {
        Box::pin(describe_mentions(state, recipient, rows, locale))
    }
}

async fn describe_mentions(
    state: &AppState,
    recipient: Id,
    rows: &[Waiting],
    locale: &str,
) -> anyhow::Result<Vec<Said>> {
    let conversation_of = |row: &Waiting| -> Option<Id> {
        serde_json::from_value::<MentionNote>(row.data.clone())
            .ok()
            .map(|n| n.conversation_id)
    };
    let mut conversations: Vec<i64> = rows
        .iter()
        .filter_map(conversation_of)
        .map(Id::get)
        .collect();
    conversations.sort_unstable();
    conversations.dedup();
    if conversations.is_empty() {
        return Ok(vec![Said::Done; rows.len()]);
    }
    // The newest mention the recipient hasn't read, by someone neither
    // blocks, in each conversation they're still in.
    let found = sqlx::query!(
        r#"SELECT c.id AS "id: Id", c.title,
                  (m.left_at IS NULL AND coalesce(messages_context_member(c.id, $1), false)) AS "member!",
                  coalesce(m.last_read_message_id, 0) AS "seen!",
                  l.id AS "newest?: Id", l.author_id AS "author?: Id", l.body_text AS "text?"
           FROM conversations c
           JOIN conversation_members m ON m.conversation_id = c.id AND m.profile_id = $1
           LEFT JOIN LATERAL (
               SELECT x.id, x.author_id, x.body_text FROM message_mentions mm
               JOIN messages x ON x.id = mm.message_id
               WHERE mm.profile_id = $1 AND mm.conversation_id = c.id
                 AND mm.message_id > GREATEST(coalesce(m.last_read_message_id, 0), coalesce(m.cleared_message_id, 0))
                 AND x.deleted_at IS NULL
                 AND NOT EXISTS (SELECT 1 FROM blocks b
                                 WHERE (b.blocker_id = $1 AND b.blocked_id = x.author_id)
                                    OR (b.blocked_id = $1 AND b.blocker_id = x.author_id))
               ORDER BY mm.message_id DESC LIMIT 1) l ON true
           WHERE c.id = ANY($2)"#,
        recipient.get(),
        &conversations,
    )
    .fetch_all(state.db().rw())
    .await?;
    let authors: Vec<Id> = found.iter().filter_map(|r| r.author).collect();
    let names: HashMap<Id, String> = una_identity::load_profiles_by_ids(state, &authors)
        .await?
        .into_iter()
        .map(|p| (p.id, p.display_name))
        .collect();
    let found: HashMap<Id, _> = found.into_iter().map(|r| (r.id, r)).collect();
    let i18n = state.i18n();
    let fallback =
        |key: &str| i18n.translate(locale, &format!("messages.notification.message.{key}"), &[]);
    Ok(rows
        .iter()
        .map(|row| {
            let Some(found) = conversation_of(row).and_then(|c| found.get(&c)) else {
                return Said::Done;
            };
            let (true, Some(newest)) = (found.member, found.newest) else {
                return Said::Done;
            };
            let title = found
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map_or_else(|| fallback("untitled"), str::to_owned);
            let actor = found
                .author
                .and_then(|a| names.get(&a).cloned())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| fallback("someone"));
            let text = excerpt(found.text.as_deref().unwrap_or_default(), EXCERPT_CHARS);
            Said::Send(Wording {
                path: format!("/messages/{}", found.id),
                args: [
                    ("actor", actor),
                    ("others", "0".to_owned()),
                    ("count", "1".to_owned()),
                    ("title", title),
                    ("excerpt", text),
                ]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
                mark: Some(newest.get()),
                seen: Some(found.seen),
            })
        })
        .collect())
}
