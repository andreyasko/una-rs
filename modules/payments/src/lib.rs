//! Payments (docs/payments.md): what modules sell, bought through Stripe
//! Checkout, and the first thing sold, terms of member roles.
//!
//! A module sells a kind of item by installing a [`Seller`]: it prices an
//! item for a buyer and delivers it when the order is paid. Every way an
//! order learns it was paid (the signed webhook, the buyer's return, the
//! cron that looks at lapsed checkouts) ends in [`orders::settle`], which
//! asks the provider and delivers once.

mod api;
mod events;
mod export;
mod jobs;
mod mails;
mod orders;
mod refunds;
mod reminders;
mod roles;
mod seller;
mod standing;
mod stripe;
mod subscriptions;
mod terms;

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_kernel::{
    AppState, Envelope, Manifest, Module, NotificationSpec, PermissionSpec, Quota, Registrar,
    SettingsGroup, roles as kernel_roles,
};

pub use events::{ChargeFailed, ChargeFailedNotice, RenewalAhead, RenewalAheadNotice};
pub use jobs::Lapse;
pub use orders::{Order, OrderStatus};
pub use reminders::Remind;
pub use seller::{Buyer, Offer, Refunded, Sale, Seller, Sellers, TrialEnded};
#[doc(hidden)]
pub use stripe::sign as stripe_signature;
pub use subscriptions::{Subscription, SubscriptionStatus};

pub mod permissions {
    /// Buy what the site sells.
    pub const BUY: &str = "payments.buy";
}

pub struct PaymentsModule;

impl Module for PaymentsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "payments",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["identity", "admin", "mail", "notify"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_mail::Composers>();
        r.requires::<una_identity::export::ExportSources>();
        r.config::<PaymentsConfig>("payments");
        r.settings::<PaymentsSettings>();
        r.extension(|_state: AppState| async { Ok(Sellers::default()) });
        r.extension(|state: AppState| async move { Payments::new(&state) });
        r.install(|state: AppState| async move {
            state.ext::<Sellers>().install(Arc::new(roles::RoleSeller));
            state
                .ext::<una_mail::Composers>()
                .install(Arc::new(mails::Compose));
            state
                .ext::<una_identity::export::ExportSources>()
                .install(Arc::new(export::PaymentsExport))?;
            Ok(())
        });
        r.permission(PermissionSpec {
            key: permissions::BUY,
            description: "Buy what the site sells.",
            granted_to: kernel_roles::MEMBERS,
            // Each checkout is a session at the provider: enough for anyone
            // changing their mind, not for filling the provider's account.
            quota: Some(Quota {
                count: 30,
                period_secs: 3_600,
            }),
            sensitive: false,
        });
        r.job::<jobs::SettleOrder>();
        r.job::<jobs::RenewSubscription>();
        r.job::<jobs::SyncSubscription>();
        r.job::<jobs::CancelSubscription>();
        r.job::<jobs::StartTerm>();
        r.job::<jobs::StopRenewing>();
        r.job::<jobs::SyncRefund>();
        r.on(
            "cancel_subscriptions",
            |state: AppState, e: Envelope<una_identity::events::ProfileDeleted>| async move {
                subscriptions::profile_deleted(&state, e.event.profile_id).await
            },
        );
        r.job::<jobs::Lapse>();
        r.cron("payments.lapse", "0 */10 * * * *", jobs::Lapse);
        r.job::<reminders::Remind>();
        r.cron("payments.remind", "0 5 * * * *", reminders::Remind);
        notices(r);
        r.routes(api::routes());
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

/// What the buyer is told in the app. Both also go out as mails that can't
/// be switched off (`mails`), so neither offers email or push here. A site
/// that takes no payments has nothing of them to set.
fn notices(r: &mut Registrar<'_>) {
    let taken = |state: &AppState| state.ext::<Payments>().stripe.is_some();
    r.notification(
        NotificationSpec::new::<ChargeFailedNotice>(
            "payments.charge_failed",
            "A charge of the recipient's subscription failed; it will be tried again.",
        )
        .only_where(taken),
    );
    r.notification(
        NotificationSpec::new::<RenewalAheadNotice>(
            "payments.renewal_ahead",
            "The recipient's subscription will soon be charged.",
        )
        .only_where(taken),
    );
    // Each charge is a notice of its own, never one row standing for two.
    r.on(
        "tell_charge_failed",
        |state: AppState, e: Envelope<ChargeFailed>| async move {
            let ChargeFailed { profile_id, notice } = e.event;
            let group = format!("payments.charge_failed:{}", e.id);
            let mut note = una_notify::Note::from_site(profile_id, "payments.charge_failed", group);
            note.data = serde_json::to_value(notice)?;
            una_notify::deliver(&state, e.id, note).await
        },
    );
    r.on(
        "tell_renewal_ahead",
        |state: AppState, e: Envelope<RenewalAhead>| async move {
            let RenewalAhead { profile_id, notice } = e.event;
            let group = format!("payments.renewal_ahead:{}", e.id);
            let mut note = una_notify::Note::from_site(profile_id, "payments.renewal_ahead", group);
            note.data = serde_json::to_value(notice)?;
            una_notify::deliver(&state, e.id, note).await
        },
    );
}

/// What an admin sets in Studio; the provider and its secrets are
/// configuration ([`PaymentsConfig`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct PaymentsSettings {
    /// Days, 0 to 30, before a subscription's first charge after a trial,
    /// or a renewal of half a year or longer, that its buyer is reminded of
    /// it; 0 for never.
    pub renewal_reminder_days: u16,
}

