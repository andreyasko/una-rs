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

/// The link of `identity`'s person, if any, locked for the caller's
/// transaction.
pub(crate) async fn find(
    conn: &mut sqlx::PgConnection,
    identity: &ExternalIdentity,
) -> una_core::Result<Option<Linked>> {
    Ok(sqlx::query_as!(
        Linked,
        r#"SELECT e.id AS "id: Id", e.account_id AS "account_id: Id", a.status AS "status: AccountStatus"
           FROM external_identities e JOIN accounts a ON a.id = e.account_id
           WHERE e.provider = $1 AND e.subject = $2 AND e.tenant IS NOT DISTINCT FROM $3
           FOR UPDATE OF e"#,
        identity.provider,
        identity.subject,
        identity.tenant,
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Links `identity`'s person to an account, in the caller's transaction.
/// The person already linked (another sign-in got there first) is `409
/// contended`, never moved.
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
        other => {
            other?;
            Ok(id)
        }
    }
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
