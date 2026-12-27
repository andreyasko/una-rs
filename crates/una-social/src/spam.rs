//! A spam check on new content and sign-ups.
//!
//! Content modules ask [`check_content`] before inserting a new item or
//! saving an edit; the answer says whether it goes out, waits for a
//! moderator (`pending`, so it shows in the moderation queue) or is
//! refused. The rules are local and cheap: links from new accounts, the
//! same text posted again and again, and words the site blocks. Staff are
//! never checked.
//!
//! Sign-ups go through a sign-up check: disposable email domains (a short
//! built-in list plus the public list a weekly job downloads), domains the
//! site blocks and, when the site turns it on, StopForumSpam's list of
//! known spammers (which sends the address and IP to StopForumSpam).
//!
//! Checks that ask other services run off the request path: sign-ups ask
//! DNS block lists about their IP (and StopForumSpam when turned on), and
//! new items are checked right after they're posted against link block
//! lists and, with a key in the configuration, Akismet. A positive answer
//! sends the item to review. UNA's antispam module also has Perspective
//! and a profanity filter; they can be added the same way.

use std::net::IpAddr;
use std::time::Duration;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use una_content::Moderation;
use una_core::{Error, FieldError, Id, Result};
use una_identity::{SignupAttempt, SignupCheck, Viewer};
use una_kernel::http::percent_encode;
use una_kernel::jobs::in_batches;
use una_kernel::{AppState, Enqueue, Job, SettingsGroup, outbound};
use utoipa::ToSchema;

