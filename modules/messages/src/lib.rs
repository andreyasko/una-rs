//! Private conversations: direct ones between two profiles, and groups
//! with an owner, their messages, read markers and typing.
//!
//! Redesigned on `una-realtime` rather than ported: UNA's messenger has
//! Jitsi calls, lots, reactions and jots, and convos is a mailbox. Here a
//! conversation is a list of messages and its members; members are told of
//! every change over realtime (ids only), and clients keep conversations
//! current through the change stream (`conversations` source).
//!
//! - A direct conversation is unique per pair of profiles. "Deleting" one
//!   hides it for the viewer until the next message; blocking either way
//!   stops it from starting and stops messages into it.
//! - A group has an owner, who names it and adds and removes members; anyone
//!   may leave. When the owner leaves, the longest-standing member takes
//!   over.
//! - Messages are sanitized rich text with up to 10 uploads. Deleting one
//!   leaves a tombstone.
//! - Members react to a message with emoji of the site's list
//!   (`messages.reactions`), each emoji once per member; a deleted message
//!   loses its reactions, and a group member doesn't see the reactions of
//!   profiles it blocks.
//! - Members find a conversation's messages by their words, and their
//!   conversations by title or member name; history opens at a message
//!   either way (`from`, `order`). Words are indexed by a trigger, and
//!   messages from before search by a job ([`search`]).
//! - Members save messages to read again in one list, their own, from the
//!   conversations they're still in; their other devices are told.
//! - A member clears a conversation for themself: their history starts
//!   after its newest message then, and their search, saved messages and
//!   notifications follow; the others keep theirs.
//! - `@handle` in a message mentions a member the author may mention
//!   (resolved when it's written), who is notified (`messages.mention`,
//!   past mute) and sees how many unread messages mention them.
//! - A group or an event has a talk ([`talks`]) whose members follow its
//!   own, whose roles say who writes and moderates, and which goes with it.
//! - Staff holding the sensitive `messages.moderate` read a conversation
//!   they aren't in (`listMessages`, `getMessage`) only under an open
//!   elevation with a stated reason, each read audited for every member;
//!   they don't search it, react, save or write in it.
//! - New messages go out by email and push (the `messages.message`
//!   notification, never shown in the app): one per recipient and
//!   conversation while something in it is unseen, worded when it's sent
//!   from the newest message the recipient hasn't seen, never the same
//!   message twice, ended by reading the conversation, pushed after a short
//!   delay, and then quiet for a while on each channel ([`notify`]).
//!
//! Not yet ported: calls, and talks of pages.

