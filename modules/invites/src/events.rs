use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

/// Someone joined with an invitation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InviteAccepted {
    pub invite_id: Id,
    /// `None` for an invitation the site sent (an approved request).
    pub inviter_id: Option<Id>,
    pub account_id: Id,
    pub profile_id: Id,
}

impl DomainEvent for InviteAccepted {
    const TYPE: &'static str = "invites.accepted";
}
