//! Permissions modules declare, with the roles that hold them by default.
//! Sites override grants per role in the database (see the `acl` module).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Keys of the Studio family: which parts of Studio an account may use.
/// Studio roles of accounts hold them (the `acl` module's `studio_roles`);
/// member roles never do, `admin` included.
pub const STUDIO_PREFIX: &str = "studio.";

/// Whether `permission` is of the Studio family.
pub fn is_studio(permission: &str) -> bool {
    permission.starts_with(STUDIO_PREFIX)
}

/// Built-in role keys. `admin` holds every declared member permission
/// without quotas, by declaration: the `acl` module adds it to every
/// permission's default holders, and a site's override for it counts as for
/// any role. It holds no Studio permission ([`is_studio`]). Checks ask for a permission, never for one of these by name
/// (`role_names_are_not_checked` in the guardrails).
pub mod roles {
    pub const GUEST: &str = "guest";
    /// UNA's level 2, *Account*: a signed-in account in good standing that
    /// acts as no profile holds it in place of `member`, with the roles
    /// granted to the account itself. It is for what belongs to the person
    /// (making a profile) and nothing that needs an identity.
    pub const ACCOUNT: &str = "account";
    pub const UNCONFIRMED: &str = "unconfirmed";
    pub const PENDING: &str = "pending";
    pub const SUSPENDED: &str = "suspended";
    pub const MEMBER: &str = "member";
    pub const PREMIUM: &str = "premium";
    pub const MODERATOR: &str = "moderator";
    pub const ADMIN: &str = "admin";
    /// A guest of a workspace, in place of `member`: it may take part in the
    /// groups it was asked into, and sees nothing else (`docs/workspaces.md`).
    pub const WORKSPACE_GUEST: &str = "workspace_guest";
    /// Who runs a workspace, its owners and admins, beside `member`. It opens
    /// nothing its holder isn't shown; the site's `admin` has no part in it.
    pub const WORKSPACE_ADMIN: &str = "workspace_admin";

    /// Roles of any signed-in account in good standing.
    pub const MEMBERS: &[&str] = &[MEMBER, PREMIUM, MODERATOR, ADMIN];
    /// [`MEMBERS`], and a workspace's guests: for taking part in what one was
    /// asked into, never for starting something or finding people.
    pub const PARTICIPANTS: &[&str] = &[MEMBER, PREMIUM, MODERATOR, ADMIN, WORKSPACE_GUEST];
    /// Everyone, signed in or not, except suspended accounts.
    pub const EVERYONE: &[&str] = &[
        GUEST,
        ACCOUNT,
        UNCONFIRMED,
        PENDING,
        MEMBER,
        PREMIUM,
        MODERATOR,
        ADMIN,
        WORKSPACE_GUEST,
    ];
    /// Every signed-in account, unconfirmed and pending ones too.
    pub const SIGNED_IN: &[&str] = &[
        ACCOUNT,
        UNCONFIRMED,
        PENDING,
        MEMBER,
        PREMIUM,
        MODERATOR,
        ADMIN,
        WORKSPACE_GUEST,
    ];
    /// Every account in good standing, acting as a profile or as itself:
    /// for what belongs to the person, such as making a profile.
    pub const ACCOUNTS: &[&str] = &[ACCOUNT, MEMBER, PREMIUM, MODERATOR, ADMIN, WORKSPACE_GUEST];
    pub const STAFF: &[&str] = &[MODERATOR, ADMIN];
    /// Who handles reports: the site's staff, and in a workspace those who
    /// run it.
    pub const REPORT_HANDLERS: &[&str] = &[MODERATOR, ADMIN, WORKSPACE_ADMIN];
    /// Roles that follow from an account's state (signed in or not, acting
    /// as no profile, email confirmed, pending, suspended) or its part in a
    /// workspace, and are never
    /// granted: `una_acl` refuses them (`role_not_assignable`).
    pub const DERIVED: &[&str] = &[
        GUEST,
        ACCOUNT,
        MEMBER,
        UNCONFIRMED,
        PENDING,
        SUSPENDED,
        WORKSPACE_GUEST,
        WORKSPACE_ADMIN,
    ];
    /// A permission only admins hold unless a site grants it.
    pub const ADMIN_ONLY: &[&str] = &[ADMIN];
}

#[derive(Debug, Clone, Copy)]
pub struct PermissionSpec {
    /// Prefixed with the module name: `posts.create`.
    pub key: &'static str,
    pub description: &'static str,
    /// Roles granted this permission unless a site overrides it. `admin`
    /// holds it whether or not it is listed.
    pub granted_to: &'static [&'static str],
    /// Default rate cap for every granted role except `admin`, which holds
    /// every permission with no quota unless a site overrides it.
    pub quota: Option<Quota>,
    /// Reaches data its owner didn't share with the holder (another
    /// member's private messages, hidden profile fields, items whose
    /// audience leaves the holder out). Holding it isn't using it: a holder
    /// opens it for a while with a stated reason (an elevation, `una_acl`),
    /// and each item read under it is audited. A sensitive permission has
    /// no default holders, `admin` included: a site grants it on purpose.
    pub sensitive: bool,
}

/// At most `count` uses per `period_secs`; a period of 0 is a lifetime cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Quota {
    pub count: u32,
    pub period_secs: u32,
}