use crate::links::extract_urls;
use crate::{PRUNE_BATCH, PRUNE_BUDGET};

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
    /// DNS block lists of spammers' addresses, asked about each sign-up's IP.
    pub ip_block_lists: Vec<String>,
    /// DNS block lists of spam sites, asked about the links in new items
    /// right after they're posted; a listed link sends the item to review.
    pub link_block_lists: Vec<String>,
    /// Refresh the list of throwaway email domains every week from the
    /// public list UNA uses.
    pub refresh_disposable_domains: bool,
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
            // UNA's defaults.
            ip_block_lists: vec!["sbl.spamhaus.org".into()],
            link_block_lists: vec!["multi.surbl.org".into()],
            refresh_disposable_domains: true,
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
        let zone = |z: &String| {
            z.len() <= 200
                && z.contains('.')
                && z.trim_end_matches('.').split('.').all(|label| {
                    !label.is_empty()
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        };
        for (field, zones) in [
            ("ip_block_lists", &self.ip_block_lists),
            ("link_block_lists", &self.link_block_lists),
        ] {
            if zones.len() > 10 || !zones.iter().all(zone) {
                errors.push(FieldError::new(
                    field,
                    "invalid",
                    "Use at most 10 DNS zones such as sbl.spamhaus.org.",
                ));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// The `[spam]` configuration section: what the settings can't hold.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SpamConfig {
    /// Ask block lists, Akismet and the domain list over the network. Off
    /// in tests.
    pub(crate) network_checks: bool,
    /// An Akismet API key; with one, new items are checked by Akismet
    /// right after they're posted.
    pub(crate) akismet_key: Option<String>,
}

impl Default for SpamConfig {
    fn default() -> Self {
        Self {
            network_checks: true,
            akismet_key: None,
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

/// Refusals of one account that are logged in [`REFUSALS_PERIOD`]. Each is a
/// row, and nothing else limits how many are tried.
const REFUSALS: u32 = 30;
const REFUSALS_PERIOD: Duration = Duration::from_hours(1);

/// A text being checked: a new item about to be written as `content_id`,
/// or an edit of it.
pub struct Checked<'a> {
    pub viewer: &'a Viewer,
    pub text: &'a str,
    pub content_id: Id,
    pub edit: bool,
    /// Who sent it, for the checks run after it's saved.
    pub ip: Option<IpAddr>,
    /// Akismet's name for it: `blog-post`, `forum-post`, `comment`, ...
    pub kind: &'static str,
}

/// The moderation state a new or edited item gets: `Approved` when it
/// passes, `Pending` when held. Refused items fail with `403 spam`.
/// Records the text's fingerprint for the repeat rule once the caller's
/// transaction commits.
///
/// `conn` is the caller's transaction, not a savepoint in it. A refusal
/// ends it, so that the log of the refusal, which outlives it, needs no
/// second connection: nothing the caller wrote stays, a use of a quota
/// counted in it neither ([`una_acl::Acl::consume_in`]), and the error goes
/// up as it is. An account has [`REFUSALS`] of them logged in
/// [`REFUSALS_PERIOD`]; those past it are refused alike.
pub async fn check_content(
    conn: &mut PgConnection,
    state: &AppState,
    checked: Checked<'_>,
) -> Result<Moderation> {
    let settings = state.settings().get::<SpamSettings>();
    let exempt = state
        .ext::<una_acl::Acl>()
        .allows(&checked.viewer.roles, crate::permissions::SKIP_SPAM_CHECK);
    if !settings.enabled || exempt {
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
        queue_recheck(conn, state, &settings, &checked).await?;
        return Ok(Moderation::Approved);
    };
    let verdict = match settings.action {
        Action::Hold => "held",
        Action::Refuse => "refused",
    };
    let detail: String = checked.text.chars().take(120).collect();
    let log = sqlx::query!(
        "INSERT INTO spam_log (id, verdict, rule, account_id, content_id, detail)
         VALUES ($1, $2::text::spam_verdict, $3, $4, (SELECT id FROM content WHERE id = $5), $6)",
        state.new_id()?.get(),
        verdict,
        rule.name(),
        checked.viewer.account_id.get(),
        // A new item isn't written yet.
        checked.edit.then_some(checked.content_id.get()),
        detail,
    );
    match settings.action {
        Action::Hold => {
            log.execute(&mut *conn).await?;
            Ok(Moderation::Pending)
        }
        Action::Refuse => {
            // `AND CHAIN` leaves an empty transaction open, which is what
            // the caller's handle rolls back when it is dropped.
            sqlx::query!("ROLLBACK AND CHAIN")
                .execute(&mut *conn)
                .await?;
            let key = format!("social.spam_refused:{}", checked.viewer.account_id);
            match una_kernel::rate::hit_in(&mut *conn, &key, REFUSALS, REFUSALS_PERIOD).await {
                Ok(()) => {}
                // Not `429`: a client would send the same text again later.
                Err(Error::RateLimited { .. }) => return Err(Error::forbidden("spam")),
                Err(e) => return Err(e),
            }
            log.execute(&mut *conn).await?;
            sqlx::query!("COMMIT AND CHAIN").execute(&mut *conn).await?;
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
        let age = state.clock().database_now() - created;
        if age < chrono::Duration::days(settings.new_account_days.into()) {
            return Ok(Some(Rule::NewAccountLinks));
        }
    }
    if let Some(hash) = fingerprint(checked.text) {
        let repeats = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM spam_fingerprints
               WHERE author_id = $1 AND hash = $2 AND created_at > now() - interval '1 day'
                 AND content_id <> $3"#,
            author.get(),
            &hash[..],
            checked.content_id.get(),
        )
        .fetch_one(&mut *conn)
        .await?;
        if repeats >= i64::from(settings.max_repeats) {
            return Ok(Some(Rule::Repeated));
        }
    }
    Ok(None)
}

/// Checks an edited text. A held edit takes the item back to `pending`
/// until a moderator approves it; returns whether it did.
pub async fn check_edit(
    conn: &mut PgConnection,
    state: &AppState,
    checked: Checked<'_>,
) -> Result<bool> {
    let id = checked.content_id;
    let checked = Checked {
        edit: true,
        ..checked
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

/// Queues the network checks for an item that passed the local ones; they
/// run after it's saved, so posting never waits for them.
async fn queue_recheck(
    conn: &mut PgConnection,
    state: &AppState,
    settings: &SpamSettings,
    checked: &Checked<'_>,
) -> Result<()> {
    let config: SpamConfig = state.config().section("spam")?;
    if !config.network_checks {
        return Ok(());
    }
    let links = !settings.link_block_lists.is_empty() && !extract_urls(checked.text, 1).is_empty();
    if !links && config.akismet_key.is_none() {
        return Ok(());
    }
    let job = RecheckSpam {
        content_id: checked.content_id,
        account_id: checked.viewer.account_id,
        ip: checked.ip.map(|ip| ip.to_string()),
        kind: checked.kind.to_owned(),
        text: checked.text.chars().take(20_000).collect(),
    };
    Enqueue::new(&job)?
        .unique_key(format!("social.recheck_spam:{}", checked.content_id))
        .send(conn, state.ids())
        .await?;
    Ok(())
}

/// Block lists and Akismet for one item, after it was posted. A positive
/// answer sends it to review; failures to ask let it be.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RecheckSpam {
    content_id: Id,
    account_id: Id,
    ip: Option<String>,
    kind: String,
    text: String,
}

impl Job for RecheckSpam {
    const KIND: &'static str = "social.recheck_spam";
    const MAX_ATTEMPTS: i32 = 3;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let settings = state.settings().get::<SpamSettings>();
        let config: SpamConfig = state.config().section("spam")?;
        let mut rule = None;
        for url in extract_urls(&self.text, 10) {
            let Some(host) = reqwest::Url::parse(&url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
            else {
                continue;
            };
            if let Some(zone) = listed_site(&host, &settings.link_block_lists).await {
                rule = Some(("link_block_list", format!("{host} in {zone}")));
                break;
            }
        }
        if rule.is_none()
            && let Some(key) = &config.akismet_key
            && akismet_says_spam(&state, key, &self).await
        {
            rule = Some(("akismet", String::new()));
        }
        let Some((rule, detail)) = rule else {
            return Ok(());
        };
        let mut tx = state.db().rw().begin().await?;
        // A photo's album comes before the photo, as when a moderator decides.
        crate::reportables::hold(&state, &mut tx, self.content_id).await?;
        let held = sqlx::query!(
            "UPDATE content SET moderation = 'pending', updated_at = now() WHERE id = $1 AND moderation = 'approved'",
            self.content_id.get()
        )
        .execute(&mut *tx)
        .await?;
        if held.rows_affected() > 0 {
            sqlx::query!(
                "INSERT INTO spam_log (id, verdict, rule, account_id, content_id, detail) VALUES ($1, 'held', $2, $3, $4, $5)",
                state.new_id()?.get(),
                rule,
                self.account_id.get(),
                self.content_id.get(),
                detail,
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Addresses a DNS name resolves to, or none within a couple of seconds.
async fn resolve(name: &str) -> Vec<IpAddr> {
    match tokio::time::timeout(Duration::from_secs(2), tokio::net::lookup_host((name, 0))).await {
        Ok(Ok(addrs)) => addrs.map(|a| a.ip()).collect(),
        _ => Vec::new(),
    }
}

/// Whether a block list answered with a listing: 127.0.0.2 and up.
/// 127.0.0.1 and 127.255.255.x are the lists' error answers.
fn is_listing(answer: &[IpAddr]) -> bool {
    answer.iter().any(|ip| match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, d] = v4.octets();
            a == 127 && b == 0 && c == 0 && d >= 2
        }
        IpAddr::V6(_) => false,
    })
}

/// The first of `zones` listing a site, by its host and its last two labels.
async fn listed_site(host: &str, zones: &[String]) -> Option<String> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<IpAddr>().is_ok() || !host.contains('.') {
        return None;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let base = labels[labels.len().saturating_sub(2)..].join(".");
    let mut names = vec![base];
    if host != names[0] {
        names.push(host.clone());
    }
    for zone in zones {
        for name in &names {
            if is_listing(&resolve(&format!("{name}.{}", zone.trim_end_matches('.'))).await) {
                return Some(zone.clone());
            }
        }
    }
    None
}

/// The first of `zones` listing a public IPv4 address.
async fn listed_ip(ip: IpAddr, zones: &[String]) -> Option<String> {
    let IpAddr::V4(v4) = ip else { return None };
    if !outbound::is_public(ip) {
        return None;
    }
    let [a, b, c, d] = v4.octets();
    for zone in zones {
        if is_listing(&resolve(&format!("{d}.{c}.{b}.{a}.{}", zone.trim_end_matches('.'))).await) {
            return Some(zone.clone());
        }
    }
    None
}

/// Akismet's verdict; `false` when it can't be asked.
async fn akismet_says_spam(state: &AppState, key: &str, job: &RecheckSpam) -> bool {
    let Some(ip) = &job.ip else { return false };
    let email = sqlx::query_scalar!(
        "SELECT email::text AS \"email!\" FROM accounts WHERE id = $1",
        job.account_id.get()
    )
    .fetch_optional(state.db().ro())
    .await
    .ok()
    .flatten()
    .unwrap_or_default();
    let form = [
        ("blog", state.config().http.app_url().to_owned()),
        ("user_ip", ip.clone()),
        ("comment_type", job.kind.clone()),
        ("comment_author_email", email),
        ("comment_content", job.text.clone()),
    ];
    let body = form
        .iter()
        .map(|(k, v)| format!("{k}={}", percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let answer = async {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()?;
        let request = client
            .post(format!("https://{key}.rest.akismet.com/1.1/comment-check"))
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body);
        outbound::send(request).await?.text().await
    };
    // The URL has the key in it, and the error goes to the log.
    match answer.await.map_err(reqwest::Error::without_url) {
        Ok(text) => text.trim() == "true",
        Err(e) => {
            tracing::warn!(error = %e, "Akismet didn't answer");
            false
        }
    }
}

/// Replaces the throwaway domain list with the public one UNA uses.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct RefreshDisposableDomains;

const DISPOSABLE_LIST: &str = "https://raw.githubusercontent.com/disposable-email-domains/disposable-email-domains/main/disposable_email_blocklist.conf";

impl Job for RefreshDisposableDomains {
    const KIND: &'static str = "social.refresh_disposable_domains";
    const MAX_ATTEMPTS: i32 = 3;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let config: SpamConfig = state.config().section("spam")?;
        if !config.network_checks
            || !state
                .settings()
                .get::<SpamSettings>()
                .refresh_disposable_domains
        {
            return Ok(());
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()?;
        let response = outbound::send(client.get(DISPOSABLE_LIST))
            .await?
            .error_for_status()?;
        let body = response.bytes().await?;
        anyhow::ensure!(body.len() < 8 * 1024 * 1024, "the list is too large");
        let domains: Vec<String> = String::from_utf8_lossy(&body)
            .lines()
            .map(|l| l.trim().to_ascii_lowercase())
            .filter(|l| !l.is_empty() && !l.starts_with('#') && l.contains('.') && l.len() <= 253)
            .collect();
        // A list that came back nearly empty is a fault, not the news.
        anyhow::ensure!(
            domains.len() > 1_000,
            "only {} domains in the list",
            domains.len()
        );
        let mut tx = state.db().rw().begin().await?;
        sqlx::query!("DELETE FROM spam_email_domains")
            .execute(&mut *tx)
            .await?;
        // Sorted, so a second run at once waits for this one's first new
        // row rather than holding one this run needs.
        sqlx::query!(
            "INSERT INTO spam_email_domains (domain)
             SELECT DISTINCT d FROM unnest($1::text[]) AS d ORDER BY d ON CONFLICT DO NOTHING",
            &domains
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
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

/// Drops day-old fingerprints, and what the check logged 90 days ago.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct PruneFingerprints;

impl Job for PruneFingerprints {
    const KIND: &'static str = "social.prune_spam_fingerprints";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        in_batches(PRUNE_BATCH as u64, PRUNE_BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM spam_fingerprints WHERE ctid IN (
                     SELECT ctid FROM spam_fingerprints
                     WHERE created_at < now() - interval '1 day' LIMIT $1)",
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        // Oldest first: ids are in the order of time, and `created_at` has
        // no index of its own.
        in_batches(PRUNE_BATCH as u64, PRUNE_BUDGET, || async {
            let done = sqlx::query!(
                "DELETE FROM spam_log WHERE id IN (
                     SELECT id FROM spam_log
                     WHERE created_at < now() - interval '90 days' ORDER BY id LIMIT $1)",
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
            // The domain and each parent domain, for the refreshed list.
            let parents: Vec<String> = domain
                .match_indices('.')
                .map(|(i, _)| domain[i + 1..].to_owned())
                .chain(std::iter::once(domain.clone()))
                .collect();
            let listed = settings.block_disposable_emails
                && sqlx::query_scalar!(
                    r#"SELECT EXISTS (SELECT 1 FROM spam_email_domains WHERE domain = ANY($1)) AS "e!""#,
                    &parents
                )
                .fetch_one(state.db().ro())
                .await?;
            let disposable = listed
                || (settings.block_disposable_emails && DISPOSABLE.iter().any(|d| blocked(d)));
            if disposable || settings.blocked_email_domains.iter().any(|d| blocked(d)) {
                log_signup(state, "email_domain", &domain).await?;
                return Err(Error::invalid(
                    "email",
                    "email_domain_blocked",
                    "Use another email address.",
                ));
            }
            let config: SpamConfig = state.config().section("spam")?;
            let ip = attempt
                .ip
                .as_deref()
                .and_then(|ip| ip.parse::<IpAddr>().ok());
            if config.network_checks
                && let Some(ip) = ip
                && let Some(zone) = listed_ip(ip, &settings.ip_block_lists).await
            {
                log_signup(state, "ip_block_list", &zone).await?;
                return Err(Error::forbidden("spam"));
            }
            if config.network_checks
                && settings.stop_forum_spam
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
        state.new_id()?.get(),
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
        outbound::send(client.get(url)).await?.bytes().await
    };
    // The URL has the email and the IP in it, and the error goes to the log.
    let answer = answer
        .await
        .map_err(|e| anyhow::Error::new(e.without_url()))
        .and_then(|body| Ok(serde_json::from_slice::<SfsAnswer>(&body)?));
    match answer {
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
    fn block_lists_answer_in_loopback() {
        let ip = |s: &str| vec![s.parse::<IpAddr>().unwrap()];
        assert!(is_listing(&ip("127.0.0.2")));
        assert!(is_listing(&ip("127.0.0.10")));
        // "Query refused" and errors aren't listings.
        assert!(!is_listing(&ip("127.0.0.1")));
        assert!(!is_listing(&ip("127.255.255.254")));
        assert!(!is_listing(&ip("93.184.216.34")));
        assert!(!is_listing(&[]));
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
