//! An account's links to providers, as its settings show and change them
//! (docs/sign-in-providers.md, O4): the list, a link made from a signed-in
//! session, and one removed by its owner or by the site's staff.
//!
//! An account has one link to a provider. Its owner removes one only while
//! another way in is left: a password where passwords sign in, or a link
//! to another provider the site offers. A link to a provider no longer
//! offered is no way in, so it is always removable and never counts as the
//! other one. Every change is serialized on the account's row, and the
//! account's address is mailed.
//!
//! Locks are taken account first, then its links, as a password reset
//! (which updates the account, then drops links), the trigger that drops a
//! deleted account's links, and a sign-in through a link
//! (`resolve::find`) take them. A link made here locks only its own
//! account: whose the provider's person is, is read without a lock, and
//! the unique key decides a race. A deadlock that still happens is `409
//! contended`, not a fault.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgConnection;
use una_core::{Error, Id, Result};
use una_kernel::{AppState, SignInProviderKind};
use utoipa::ToSchema;

use super::flow::ExternalIdentity;
use super::{ExternalProviders, SignInSettings, flows_ready, resolve};
use crate::model::{AccountStatus, TokenPurpose};
use crate::service;

/// A link between the account and a person at a sign-in provider.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ExternalIdentityLink {
    /// The provider's id, as discovery lists it; what unlinking names.
    pub provider: String,
    /// The provider's name; its id when the site no longer configures it.
    pub name: String,
    /// `null` when the site no longer configures the provider.
    pub kind: Option<SignInProviderKind>,
    /// Whether the site offers the provider now: the account signs in
    /// through this link only while it does.
    pub offered: bool,
    /// The address the provider last gave for the person.
    pub email: Option<String>,
    /// Whether the provider called that address verified.
    pub email_verified: bool,
    /// Whether the link vouches for the account's address: the provider
    /// verified that very address and the site takes its word. A link
    /// that doesn't is dropped when the account is reset or recovered by a
    /// mail to its address, with its two-factor authentication.
    pub vouches: bool,
    /// Whether the account may remove it now: not while it is the last
    /// way in (`last_sign_in_method`).
    pub can_remove: bool,
    pub created_at: DateTime<Utc>,
    pub last_used_at: DateTime<Utc>,
}

/// What a change to an account's links needs to know of the account, read
/// with its row locked.
struct Standing {
    email: String,
    locale: String,
    has_password: bool,
    status: AccountStatus,
}

struct LinkRow {
    id: Id,
    provider: String,
    email: Option<String>,
    email_verified: bool,
    created_at: DateTime<Utc>,
    last_used_at: DateTime<Utc>,
}

async fn standing(conn: &mut PgConnection, account: Id, lock: bool) -> Result<Standing> {
    // Two statements rather than one built from strings: the lock is what
    // serializes an account's link changes, with each other and with
    // whatever else updates the account (a reset, a deletion).
    let row = if lock {
        sqlx::query_as!(
            Standing,
            r#"SELECT email::text AS "email!", locale, password_hash IS NOT NULL AS "has_password!",
                      status AS "status: AccountStatus"
               FROM accounts WHERE id = $1 FOR NO KEY UPDATE"#,
            account.get(),
        )
        .fetch_optional(&mut *conn)
        .await
        .map_err(resolve::contended)?
    } else {
        sqlx::query_as!(
            Standing,
            r#"SELECT email::text AS "email!", locale, password_hash IS NOT NULL AS "has_password!",
                      status AS "status: AccountStatus"
               FROM accounts WHERE id = $1"#,
            account.get(),
        )
        .fetch_optional(&mut *conn)
        .await?
    };
    row.ok_or(Error::not_found("account"))
}

