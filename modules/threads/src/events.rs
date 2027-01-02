//! What happens to messages, for other modules. A message held for a
//! moderator is posted once it is approved.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessagePosted {
    pub message_id: Id,
    pub channel_id: Id,
    /// The message it replies to; `None` for one that starts a thread.
    pub parent_id: Option<Id>,
    pub author_id: Id,
}

impl DomainEvent for MessagePosted {
    const TYPE: &'static str = "threads.message_posted";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageEdited {
    pub message_id: Id,
    pub revision: i32,
}

impl DomainEvent for MessageEdited {
    const TYPE: &'static str = "threads.message_edited";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageDeleted {
    pub message_id: Id,
}

impl DomainEvent for MessageDeleted {
    const TYPE: &'static str = "threads.message_deleted";
}
