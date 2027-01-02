//! Sign-in through identity providers: Google, Apple, Microsoft and any
//! OpenID Connect provider, one generic client configured per provider.
//!
//! - [`config`]: the `[sign_in]` section, which declares the providers and
//!   holds their secrets.
//! - [`SignInSettings`]: what Studio may switch (password sign-in, and per
//!   provider whether it's offered, signs people up and links by verified
//!   email).
//! - [`providers`]: the registry, which fetches each provider's discovery
//!   document and keys when first needed, exchanges sign-ins' codes and
//!   verifies its id tokens.
//! - `flow`: a sign-in from its start to its callback, bound to the client
//!   that started it; `resolve`: the links between providers' people and
//!   accounts; [`links`]: an account's links as its settings list, make
//!   and remove them. The routes are `api::external` and `api::links`.
//!
//! Apple signs in with its own slice (O6): until then it isn't offered
//! ([`flows_ready`]).

pub mod config;
pub(crate) mod flow;
pub mod links;
pub mod providers;
pub(crate) mod resolve;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_kernel::{AppState, SettingsGroup, SignIn, SignInProvider, SignInProviderKind as Kind};
use utoipa::ToSchema;

pub use config::{ProviderConfig, SignInConfig};
pub use links::{ExternalIdentityLink, StaffRemoval, links_of, remove_by_staff_in};
pub use providers::{ExternalError, ExternalProviders, Metadata, ProviderStatus};

use crate::IdentitySettings;

/// Whether this server signs people in through a provider of `kind`:
/// every kind but Apple, whose web sign-in answers by a form post and
/// signs its client secret, which come with their own slice.
pub fn flows_ready(kind: Kind) -> bool {
    kind != Kind::Apple
}

/// What Studio may switch about sign-in. Providers themselves, and their
/// secrets, are `una.toml`'s (`[sign_in.providers.<id>]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct SignInSettings {
    /// Email and password sign in and sign up. Off, people sign in only
    /// through providers, and `una admin password-sign-in on` turns it
    /// back on.
    pub password: bool,
    /// A code sent by email signs in, and up where the site takes new
    /// accounts or someone was invited: no password needed.
    pub email_code: bool,
    /// Per provider, by its id in `una.toml`. A provider not listed is
    /// offered with its defaults; an id no provider has is ignored.
    pub providers: BTreeMap<String, ProviderSwitches>,
}

impl Default for SignInSettings {
    fn default() -> Self {
        Self {
            password: true,
            email_code: false,
            providers: BTreeMap::new(),
        }
    }
}

/// One provider's switches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct ProviderSwitches {
    /// Offered as a way to sign in.
    pub enabled: bool,
    /// Someone it names who has no account here gets one, when the site
    /// takes new accounts.
    pub allow_signup: bool,
    /// Someone it names whose email (verified by the provider, and trusted
    /// for its kind) is an account's here signs in to that account.
    /// `null`: on for Google and Apple, off for Microsoft and other
    /// providers.
    pub link_by_verified_email: Option<bool>,
}

impl Default for ProviderSwitches {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_signup: true,
            link_by_verified_email: None,
        }
    }
}

/// A provider's switches with its kind's defaults applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switches {
    pub enabled: bool,
    pub allow_signup: bool,
    pub link_by_verified_email: bool,
}

impl SignInSettings {
    pub fn switches(&self, id: &str, kind: Kind) -> Switches {
        let set = self.providers.get(id).cloned().unwrap_or_default();
        Switches {
            enabled: set.enabled,
            allow_signup: set.allow_signup,
            link_by_verified_email: set
                .link_by_verified_email
                .unwrap_or(matches!(kind, Kind::Google | Kind::Apple)),
        }
    }
}

