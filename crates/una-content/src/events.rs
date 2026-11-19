//! Events any content module can publish, so other modules react to every
//! kind alike without depending on each of them.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

/// An item of any kind became visible beyond its author: published now, on
/// schedule or after processing, or approved by a moderator. Every content
/// module announces its items with this one event, and the timeline
/// records it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemPublished {
    pub item_id: Id,
    /// The item's content kind, `post` or `photo`; empty in events written
    /// before 0.3.
    #[serde(default)]
    pub kind: String,
    pub author_id: Id,
    pub anonymous: bool,
    pub context_id: Option<Id>,
}

impl ItemPublished {
    pub fn new(
        kind: &str,
        item_id: Id,
        author_id: Id,
        anonymous: bool,
        context_id: Option<Id>,
    ) -> Self {
        Self {
            item_id,
            kind: kind.to_owned(),
            author_id,
            anonymous,
            context_id,
        }
    }

    /// The announcement of `item`, as its content row describes it.
    pub fn of(item: &crate::ContentMeta) -> Self {
        Self::new(
            &item.kind,
            item.id,
            item.author_id,
            item.anonymous,
            item.context_id,
        )
    }
}

impl DomainEvent for ItemPublished {
    const TYPE: &'static str = "content.item_published";
}

/// Profiles were added to the picks of an item with the audience
/// `selected` by an edit. The timeline gives them the item in their home
/// feeds, as fan-out gave it to those picked when it was published.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PicksAdded {
    pub item_id: Id,
    pub profiles: Vec<Id>,
}

impl DomainEvent for PicksAdded {
    const TYPE: &'static str = "content.picks_added";
}
