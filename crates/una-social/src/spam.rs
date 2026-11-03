//! A spam check on new content and sign-ups.
//!
//! Content modules ask [`check_content`] before inserting a new item or
//! saving an edit; the answer says whether it goes out, waits for a
//! moderator (`pending`, so it shows in the moderation queue) or is
//! refused. The rules are local and cheap: links from new accounts, the
//! same text posted again and again, and words the site blocks. Staff are
//! never checked.
//!
//! Sign-ups go through a sign-up check: disposable email domains, domains
//! the site blocks and, when the site turns it on, StopForumSpam's list of
//! known spammers (which sends the address and IP to StopForumSpam).
//!
//! UNA's antispam module also asks IP block lists, Akismet and Perspective;
//! those can be added as further rules behind the same calls.

use std::time::Duration;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use una_content::Moderation;
use una_core::{Error, FieldError, Id, Result};
use una_identity::{SignupAttempt, SignupCheck, Viewer};
use una_kernel::{AppState, Job, SettingsGroup};
use utoipa::ToSchema;

use crate::links::extract_urls;

/// What the check does with content it flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = SpamAction)]
pub enum Action {
    /// Keep it for a moderator to approve.
    Hold,
    /// Refuse it with `403 spam`.
    Refuse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct SpamSettings {
    pub enabled: bool,
    pub action: Action,
    /// Accounts younger than this many days count as new.
    pub new_account_days: u16,
    /// Links a new account may put in one item.
    pub new_account_max_links: u8,
    /// Times one author may post the same text within a day.
    pub max_repeats: u8,
    /// Words or phrases that flag an item, matched without case.
    pub blocked_words: Vec<String>,
    /// Refuse sign-ups from throwaway email services.
    pub block_disposable_emails: bool,
    /// More email domains to refuse at sign-up.
    pub blocked_email_domains: Vec<String>,
    /// Ask StopForumSpam about each sign-up's email and IP. Sends both to
    /// StopForumSpam.
    pub stop_forum_spam: bool,
    /// Reports of a sign-up's email or IP at StopForumSpam that refuse it.
    pub stop_forum_spam_min_reports: u16,
}

impl Default for SpamSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            action: Action::Hold,
            new_account_days: 3,
            new_account_max_links: 2,
            max_repeats: 3,
            blocked_words: Vec::new(),
            block_disposable_emails: true,
            blocked_email_domains: Vec::new(),
            stop_forum_spam: false,
            stop_forum_spam_min_reports: 3,
        }
    }
}

