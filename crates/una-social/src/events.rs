//! Interactions that notifications and feeds react to.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommentCreated {
    pub comment_id: Id,
    pub target_id: Id,
    pub parent_id: Option<Id>,
    pub author_id: Id,
}

impl DomainEvent for CommentCreated {
    const TYPE: &'static str = "social.comment_created";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reacted {
    pub target_id: Id,
    pub profile_id: Id,
    pub kind: String,
}

impl DomainEvent for Reacted {
    const TYPE: &'static str = "social.reacted";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mentioned {
    pub content_id: Id,
    pub profile_id: Id,
    pub by_id: Id,
}

impl DomainEvent for Mentioned {
    const TYPE: &'static str = "social.mentioned";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reported {
    pub report_id: Id,
    /// The subject's type (`una_social::reports`): `content` in envelopes
    /// written before there were others.
    #[serde(default = "content")]
    pub subject_type: String,
    pub target_id: Id,
}

fn content() -> String {
    crate::reports::CONTENT.to_owned()
}

impl DomainEvent for Reported {
    const TYPE: &'static str = "social.reported";
}
