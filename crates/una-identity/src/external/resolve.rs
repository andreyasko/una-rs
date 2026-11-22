//! Who a provider's person is here: the account their link names, the
//! links themselves, and a confirmation's mark on its session. The routes
//! (`api::external`) decide from these whether a callback signs in, signs
//! up, links by a verified email or confirms.

use chrono::{DateTime, Utc};
use una_core::{Error, Id};
use una_kernel::AppState;

use super::flow::ExternalIdentity;
use crate::model::AccountStatus;

/// The account a provider's person is linked to.
#[derive(Debug)]
pub(crate) struct Linked {
    pub id: Id,
    pub account_id: Id,
    pub status: AccountStatus,
}

/// A database error as `409 contended` when it is a deadlock the database
/// broke (SQLSTATE 40P01): two changes to one account's links met, and
/// the one refused may be tried again. Anything else as it is.
pub(crate) fn contended(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("40P01") => {
            Error::conflict("contended")
        }
        _ => e.into(),
    }
}

/// The account `identity`'s person is linked to, if any, read without a
/// lock.
pub(crate) async fn owner(
    conn: &mut sqlx::PgConnection,
    identity: &ExternalIdentity,
) -> una_core::Result<Option<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT account_id AS "account_id: Id" FROM external_identities
           WHERE provider = $1 AND subject = $2 AND tenant IS NOT DISTINCT FROM $3"#,
        identity.provider,
        identity.subject,
        identity.tenant,
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The link of `identity`'s person, if any, locked for the caller's
/// transaction with its account: the account first, then the link, the
/// order a reset, an account's deletion and the removal of a link take
/// them, since a sign-in through the link may go on to update the account
/// ([`vouch`]). A link that went between the two reads is none.
pub(crate) async fn find(
    conn: &mut sqlx::PgConnection,
    identity: &ExternalIdentity,
) -> una_core::Result<Option<Linked>> {
    let Some(account) = owner(conn, identity).await? else {
        return Ok(None);
    };
    sqlx::query_scalar!(
        "SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE",
        account.get(),
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(contended)?;
    sqlx::query_as!(
        Linked,
        r#"SELECT e.id AS "id: Id", e.account_id AS "account_id: Id", a.status AS "status: AccountStatus"
           FROM external_identities e JOIN accounts a ON a.id = e.account_id
           WHERE e.provider = $1 AND e.subject = $2 AND e.tenant IS NOT DISTINCT FROM $3
             AND e.account_id = $4
           FOR UPDATE OF e"#,
        identity.provider,
        identity.subject,
        identity.tenant,
        account.get(),
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(contended)
}

/// Links `identity`'s person to an account, in the caller's transaction.
/// The person already linked (another sign-in got there first) is `409
/// contended`, never moved; an account already linked to someone else at
/// the provider keeps that link (`409 external_provider_linked`).
pub(crate) async fn link(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account_id: Id,
    identity: &ExternalIdentity,
) -> una_core::Result<Id> {
    let id = state.new_id()?;
    let inserted = sqlx::query!(
        "INSERT INTO external_identities (id, account_id, provider, subject, tenant, email, email_verified)
         VALUES ($1, $2, $3, $4, $5, ($6::text)::citext, $7)",
        id.get(),
        account_id.get(),
        identity.provider,
        identity.subject,
        identity.tenant,
        identity.email,
        identity.email_verified,
    )
    .execute(&mut *conn)
    .await;
    match inserted {
        Err(e) if crate::service::is_unique_violation(&e, "external_identities_subject_key") => {
            Err(Error::conflict("contended"))
        }
        Err(e)
            if crate::service::is_unique_violation(&e, "external_identities_account_provider") =>
        {
            Err(Error::conflict("external_provider_linked"))
        }
        other => {
            other?;
            Ok(id)
        }
    }
}

/// Whether `link` is still one of `account`'s links.
pub(crate) async fn holds(
    conn: &mut sqlx::PgConnection,
    account: Id,
    link: Id,
) -> una_core::Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM external_identities WHERE id = $1 AND account_id = $2) AS "held!""#,
        link.get(),
        account.get(),
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Records a sign-in through a link, with what the provider now says of
/// the person's email.
pub(crate) async fn used(
    conn: &mut sqlx::PgConnection,
    link: Id,
    identity: &ExternalIdentity,
) -> una_core::Result<()> {
    sqlx::query!(
        "UPDATE external_identities SET last_used_at = now(), email = ($2::text)::citext, email_verified = $3
         WHERE id = $1",
        link.get(),
        identity.email,
        identity.email_verified,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Marks `account`'s address verified when the provider vouches for it:
/// it verified that very address (ASCII case aside) and the site takes
/// its word (`trust_email`), the rule a sign-up through it is verified by
/// (docs/sign-in-providers.md, "Links that vouch"). Called where a link
/// is made from a signed-in session and where a linked person signs in or
/// confirms, with what the provider says now; an address the provider
/// doesn't vouch for is left as it is. Answers whether it changed.
pub(crate) async fn vouch(
    conn: &mut sqlx::PgConnection,
    account: Id,
    identity: &ExternalIdentity,
) -> una_core::Result<bool> {
    let Some(email) = identity.email.as_deref().filter(|_| identity.trusted) else {
        return Ok(false);
    };
    // The address as text, in ASCII case only: citext's folding makes
    // other mailboxes equal (U+212A KELVIN SIGN is `k`).
    let verified = sqlx::query!(
        "UPDATE accounts SET email_verified_at = now(), updated_at = now()
         WHERE id = $1 AND email_verified_at IS NULL AND status = 'active'
           AND lower(email::text COLLATE \"C\") = lower($2::text COLLATE \"C\")",
        account.get(),
        email,
    )
    .execute(&mut *conn)
    .await?;
    Ok(verified.rows_affected() > 0)
}

/// Marks `session` (of `account`) confirmed, as `/me/confirm` does; `None`
/// when it has ended since its confirmation started.
pub(crate) async fn confirm_session(
    conn: &mut sqlx::PgConnection,
    account: Id,
    session: Id,
) -> una_core::Result<Option<DateTime<Utc>>> {
    Ok(sqlx::query_scalar!(
        r#"UPDATE sessions SET confirmed_at = now()
           WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL AND expires_at > now()
           RETURNING confirmed_at + make_interval(secs => $3) AS "until!""#,
        session.get(),
        account.get(),
        crate::CONFIRM_WINDOW_SECS as f64,
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Whether `account` has a link to `provider`.
pub(crate) async fn has_link(
    state: &AppState,
    account: Id,
    provider: &str,
) -> una_core::Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM external_identities WHERE account_id = $1 AND provider = $2) AS "linked!""#,
        account.get(),
        provider,
    )
    .fetch_one(state.db().rw())
    .await?)
}

/// Whether two-factor is on for `account`.
pub(crate) async fn two_factor(
    conn: &mut sqlx::PgConnection,
    account: Id,
) -> una_core::Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM totp_credentials WHERE account_id = $1 AND enabled_at IS NOT NULL) AS "on!""#,
        account.get(),
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Keeps a sign-up waiting for its form: the identity sealed on the flow,
/// found by the token's hash for [`super::flow::SIGNUP_TTL`].
pub(crate) async fn hold_signup(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    flow: Id,
    identity: &ExternalIdentity,
) -> una_core::Result<(String, DateTime<Utc>)> {
    let token = crate::crypto::random_token()?;
    let until = sqlx::query_scalar!(
        r#"UPDATE external_flows
           SET signup_hash = $2, claims_sealed = $3, signup_expires_at = now() + make_interval(secs => $4)
           WHERE id = $1
           RETURNING signup_expires_at AS "until!""#,
        flow.get(),
        crate::crypto::hash_token(&token),
        identity.seal(state)?,
        super::flow::SIGNUP_TTL.as_secs_f64(),
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok((token, until))
}

/// A sign-up waiting for its form, locked for the caller's transaction.
pub(crate) struct HeldSignup {
    pub flow: Id,
    pub client: crate::model::SessionKind,
    pub invite: Option<String>,
    pub identity: ExternalIdentity,
}

pub(crate) async fn held_signup(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    token: &str,
) -> una_core::Result<Option<HeldSignup>> {
    let Some(row) = sqlx::query!(
        r#"SELECT id AS "id: Id", client AS "client: crate::model::SessionKind", invite, claims_sealed
           FROM external_flows
           WHERE signup_hash = $1 AND signup_expires_at > now()
           FOR UPDATE"#,
        crate::crypto::hash_token(token),
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    let Some(sealed) = row.claims_sealed else {
        return Ok(None);
    };
    Ok(Some(HeldSignup {
        flow: row.id,
        client: row.client,
        invite: row.invite,
        identity: ExternalIdentity::open(state, &sealed)?,
    }))
}

/// Spends a held sign-up: its token works once.
pub(crate) async fn spend_signup(conn: &mut sqlx::PgConnection, flow: Id) -> una_core::Result<()> {
    sqlx::query!(
        "UPDATE external_flows SET signup_hash = NULL, claims_sealed = NULL WHERE id = $1",
        flow.get()
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Whether a link is known to be the person who holds `email`: its
/// provider verified that very address (in ASCII case only: citext's
/// Unicode folding makes other mailboxes equal) and the site takes its
/// word on it (`trust_email`). A link that made an account with an address
/// nobody proved, or one an account's address changed away from, isn't.
pub(crate) fn vouches(
    providers: Option<&super::ExternalProviders>,
    provider: &str,
    link_email: Option<&str>,
    link_verified: bool,
    email: &str,
) -> bool {
    link_verified
        && link_email.is_some_and(|e| e.eq_ignore_ascii_case(email))
        && providers
            .and_then(|p| p.get(provider))
            .is_some_and(|p| p.trust_email)
}

/// The links of `account` that don't vouch for `email`, its address.
pub(crate) async fn unvouched(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    email: &str,
) -> una_core::Result<Vec<i64>> {
    let links = sqlx::query!(
        r#"SELECT id, provider, email::text AS email, email_verified
           FROM external_identities WHERE account_id = $1"#,
        account.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    let providers = state.try_ext::<super::ExternalProviders>();
    Ok(links
        .into_iter()
        .filter(|l| {
            !vouches(
                providers.as_deref(),
                &l.provider,
                l.email.as_deref(),
                l.email_verified,
                email,
            )
        })
        .map(|l| l.id)
        .collect())
}

/// The names of the providers offered whose links of `account` vouch for
/// `email`, its address, in the order they are offered: whoever holds that
/// address signs in through one of them, so a mail to it doesn't sign
/// anyone in where passwords are off. A link to a provider no longer
/// offered isn't a way in.
pub(crate) async fn vouching_providers(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    email: &str,
) -> una_core::Result<Vec<String>> {
    let Some(providers) = state.try_ext::<super::ExternalProviders>() else {
        return Ok(Vec::new());
    };
    let links = sqlx::query!(
        r#"SELECT id, provider, email::text AS email, email_verified
           FROM external_identities WHERE account_id = $1"#,
        account.get(),
    )
    .fetch_all(&mut *conn)
    .await?;
    if links.is_empty() {
        return Ok(Vec::new());
    }
    let settings = state.settings().get::<super::SignInSettings>();
    Ok(super::offered(&providers, &settings)
        .into_iter()
        .filter(|p| {
            links.iter().any(|l| {
                l.provider == p.id
                    && vouches(
                        Some(&*providers),
                        &l.provider,
                        l.email.as_deref(),
                        l.email_verified,
                        email,
                    )
            })
        })
        .map(|p| p.name)
        .collect())
}

/// Drops the links of `account` that don't vouch for `email`: whoever just
/// proved they hold that mailbox (a password reset) has the account, and
/// someone at a provider who never proved it doesn't keep a way in.
/// Answers how many went: any one of them may be whoever set the account's
/// second factor, whether or not its provider verified the link's own
/// address, since nothing kept tells its owner from a squatter who changed
/// the account's address to someone else's.
pub(crate) async fn forget_unvouched(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    account: Id,
    email: &str,
) -> una_core::Result<u64> {
    let ids = unvouched(conn, state, account, email).await?;
    if ids.is_empty() {
        return Ok(0);
    }
    Ok(
        sqlx::query!("DELETE FROM external_identities WHERE id = ANY($1)", &ids)
            .execute(&mut *conn)
            .await?
            .rows_affected(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_trusted_provider_verifying_the_very_address_vouches() {
        // No registry: no provider's word is taken.
        assert!(!vouches(
            None,
            "google",
            Some("ana@x.example"),
            true,
            "ana@x.example"
        ));
        let config: super::super::SignInConfig = serde_json::from_value(serde_json::json!({ "providers": {
            "google": { "kind": "google", "client_id": "g", "client_secret": "s" },
            "work": { "kind": "microsoft", "issuer": "https://login.microsoftonline.com/common/v2.0", "client_id": "m", "client_secret": "s", "trust_email": false },
        } }))
        .unwrap();
        let providers = super::super::ExternalProviders::new(&config).unwrap();
        let p = Some(&providers);
        assert!(vouches(
            p,
            "google",
            Some("Ana@X.example"),
            true,
            "ana@x.example"
        ));
        assert!(!vouches(
            p,
            "google",
            Some("ana@x.example"),
            false,
            "ana@x.example"
        ));
        assert!(!vouches(
            p,
            "google",
            Some("bo@x.example"),
            true,
            "ana@x.example"
        ));
        assert!(!vouches(p, "google", None, true, "ana@x.example"));
        // U+212A KELVIN SIGN, which citext folds to `k`.
        assert!(!vouches(
            p,
            "google",
            Some("\u{212A}ate@x.example"),
            true,
            "kate@x.example"
        ));
        assert!(!vouches(
            p,
            "work",
            Some("ana@x.example"),
            true,
            "ana@x.example"
        ));
        assert!(!vouches(
            p,
            "gone",
            Some("ana@x.example"),
            true,
            "ana@x.example"
        ));
    }
}
