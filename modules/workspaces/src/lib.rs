//! Workspaces people make for themselves on one server, each as if it were
//! alone there (`docs/workspaces.md`): making one, who is in it and as what,
//! asking people in, leaving, and what it uses.
//!
//! What keeps them apart is the platform's: a profile is in one workspace for
//! good and is the membership of it (`una_identity::WorkspaceRole`), and
//! everything it writes is there. This module is how profiles come into
//! workspaces other than the site's own, and out of them.
//!
//! Off by default: a community has the site's own workspace alone.

mod api;
mod invitations;
mod jobs;
mod members;
mod name;
mod signup;
mod usage;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_identity::events::ProfileDeleted;
use una_identity::{SignupChecks, SignupPlaces};
use una_kernel::{
    AppState, Envelope, Manifest, Module, PermissionSpec, Quota, Registrar, SettingsGroup, roles,
};
use utoipa_axum::router::OpenApiRouter;

pub use crate::jobs::{CountUsage, PruneInvitations};

pub mod permissions {
    /// Make a workspace.
    pub const CREATE: &str = "workspaces.create";
    /// Run the workspace one acts in: its name, people and invitations.
    /// Which of them is the role's to say (`WorkspaceRole::manages`).
    pub const MANAGE: &str = "workspaces.manage";
    /// Send invitations into it.
    pub const INVITE: &str = "workspaces.invite";
}

pub struct WorkspacesModule;

impl Module for WorkspacesModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "workspaces",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["identity", "groups"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<SignupChecks>();
        r.requires::<SignupPlaces>();
        r.requires::<una_identity::deletion::ProfileDeletionChecks>();
        r.settings::<WorkspacesSettings>();
        r.install(|state: AppState| async move {
            state
                .ext::<SignupPlaces>()
                .install(Arc::new(signup::Places));
            state
                .ext::<SignupChecks>()
                .install(Arc::new(signup::Invited));
            state
                .ext::<una_identity::deletion::ProfileDeletionChecks>()
                .install(Arc::new(members::LastOwner));
            if let Some(config) = state.try_ext::<una_kernel::ClientConfigInfo>() {
                config.fill(|state, features| features.workspaces_enabled = enabled(state));
            }
            Ok(())
        });
        declare_permissions(r);
        r.on(
            "forget_member",
            |state: AppState, e: Envelope<ProfileDeleted>| async move {
                members::forget(&state, e.event.profile_id).await
            },
        );
        r.job::<CountUsage>();
        r.cron("workspaces.count_usage", "0 7 * * * *", CountUsage);
        r.job::<PruneInvitations>();
        r.cron(
            "workspaces.prune_invitations",
            "0 50 4 * * *",
            PruneInvitations,
        );
        r.routes(
            OpenApiRouter::new()
                .merge(api::routes())
                .merge(members::routes())
                .merge(invitations::routes())
                .merge(usage::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

fn declare_permissions(r: &mut Registrar<'_>) {
    r.permission(PermissionSpec {
        key: permissions::CREATE,
        description: "Make workspaces.",
        granted_to: roles::ACCOUNTS,
        quota: Some(Quota {
            count: 5,
            period_secs: 86_400,
        }),
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: permissions::MANAGE,
        description: "Run the workspace one is an owner or admin of.",
        granted_to: &[roles::WORKSPACE_ADMIN],
        quota: None,
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: permissions::INVITE,
        description: "Invite people into the workspace one runs.",
        granted_to: &[roles::WORKSPACE_ADMIN],
        quota: Some(Quota {
            count: 100,
            period_secs: 86_400,
        }),
        sensitive: false,
    });
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct WorkspacesSettings {
    /// People may make workspaces, and whoever signs up without an
    /// invitation into one gets one of their own. Turned off later, those
    /// there are stay, and people may still be asked into them.
    pub enabled: bool,
    /// Days an invitation stays valid.
    pub invite_days: u16,
}

impl Default for WorkspacesSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            invite_days: 14,
        }
    }
}

impl SettingsGroup for WorkspacesSettings {
    const KEY: &'static str = "workspaces";
    const STUDIO: Option<&'static str> = Some("studio.extensions");

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        if (1..=90).contains(&self.invite_days) {
            return Ok(());
        }
        Err(vec![FieldError::new(
            "invite_days",
            "out_of_range",
            "Must be 1 to 90.",
        )])
    }
}

pub(crate) fn enabled(state: &AppState) -> bool {
    state.settings().get::<WorkspacesSettings>().enabled
}
