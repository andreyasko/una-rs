//! Outgoing email.
//!
//! Modules queue a [`SendEmail`] inside the transaction that warrants
//! the email; the job renders it from message catalogs in the recipient's
//! locale, in the one layout every email shares ([`render`]), and hands
//! text and HTML to the configured transport.
//!
//! An email whose wording is private, or may change while it waits, is
//! queued with what it's of instead ([`SendEmail::compose`]), and worded
//! by a [`Composer`] each time the job tries to send it: the job never
//! holds the text.
//!
//! Each email has a class. System emails (confirming an address, a new
//! password, an invitation) always go out and can't be unsubscribed from;
//! notification and news emails carry a link and the `List-Unsubscribe`
//! headers (RFC 8058) that switch them off for the account they went to.

mod brand;
pub mod render;
mod unsubscribe;

pub use brand::{Brand, BrandSource, Branding, DEFAULT_ACCENT};

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, RwLock};

use anyhow::Context;
use futures::future::BoxFuture;
use lettre::message::header::{HeaderName, HeaderValue};
use lettre::message::{Mailbox, MultiPart};
use lettre::{Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::{Id, IdGenerator};
use una_kernel::outbound::Url;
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
        r.translations("ru", include_str!("../i18n/ru.json"));
        r.extension(|state: AppState| async move {
            let config: MailConfig = state.config().section("mail")?;
            Mailer::new(
                &config,
                state.config().environment,
                &state.config().secret_key,
            )
        });
        r.extension(|_state: AppState| async { Ok(Branding::default()) });
        r.extension(|_state: AppState| async { Ok(Composers::default()) });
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
    /// `smtps://user:pass@host:465` (TLS from the start) or
    /// `smtp://user:pass@host:587?tls=required` (STARTTLS). `smtp://` alone
    /// isn't encrypted: it's for a local catcher (`smtp://host:1025`), and
    /// refused with a user name or password for another machine.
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
    /// The headers added to the standard ones (`List-Unsubscribe`,
    /// `Reply-To` ...), as they read before they're encoded.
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

/// `address` as the mailer reads it; `None` for one it can't send to or name
/// in a header. Anything but ASCII needs SMTPUTF8, which many mail servers
/// don't speak.
fn mailable(address: &str) -> Option<Address> {
    address.parse().ok().filter(|_| address.is_ascii())
}

/// Whether email can be sent to `to`: an address kept to be mailed is
/// refused when it's saved, not each time an email to it fails.
pub fn can_mail(to: &str) -> bool {
    mailable(to).is_some()
}

/// Whom an answer to an email goes to, when that isn't the site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyTo {
    /// As its owner typed it.
    pub name: String,
    pub email: String,
}

impl ReplyTo {
    /// What the `Reply-To` header is made of; `None` for an address it can't
    /// carry, so that the email goes out without one instead of never.
    fn mailbox(&self) -> Option<Mailbox> {
        let address = mailable(&self.email)?;
        let name: String = self
            .name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let name = Some(name.trim().to_owned()).filter(|n| !n.is_empty());
        Some(Mailbox::new(name, address))
    }
}