mod conversations;
mod erase;
pub mod events;
mod export;
mod members;
mod messages;
pub mod notify;
pub mod reports;
pub mod search;
mod stream;
pub mod talks;
mod view;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_kernel::{
    AppState, Channel, Envelope, Manifest, Module, NotificationGroup, NotificationSpec,
    PermissionSpec, Quota, Registrar, SettingsGroup, roles,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub use members::ConversationMember;
pub use messages::{MAX_MEDIA, MessageOrder, bare_reaction, imported_body, reaction_of};
pub use view::{
    Conversation, ConversationContext, ConversationContextKind, ConversationKind,
    ConversationLastMessage, ConversationRole, ConversationSendRefusal, ConversationViewer,
    Message, MessageMention, MessageReaction, MessageReply, MessageViewer,
};

pub mod permissions {
    /// Send messages; quota 600 an hour.
    pub const SEND: &str = "messages.send";
    /// React to messages; quota 600 an hour.
    pub const REACT: &str = "messages.react";
    /// Start conversations; quota 60 an hour.
    pub const START: &str = "messages.start";
    /// Sensitive: read a conversation one isn't in, under an elevation,
    /// each read audited.
    pub const MODERATE: &str = "messages.moderate";
}

/// Realtime message kinds, sent to every current member.
pub mod kinds {
    pub const CREATED: &str = "messages.created";
    pub const UPDATED: &str = "messages.updated";
    pub const DELETED: &str = "messages.deleted";
    pub const READ: &str = "messages.read";
    pub const TYPING: &str = "messages.typing";
    pub const CONVERSATION: &str = "messages.conversation";
    pub const REACTED: &str = "messages.reacted";
    /// To the member alone, for their other devices: they cleared the
    /// conversation up to `message_id`.
    pub const CLEARED: &str = "messages.cleared";
    /// To the member alone, for their other devices: they saved a message
    /// (`saved: true`) or took it out of their saved ones.
    pub const SAVED: &str = "messages.saved";
}

pub struct MessagesModule;

impl Module for MessagesModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "messages",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["identity", "graph", "media", "realtime", "notify"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_notify::outgoing::Describers>();
        r.requires::<una_realtime::SyncSources>();
        jobs(r);
        install(r);
        notifications(r);
        talk_subscribers(r);
        block_subscribers(r);
        declare_permissions(r);
        r.sync_type(una_kernel::PayloadSpec::of::<view::Conversation>(
            "conversation",
            "A conversation, as `getConversation` answers it.",
        ));
        r.sync_type(una_kernel::PayloadSpec::of::<una_core::Page<view::Message>>(
            stream::MESSAGES,
            "A conversation's newest messages, as `listMessages` answers them with `limit=30`, named by the conversation.",
        ));
        r.routes(
            OpenApiRouter::new()
                .merge(conversations::routes())
                .merge(members::routes())
                .merge(messages::routes())
                .merge(talks::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

/// The settings, jobs, the erasure subscriber and the cron entries.
fn jobs(r: &mut Registrar<'_>) {
    r.settings::<MessagesSettings>();
    r.job::<search::IndexSearch>();
    r.job::<talks::DeleteTalk>();
    r.job::<talks::CloseTalks>();
    r.job::<erase::EraseMessages>();
    r.on(
        "erase_profile",
        |state: AppState, e: Envelope<una_identity::events::ProfileDeleted>| async move {
            if e.event.erases_marks() {
                erase::queue(&state, e.event.profile_id, e.event.delete_content).await?;
            }
            Ok(())
        },
    );
    // Closes the talks of groups and events deleted without saying so
    // (a report resolved by deleting, the importer).
    r.cron("messages.close_talks", "0 */10 * * * *", talks::CloseTalks);
    // Starts the indexing of messages from before search, and starts it
    // again should a run die; once it's done, a run reads one row.
    r.cron(
        "messages.index_search",
        "0 17 * * * *",
        search::IndexSearch::default(),
    );
}

/// What the module installs into other modules' registries.
fn install(r: &mut Registrar<'_>) {
    r.install(|state: AppState| async move {
        state
            .ext::<una_acl::Acl>()
            .switched(permissions::REACT, una_acl::Switch::Reactions);
        state
            .ext::<una_identity::export::ExportSources>()
            .install(Arc::new(export::MessagesExport))?;
        if let Some(dependents) = state.try_ext::<una_groups::Dependents>() {
            dependents.install(Arc::new(talks::TalksOfGroups));
        }
        if let Some(reports) = state.try_ext::<una_social::reports::Reports>() {
            reports.install(Arc::new(reports::MessageReports));
        }
        if let Some(holds) = state.try_ext::<una_social::erase::ErasureHolds>() {
            holds.install(Arc::new(erase::EventTalks));
        }
        state
            .ext::<una_realtime::SyncSources>()
            .install(Arc::new(stream::ConversationsSync));
        state
            .ext::<una_realtime::SyncSources>()
            .install(Arc::new(una_realtime::ViewSync {
                name: "messages",
                types: &[stream::MESSAGES],
                paths: stream::message_paths,
                refused: None,
            }));
        state
            .ext::<una_notify::outgoing::Describers>()
            .install(Arc::new(notify::Messages));
        state
            .ext::<una_notify::outgoing::Describers>()
            .install(Arc::new(notify::Mentions));
        Ok(())
    });
}

/// The notifications messages and mentions send, and their subscribers.
fn notifications(r: &mut Registrar<'_>) {
    r.notification(
        NotificationSpec::new::<notify::MessageNote>(
            notify::KIND,
            "Someone sent the recipient a private message. Never shown in the app, \
             where the conversation's unread count stands for it.",
        )
        .group(NotificationGroup::Personal)
        .channel(Channel::InApp, None)
        .email(true)
        .push(true),
    );
    r.notification(
        NotificationSpec::new::<notify::MentionNote>(
            notify::MENTION,
            "A message in a conversation of the recipient's mentions them. Never shown \
             in the app, where the conversation's count of mentions stands for it; sent \
             when the conversation is muted too.",
        )
        .group(NotificationGroup::Personal)
        .channel(Channel::InApp, None)
        .email(true)
        .push(true),
    );
    r.on(
        "notify",
        |state: AppState, e: Envelope<events::MessageSent>| async move {
            notify::sent(&state, e).await
        },
    );
    r.on(
        "mentioned",
        |state: AppState, e: Envelope<events::MessageMentioned>| async move {
            notify::mentioned(&state, e).await
        },
    );
}

fn talk_subscribers(r: &mut Registrar<'_>) {
    // Talks of groups and events follow who belongs to them. Each
    // reads who belongs now and puts back only whom it took out, so a
    // delivery twice, late or out of order changes nothing more.
    r.on(
        "group_joined",
        |state: AppState, e: Envelope<una_groups::events::MemberJoined>| async move {
            let context = talks::Context::Group(e.event.group_id);
            Ok(talks::follow(&state, context, e.event.profile_id).await?)
        },
    );
    r.on(
        "group_left",
        |state: AppState, e: Envelope<una_groups::events::MemberLeft>| async move {
            let context = talks::Context::Group(e.event.group_id);
            Ok(talks::follow(&state, context, e.event.profile_id).await?)
        },
    );
    r.on(
        "group_deleted",
        |state: AppState, e: Envelope<una_groups::events::GroupDeleted>| async move {
            Ok(talks::close(&state, talks::Context::Group(e.event.group_id)).await?)
        },
    );
    r.on(
        "event_answered",
        |state: AppState, e: Envelope<una_events::events::AttendanceChanged>| async move {
            let context = talks::Context::Event(e.event.event_id);
            Ok(talks::follow(&state, context, e.event.profile_id).await?)
        },
    );
    r.on(
        "event_deleted",
        |state: AppState, e: Envelope<una_events::events::EventDeleted>| async move {
            Ok(talks::close(&state, talks::Context::Event(e.event.event_id)).await?)
        },
    );
}

fn block_subscribers(r: &mut Registrar<'_>) {
    r.on(
        "blocked",
        |state: AppState, e: Envelope<una_graph::events::Blocked>| async move {
            Ok(conversations::blocked(&state, e.event.blocker_id, e.event.blocked_id).await?)
        },
    );
    r.on(
        "unblocked",
        |state: AppState, e: Envelope<una_graph::events::Unblocked>| async move {
            Ok(conversations::unblocked(&state, e.event.blocker_id, e.event.blocked_id).await?)
        },
    );
}

fn declare_permissions(r: &mut Registrar<'_>) {
    r.permission(PermissionSpec {
        key: permissions::SEND,
        description: "Send private messages.",
        granted_to: roles::PARTICIPANTS,
        quota: Some(Quota {
            count: 600,
            period_secs: 3_600,
        }),
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: permissions::REACT,
        description: "React to private messages.",
        granted_to: roles::PARTICIPANTS,
        quota: Some(Quota {
            count: 600,
            period_secs: 3_600,
        }),
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: permissions::START,
        description: "Start private conversations.",
        granted_to: roles::MEMBERS,
        quota: Some(Quota {
            count: 60,
            period_secs: 3_600,
        }),
        sensitive: false,
    });
    // Sensitive: nobody holds it until a site grants it, and a holder
    // opens it with a reason (`POST /me/elevations`), each read audited.
    r.permission(PermissionSpec {
        key: permissions::MODERATE,
        description: "Read private conversations one isn't in, opened with a stated reason, each read recorded.",
        granted_to: &[],
        quota: None,
        sensitive: true,
    });
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct MessagesSettings {
    /// Members a group conversation may have, its owner included.
    pub max_members: u32,
    /// Members a talk of a group or an event may have: a group or an event
    /// with more has none, and one who joins a full one's isn't added.
    /// Each message in a talk writes every member's row. 2 to 2000.
    pub max_talk_members: u32,
    /// Characters of text one message may have.
    pub max_length: u32,
    /// Seconds a push waits after the first message of a burst, so one
    /// read meanwhile (in an open conversation) isn't pushed and the burst
    /// is pushed once. 0 to 300; 0 pushes each message at once.
    pub push_delay_seconds: u32,
    /// Seconds after a push about a conversation during which more of its
    /// messages aren't pushed, unless the member has seen what was pushed.
    /// 0 to 86400; 0 pushes every burst.
    pub push_quiet_seconds: u32,
    /// Seconds after an email about a conversation before the next one
    /// about it, unless the member has seen what was emailed. 0 to 86400; 0
    /// emails every hold (`notify.email_hold_seconds`).
    pub email_quiet_seconds: u32,
    /// The emoji members may react to a message with, in the order a
    /// client offers them: 1 to 20, each 1 to 32 characters without
    /// spaces, none twice (a variation selector doesn't tell two apart),
    /// and none made only of characters that show nothing.
    pub reactions: Vec<String>,
}

/// Whether `c` shows nothing of its own: a variation selector, a joiner or
/// another zero-width character, a combining mark or a tag. A reaction made
/// only of these is refused.
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036f}'
        | '\u{1ab0}'..='\u{1aff}'
        | '\u{1dc0}'..='\u{1dff}'
        | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2064}'
        | '\u{20d0}'..='\u{20ff}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{fe20}'..='\u{fe2f}'
        | '\u{feff}'
        | '\u{e0000}'..='\u{e007f}'
        | '\u{e0100}'..='\u{e01ef}')
}

/// Reactions a site offers at most.
pub const MAX_REACTIONS: usize = 20;
/// Characters of one reaction at most.
pub const MAX_REACTION_CHARS: usize = 32;

/// The reactions offered unless a site picks its own: the fifteen UNA's
/// emoji picker (emoji-mart) shows as frequently used before a member has
/// used any, and five more of the most used, so that most of what a UNA
/// site's members reacted with is brought over.
fn default_reactions() -> Vec<String> {
    [
        "👍", "❤️", "😂", "😍", "😀", "😆", "😅", "😘", "😜", "😎", "😱", "😞", "😒", "😩", "😭",
        "😮", "😢", "🙏", "🎉", "🔥",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

impl Default for MessagesSettings {
    fn default() -> Self {
        Self {
            max_members: 50,
            max_talk_members: 500,
            max_length: 4_000,
            push_delay_seconds: 10,
            push_quiet_seconds: 300,
            email_quiet_seconds: 3_600,
            reactions: default_reactions(),
        }
    }
}

impl SettingsGroup for MessagesSettings {
    const KEY: &'static str = "messages";
    /// A content module's app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.content");

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if !(2..=500).contains(&self.max_members) {
            errors.push(FieldError::new(
                "max_members",
                "out_of_range",
                "Must be 2 to 500.",
            ));
        }
        if !(2..=2_000).contains(&self.max_talk_members) {
            errors.push(FieldError::new(
                "max_talk_members",
                "out_of_range",
                "Must be 2 to 2000.",
            ));
        }
        if !(1..=100_000).contains(&self.max_length) {
            errors.push(FieldError::new(
                "max_length",
                "out_of_range",
                "Must be 1 to 100000.",
            ));
        }
        if self.push_delay_seconds > 300 {
            errors.push(FieldError::new(
                "push_delay_seconds",
                "out_of_range",
                "Must be 0 to 300.",
            ));
        }
        if self.push_quiet_seconds > 86_400 {
            errors.push(FieldError::new(
                "push_quiet_seconds",
                "out_of_range",
                "Must be 0 to 86400.",
            ));
        }
        if self.email_quiet_seconds > 86_400 {
            errors.push(FieldError::new(
                "email_quiet_seconds",
                "out_of_range",
                "Must be 0 to 86400.",
            ));
        }
        if !(1..=MAX_REACTIONS).contains(&self.reactions.len()) {
            errors.push(FieldError::new(
                "reactions",
                "out_of_range",
                "Offer 1 to 20 reactions.",
            ));
        }
        let bare: Vec<String> = self.reactions.iter().map(|r| bare_reaction(r)).collect();
        for (n, reaction) in self.reactions.iter().enumerate() {
            let chars = reaction.chars().count();
            if !(1..=MAX_REACTION_CHARS).contains(&chars)
                || reaction
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control() || c == '/')
                || reaction.chars().all(invisible)
            {
                errors.push(FieldError::new(
                    "reactions",
                    "invalid",
                    "Each reaction is 1 to 32 characters, without spaces or slashes.",
                ));
            } else if bare[..n].contains(&bare[n]) {
                // As reactions are matched: a variation selector doesn't
                // tell two apart.
                errors.push(FieldError::new(
                    "reactions",
                    "duplicate",
                    "Offer each reaction once.",
                ));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}