async fn rows(conn: &mut PgConnection, account: Id) -> Result<Vec<LinkRow>> {
    Ok(sqlx::query_as!(
        LinkRow,
        r#"SELECT id AS "id: Id", provider, email::text AS email, email_verified, created_at, last_used_at
           FROM external_identities WHERE account_id = $1 ORDER BY provider"#,
        account.get(),
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether the site signs people in through the provider `id` now.
fn offered(providers: Option<&ExternalProviders>, settings: &SignInSettings, id: &str) -> bool {
    providers
        .and_then(|p| p.get(id))
        .is_some_and(|p| flows_ready(p.kind) && settings.switches(&p.id, p.kind).enabled)
}

/// Whether the account still has a way in without the link `without`: a
/// password, where passwords sign in, or another link to a provider the
/// site offers. A mail to its address isn't one: it recovers an account,
/// and the address may be nobody's.
fn another_way_in(
    providers: Option<&ExternalProviders>,
    settings: &SignInSettings,
    standing: &Standing,
    links: &[LinkRow],
    without: Id,
) -> bool {
    (standing.has_password && settings.password)
        || links
            .iter()
            .any(|l| l.id != without && offered(providers, settings, &l.provider))
}

fn describe(state: &AppState, standing: &Standing, links: &[LinkRow]) -> Vec<ExternalIdentityLink> {
    let providers = state.try_ext::<ExternalProviders>();
    let providers = providers.as_deref();
    let settings = state.settings().get::<SignInSettings>();
    links
        .iter()
        .map(|l| {
            let provider = providers.and_then(|p| p.get(&l.provider));
            let is_offered = offered(providers, &settings, &l.provider);
            ExternalIdentityLink {
                provider: l.provider.clone(),
                name: provider.map_or_else(|| l.provider.clone(), |p| p.name.clone()),
                kind: provider.map(|p| p.kind),
                offered: is_offered,
                email: l.email.clone(),
                email_verified: l.email_verified,
                vouches: resolve::vouches(
                    providers,
                    &l.provider,
                    l.email.as_deref(),
                    l.email_verified,
                    &standing.email,
                ),
                // A link that is no way in takes none away.
                can_remove: !is_offered
                    || another_way_in(providers, &settings, standing, links, l.id),
                created_at: l.created_at,
                last_used_at: l.last_used_at,
            }
        })
        .collect()
}

/// The account's links, in the order of their providers' ids: at most one
/// for each provider the site has configured.
pub async fn links_of(
    conn: &mut PgConnection,
    state: &AppState,
    account: Id,
) -> Result<Vec<ExternalIdentityLink>> {
    let standing = standing(conn, account, false).await?;
    let links = rows(conn, account).await?;
    Ok(describe(state, &standing, &links))
}

/// Whether the account is linked to someone at `provider` already.
pub(crate) async fn linked_to(
    conn: &mut PgConnection,
    account: Id,
    provider: &str,
) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM external_identities WHERE account_id = $1 AND provider = $2) AS "linked!""#,
        account.get(),
        provider,
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// How many links an account makes from its settings in an hour, and how
/// many it removes: each mails its address, which may be someone's who
/// never verified it.
pub(crate) const CHANGES_AN_HOUR: u32 = 5;

fn provider_linked() -> Error {
    Error::conflict("external_provider_linked")
}

/// Links the provider's person to `account`, whose confirmed `session`
/// started the flow and finished it. The person is who the provider says,
/// never whoever an email matches. Someone linked to another account
/// stays theirs (`409 external_identity_taken`), and an account keeps the
/// one link it has to a provider (`409 external_provider_linked`). The
/// account's address is mailed, once.
///
/// The session was live when the callback came, before the provider was
/// called; it must still be, with the account locked: a reset, a new
/// password, a removal by the staff or a sign-out that ended it meanwhile
/// ends the link it was making too (`401 external_state_invalid`).
pub(crate) async fn add(
    conn: &mut PgConnection,
    state: &AppState,
    account: Id,
    session: Id,
    identity: &ExternalIdentity,
) -> Result<ExternalIdentityLink> {
    let standing = standing(conn, account, true).await?;
    match standing.status {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(Error::forbidden("account_suspended")),
        AccountStatus::Deleted => return Err(Error::forbidden("account_not_active")),
    }
    // Locked, so a sign-out under way either ended it already or waits.
    let live = sqlx::query_scalar!(
        "SELECT id FROM sessions
         WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL AND expires_at > now()
         FOR SHARE",
        session.get(),
        account.get(),
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(resolve::contended)?;
    if live.is_none() {
        return Err(Error::unauthenticated_because("external_state_invalid"));
    }
    match resolve::owner(conn, identity).await? {
        Some(other) if other != account => {
            return Err(Error::conflict("external_identity_taken"));
        }
        Some(_) => return Err(provider_linked()),
        None => {}
    }
    if linked_to(conn, account, &identity.provider).await? {
        return Err(provider_linked());
    }
    let id = match resolve::link(conn, state, account, identity).await {
        // Someone else's sign-in linked the person since `find`.
        Err(Error::Conflict {
            reason: "contended",
        }) => {
            return Err(Error::conflict("external_identity_taken"));
        }
        other => other?,
    };
    resolve::vouch(conn, account, identity).await?;
    tell(
        conn,
        state,
        account,
        &standing,
        "identity.email.sign_in_method_added",
        &identity.provider,
        Some(id),
    )
    .await?;
    // Read again: the link may have just verified the address.
    let standing = self::standing(conn, account, false).await?;
    let links = rows(conn, account).await?;
    describe(state, &standing, &links)
        .into_iter()
        .find(|l| l.provider == identity.provider)
        .ok_or(Error::not_found("external_identity"))
}

/// Mails the account's address that a way to sign in was added or
/// removed, its button leading to the app's security settings. `key`, when given, is what the mail is of, so it is sent once
/// however often it is queued; a mail without one is still sent once
/// however often its job runs.
async fn tell(
    conn: &mut PgConnection,
    state: &AppState,
    account: Id,
    standing: &Standing,
    template: &str,
    provider: &str,
    key: Option<Id>,
) -> Result<()> {
    let name = match service::default_profile(conn, account).await? {
        Some(id) => service::load_profile(state.db(), id)
            .await?
            .map(|p| p.display_name)
            .unwrap_or_default(),
        None => String::new(),
    };
    let provider = state
        .try_ext::<ExternalProviders>()
        .and_then(|p| p.get(provider).map(|p| p.name.clone()))
        .unwrap_or_else(|| provider.to_owned());
    let email = una_mail::SendEmail {
        to: standing.email.clone(),
        locale: standing.locale.clone(),
        template: template.into(),
        args: BTreeMap::from([
            ("name".into(), name),
            ("provider".into(), provider),
            (
                "link".into(),
                format!(
                    "{}{}",
                    state.config().http.app_url(),
                    crate::api::SECURITY_SETTINGS
                ),
            ),
        ]),
        ..Default::default()
    };
    match key {
        Some(key) => email.queue_once(conn, state.ids(), key).await?,
        None => email.queue(conn, state.ids()).await?,
    }
    Ok(())
}

/// Mails the account's address that `identity`'s provider signs it in
/// now: a link made by a verified email at sign-in, keyed by the link.
pub(crate) async fn tell_added(
    conn: &mut PgConnection,
    state: &AppState,
    account: Id,
    provider: &str,
    link: Id,
) -> Result<()> {
    let standing = standing(conn, account, false).await?;
    tell(
        conn,
        state,
        account,
        &standing,
        "identity.email.sign_in_method_added",
        provider,
        Some(link),
    )
    .await
}

/// Ends what may have come in through a link that went: the account's
/// sessions but `keep`, and the second steps, mailed confirmations and
/// authorization codes that would start or confirm another.
async fn end_sessions(conn: &mut PgConnection, account: Id, keep: Option<Id>) -> Result<()> {
    service::retire_tokens(conn, account, TokenPurpose::MfaChallenge).await?;
    service::retire_tokens(conn, account, TokenPurpose::EmailConfirm).await?;
    service::retire_tokens(conn, account, TokenPurpose::OauthCode).await?;
    service::revoke_sessions(conn, account, keep).await
}

async fn delete(conn: &mut PgConnection, link: Id) -> Result<()> {
    sqlx::query!("DELETE FROM external_identities WHERE id = $1", link.get())
        .execute(&mut *conn)
        .await
        .map_err(resolve::contended)?;
    Ok(())
}

/// Removes the account's own link to `provider`, for the session `keep`
/// (confirmed, the handler checked). `404` when it has none; `409
/// last_sign_in_method` when nothing else would sign the account in. The
/// account's other sessions end, since any of them may have come in
/// through the link, and its address is mailed. The caller commits and
/// then forgets the account's cached sessions.
pub(crate) async fn remove_own(
    conn: &mut PgConnection,
    state: &AppState,
    account: Id,
    keep: Id,
    provider: &str,
) -> Result<()> {
    let standing = standing(conn, account, true).await?;
    // Read with the account locked: another removal may have taken the
    // other way in while this one waited.
    let links = rows(conn, account).await?;
    let Some(link) = links.iter().find(|l| l.provider == provider) else {
        return Err(Error::not_found("external_identity"));
    };
    let providers = state.try_ext::<ExternalProviders>();
    let settings = state.settings().get::<SignInSettings>();
    if offered(providers.as_deref(), &settings, provider)
        && !another_way_in(providers.as_deref(), &settings, &standing, &links, link.id)
    {
        return Err(Error::conflict("last_sign_in_method"));
    }
    delete(conn, link.id).await?;
    end_sessions(conn, account, Some(keep)).await?;
    tell(
        conn,
        state,
        account,
        &standing,
        "identity.email.sign_in_method_removed",
        provider,
        None,
    )
    .await
}

/// What the staff's removal of a link took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaffRemoval {
    /// Nothing else signs the account in now: its owner gets back in by a
    /// mail to its address (a password reset or, where passwords are off,
    /// a recovery).
    pub last_way_in: bool,
}

/// Removes an account's link to `provider` for the site's staff (Studio,
/// or `una admin unlink-provider`), in the caller's transaction, which
/// also records it (`una_admin::audit_about_in` or `audit_cli_in`).
/// `None` when the account has no such link: nothing changes and nothing
/// is mailed. Unlike the owner's own removal it may take the last way in,
/// for a link the wrong person holds; every session of the account ends,
/// and its address is mailed that the staff removed it. After committing,
/// the caller forgets the account's cached sessions
/// ([`crate::forget_sessions`]).
pub async fn remove_by_staff_in(
    conn: &mut PgConnection,
    state: &AppState,
    account: Id,
    provider: &str,
) -> Result<Option<StaffRemoval>> {
    let standing = standing(conn, account, true).await?;
    let links = rows(conn, account).await?;
    let Some(link) = links.iter().find(|l| l.provider == provider) else {
        return Ok(None);
    };
    let providers = state.try_ext::<ExternalProviders>();
    let settings = state.settings().get::<SignInSettings>();
    let last_way_in = !another_way_in(providers.as_deref(), &settings, &standing, &links, link.id);
    delete(conn, link.id).await?;
    end_sessions(conn, account, None).await?;
    tell(
        conn,
        state,
        account,
        &standing,
        "identity.email.sign_in_method_removed_by_staff",
        provider,
        None,
    )
    .await?;
    Ok(Some(StaffRemoval { last_way_in }))
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use serde_json::json;

    use super::*;

    fn link(id: i64, provider: &str) -> LinkRow {
        let at = Utc.timestamp_opt(0, 0).unwrap();
        LinkRow {
            id: Id::from_raw(id),
            provider: provider.to_owned(),
            email: None,
            email_verified: false,
            created_at: at,
            last_used_at: at,
        }
    }

    fn standing(has_password: bool) -> Standing {
        Standing {
            email: "ana@x.example".into(),
            locale: "en".into(),
            has_password,
            status: AccountStatus::Active,
        }
    }

    #[test]
    fn a_way_in_is_a_password_that_signs_in_or_an_offered_provider() {
        let config: super::super::SignInConfig = serde_json::from_value(json!({ "providers": {
            "google": { "kind": "google", "client_id": "g", "client_secret": "s" },
            "okta": { "kind": "oidc", "issuer": "https://example.okta.com", "client_id": "o", "client_secret": "s" },
        } }))
        .unwrap();
        let providers = ExternalProviders::new(&config).unwrap();
        let p = Some(&providers);
        let on = SignInSettings::default();
        let off = SignInSettings {
            password: false,
            ..SignInSettings::default()
        };
        let okta_off: SignInSettings =
            serde_json::from_value(json!({ "providers": { "okta": { "enabled": false } } }))
                .unwrap();
        let one = [link(1, "google")];
        let two = [link(1, "google"), link(2, "okta")];
        let gone = [link(1, "google"), link(2, "removed")];
        let me = Id::from_raw(1);
        // The only link, and no password: nothing else.
        assert!(!another_way_in(p, &on, &standing(false), &one, me));
        // A password counts only where passwords sign in.
        assert!(another_way_in(p, &on, &standing(true), &one, me));
        assert!(!another_way_in(p, &off, &standing(true), &one, me));
        // Another provider, while it is offered and configured.
        assert!(another_way_in(p, &off, &standing(false), &two, me));
        assert!(!another_way_in(p, &okta_off, &standing(false), &two, me));
        assert!(!another_way_in(p, &on, &standing(false), &gone, me));
        // No registry: no provider signs anyone in.
        assert!(!another_way_in(None, &on, &standing(false), &two, me));
        assert!(offered(p, &on, "google"));
        assert!(!offered(p, &okta_off, "okta"));
        assert!(!offered(p, &on, "removed"));
    }
}