/// A rendered email with where it goes.
pub struct Outgoing {
    pub to: String,
    pub reply_to: Option<ReplyTo>,
    pub rendered: Rendered,
    pub headers: Vec<(&'static str, String)>,
    /// The catalog template it was rendered from, and its class: what a
    /// log may say of it, where its subject (a private conversation's
    /// name, say) may not go.
    pub template: String,
    pub class: EmailClass,
}

enum Transport {
    Log { show_body: bool },
    Smtp(AsyncSmtpTransport<Tokio1Executor>),
    Capture(Mutex<Vec<SentEmail>>),
}

/// Refuses an address that would send its user name and password to another
/// machine unencrypted, and every email after them. lettre encrypts `smtp://`
/// only when the address asks for it, and `tls=opportunistic` goes on without
/// when the server, or someone in between, offers no STARTTLS. The error says
/// nothing of the address: it holds the password.
fn refuse_open_credentials(url: &str) -> anyhow::Result<()> {
    let url = Url::parse(url).context("mail.smtp_url isn't a URL")?;
    let credentials = !url.username().is_empty() || url.password().is_some();
    let encrypted = url.scheme() == "smtps"
        || url
            .query_pairs()
            .any(|(key, value)| key == "tls" && value == "required");
    // `Url::host` reads an IPv4 address as a name in any scheme but the web's.
    let host = url.host_str().unwrap_or_default();
    let here = host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    anyhow::ensure!(
        !credentials || encrypted || here,
        "mail.smtp_url would send its user name and password unencrypted: use \
         smtps://user:pass@host:465 (TLS) or smtp://user:pass@host:587?tls=required (STARTTLS)"
    );
    Ok(())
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
                let smtp = AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
                    .context("mail.smtp_url can't be used")?;
                refuse_open_credentials(url)?;
                Transport::Smtp(smtp.build())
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
        if let Some(reply_to) = email.reply_to.as_ref().and_then(ReplyTo::mailbox) {
            builder = builder.reply_to(reply_to);
        }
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
                    // Not the subject: it can name what only the recipient
                    // may know.
                    tracing::info!(
                        template = email.template,
                        class = email.class.as_str(),
                        "email not sent (log transport)"
                    );
                }
            }
            Transport::Smtp(smtp) => {
                smtp.send(self.message(email)?)
                    .await
                    .context("SMTP delivery failed")?;
            }
            Transport::Capture(sent) => {
                let raw = String::from_utf8_lossy(&self.message(email)?.formatted()).into_owned();
                let reply_to = email.reply_to.as_ref().and_then(ReplyTo::mailbox);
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
                            .chain(reply_to.map(|m| ("Reply-To".to_owned(), m.to_string())))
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
            reply_to: None,
            rendered,
            headers,
            template: email.template.clone(),
            class: email.class,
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
    /// Where it goes, unless it names an `account`.
    pub to: String,
    /// The recipient's language as stored for them (an account's
    /// `locale`). It is sent in the served language that resolves to
    /// (`AppState::wording_locale`), the site's default failing that.
    pub locale: String,
    pub template: String,
    pub args: BTreeMap<String, String>,
    #[serde(default)]
    pub class: EmailClass,
    /// The account it goes to: at the address the account has confirmed when
    /// it's sent, which may have changed while it waited, and not at all to
    /// one that isn't active or has none. Its unsubscribe link switches that
    /// account's off, so every class but `system` needs it. Left out by an
    /// email about an address (a link confirming it, a warning to the one
    /// given up) and by one about how the account signs in, which is for
    /// whoever held it when that changed. An email that every account gets
    /// names it only when it's active with a confirmed address, and goes to
    /// `to` otherwise.
    #[serde(default)]
    pub account: Option<Id>,
    /// A list drawn before the button.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<EmailItem>,
    #[serde(default)]
    pub action: Option<String>,
    /// Has the email's `template`, `args`, `items` and `action` (and whom an
    /// answer goes to, [`Composed::reply_to`]) made when
    /// it's sent instead of when it's queued, by the [`Composer`] named:
    /// for an email whose wording is private or may change while it waits.
    /// The job then holds only `data`, never the wording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compose: Option<ComposeWith>,
}

/// Which [`Composer`] words an email when it's sent, and what it's of.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeWith {
    /// [`Composer::name`].
    pub by: String,
    /// What the composer needs to find it again: ids, never text.
    pub data: serde_json::Value,
}

/// What a [`Composer`] made of an email.
#[derive(Debug, Clone, Default)]
pub struct Composed {
    pub template: String,
    pub args: BTreeMap<String, String>,
    pub items: Vec<EmailItem>,
    pub action: Option<String>,
    /// Whom an answer goes to, if not the site: only a composed email can
    /// say, so that nobody's address waits in a job.
    pub reply_to: Option<ReplyTo>,
}

/// Words emails when they're sent ([`SendEmail::compose`]). Each try of the
/// job asks again, so what was deleted, edited or seen while the email
/// waited (a hold, a mail server that is down) is never sent as it was, and
/// a job that fails for good keeps none of it.
pub trait Composer: Send + Sync + 'static {
    /// What emails name it by. Never rename it: queued jobs hold it.
    fn name(&self) -> &'static str;

    /// The email `data` stands for, in `locale`; `None` when there is
    /// nothing left to send.
    fn compose<'a>(
        &'a self,
        state: &'a AppState,
        data: &'a serde_json::Value,
        locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<Composed>>>;
}

/// The installed composers, by name.
#[derive(Default)]
pub struct Composers(RwLock<HashMap<&'static str, Arc<dyn Composer>>>);

impl Composers {
    pub fn install(&self, composer: Arc<dyn Composer>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(composer.name(), composer);
    }

    fn get(&self, name: &str) -> Option<Arc<dyn Composer>> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
    }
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

/// Where `account` is mailed now; `None` for one that isn't active or has
/// confirmed no address.
async fn address(state: &AppState, account: Id) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT email::text AS "email!" FROM accounts
           WHERE id = $1 AND status = 'active' AND email_verified_at IS NOT NULL"#,
        account.get(),
    )
    .fetch_optional(state.db().rw())
    .await?)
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
        let mut email = self.email;
        if let Some(account) = email.account {
            let Some(to) = address(&state, account).await? else {
                return Ok(());
            };
            email.to = to;
        }
        // In the language the site serves the recipient's in now: the tag
        // stored for them may be a region of one (`en-US`), or a language
        // the site has switched off or removed since.
        email.locale = state.wording_locale(&email.locale);
        let mut reply_to = None;
        // Worded now, on every try: what it's of may have changed, or gone.
        if let Some(with) = email.compose.take() {
            let composer = state
                .ext::<Composers>()
                .get(&with.by)
                .with_context(|| format!("no email composer `{}` is installed", with.by))?;
            let Some(composed) = composer.compose(&state, &with.data, &email.locale).await? else {
                return Ok(());
            };
            email.template = composed.template;
            email.args = composed.args;
            email.items = composed.items;
            email.action = composed.action;
            reply_to = composed.reply_to;
        }
        let mailer = state.ext::<Mailer>();
        let class = email.class.as_str();
        let mut outgoing = mailer.render(&state, &email).await?;
        outgoing.reply_to = reply_to;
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

