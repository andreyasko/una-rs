//! Outgoing email.
//!
//! Modules queue a [`SendEmail`] inside the transaction that warrants
//! the email; the job renders it from message catalogs in the recipient's
//! locale, in the one layout every email shares ([`render`]), and hands
//! text and HTML to the configured transport.
//!
//! Each email has a class. System emails (confirming an address, a new
//! password, an invitation) always go out and can't be unsubscribed from;
//! notification and news emails carry a link and the `List-Unsubscribe`
//! headers (RFC 8058) that switch them off for the account they went to.

mod brand;
pub mod render;
mod unsubscribe;

pub use brand::{Brand, BrandSource, Branding, DEFAULT_ACCENT};

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::Context;
use lettre::message::header::{HeaderName, HeaderValue};
use lettre::message::{Mailbox, MultiPart};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::{Id, IdGenerator};
use una_kernel::{AppState, Enqueue, Environment, Job, Manifest, Module, Registrar};

use crate::render::{Links, Rendered};
use crate::unsubscribe::UnsubscribeKey;

pub struct MailModule;

impl Module for MailModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "mail",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.config::<MailConfig>("mail");
        r.translations("en", include_str!("../i18n/en.json"));
        r.extension(|state: AppState| async move {
            let config: MailConfig = state.config().section("mail")?;
            Mailer::new(
                &config,
                state.config().environment,
                &state.config().secret_key,
            )
        });
        r.extension(|_state: AppState| async { Ok(Branding::default()) });
        r.job::<Delivery>();
        r.job::<PruneDeliveries>();
        r.cron("mail.prune_deliveries", "0 50 3 * * *", PruneDeliveries);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransportKind {
    /// Logs instead of sending. For development.
    #[default]
    Log,
    Smtp,
    /// Keeps sent emails in memory. For tests.
    Capture,
}

/// The `[mail]` configuration section.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MailConfig {
    pub transport: TransportKind,
    /// `smtp://user:pass@host:587` (STARTTLS), `smtps://...` (TLS) or
    /// `smtp://host:1025` for a local catcher.
    pub smtp_url: Option<String>,
    pub from: String,
}

impl Default for MailConfig {
    fn default() -> Self {
        Self {
            transport: TransportKind::Log,
            smtp_url: None,
            from: "UNA <no-reply@localhost>".into(),
        }
    }
}

/// What an email is, which decides whether it can be unsubscribed from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmailClass {
    /// About the account itself: always sent, never unsubscribable.
    #[default]
    System,
    /// Activity: notifications. Off with the account's `email_notifications`.
    Notification,
    /// The site's news and announcements. Off with `email_news`.
    News,
}

impl EmailClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Notification => "notification",
            Self::News => "news",
        }
    }

    fn byte(self) -> u8 {
        match self {
            Self::System => 0,
            Self::Notification => 1,
            Self::News => 2,
        }
    }

    fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            0 => Self::System,
            1 => Self::Notification,
            2 => Self::News,
            _ => return None,
        })
    }
}

/// An email as the capture transport keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentEmail {
    pub to: String,
    pub subject: String,
    /// The plain-text part.
    pub body: String,
    /// The HTML part.
    pub html: String,
    /// The headers added to the standard ones (`List-Unsubscribe` ...).
    pub headers: Vec<(String, String)>,
    /// The whole message as it would go over SMTP.
    pub raw: String,
}

impl SentEmail {
    /// The value of header `name`, if the email has it.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// A rendered email with where it goes.
pub struct Outgoing {
    pub to: String,
    pub rendered: Rendered,
    pub headers: Vec<(&'static str, String)>,
}

enum Transport {
    Log { show_body: bool },
    Smtp(AsyncSmtpTransport<Tokio1Executor>),
    Capture(Mutex<Vec<SentEmail>>),
}

pub struct Mailer {
    from: Mailbox,
    transport: Transport,
    templates: minijinja::Environment<'static>,
    unsubscribe: UnsubscribeKey,
}

const LIST_UNSUBSCRIBE: HeaderName = HeaderName::new_from_ascii_str("List-Unsubscribe");
const LIST_UNSUBSCRIBE_POST: HeaderName = HeaderName::new_from_ascii_str("List-Unsubscribe-Post");

impl Mailer {
    pub fn new(
        config: &MailConfig,
        environment: Environment,
        secret: &str,
    ) -> anyhow::Result<Self> {
        let from = config
            .from
            .parse()
            .with_context(|| format!("invalid mail.from `{}`", config.from))?;
        let transport = match config.transport {
            TransportKind::Log => {
                if environment == Environment::Production {
                    tracing::warn!("mail.transport is `log`: emails are not being sent");
                }
                Transport::Log {
                    show_body: environment != Environment::Production,
                }
            }
            TransportKind::Smtp => {
                let url = config
                    .smtp_url
                    .as_deref()
                    .context("mail.smtp_url is required for smtp")?;
                Transport::Smtp(AsyncSmtpTransport::<Tokio1Executor>::from_url(url)?.build())
            }
            TransportKind::Capture => Transport::Capture(Mutex::new(Vec::new())),
        };
        Ok(Self {
            from,
            transport,
            templates: render::environment()?,
            unsubscribe: UnsubscribeKey::derive(secret),
        })
    }

