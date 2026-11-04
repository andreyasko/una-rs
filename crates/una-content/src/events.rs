//! Events any content module can publish, so other modules react to every
//! kind alike without depending on each of them.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

/// An item became visible beyond its author: published now, published
/// after processing, or approved by a moderator. The timeline records it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemPublished {
    pub item_id: Id,
    pub author_id: Id,
    pub anonymous: bool,
    pub context_id: Option<Id>,
}

impl DomainEvent for ItemPublished {
    const TYPE: &'static str = "content.item_published";
}
