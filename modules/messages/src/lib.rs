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
//!
//! Not yet ported: calls, reactions, message search, and email or push
//! notifications of new messages (`messages.sent` is announced for them).

mod conversations;
pub mod events;
mod messages;
mod stream;
mod view;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_kernel::{
    AppState, Manifest, Module, PermissionSpec, Quota, Registrar, SettingsGroup, roles,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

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
            depends_on: &["identity", "graph", "media", "realtime"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.settings::<MessagesSettings>();
        r.install(|state: AppState| async move {
            state
                .ext::<una_realtime::SyncSources>()
                .install(Arc::new(stream::ConversationsSync));
            Ok(())
        });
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
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct MessagesSettings {
    /// Members a group conversation may have, its owner included.
    pub max_members: u32,
    /// Characters of text one message may have.
    pub max_length: u32,
}

impl Default for MessagesSettings {
    fn default() -> Self {
        Self {
            max_members: 50,
            max_length: 4_000,
        }
    }
}

impl SettingsGroup for MessagesSettings {
    const KEY: &'static str = "messages";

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
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}