/// Rows deleted per statement when old deliveries are forgotten.
const PRUNE_BATCH: i64 = 5_000;

/// Forgets deliveries older than a week; no job is retried that late.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PruneDeliveries;

impl Job for PruneDeliveries {
    const KIND: &'static str = "mail.prune_deliveries";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let budget = std::time::Duration::from_mins(1);
        una_kernel::jobs::in_batches(PRUNE_BATCH as u64, budget, || async {
            let done = sqlx::query!(
                "DELETE FROM mail_deliveries WHERE key IN (
                     SELECT key FROM mail_deliveries
                     WHERE sent_at < now() - interval '7 days' LIMIT $1)",
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why a server with this `mail.smtp_url` doesn't start, if it doesn't.
    fn refusal(transport: TransportKind, url: &str) -> Option<anyhow::Error> {
        let config = MailConfig {
            transport,
            smtp_url: Some(url.to_owned()),
            ..MailConfig::default()
        };
        Mailer::new(&config, Environment::Production, "secret").err()
    }

    #[test]
    fn encrypted_and_local_mail_servers_are_accepted() {
        for url in [
            "smtps://user:pass@mail.example.com:465",
            "smtps://user:pass@mail.example.com",
            "smtp://user:pass@mail.example.com:587?tls=required",
            "smtp://user:pass@mail.example.com?tls=required",
            // A catcher, or a relay that asks for nothing.
            "smtp://localhost:51025",
            "smtp://mailpit:1025",
            "smtp://mailpit:1025?tls=opportunistic",
            // Never leaves this machine.
            "smtp://user:pass@localhost:1025",
            "smtp://user:pass@LOCALHOST:1025",
            "smtp://user:pass@127.0.0.1:1025",
            "smtp://user:pass@[::1]:1025",
            "smtp://user:pass@localhost:1025?tls=opportunistic",
        ] {
            let refused = refusal(TransportKind::Smtp, url);
            assert!(refused.is_none(), "{url}: {refused:?}");
        }
    }

    #[test]
    fn credentials_are_not_sent_unencrypted() {
        for url in [
            "smtp://user:pass@mail.example.com:587",
            "smtp://user:pass@mail.example.com",
            "SMTP://user:pass@mail.example.com:587",
            "smtp://user:pass@mail.example.com:587?tls=opportunistic",
            "smtp://user@mail.example.com:587",
            "smtp://:pass@mail.example.com:587",
            "smtp://user:pass@mailpit:1025",
            "smtp://user:pass@10.0.0.5:587",
            "smtp://user:pass@[2001:db8::1]:587",
            "smtp://user:pass@localhost.example.com:587",
            "smtp://user:pass@127.0.0.1.example.com:587",
        ] {
            let refused = refusal(TransportKind::Smtp, url).map(|e| format!("{e:#}"));
            let refused = refused.unwrap_or_else(|| panic!("{url} was accepted"));
            assert!(
                refused.contains("smtps://user:pass@host:465")
                    && refused.contains("smtp://user:pass@host:587?tls=required"),
                "{url}: {refused}"
            );
        }
    }

    #[test]
    fn a_refused_address_is_not_repeated() {
        for url in [
            "smtp://SENTINEL-user:SENTINEL%2Dpass@SENTINEL-host.example.com:587",
            "smtp://SENTINEL-user:SENTINEL-pass@SENTINEL-host:587?tls=opportunistic",
            "smtp://SENTINEL-user:SENTINEL-pass@SENTINEL-host:587?tls=on",
            "smtp://SENTINEL-user:SENTINEL-pass@SENTINEL-host:587?SENTINEL=1",
            "smtp://SENTINEL-user:SENTINEL-pass@SENTINEL-host:port",
            "smtp://SENTINEL-user:SENTINEL#pass@SENTINEL-host:587",
            "smtp://SENTINEL-user:SENTINEL/pass@SENTINEL-host:587",
            "https://SENTINEL-user:SENTINEL-pass@SENTINEL-host",
            "SENTINEL-user:SENTINEL-pass@SENTINEL-host:587",
            "SENTINEL-host",
        ] {
            let e =
                refusal(TransportKind::Smtp, url).unwrap_or_else(|| panic!("{url} was accepted"));
            for said in [format!("{e}"), format!("{e:#}"), format!("{e:?}")] {
                assert!(!said.to_uppercase().contains("SENTINEL"), "{url}: {said}");
                assert!(said.contains("mail.smtp_url"), "{url}: {said}");
            }
        }
    }

    #[test]
    fn the_address_is_read_only_to_send_through_it() {
        let url = "smtp://user:pass@mail.example.com:587";
        for transport in [TransportKind::Log, TransportKind::Capture] {
            assert!(refusal(transport, url).is_none(), "{transport:?}");
        }
    }
}
