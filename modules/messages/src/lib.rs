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
//! - Staff with `messages.moderate` may read any conversation's messages.
//! - New messages go out by email and push (the `messages.message`
//!   notification, never shown in the app): one per recipient and
//!   conversation while something in it is unseen, worded when it's sent
//!   from the newest message the recipient hasn't seen, never the same
//!   message twice, ended by reading the conversation, pushed after a short
//!   delay, and then quiet for a while on each channel ([`notify`]).
//!
//! Not yet ported: calls, reactions and message search.

mod conversations;
pub mod events;
mod messages;
pub mod notify;
mod stream;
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

pub use messages::{MAX_MEDIA, imported_body};
pub use view::{
    Conversation, ConversationKind, ConversationLastMessage, ConversationRole, ConversationViewer,
    Message, MessageReply, MessageViewer,
};

pub mod permissions {
    /// Send messages; quota 600 an hour.
    pub const SEND: &str = "messages.send";
    /// Start conversations; quota 60 an hour.
    pub const START: &str = "messages.start";
    /// Read any conversation.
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
        r.settings::<MessagesSettings>();
        r.install(|state: AppState| async move {
            state
                .ext::<una_realtime::SyncSources>()
                .install(Arc::new(stream::ConversationsSync));
            state
                .ext::<una_notify::outgoing::Describers>()
                .install(Arc::new(notify::Messages));
            Ok(())
        });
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
        r.on(
            "notify",
            |state: AppState, e: Envelope<events::MessageSent>| async move {
                notify::sent(&state, e).await
            },
        );
        r.on(
            "blocked",
            |state: AppState, e: Envelope<una_graph::events::Blocked>| async move {
                Ok(conversations::blocked(&state, e.event.blocker_id, e.event.blocked_id).await?)
            },
        );
        r.on(
            "unblocked",
            |state: AppState, e: Envelope<una_graph::events::Unblocked>| async move {
                Ok(
                    conversations::unblocked(&state, e.event.blocker_id, e.event.blocked_id)
                        .await?,
                )
            },
        );
        r.permission(PermissionSpec {
            key: permissions::SEND,
            description: "Send private messages.",
            granted_to: roles::MEMBERS,
            quota: Some(Quota {
                count: 600,
                period_secs: 3_600,
            }),
        });
        r.permission(PermissionSpec {
            key: permissions::START,
            description: "Start private conversations.",
            granted_to: roles::MEMBERS,
            quota: Some(Quota {
                count: 60,
                period_secs: 3_600,
            }),
        });
        r.permission(PermissionSpec {
            key: permissions::MODERATE,
            description: "Read anyone's private conversations.",
            granted_to: roles::STAFF,
            quota: None,
        });
        r.sync_type(una_kernel::PayloadSpec::of::<view::Conversation>(
            "conversation",
            "A conversation, as `getConversation` answers it.",
        ));
        r.routes(
            OpenApiRouter::new()
                .merge(conversations::routes())
                .merge(messages::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct MessagesSettings {
    /// Members a group conversation may have, its owner included.
    pub max_members: u32,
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
}

impl Default for MessagesSettings {
    fn default() -> Self {
        Self {
            max_members: 50,
            max_length: 4_000,
            push_delay_seconds: 10,
            push_quiet_seconds: 300,
            email_quiet_seconds: 3_600,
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
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}