impl Default for PaymentsSettings {
    fn default() -> Self {
        Self {
            renewal_reminder_days: 7,
        }
    }
}

impl SettingsGroup for PaymentsSettings {
    const KEY: &'static str = "payments";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        if self.renewal_reminder_days > 30 {
            return Err(vec![FieldError::new(
                "renewal_reminder_days",
                "out_of_range",
                "Must be 0 to 30.",
            )]);
        }
        Ok(())
    }
}

/// Which service takes payments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    /// None: nothing is offered and checkout answers `503 payments_off`.
    #[default]
    None,
    Stripe,
}

/// The `[payments]` configuration section.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PaymentsConfig {
    pub provider: Provider,
    /// Minutes a checkout stays open at the provider, 30 to 1440.
    pub checkout_minutes: u32,
    /// Days, 0 to 30, a subscription's item is held past its paid period
    /// while the provider retries a failed charge or a renewal's webhook
    /// is late.
    pub subscription_grace_days: u32,
    /// Stripe's secret API key (`sk_live_…`, `sk_test_…`, or a restricted
    /// `rk_…` one). Live or test follows from it.
    pub stripe_secret_key: Option<String>,
    /// A file holding it, in place of the key.
    pub stripe_secret_key_path: Option<String>,
    /// The Stripe webhook endpoint's signing secret (`whsec_…`).
    pub stripe_webhook_secret: Option<String>,
    /// A file holding it, in place of the secret.
    pub stripe_webhook_secret_path: Option<String>,
    /// Another address for Stripe's API than Stripe's, for tests: one on
    /// this machine, with a test key. Refused at startup otherwise, so a
    /// real key can't be sent anywhere but to Stripe.
    pub stripe_api_url: Option<String>,
}

impl Default for PaymentsConfig {
    fn default() -> Self {
        Self {
            provider: Provider::None,
            checkout_minutes: 60,
            subscription_grace_days: 3,
            stripe_secret_key: None,
            stripe_secret_key_path: None,
            stripe_webhook_secret: None,
            stripe_webhook_secret_path: None,
            stripe_api_url: None,
        }
    }
}

/// Without the secrets, which never reach a log.
impl fmt::Debug for PaymentsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = |v: &Option<String>| v.as_ref().map(|_| "<set>");
        f.debug_struct("PaymentsConfig")
            .field("provider", &self.provider)
            .field("checkout_minutes", &self.checkout_minutes)
            .field("subscription_grace_days", &self.subscription_grace_days)
            .field("stripe_secret_key", &set(&self.stripe_secret_key))
            .field("stripe_secret_key_path", &self.stripe_secret_key_path)
            .field("stripe_webhook_secret", &set(&self.stripe_webhook_secret))
            .field(
                "stripe_webhook_secret_path",
                &self.stripe_webhook_secret_path,
            )
            .field("stripe_api_url", &self.stripe_api_url)
            .finish()
    }
}

/// The configuration and the provider's client.
pub(crate) struct Payments {
    pub(crate) config: PaymentsConfig,
    pub(crate) stripe: Option<stripe::Stripe>,
}

impl Payments {
    fn new(state: &AppState) -> anyhow::Result<Self> {
        let config: PaymentsConfig = state.config().section("payments")?;
        anyhow::ensure!(
            (30..=1_440).contains(&config.checkout_minutes),
            "payments.checkout_minutes must be 30 to 1440"
        );
        anyhow::ensure!(
            config.subscription_grace_days <= 30,
            "payments.subscription_grace_days must be 0 to 30"
        );
        let stripe = match config.provider {
            Provider::None => None,
            Provider::Stripe => Some(stripe::Stripe::new(&config)?),
        };
        Ok(Self { config, stripe })
    }

    /// The provider, or `503 payments_off` when the site takes no payments.
    pub(crate) fn stripe(&self) -> una_core::Result<&stripe::Stripe> {
        self.stripe.as_ref().ok_or(una_core::Error::Unavailable {
            reason: "payments_off",
        })
    }
}
