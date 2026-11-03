//! Discussion lifecycle events; the timeline turns `DiscussionStarted`
//! into activity.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscussionStarted {
    pub discussion_id: Id,
    pub author_id: Id,
    pub context_id: Option<Id>,
}

impl DomainEvent for DiscussionStarted {
    const TYPE: &'static str = "discussions.started";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscussionUpdated {
    pub discussion_id: Id,
}

impl DomainEvent for DiscussionUpdated {
    const TYPE: &'static str = "discussions.updated";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscussionDeleted {
    pub discussion_id: Id,
}

impl DomainEvent for DiscussionDeleted {
    const TYPE: &'static str = "discussions.deleted";
}