impl SettingsGroup for SpamSettings {
    const KEY: &'static str = "spam";

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if self.new_account_days > 365 {
            errors.push(FieldError::new(
                "new_account_days",
                "out_of_range",
                "Must be 0 to 365.",
            ));
        }
        if self.max_repeats == 0 {
            errors.push(FieldError::new(
                "max_repeats",
                "out_of_range",
                "Must be at least 1.",
            ));
        }
        if self.blocked_words.len() > 500
            || self
                .blocked_words
                .iter()
                .any(|w| w.trim().is_empty() || w.chars().count() > 100)
        {
            errors.push(FieldError::new(
                "blocked_words",
                "invalid",
                "Use at most 500 words of 1 to 100 characters.",
            ));
        }
        if self.blocked_email_domains.len() > 1_000
            || !self
                .blocked_email_domains
                .iter()
                .all(|d| d.contains('.') && !d.contains(['@', ' ']))
        {
            errors.push(FieldError::new(
                "blocked_email_domains",
                "invalid",
                "Use at most 1000 domains such as example.com.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// Which rule flagged something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    NewAccountLinks,
    Repeated,
    BlockedWord,
}

impl Rule {
    fn name(self) -> &'static str {
        match self {
            Self::NewAccountLinks => "new_account_links",
            Self::Repeated => "repeated",
            Self::BlockedWord => "blocked_word",
        }
    }
}

/// A text being checked: a new item, or an edit of `existing`.
pub struct Checked<'a> {
    pub viewer: &'a Viewer,
    pub text: &'a str,
    pub existing: Option<Id>,
}

/// The moderation state a new or edited item gets: `Approved` when it
/// passes, `Pending` when held. Refused items fail with `403 spam`.
/// Records the text's fingerprint for the repeat rule once the caller's
/// transaction commits.
pub async fn check_content(
    conn: &mut PgConnection,
    state: &AppState,
    checked: Checked<'_>,
) -> Result<Moderation> {
    let settings = state.settings().get::<SpamSettings>();
    if !settings.enabled || checked.viewer.roles.is_staff() {
        return Ok(Moderation::Approved);
    }
    let Some(author) = checked.viewer.profile_id else {
        return Ok(Moderation::Approved);
    };
    let rule = flagged(
        conn,
        state,
        &settings,
        checked.viewer.account_id,
        author,
        &checked,
    )
    .await?;
    let Some(rule) = rule else {
        return Ok(Moderation::Approved);
    };
    let verdict = match settings.action {
        Action::Hold => "held",
        Action::Refuse => "refused",
    };
    let detail: String = checked.text.chars().take(120).collect();
    // A refusal rolls the caller's transaction back, so it's logged apart.
    let log = sqlx::query!(
        "INSERT INTO spam_log (id, verdict, rule, account_id, content_id, detail)
         VALUES ($1, $2::text::spam_verdict, $3, $4, $5, $6)",
        state.new_id().get(),
        verdict,
        rule.name(),
        checked.viewer.account_id.get(),
        checked.existing.map(Id::get),
        detail,
    );
    match settings.action {
        Action::Hold => {
            log.execute(&mut *conn).await?;
            Ok(Moderation::Pending)
        }
        Action::Refuse => {
            log.execute(state.db().rw()).await?;
            Err(Error::forbidden("spam"))
        }
    }
}

async fn flagged(
    conn: &mut PgConnection,
    state: &AppState,
    settings: &SpamSettings,
    account: Id,
    author: Id,
    checked: &Checked<'_>,
) -> Result<Option<Rule>> {
    let lower = checked.text.to_lowercase();
    if settings
        .blocked_words
        .iter()
        .any(|w| contains_word(&lower, &w.trim().to_lowercase()))
    {
        return Ok(Some(Rule::BlockedWord));
    }
    let links = extract_urls(checked.text, 50).len();
    if links > settings.new_account_max_links.into() {
        let created = sqlx::query_scalar!(
            "SELECT created_at FROM accounts WHERE id = $1",
            account.get()
        )
        .fetch_one(&mut *conn)
        .await?;
        let age = state.clock().now() - created;
        if age < chrono::Duration::days(settings.new_account_days.into()) {
            return Ok(Some(Rule::NewAccountLinks));
        }
    }
    if let Some(hash) = fingerprint(checked.text) {
        let repeats = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM spam_fingerprints
               WHERE author_id = $1 AND hash = $2 AND created_at > now() - interval '1 day'
                 AND content_id IS DISTINCT FROM $3"#,
            author.get(),
            &hash[..],
            checked.existing.map(Id::get),
        )
        .fetch_one(&mut *conn)
        .await?;
        if repeats >= i64::from(settings.max_repeats) {
            return Ok(Some(Rule::Repeated));
        }
    }
    Ok(None)
}

/// Checks an edited text of `id`. A held edit takes the item back to
/// `pending` until a moderator approves it; returns whether it did.
pub async fn check_edit(
    conn: &mut PgConnection,
    state: &AppState,
    viewer: &Viewer,
    id: Id,
    text: &str,
) -> Result<bool> {
    let checked = Checked {
        viewer,
        text,
        existing: Some(id),
    };
    if check_content(conn, state, checked).await? == Moderation::Approved {
        return Ok(false);
    }
    let held = sqlx::query!(
        "UPDATE content SET moderation = 'pending' WHERE id = $1 AND moderation = 'approved'",
        id.get()
    )
    .execute(conn)
    .await?;
    Ok(held.rows_affected() > 0)
}

