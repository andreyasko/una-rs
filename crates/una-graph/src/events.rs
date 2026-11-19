//! Graph changes other modules react to, such as feeds and notifications.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Followed {
    pub follower_id: Id,
    pub followee_id: Id,
}

impl DomainEvent for Followed {
    const TYPE: &'static str = "graph.followed";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Unfollowed {
    pub follower_id: Id,
    pub followee_id: Id,
}

impl DomainEvent for Unfollowed {
    const TYPE: &'static str = "graph.unfollowed";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FriendRequested {
    pub from_id: Id,
    pub to_id: Id,
}

impl DomainEvent for FriendRequested {
    const TYPE: &'static str = "graph.friend_requested";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Befriended {
    /// The profile that accepted the request.
    pub accepted_by: Id,
    pub requested_by: Id,
}

impl DomainEvent for Befriended {
    const TYPE: &'static str = "graph.befriended";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Blocked {
    pub blocker_id: Id,
    pub blocked_id: Id,
}

impl DomainEvent for Blocked {
    const TYPE: &'static str = "graph.blocked";
}

/// A block was lifted: what it hid may be seen again.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Unblocked {
    pub blocker_id: Id,
    pub blocked_id: Id,
}

impl DomainEvent for Unblocked {
    const TYPE: &'static str = "graph.unblocked";
}
