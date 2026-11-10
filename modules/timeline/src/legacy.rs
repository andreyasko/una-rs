//! Events posts and discussions published before 0.3, when each announced
//! itself; now every kind publishes `una_content::ItemPublished`. Only read,
//! never written: an upgrade may find some still in the outbox.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PostPublished {
    pub(crate) post_id: Id,
    pub(crate) author_id: Id,
    pub(crate) anonymous: bool,
    pub(crate) context_id: Option<Id>,
}

impl DomainEvent for PostPublished {
    const TYPE: &'static str = "posts.published";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct DiscussionStarted {
    pub(crate) discussion_id: Id,
    pub(crate) author_id: Id,
    pub(crate) context_id: Option<Id>,
}

impl DomainEvent for DiscussionStarted {
    const TYPE: &'static str = "discussions.started";
}