    /// The token that unsubscribes `account` from emails of `class`.
    pub fn unsubscribe_token(&self, account: Id, class: EmailClass) -> String {
        self.unsubscribe.token(account, class)
    }

    /// The account and class an unsubscribe token stands for, if it's one
    /// this server made. Never a system email.
    pub fn check_unsubscribe(&self, token: &str) -> Option<(Id, EmailClass)> {
        self.unsubscribe.check(token)
    }

    fn message(&self, email: &Outgoing) -> anyhow::Result<Message> {
        let mut builder = Message::builder()
            .from(self.from.clone())
            .to(email
                .to
                .parse()
                .with_context(|| "invalid recipient address")?)
            .subject(email.rendered.subject.clone());
        for (name, value) in &email.headers {
            let name = match *name {
                "List-Unsubscribe" => LIST_UNSUBSCRIBE,
                "List-Unsubscribe-Post" => LIST_UNSUBSCRIBE_POST,
                other => anyhow::bail!("header `{other}` isn't one emails carry"),
            };
            builder = builder.raw_header(HeaderValue::new(name, value.clone()));
        }
        Ok(builder.multipart(MultiPart::alternative_plain_html(
            email.rendered.text.clone(),
            email.rendered.html.clone(),
        ))?)
    }

    pub async fn send(&self, email: &Outgoing) -> anyhow::Result<()> {
        let subject = email.rendered.subject.as_str();
        match &self.transport {
            Transport::Log { show_body } => {
                if *show_body {
                    tracing::info!(
                        to = email.to,
                        subject,
                        body = email.rendered.text,
                        "email not sent (log transport)"
                    );
                } else {
                    tracing::info!(subject, "email not sent (log transport)");
                }
            }
            Transport::Smtp(smtp) => {
                smtp.send(self.message(email)?)
                    .await
                    .context("SMTP delivery failed")?;
            }
            Transport::Capture(sent) => {
                let raw = String::from_utf8_lossy(&self.message(email)?.formatted()).into_owned();
                sent.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(SentEmail {
                        to: email.to.clone(),
                        subject: subject.to_owned(),
                        body: email.rendered.text.clone(),
                        html: email.rendered.html.clone(),
                        headers: email
                            .headers
                            .iter()
                            .map(|(n, v)| ((*n).to_owned(), v.clone()))
                            .collect(),
                        raw,
                    })
            }
        }
        Ok(())
    }

    /// Emails kept by the capture transport, oldest first.
    pub fn captured(&self) -> Vec<SentEmail> {
        match &self.transport {
            Transport::Capture(sent) => sent.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            _ => Vec::new(),
        }
    }

