//! Identity: accounts, sign-in, sessions, two-factor authentication and
//! profiles, plus the [`Viewer`] extractor every module uses to learn who is
//! making a request.
//!
//! Deliberate differences from UNA:
//! - Passwords use argon2id. Imported `sha1(md5())` hashes are upgraded at
//!   the first successful sign-in.
//! - Tokens come from the OS CSPRNG and are stored hashed. Each is single
//!   use and bound to one purpose.
//! - A sign-in always creates a new session, and the active profile belongs
//!   to the session.
//! - Two-factor checks apply to every sign-in path. Confirming an email never
//!   signs anyone in.
//! - Cookie sessions need a CSRF header on every unsafe request.

mod api;
mod crypto;
pub mod dashboard;
pub mod deletion;
pub mod devices;
mod erase;
pub mod events;
pub mod export;
pub mod external;
mod fields;
mod model;
mod privacy;
pub mod row_actions;
mod service;
mod service_accounts;
mod session_cache;
mod signup;
mod totp;
mod viewer;
mod workspace;

use std::time::Duration;

use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_kernel::{
    AppState, Job, Manifest, Module, PermissionSpec, Registrar, SettingsGroup, roles,
};

pub use api::{
    AccountStanding, CONFIRM_WINDOW_SECS, ListClass, Me, OAuthClient, OAuthSettings, ProfileImage,
    StandingAction, check_shows, me_of, profile_to_edit, recently_confirmed, rights_of,
    set_profile_image,
};
pub use crypto::hash_password;
pub use dashboard::{DashboardSource, DashboardSources, DashboardTile};
pub use devices::{PushDevice, SessionDevices, SessionDevicesSource};
pub use erase::retired_handles;
pub use external::{ExternalProviders, SignInSettings};
pub use fields::{
    FEW_CANDIDATES, FieldAudience, FieldFilter, FieldInput, FieldValue, FieldsForm, FieldsSave,
    FieldsWrite, FilterRequest, MAX_FILTERS, ProfileFields, ProfileFieldsHook, Reach, SCAN_LIMIT,
    Wanted, filter_problem,
};
pub use model::{AccountStatus, PROFILE_SECTIONS, ProfileKind, ProfileStatus};
pub use privacy::{
    Contact, Looker, Relation, Ties, may_contact, may_view, may_view_as, record_staff_read,
    relation, require_contact, require_view, ties,
};
pub use row_actions::{Connected, ProfileRow, RowAction, RowActions, profile_rows};
pub use service::{
    AccountRow, Beside, Blocking, ImagePath, Profile, account_profile_ids, clear_second_factor_in,
    find_account_by_email, find_own_profile, load_profile, load_profile_facing, load_profiles,
    load_profiles_by_ids, mark_email_verified, owned_beside, owned_profile_ids, two_factor,
    validate_display_name, validate_email, validate_handle, validate_locale,
};
pub use service_accounts::{
    ServiceIdentity, create_service_profile, delete_service_profile, open_secret,
    rename_service_profile, seal_secret,
};
pub use signup::{SignupAttempt, SignupCheck, SignupChecks};
pub use viewer::{MaybeViewer, Viewer, profile_roles, roles_of_profiles, viewer_for_session};
pub use workspace::{
    HOME_WORKSPACE, NewMember, Place, Placed, SignupPlace, SignupPlaces, WorkspaceRole,
    join_workspace, knows_of, leave_workspace, workspace_of,
};

pub mod permissions {
    pub const PROFILES_CREATE: &str = "identity.profiles.create";
    pub const PROFILES_VIEW: &str = "identity.profiles.view";
    pub const PROFILES_EDIT_ANY: &str = "identity.profiles.edit_any";
    pub const PROFILES_FEATURE: &str = "identity.profiles.feature";
    /// See profiles that aren't active (pending or suspended).
    pub const PROFILES_VIEW_INACTIVE: &str = "identity.profiles.view_inactive";
    /// Sensitive: see a profile its `visible_to` or a block keeps from the
    /// viewer, under an elevation, each read audited. Editing any profile
    /// (`identity.profiles.edit_any`) no longer passes its audience.
    pub const PROFILES_VIEW_RESTRICTED: &str = "identity.profiles.view_restricted";
    /// Sensitive: read other accounts' email addresses in Studio's
    /// accounts, under an elevation, each read audited; without one they
    /// are shown masked.
    pub const ACCOUNTS_VIEW_EMAIL: &str = "identity.accounts.view_email";
}

pub struct IdentityModule;