impl SettingsGroup for SignInSettings {
    const KEY: &'static str = "sign_in";
    const STUDIO: Option<&'static str> = Some("studio.integrations");

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if self.providers.len() > config::MAX_PROVIDERS {
            errors.push(FieldError::new(
                "providers",
                "too_many",
                "At most 16 providers.",
            ));
        }
        if self.providers.keys().any(|id| !config::valid_id(id)) {
            errors.push(FieldError::new(
                "providers",
                "invalid_id",
                "A provider's id is 1 to 32 of a-z, 0-9 and '_'.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// The providers offered: configured, of a kind this server signs in
/// with, and on in settings, in the order of their ids.
pub fn offered(providers: &ExternalProviders, settings: &SignInSettings) -> Vec<SignInProvider> {
    providers
        .providers()
        .filter(|p| flows_ready(p.kind) && settings.switches(&p.id, p.kind).enabled)
        .map(|p| SignInProvider {
            id: p.id.clone(),
            kind: p.kind,
            name: p.name.clone(),
            ios_client_id: p.ios_client_id.clone(),
            android_client_id: p.android_client_id.clone(),
        })
        .collect()
}

/// Whether `account` (the admin making the change) could still sign in
/// with `settings`' passwords off: a provider is offered and the account
/// is linked to one of those offered. Without that, the admin turning
/// passwords off may be the first one they keep out (an account with a
/// password links itself from its settings first), so Studio may not
/// turn them off (the command line still may, and turns them back on:
/// `una admin password-sign-in`).
pub async fn other_way_in(
    state: &AppState,
    settings: &SignInSettings,
    account: una_core::Id,
) -> una_core::Result<bool> {
    let Some(providers) = state.try_ext::<ExternalProviders>() else {
        return Ok(false);
    };
    let ids: Vec<String> = offered(&providers, settings)
        .into_iter()
        .map(|p| p.id)
        .collect();
    if ids.is_empty() {
        return Ok(false);
    }
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM external_identities
                          WHERE account_id = $1 AND provider = ANY($2)) AS "linked!""#,
        account.get(),
        &ids,
    )
    .fetch_one(state.db().rw())
    .await?)
}

/// What discovery says about sign-in.
pub(crate) fn sign_in(state: &AppState) -> SignIn {
    let settings = state.settings();
    let sign_in = settings.get::<SignInSettings>();
    let identity = settings.get::<IdentitySettings>();
    let providers = match state.try_ext::<ExternalProviders>() {
        Some(providers) => offered(&providers, &sign_in),
        None => Vec::new(),
    };
    SignIn {
        password: sign_in.password,
        email_code: sign_in.email_code,
        registration: sign_in.password && identity.allow_registration,
        providers,
    }
}

/// The registry for the configuration, warning of settings for ids no
/// provider has.
pub(crate) fn registry(state: &AppState) -> anyhow::Result<ExternalProviders> {
    let config: SignInConfig = state.config().section("sign_in")?;
    let providers = ExternalProviders::new(&config)?;
    for id in state.settings().get::<SignInSettings>().providers.keys() {
        if providers.get(id).is_none() {
            tracing::warn!(
                provider = %id,
                "sign_in settings name a provider una.toml doesn't configure; ignored"
            );
        }
    }
    Ok(providers)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn linking_by_verified_email_defaults_by_kind() {
        let settings = SignInSettings::default();
        assert!(settings.password);
        for (kind, linked) in [
            (Kind::Google, true),
            (Kind::Apple, true),
            (Kind::Microsoft, false),
            (Kind::Oidc, false),
        ] {
            let switches = settings.switches("x", kind);
            assert!(switches.enabled && switches.allow_signup);
            assert_eq!(switches.link_by_verified_email, linked, "{kind:?}");
        }
        let settings: SignInSettings = serde_json::from_value(json!({
            "providers": { "work": { "link_by_verified_email": true, "allow_signup": false } }
        }))
        .unwrap();
        let switches = settings.switches("work", Kind::Microsoft);
        assert!(switches.enabled && !switches.allow_signup && switches.link_by_verified_email);
    }

    #[test]
    fn a_provider_switched_off_is_not_offered() {
        let config: SignInConfig = serde_json::from_value(json!({ "providers": {
            "google": { "kind": "google", "client_id": "g", "client_secret": "s", "android_client_id": "g-android" },
            "okta": { "kind": "oidc", "name": "Okta", "issuer": "https://example.okta.com", "client_id": "o", "client_secret": "s" },
        } }))
        .unwrap();
        let providers = ExternalProviders::new(&config).unwrap();
        let all = offered(&providers, &SignInSettings::default());
        assert_eq!(
            all.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["google", "okta"]
        );
        assert_eq!(all[0].android_client_id.as_deref(), Some("g-android"));
        assert_eq!(all[1].name, "Okta");
        let settings: SignInSettings =
            serde_json::from_value(json!({ "providers": { "okta": { "enabled": false } } }))
                .unwrap();
        let some = offered(&providers, &settings);
        assert_eq!(
            some.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["google"]
        );
    }

    #[test]
    fn apple_waits_for_its_own_slice() {
        assert!(!flows_ready(Kind::Apple));
        for kind in [Kind::Google, Kind::Microsoft, Kind::Oidc] {
            assert!(flows_ready(kind), "{kind:?}");
        }
    }

    #[test]
    fn settings_hold_provider_ids_to_what_config_can_name() {
        let settings: SignInSettings =
            serde_json::from_value(json!({ "providers": { "Bad-Id": {} } })).unwrap();
        assert!(settings.validate().is_err());
        SignInSettings::default().validate().unwrap();
    }
}
