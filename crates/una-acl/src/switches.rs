//! The site's feature switches: what an admin may turn off for everyone at
//! once. A module puts a permission under a switch as it's installed
//! ([`Acl::switched`]), and then every check of that permission holds to
//! it: while the switch is off nobody may use it, whatever their role, a
//! write answers `403 feature_off`, and what a client offers by `/me` or an
//! item's `can_*` goes with it. Reading, taking back one's own and
//! moderating ask other permissions, or none, and go on.

use std::collections::HashMap;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use una_core::{Error, Result};
use una_kernel::{Settings, SettingsGroup};
use utoipa::ToSchema;

use crate::{Acl, RoleSet, denied};

/// What members may do on this site, switched off and on without a deploy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct FeatureSwitches {
    /// Members may write comments and edit theirs.
    pub comments_enabled: bool,
    /// Members may react and vote, in polls and messages too.
    pub reactions_enabled: bool,
    /// Members may upload images, files and other media.
    pub uploads_enabled: bool,
    /// Members may report content, people, groups and messages.
    pub reports_enabled: bool,
}

impl Default for FeatureSwitches {
    fn default() -> Self {
        Self {
            comments_enabled: true,
            reactions_enabled: true,
            uploads_enabled: true,
            reports_enabled: true,
        }
    }
}

impl SettingsGroup for FeatureSwitches {
    const KEY: &'static str = "feature_switches";
}

/// One of [`FeatureSwitches`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Comments,
    Reactions,
    Uploads,
    Reports,
}

impl Switch {
    fn is_on(self, switches: &FeatureSwitches) -> bool {
        match self {
            Self::Comments => switches.comments_enabled,
            Self::Reactions => switches.reactions_enabled,
            Self::Uploads => switches.uploads_enabled,
            Self::Reports => switches.reports_enabled,
        }
    }
}

/// Which permissions are under a switch, and where the switches are read.
#[derive(Default)]
pub(crate) struct Switched {
    settings: Option<Settings>,
    permissions: RwLock<HashMap<&'static str, Switch>>,
}

impl Acl {
    /// The access list of a running site, which holds to its switches.
    pub(crate) fn with_settings(mut self, settings: Settings) -> Self {
        self.switched.settings = Some(settings);
        self
    }

    /// Puts `permission` under a switch: a module calls it for its own
    /// permissions in `Registrar::install`.
    pub fn switched(&self, permission: &'static str, switch: Switch) {
        self.switched
            .permissions
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(permission, switch);
    }

    /// Whether the site has switched off what `permission` allows.
    pub fn is_off(&self, permission: &str) -> bool {
        let switch = self
            .switched
            .permissions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(permission)
            .copied();
        match (switch, &self.switched.settings) {
            (Some(switch), Some(settings)) => !switch.is_on(&settings.get::<FeatureSwitches>()),
            _ => false,
        }
    }

    /// `403 feature_off` while what `permission` allows is switched off,
    /// for a write that asks no permission, such as an edit of one's own.
    pub fn check_on(&self, permission: &str) -> Result<()> {
        if self.is_off(permission) {
            Err(Error::forbidden("feature_off"))
        } else {
            Ok(())
        }
    }

    /// Whether `roles` hold `permission`, on or off: for what is under the
    /// same permission and not the switch, such as a favorite.
    pub fn holds(&self, roles: &RoleSet, permission: &str) -> bool {
        self.grant(roles, permission).is_some()
    }

    /// [`Acl::holds`] as a check: `403 permission_denied`, or the
    /// standing's own code.
    pub fn check_held(&self, roles: &RoleSet, permission: &str) -> Result<()> {
        if self.holds(roles, permission) {
            Ok(())
        } else {
            Err(denied(roles))
        }
    }
}
