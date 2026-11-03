//! Events other modules can subscribe to.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

use crate::model::ProfileKind;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountRegistered {
    pub account_id: Id,
    pub profile_id: Id,
}

impl DomainEvent for AccountRegistered {
    const TYPE: &'static str = "identity.account_registered";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileCreated {
    pub profile_id: Id,
    pub account_id: Id,
    pub kind: ProfileKind,
}

impl DomainEvent for ProfileCreated {
    const TYPE: &'static str = "identity.profile_created";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileUpdated {
    pub profile_id: Id,
}

impl DomainEvent for ProfileUpdated {
    const TYPE: &'static str = "identity.profile_updated";
}
