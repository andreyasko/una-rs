//! Events other modules can subscribe to.

use chrono::{DateTime, Utc};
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

/// A person or organization profile went: deleted by its owner
/// (`DELETE /profiles/{id}`), or with its account (`POST /me/delete`, or a
/// full import of a UNA that has the account no more), whose profiles are
/// suspended. Published in the deletion's transaction, once a
/// profile. Modules clean up what they hold of it from here, each
/// idempotently.
///
/// `identity.erase_earlier` publishes it again, with its account when that
/// is deleted too, for one deleted before its erasure was built.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileDeleted {
    pub profile_id: Id,
    pub account_id: Id,
    /// Its owner asked for what it wrote to go too: its items, comments and
    /// messages, erased in the background a batch at a time.
    #[serde(default)]
    pub delete_content: bool,
    /// It went with its account: what it marked (reactions, votes, saves)
    /// goes too, whatever `delete_content` says.
    #[serde(default)]
    pub account_deleted: bool,
}

impl ProfileDeleted {
    /// Whether what it marked (reactions, votes, poll votes, favorites,
    /// saved messages) is erased: with its account always, alone only with
    /// what it wrote.
    pub fn erases_marks(&self) -> bool {
        self.delete_content || self.account_deleted
    }
}

/// A profile is out of its workspace: its person left it, or was taken out.
/// Published in the same transaction. What it belonged to there goes; what
/// it wrote stays. It may be asked back, as the same profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileLeft {
    pub profile_id: Id,
    pub account_id: Id,
}

impl DomainEvent for ProfileLeft {
    const TYPE: &'static str = "identity.profile_left";
}

impl DomainEvent for ProfileDeleted {
    const TYPE: &'static str = "identity.profile_deleted";
}

/// An account is deleted, whatever deleted it: published once, as what
/// identity kept of it is erased. For modules that keep rows by account;
/// what they keep by profile goes with [`ProfileDeleted`], which an account
/// with no profile has none of.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountDeleted {
    pub account_id: Id,
}

impl DomainEvent for AccountDeleted {
    const TYPE: &'static str = "identity.account_deleted";
}

/// An account was used again after `dormant_days` away.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountReturned {
    pub account_id: Id,
    /// When it was last used before.
    pub away_since: DateTime<Utc>,
}

impl DomainEvent for AccountReturned {
    const TYPE: &'static str = "identity.account_returned";
}
