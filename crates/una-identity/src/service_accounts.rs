//! Profiles for services that act on the site through its own API, such as
//! AI agents. They belong to one service account that can't sign in (it has
//! no password and its address is reserved), so a service holds exactly
//! the roles and permissions a member does unless a site grants it more,
//! and everything it does is checked like a member's request.

use std::time::Duration;

use una_core::{Id, Result};
use una_kernel::AppState;

use crate::Identity;
use crate::model::SessionKind;
use crate::service::{ClientInfo, create_session};

/// The service account's address; `.invalid` can never receive mail.
const SERVICE_EMAIL: &str = "services@una.invalid";
/// Service sessions are replaced when the service is, not when they age.
const SERVICE_SESSION: Duration = Duration::from_secs(10 * 365 * 24 * 3600);

/// A service's profile and the bearer token it acts with.
pub struct ServiceIdentity {
    pub profile_id: Id,
    pub token: String,
}

/// Creates a profile named `display_name` for a service, with a session to act as it.
pub async fn create_service_profile(
    state: &AppState,
    display_name: &str,
) -> Result<ServiceIdentity> {
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        r#"INSERT INTO accounts (id, email, email_verified_at) VALUES ($1, $2, now())
           ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email
           RETURNING id AS "id: Id", password_hash IS NULL AS "service!""#,
        state.new_id()?.get(),
        SERVICE_EMAIL,
    )
    .fetch_one(&mut *tx)
    .await?;
    // Sign-up refuses the address; an account someone can sign in to isn't ours.
    if !row.service {
        return Err(una_core::Error::Internal(anyhow::anyhow!(
            "{SERVICE_EMAIL} belongs to an account with a password"
        )));
    }
    let account = row.id;
    let profile = state.new_id()?;
    sqlx::query!(
        "INSERT INTO profiles (id, account_id, kind, display_name) VALUES ($1, $2, 'person', $3)",
        profile.get(),
        account.get(),
        display_name,
    )
    .execute(&mut *tx)
    .await?;
    let session = create_session(
        &mut tx,
        state,
        account,
        SessionKind::Native,
        Some(profile),
        &ClientInfo {
            ip: None,
            user_agent: Some("una-service".into()),
        },
        SERVICE_SESSION,
    )
    .await?;
    tx.commit().await?;
    Ok(ServiceIdentity {
        profile_id: profile,
        token: session.token,
    })
}

/// Renames a service's profile.
pub async fn rename_service_profile(
    state: &AppState,
    profile: Id,
    display_name: &str,
) -> Result<()> {
    sqlx::query!(
        "UPDATE profiles SET display_name = $2, updated_at = now()
         WHERE id = $1 AND account_id = (SELECT id FROM accounts WHERE email = $3)",
        profile.get(),
        display_name,
        SERVICE_EMAIL,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

/// Ends a service's sessions and deletes its profile; what it posted stays
/// unless the profile's content goes with it.
pub async fn delete_service_profile(state: &AppState, profile: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "UPDATE sessions SET revoked_at = now() WHERE active_profile_id = $1",
        profile.get()
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM profiles WHERE id = $1 AND account_id = (SELECT id FROM accounts WHERE email = $2)",
        profile.get(),
        SERVICE_EMAIL,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Encrypts a secret a module stores (an API key) with the server's key.
pub fn seal_secret(state: &AppState, plaintext: &[u8]) -> Result<Vec<u8>> {
    Ok(state.ext::<Identity>().keys.seal(plaintext)?)
}

/// Decrypts what [`seal_secret`] stored.
pub fn open_secret(state: &AppState, sealed: &[u8]) -> Result<Vec<u8>> {
    Ok(state.ext::<Identity>().keys.open(sealed)?)
}
