//! The contact form: anyone may write to the site, and what they write is
//! emailed to it, to an address of the site's choosing or else to its first
//! administrator.
//!
//! What is written is kept only to word that email, so that it never lies in
//! the job queue ([`una_mail::SendEmail::compose`]): nothing lists it, it
//! goes with the account that wrote it, and all of it after 30 days.
//! Differences from UNA's contact module:
//! - There is no captcha. Each address may write five times an hour and
//!   everyone together a hundred, and only the site is mailed, never the
//!   address typed in, so the form can't be made to write to anyone else.
//! - What was written isn't kept for good.
//! - The answer goes to the sender (`Reply-To`) unless a site switches that
//!   off; UNA's starts switched off.

mod api;
mod export;
mod messages;

use std::sync::Arc;

pub use messages::PruneMessages;

use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_identity::events::AccountDeleted;
use una_identity::validate_email;
use una_kernel::{
    AppState, Envelope, FieldHint, FormMethod, FormSpec, Manifest, Module, PermissionSpec,
    Registrar, SettingsGroup, Widget, roles,
};

pub mod permissions {
    pub const SEND: &str = "contact.send";
}

pub struct ContactModule;

impl Module for ContactModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "contact",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["identity"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_mail::Composers>();
        r.requires::<una_identity::export::ExportSources>();
        r.settings::<ContactSettings>();
        r.install(|state: AppState| async move {
            state
                .ext::<una_mail::Composers>()
                .install(Arc::new(messages::Compose));
            state
                .ext::<una_identity::export::ExportSources>()
                .install(Arc::new(export::ContactExport))?;
            Ok(())
        });
        r.permission(PermissionSpec {
            key: permissions::SEND,
            description: "Write to the site through its contact form.",
            // `roles::EVERYONE` and suspended people, who may most need to
            // write. `una_acl` refuses a suspended session every permission
            // all the same, so today they write signed out.
            granted_to: &[
                roles::GUEST,
                roles::ACCOUNT,
                roles::UNCONFIRMED,
                roles::PENDING,
                roles::SUSPENDED,
                roles::MEMBER,
                roles::PREMIUM,
                roles::MODERATOR,
                roles::ADMIN,
            ],
            quota: None,
            sensitive: false,
        });
        r.form(FormSpec::new::<api::NewContactMessage>(
            "contact.send",
            "Write to the site.",
            FormMethod::Post,
            "/contact",
            Some(permissions::SEND),
            const {
                &[
                    FieldHint::new("name", Widget::Text),
                    FieldHint::new("email", Widget::Email),
                    FieldHint::new("subject", Widget::Text),
                    FieldHint::new("body", Widget::Textarea),
                ]
            },
        ));
        r.on(
            "forget_account",
            |state: AppState, e: Envelope<AccountDeleted>| async move {
                messages::forget_account(&state, e.event.account_id).await
            },
        );
        r.job::<PruneMessages>();
        r.cron("contact.prune_messages", "0 25 4 * * *", PruneMessages);
        r.routes(api::routes());
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct ContactSettings {
    /// Where messages go; empty for the site's first administrator.
    pub email: String,
    /// Answers to a message go to whoever wrote it.
    pub reply_to: bool,
}

impl Default for ContactSettings {
    fn default() -> Self {
        Self {
            email: String::new(),
            reply_to: true,
        }
    }
}

impl SettingsGroup for ContactSettings {
    const KEY: &'static str = "contact";
    /// An extensions app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.extensions");

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let email = self.email.trim();
        // One the mailer can't use would have every message taken and none
        // arrive.
        if email.is_empty() || (validate_email(email).is_ok() && una_mail::can_mail(email)) {
            return Ok(());
        }
        Err(vec![FieldError::new(
            "email",
            "invalid_email",
            "Enter an email address, or leave it empty.",
        )])
    }
}
