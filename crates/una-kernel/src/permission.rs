//! Permissions modules declare, with the roles that hold them by default.
//! Sites override grants per role in the database (see the `acl` module).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Built-in role keys. `admin` holds every permission without quotas.
pub mod roles {
    pub const GUEST: &str = "guest";
    pub const UNCONFIRMED: &str = "unconfirmed";
    pub const PENDING: &str = "pending";
    pub const SUSPENDED: &str = "suspended";
    pub const MEMBER: &str = "member";
    pub const PREMIUM: &str = "premium";
    pub const MODERATOR: &str = "moderator";
    pub const ADMIN: &str = "admin";

    /// Roles of any signed-in account in good standing.
    pub const MEMBERS: &[&str] = &[MEMBER, PREMIUM, MODERATOR, ADMIN];
    /// Everyone, signed in or not, except suspended accounts.
    pub const EVERYONE: &[&str] = &[
        GUEST,
        UNCONFIRMED,
        PENDING,
        MEMBER,
        PREMIUM,
        MODERATOR,
        ADMIN,
    ];
    pub const STAFF: &[&str] = &[MODERATOR, ADMIN];
}

#[derive(Debug, Clone, Copy)]
pub struct PermissionSpec {
    /// Prefixed with the module name: `posts.create`.
    pub key: &'static str,
    pub description: &'static str,
    /// Roles granted this permission unless a site overrides it.
    pub granted_to: &'static [&'static str],
    /// Default rate cap for every granted role except `admin`.
    pub quota: Option<Quota>,
}

/// At most `count` uses per `period_secs`; a period of 0 is a lifetime cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Quota {
    pub count: u32,
    pub period_secs: u32,
}
