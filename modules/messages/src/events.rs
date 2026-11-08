//! What the messages module announces, for modules that react to messages
//! (email or push notifications, for example).

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

/// A message was sent. `recipients` are the conversation's other current
/// members who haven't muted it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageSent {
    pub message_id: Id,
    pub conversation_id: Id,
    pub author_id: Id,
    pub recipients: Vec<Id>,
}

impl DomainEvent for MessageSent {
    const TYPE: &'static str = "messages.sent";
}
