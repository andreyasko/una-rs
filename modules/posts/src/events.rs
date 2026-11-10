//! Post lifecycle events. Publishing is announced with the shared
//! `una_content::ItemPublished`, which the timeline records.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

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
