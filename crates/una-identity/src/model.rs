use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "account_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum AccountStatus {
    Active,
    Suspended,
    Deleted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "profile_kind", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ProfileKind {
    Person,
    Organization,
    Group,
}

impl ProfileKind {
    /// The kind as the API and `profiles.kind` write it: `person`. Its
    /// pages' address is its type's (`AppState::profile_types`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Organization => "organization",
            Self::Group => "group",
        }
    }
}

/// The sections of a person's and an organization's page, each a path
/// under it (`/people/{id}/followers`): what the profile says of itself,
/// its content by kind, and its connections.
pub const PROFILE_SECTIONS: &[&str] = &["about", "content", "followers", "following", "friends"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "profile_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ProfileStatus {
    Active,
    Pending,
    Suspended,
    /// Being deleted: gone for everyone while a job removes what it owns.
    Deleted,
    /// Out of its workspace: nobody acts as it or finds it, and what it
    /// wrote stays under its name.
    Left,
}

impl ProfileStatus {
    /// Whether its account may no longer act as it, nor see it as its owner.
    pub fn over(self) -> bool {
        matches!(self, Self::Deleted | Self::Left)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "session_kind", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    /// Cookie session for browsers, protected by a CSRF header.
    Web,
    /// Bearer token for native apps and other non-browser clients.
    Native,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "token_purpose", rename_all = "snake_case")]
pub(crate) enum TokenPurpose {
    EmailVerify,
    PasswordReset,
    MfaChallenge,
    OauthCode,
    EmailConfirm,
}
