//! Timeline events.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

/// An activity was recorded; its fan-out into home inboxes follows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityCreated {
    pub activity_id: Id,
}

impl DomainEvent for ActivityCreated {
    const TYPE: &'static str = "timeline.activity_created";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reposted {
    pub activity_id: Id,
    pub object_id: Id,
    pub actor_id: Id,
}

impl DomainEvent for Reposted {
    const TYPE: &'static str = "timeline.reposted";
}