impl Module for IdentityModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "identity",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["acl", "mail"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_mail::Mailer>();
        // People's and organizations' pages; groups' are the groups module's.
        r.profile_type(
            una_kernel::ProfileType::new(ProfileKind::Person.as_str(), "people")
                .with_sections(PROFILE_SECTIONS),
        );
        r.profile_type(
            una_kernel::ProfileType::new(ProfileKind::Organization.as_str(), "organizations")
                .with_sections(PROFILE_SECTIONS),
        );
        r.settings::<IdentitySettings>();
        r.settings::<OAuthSettings>();
        r.settings::<external::SignInSettings>();
        r.config::<external::SignInConfig>("sign_in");
        r.config_entries::<external::ProviderConfig>("sign_in", "providers");
        extensions(r);
        declare_permissions(r);
        r.job::<PruneSessions>();
        r.cron("identity.prune_sessions", "0 5 4 * * *", PruneSessions);
        erase::register(r);
        r.routes(api::routes());
        api::layout(r);
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

/// Identity's shared state, the registries other modules fill, and its
/// caches' change listeners.
fn extensions(r: &mut Registrar<'_>) {
    r.extension(|state: AppState| async move { Identity::new(&state).await });
    // A provider the server can't use stops the start.
    r.extension(|state: AppState| async move { external::registry(&state) });
    r.extension(|_state: AppState| async { Ok(una_kernel::SignInInfo::new(external::sign_in)) });
    // Idempotency keys are recorded and replayed for live sessions only,
    // by their account and the profile they act as.
    r.extension(|_state: AppState| async {
        Ok(una_kernel::SessionCheck::new(|state, headers| async move {
            viewer::live_credential(&state, &headers).await
        }))
    });
    r.extension(|_state: AppState| async { Ok(SignupChecks::default()) });
    r.extension(|_state: AppState| async { Ok(SignupPlaces::default()) });
    r.extension(|_state: AppState| async { Ok(deletion::ProfileDeletionChecks::default()) });
    r.extension(|_state: AppState| async { Ok(fields::ProfileFields::default()) });
    r.extension(|_state: AppState| async { Ok(dashboard::DashboardSources::default()) });
    r.extension(|_state: AppState| async { Ok(devices::SessionDevices::default()) });
    r.extension(|_state: AppState| async { Ok(RowActions::default()) });
    r.extension(|_state: AppState| async { Ok(export::ExportSources::default()) });
    r.install(|state: AppState| async move {
        let sources = state.ext::<export::ExportSources>();
        sources.install(std::sync::Arc::new(export::AccountExport))?;
        sources.install(std::sync::Arc::new(export::AuditExport))?;
        let rows = state.ext::<RowActions>();
        rows.declare_menu(row_actions::RowMenuSpec {
            name: row_actions::PROFILE_ROW,
            subject: row_actions::subjects::PROFILE,
            lists: &[],
        });
        rows.install(std::sync::Arc::new(row_actions::IdentityActions));
        Ok(())
    });
    r.on_change_detail(
        service::PROFILES_CHANGED,
        |state: AppState, profile: Option<String>| async move {
            if let Some(identity) = state.try_ext::<Identity>() {
                identity.profiles.changed(profile.as_deref());
            }
            Ok(())
        },
    );
    r.on_change_detail(
        session_cache::CHANGE_TOPIC,
        |state: AppState, account: Option<String>| async move {
            if let Some(identity) = state.try_ext::<Identity>() {
                identity.sessions.changed(account.as_deref());
            }
            Ok(())
        },
    );
}

fn declare_permissions(r: &mut Registrar<'_>) {
    r.permission(PermissionSpec {
            key: permissions::PROFILES_CREATE,
            description: "Create profiles, such as an organization; an account acting as none may make its first.",
            granted_to: roles::ACCOUNTS,
            quota: None, sensitive: false,
        });
    r.permission(PermissionSpec {
        key: permissions::PROFILES_VIEW,
        description: "View profiles.",
        granted_to: roles::EVERYONE,
        quota: None,
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: permissions::PROFILES_EDIT_ANY,
        description: "Edit any profile.",
        granted_to: roles::STAFF,
        quota: None,
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: permissions::PROFILES_FEATURE,
        description: "Feature people, organizations and groups, for showcases such as Explore.",
        granted_to: roles::STAFF,
        quota: None,
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: permissions::PROFILES_VIEW_INACTIVE,
        description: "See profiles waiting for approval or suspended, and their fields.",
        granted_to: roles::STAFF,
        quota: None,
        sensitive: false,
    });
    r.permission(PermissionSpec {
            key: permissions::PROFILES_VIEW_RESTRICTED,
            description: "See profiles their owners show only to some people, or that a block keeps from you.",
            granted_to: &[],
            quota: None,
            sensitive: true,
        });
    r.permission(PermissionSpec {
        key: permissions::ACCOUNTS_VIEW_EMAIL,
        description: "See other accounts' email addresses in Studio, not masked.",
        granted_to: &[],
        quota: None,
        sensitive: true,
    });
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct IdentitySettings {
    pub allow_registration: bool,
    /// Accounts act as `unconfirmed` until their email is verified.
    pub require_verified_email: bool,
    /// New profiles are `active` at once rather than `pending` review.
    pub auto_approve_profiles: bool,
    /// Person and organization profiles one account may own.
    pub max_profiles_per_account: u32,
    /// Sessions expire after this many days without use.
    pub session_days: u32,
    pub min_password_length: u32,
    /// Days without use after which an account counts as away: home feeds
    /// stop receiving copies, and are rebuilt when it's used again.
    pub dormant_days: u32,
}

impl Default for IdentitySettings {
    fn default() -> Self {
        Self {
            allow_registration: true,
            require_verified_email: true,
            auto_approve_profiles: true,
            max_profiles_per_account: 5,
            session_days: 30,
            min_password_length: 10,
            dormant_days: 30,
        }
    }
}

impl SettingsGroup for IdentitySettings {
    const KEY: &'static str = "identity";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if !(1..=50).contains(&self.max_profiles_per_account) {
            errors.push(FieldError::new(
                "max_profiles_per_account",
                "out_of_range",
                "Must be 1 to 50.",
            ));
        }
        if !(1..=365).contains(&self.session_days) {
            errors.push(FieldError::new(
                "session_days",
                "out_of_range",
                "Must be 1 to 365.",
            ));
        }
        if !(8..=64).contains(&self.min_password_length) {
            errors.push(FieldError::new(
                "min_password_length",
                "out_of_range",
                "Must be 8 to 64.",
            ));
        }
        if !(7..=365).contains(&self.dormant_days) {
            errors.push(FieldError::new(
                "dormant_days",
                "out_of_range",
                "Must be 7 to 365.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

impl IdentitySettings {
    pub(crate) fn session_ttl(&self) -> Duration {
        Duration::from_secs(u64::from(self.session_days) * 86_400)
    }
}

/// The roles an account has the moment it signs up, before its email is
/// confirmed or its profile approved: what its sign-up may set, and what
/// the sign-up form offers.
pub fn new_account_roles(settings: &IdentitySettings) -> una_acl::RoleSet {
    una_acl::Standing {
        signed_in: true,
        require_verified_email: settings.require_verified_email,
        profile_pending: !settings.auto_approve_profiles,
        ..Default::default()
    }
    .roles()
}

/// Secrets the identity module needs at runtime.
pub(crate) struct Identity {
    pub(crate) keys: crypto::Keys,
    /// Verified against when an email is unknown, to equalize timing.
    pub(crate) dummy_hash: String,
    pub(crate) sessions: session_cache::SessionCache,
    pub(crate) profiles: una_kernel::IdCache<Profile>,
}

/// The change topic whose detail names an account when something that
/// decides what it may do changed: a sign-out, a switched profile, its
/// status, its confirmed email, a role, a profile's status (triggers in
/// `migrations/*_identity_session_changes.sql`). No detail means any.
pub const SESSIONS_CHANGED: &str = session_cache::CHANGE_TOPIC;

/// Forgets an account's cached sessions on this server at once, after a
/// change this server committed. Other servers hear of it from the database.
pub fn forget_sessions(state: &AppState, account: una_core::Id) {
    state.ext::<Identity>().sessions.forget_account(account);
}

impl Identity {
    async fn new(state: &AppState) -> anyhow::Result<Self> {
        let cache = &state.config().cache;
        Ok(Self {
            keys: crypto::Keys::derive(&state.config().secret_key),
            dummy_hash: crypto::hash_password(crypto::random_token()?).await?,
            sessions: session_cache::SessionCache::new(cache.sessions()),
            profiles: una_kernel::IdCache::new("identity.profiles", cache.items()),
        })
    }
}

/// Deletes sessions, tokens and sign-ins at providers that can no longer be
/// used.
/// Sign-ins at providers dropped per statement by the daily prune.
const FLOW_PRUNE_BATCH: i64 = 5_000;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct PruneSessions;

impl Job for PruneSessions {
    const KIND: &'static str = "identity.prune_sessions";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let db = state.db().rw();
        sqlx::query!(
            "DELETE FROM sessions
             WHERE expires_at < now() - interval '7 days' OR revoked_at < now() - interval '30 days'"
        )
        .execute(db)
        .await?;
        sqlx::query!("DELETE FROM auth_tokens WHERE expires_at < now() - interval '7 days'")
            .execute(db)
            .await?;
        // Asked for by anyone, for addresses that may be nobody's: gone the
        // day they stop working.
        una_kernel::jobs::in_batches(
            FLOW_PRUNE_BATCH as u64,
            std::time::Duration::from_mins(1),
            || async {
                let done = sqlx::query!(
                    "DELETE FROM sign_in_codes WHERE id IN (
                         SELECT id FROM sign_in_codes WHERE expires_at < now() LIMIT $1)",
                    FLOW_PRUNE_BATCH,
                )
                .execute(db)
                .await?;
                Ok(done.rows_affected())
            },
        )
        .await?;
        // Sign-ins at providers last ten minutes, and the sign-up form a
        // callback leaves half an hour more. Guests start them, so there
        // may be many: a batch at a time.
        una_kernel::jobs::in_batches(
            FLOW_PRUNE_BATCH as u64,
            std::time::Duration::from_mins(1),
            || async {
                let done = sqlx::query!(
                    "DELETE FROM external_flows WHERE id IN (
                         SELECT id FROM external_flows
                         WHERE expires_at < now() - interval '1 day' LIMIT $1)",
                    FLOW_PRUNE_BATCH,
                )
                .execute(db)
                .await?;
                Ok(done.rows_affected())
            },
        )
        .await?;
        Ok(())
    }
}
