//! Post lifecycle events; the timeline turns `PostPublished` into activity.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

/// A post became visible beyond its author: published now, published on
/// schedule, or approved by a moderator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostPublished {
    pub post_id: Id,
    pub author_id: Id,
    pub anonymous: bool,
    pub context_id: Option<Id>,
}

impl DomainEvent for PostPublished {
    const TYPE: &'static str = "posts.published";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostUpdated {
    pub post_id: Id,
}

impl DomainEvent for PostUpdated {
    const TYPE: &'static str = "posts.updated";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostDeleted {
    pub post_id: Id,
}

impl DomainEvent for PostDeleted {
    const TYPE: &'static str = "posts.deleted";
}