/// Remembers an item's text for the repeat rule, in the transaction that
/// saved it.
pub async fn remember(
    conn: &mut PgConnection,
    author: Id,
    content_id: Id,
    text: &str,
) -> Result<()> {
    let Some(hash) = fingerprint(text) else {
        return Ok(());
    };
    sqlx::query!(
        "INSERT INTO spam_fingerprints (author_id, hash, content_id) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
        author.get(),
        &hash[..],
        content_id.get(),
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// A hash of the text with case and spacing evened out; short texts ("thanks!")
/// repeat innocently and get none.
fn fingerprint(text: &str) -> Option<[u8; 32]> {
    let even: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (even.chars().count() >= 24).then(|| Sha256::digest(even.as_bytes()).into())
}

/// Whether `phrase` occurs in `text` (both lowercase) as whole words.
fn contains_word(text: &str, phrase: &str) -> bool {
    if phrase.is_empty() {
        return false;
    }
    text.match_indices(phrase).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + phrase.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// Drops day-old fingerprints.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneFingerprints;

impl Job for PruneFingerprints {
    const KIND: &'static str = "social.prune_spam_fingerprints";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        sqlx::query!("DELETE FROM spam_fingerprints WHERE created_at < now() - interval '1 day'")
            .execute(state.db().rw())
            .await?;
        sqlx::query!("DELETE FROM spam_log WHERE created_at < now() - interval '90 days'")
            .execute(state.db().rw())
            .await?;
        Ok(())
    }
}

/// Throwaway email services. UNA downloads a longer list; this one covers
/// the common services and sites add more in `blocked_email_domains`.
const DISPOSABLE: &[&str] = &[
    "10minutemail.com",
    "20minutemail.com",
    "33mail.com",
    "anonbox.net",
    "burnermail.io",
    "discard.email",
    "dispostable.com",
    "dropmail.me",
    "emailondeck.com",
    "fakeinbox.com",
    "getairmail.com",
    "getnada.com",
    "guerrillamail.biz",
    "guerrillamail.com",
    "guerrillamail.de",
    "guerrillamail.net",
    "guerrillamail.org",
    "guerrillamailblock.com",
    "harakirimail.com",
    "inboxbear.com",
    "incognitomail.org",
    "jetable.org",
    "mail-temp.com",
    "mailcatch.com",
    "maildrop.cc",
    "mailinator.com",
    "mailinator.net",
    "mailnesia.com",
    "mailpoof.com",
    "mintemail.com",
    "mohmal.com",
    "moakt.com",
    "mytemp.email",
    "nada.email",
    "sharklasers.com",
    "spam4.me",
    "spamgourmet.com",
    "temp-mail.io",
    "temp-mail.org",
    "tempail.com",
    "tempmail.dev",
    "tempmail.net",
    "tempmailo.com",
    "tempr.email",
    "throwawaymail.com",
    "tmail.ws",
    "tmpmail.org",
    "trash-mail.com",
    "trashmail.com",
    "trashmail.de",
    "yopmail.com",
    "yopmail.fr",
    "yopmail.net",
];

/// The sign-up rules, installed into identity's sign-up checks.
pub(crate) struct SpamSignupCheck;

impl SignupCheck for SpamSignupCheck {
    fn check<'a>(
        &'a self,
        state: &'a AppState,
        attempt: &'a SignupAttempt,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let settings = state.settings().get::<SpamSettings>();
            if !settings.enabled {
                return Ok(());
            }
            let domain = attempt
                .email
                .rsplit_once('@')
                .map(|(_, d)| d.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let blocked = |d: &str| {
                let d = d.trim().to_ascii_lowercase();
                domain == d || domain.ends_with(&format!(".{d}"))
            };
            let disposable =
                settings.block_disposable_emails && DISPOSABLE.iter().any(|d| blocked(d));
            if disposable || settings.blocked_email_domains.iter().any(|d| blocked(d)) {
                log_signup(state, "email_domain", &domain).await?;
                return Err(Error::invalid(
                    "email",
                    "email_domain_blocked",
                    "Use another email address.",
                ));
            }
            if settings.stop_forum_spam
                && listed_spammer(attempt, settings.stop_forum_spam_min_reports).await
            {
                log_signup(state, "stop_forum_spam", &domain).await?;
                return Err(Error::forbidden("spam"));
            }
            Ok(())
        })
    }
}

async fn log_signup(state: &AppState, rule: &str, detail: &str) -> Result<()> {
    sqlx::query!(
        "INSERT INTO spam_log (id, verdict, rule, detail) VALUES ($1, 'refused', $2, $3)",
        state.new_id().get(),
        rule,
        detail,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

#[derive(Deserialize, Default)]
struct SfsAnswer {
    #[serde(default)]
    email: SfsEntry,
    #[serde(default)]
    ip: SfsEntry,
}

#[derive(Deserialize, Default)]
struct SfsEntry {
    #[serde(default)]
    frequency: u32,
}

/// Whether StopForumSpam has `min_reports` reports of the email or IP.
/// Unreachable or slow answers let the sign-up through.
async fn listed_spammer(attempt: &SignupAttempt, min_reports: u16) -> bool {
    let mut url =
        reqwest::Url::parse("https://api.stopforumspam.org/api").unwrap_or_else(|_| unreachable!());
    url.query_pairs_mut()
        .append_pair("email", &attempt.email)
        .append_pair("json", "")
        .append_pair("confidence", "");
    if let Some(ip) = &attempt.ip {
        url.query_pairs_mut().append_pair("ip", ip);
    }
    let answer = async {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()?;
        let body = client.get(url).send().await?.bytes().await?;
        anyhow::Ok(serde_json::from_slice::<SfsAnswer>(&body)?)
    };
    match answer.await {
        Ok(a) => a.email.frequency.max(a.ip.frequency) >= u32::from(min_reports),
        Err(e) => {
            tracing::warn!(error = %e, "StopForumSpam didn't answer");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_match_whole() {
        assert!(contains_word("buy cheap pills now", "cheap pills"));
        assert!(contains_word("cheap pills!", "cheap pills"));
        assert!(!contains_word("cheapest pills", "cheap"));
        assert!(!contains_word("anything", ""));
    }

    #[test]
    fn fingerprints_even_out_spacing_and_case() {
        let a = fingerprint("Visit my   great site for DEALS today");
        let b = fingerprint("visit my great site for deals today\n");
        assert!(a.is_some());
        assert_eq!(a, b);
        assert_eq!(fingerprint("thanks!"), None);
    }
}
