//! Discussion lifecycle events. Starting one is announced with the shared
//! `una_content::ItemPublished`, which the timeline records.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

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