    /// Renders `email` as it would go out, for `state`'s site.
    pub async fn render(&self, state: &AppState, email: &SendEmail) -> anyhow::Result<Outgoing> {
        let brand = state.ext::<Branding>().brand(state).await?;
        let http = &state.config().http;
        let app_url = http.app_url();
        let token = match (email.class, email.account) {
            (EmailClass::System, _) => None,
            (_, Some(account)) => Some(self.unsubscribe_token(account, email.class)),
            (class, None) => {
                tracing::warn!(
                    class = class.as_str(),
                    "an email that can be unsubscribed from names no account"
                );
                None
            }
        };
        let links = Links {
            home: format!("{app_url}/"),
            unsubscribe: token
                .as_ref()
                .map(|t| format!("{app_url}/unsubscribe?token={t}")),
            settings: (email.class == EmailClass::Notification)
                .then(|| format!("{app_url}/settings/notifications")),
        };
        let rendered = render::render(&self.templates, state.i18n(), &brand, email, &links)?;
        let mut headers = Vec::new();
        if let Some(token) = token {
            let api = http.public_url.trim_end_matches('/');
            headers.push((
                "List-Unsubscribe",
                format!("<{api}/api/v1/email/unsubscribe?token={token}>"),
            ));
            headers.push((
                "List-Unsubscribe-Post",
                "List-Unsubscribe=One-Click".to_owned(),
            ));
        }
        Ok(Outgoing {
            to: email.to.clone(),
            rendered,
            headers,
        })
    }
}

/// A line of an email's list: `template` (a whole catalog key) given
/// `args` plus `site`, linking to `link`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmailItem {
    pub template: String,
    #[serde(default)]
    pub args: BTreeMap<String, String>,
    #[serde(default)]
    pub link: Option<String>,
}

/// A localized email. The subject and body are the messages
/// `<template>.subject` and `<template>.body`, given `args` plus `site`.
/// A `link` argument is the email's button, labelled `action` (a catalog
/// key), else `<template>.action` when the catalog has it, else "Open".
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SendEmail {
    pub to: String,
    pub locale: String,
    pub template: String,
    pub args: BTreeMap<String, String>,
    #[serde(default)]
    pub class: EmailClass,
    /// The account it goes to, which its unsubscribe link switches off;
    /// needed for every class but `system`.
    #[serde(default)]
    pub account: Option<Id>,
    /// A list drawn before the button.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<EmailItem>,
    #[serde(default)]
    pub action: Option<String>,
}

impl SendEmail {
    /// Queues the email on `conn`, normally the transaction that warrants it.
    pub async fn queue(&self, conn: &mut PgConnection, ids: &IdGenerator) -> anyhow::Result<()> {
        self.queue_once(conn, ids, ids.next_id()?).await
    }

    /// Queues the email under `key`: of all the emails queued with one key,
    /// only the first is sent (for a week, `mail_deliveries`). For a job
    /// that may queue the same email again, with a key made from what the
    /// email is of (a digest of it, for example).
    pub async fn queue_once(
        &self,
        conn: &mut PgConnection,
        ids: &IdGenerator,
        key: Id,
    ) -> anyhow::Result<()> {
        let delivery = Delivery {
            key: Some(key),
            email: self.clone(),
        };
        Enqueue::new(&delivery)?.send(conn, ids).await?;
        Ok(())
    }
}

/// The job that sends a queued [`SendEmail`] once, keyed so that running
/// it again after it succeeded sends nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Delivery {
    /// Absent for jobs queued before keys existed.
    #[serde(default)]
    key: Option<una_core::Id>,
    #[serde(flatten)]
    email: SendEmail,
}

impl Job for Delivery {
    const KIND: &'static str = "mail.send";
    const MAX_ATTEMPTS: i32 = 8;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        if let Some(key) = self.key {
            let sent = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM mail_deliveries WHERE key = $1) AS "sent!""#,
                key.get()
            )
            .fetch_one(state.db().rw())
            .await?;
            if sent {
                return Ok(());
            }
        }
        let mailer = state.ext::<Mailer>();
        let class = self.email.class.as_str();
        let outgoing = mailer.render(&state, &self.email).await?;
        if let Err(e) = mailer.send(&outgoing).await {
            metrics::counter!("una_mail_sent_total", "class" => class, "outcome" => "failed")
                .increment(1);
            return Err(e);
        }
        metrics::counter!("una_mail_sent_total", "class" => class, "outcome" => "sent")
            .increment(1);
        // Recorded after sending: a crash in between can send it twice,
        // which beats losing it.
        if let Some(key) = self.key {
            sqlx::query!(
                "INSERT INTO mail_deliveries (key) VALUES ($1) ON CONFLICT DO NOTHING",
                key.get()
            )
            .execute(state.db().rw())
            .await?;
        }
        Ok(())
    }
}

/// Forgets deliveries older than a week; no job is retried that late.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PruneDeliveries;

impl Job for PruneDeliveries {
    const KIND: &'static str = "mail.prune_deliveries";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        sqlx::query!("DELETE FROM mail_deliveries WHERE sent_at < now() - interval '7 days'")
            .execute(state.db().rw())
            .await?;
        Ok(())
    }
}
