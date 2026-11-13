//! Outgoing email.
//!
//! Modules queue a [`SendEmail`] inside the transaction that warrants
//! the email; the job renders the subject and body from message catalogs in
//! the recipient's locale and hands the result to the configured transport.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::Context;
use lettre::message::Mailbox;
use lettre::message::header::ContentType;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::IdGenerator;
use una_kernel::{AppState, Enqueue, Environment, Job, Manifest, Module, Registrar, SiteSettings};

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
        r.extension(|state: AppState| async move {
            let config: MailConfig = state.config().section("mail")?;
            Mailer::new(&config, state.config().environment)
        });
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentEmail {
    pub to: String,
    pub subject: String,
    pub body: String,
}

enum Transport {
    Log { show_body: bool },
    Smtp(AsyncSmtpTransport<Tokio1Executor>),
    Capture(Mutex<Vec<SentEmail>>),
}

pub struct Mailer {
    from: Mailbox,
    transport: Transport,
}

impl Mailer {
    pub fn new(config: &MailConfig, environment: Environment) -> anyhow::Result<Self> {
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
        Ok(Self { from, transport })
    }

    pub async fn send(&self, to: &str, subject: &str, body: &str) -> anyhow::Result<()> {
        match &self.transport {
            Transport::Log { show_body } => {
                if *show_body {
                    tracing::info!(to, subject, body, "email not sent (log transport)");
                } else {
                    tracing::info!(subject, "email not sent (log transport)");
                }
            }
            Transport::Smtp(smtp) => {
                let message = Message::builder()
                    .from(self.from.clone())
                    .to(to.parse().with_context(|| "invalid recipient address")?)
                    .subject(subject)
                    .header(ContentType::TEXT_PLAIN)
                    .body(body.to_owned())?;
                smtp.send(message).await.context("SMTP delivery failed")?;
            }
            Transport::Capture(sent) => {
                sent.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(SentEmail {
                        to: to.into(),
                        subject: subject.into(),
                        body: body.into(),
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
}

/// A localized email. The subject and body are the messages
/// `<template>.subject` and `<template>.body`, given `args` plus `site`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendEmail {
    pub to: String,
    pub locale: String,
    pub template: String,
    pub args: BTreeMap<String, String>,
}

impl SendEmail {
    /// Queues the email on `conn`, normally the transaction that warrants it.
    pub async fn queue(&self, conn: &mut PgConnection, ids: &IdGenerator) -> anyhow::Result<()> {
        let delivery = Delivery {
            key: Some(ids.next_id()?),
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
        let email = self.email;
        let site = state.settings().get::<SiteSettings>();
        let mut args: Vec<(&str, &str)> = email
            .args
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        args.push(("site", &site.name));
        let i18n = state.i18n();
        let subject = i18n.translate(&email.locale, &format!("{}.subject", email.template), &args);
        let body = i18n.translate(&email.locale, &format!("{}.body", email.template), &args);
        state
            .ext::<Mailer>()
            .send(&email.to, &subject, &body)
            .await?;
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
