use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupCreated {
    pub group_id: Id,
    pub owner_id: Id,
}

impl DomainEvent for GroupCreated {
    const TYPE: &'static str = "groups.created";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinRequested {
    pub group_id: Id,
    pub profile_id: Id,
}

impl DomainEvent for JoinRequested {
    const TYPE: &'static str = "groups.join_requested";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinApproved {
    pub group_id: Id,
    pub profile_id: Id,
    pub by_id: Id,
}

impl DomainEvent for JoinApproved {
    const TYPE: &'static str = "groups.join_approved";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invited {
    pub group_id: Id,
    pub profile_id: Id,
    pub by_id: Id,
}

impl DomainEvent for Invited {
    const TYPE: &'static str = "groups.invited";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberJoined {
    pub group_id: Id,
    pub profile_id: Id,
}

impl DomainEvent for MemberJoined {
    const TYPE: &'static str = "groups.member_joined";
}

/// An active member left, was removed or was banned.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberLeft {
    pub group_id: Id,
    pub profile_id: Id,
}

impl DomainEvent for MemberLeft {
    const TYPE: &'static str = "groups.member_left";
}

/// A group was deleted: it's gone at once, and what was posted in it is
/// removed in the background (`groups.delete`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupDeleted {
    pub group_id: Id,
}

impl DomainEvent for GroupDeleted {
    const TYPE: &'static str = "groups.deleted";
}
