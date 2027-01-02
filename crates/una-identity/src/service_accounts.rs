//! Profiles for services that act on the site through its own API, such as
//! AI agents. Each belongs to a service account of its own, which can't sign
//! in (it has no password and its address is reserved). So a service holds
//! exactly the roles and permissions a member does unless a site grants it
//! more, everything it does is checked like a member's request, and one
//! service is to another what one member is to another: ownership and
//! quotas go by account.

use std::time::Duration;

use una_core::{Id, Result};
use una_kernel::AppState;

use crate::Identity;
use crate::model::SessionKind;
use crate::service::{ClientInfo, create_session};

/// Service sessions are replaced when the service is, not when they age.
const SERVICE_SESSION: Duration = Duration::from_hours(10 * 365 * 24);

/// A service's profile and the bearer token it acts with.
pub struct ServiceIdentity {
    pub profile_id: Id,
    pub token: String,
}

/// The address of the service account `account`: under `una.invalid`, which
/// can never receive mail and which sign-up refuses.
fn address(account: Id) -> String {
    format!("service-{account}@una.invalid")
}

/// Creates a profile named `display_name` for a service in a workspace, under
/// an account of its own, with a session to act as it.
pub async fn create_service_profile(
    state: &AppState,
    workspace: Id,
    display_name: &str,
) -> Result<ServiceIdentity> {
    let mut tx = state.db().rw().begin().await?;
    let account = state.new_id()?;
    sqlx::query!(
        "INSERT INTO accounts (id, email, email_verified_at) VALUES ($1, $2::text::citext, now())",
        account.get(),
        address(account),
    )
    .execute(&mut *tx)
    .await?;
    let profile = state.new_id()?;
    sqlx::query!(
        "INSERT INTO profiles (id, account_id, kind, display_name, workspace_id) VALUES ($1, $2, 'person', $3, $4)",
        profile.get(),
        account.get(),
        display_name,
        workspace.get(),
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
        "UPDATE profiles p SET display_name = $2, updated_at = now()
         FROM accounts a
         WHERE p.id = $1 AND a.id = p.account_id AND a.email::text LIKE '%@una.invalid'",
        profile.get(),
        display_name,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

/// Ends a service's sessions, deletes its profile with what it wrote, and
/// closes its account.
pub async fn delete_service_profile(state: &AppState, profile: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let account = sqlx::query_scalar!(
        r#"SELECT a.id AS "id: Id" FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.id = $1 AND a.email::text LIKE '%@una.invalid'
           FOR UPDATE OF a"#,
        profile.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(account) = account else {
        return Ok(());
    };
    sqlx::query!(
        "UPDATE sessions SET revoked_at = now() WHERE active_profile_id = $1",
        profile.get()
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM profiles WHERE id = $1", profile.get())
        .execute(&mut *tx)
        .await?;
    // A server of an older release, still running during an upgrade, puts
    // the services it makes under one account.
    let shared = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM profiles WHERE account_id = $1 AND kind <> 'group') AS "shared!""#,
        account.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if !shared {
        crate::deletion::erase_accounts_in(&mut tx, state, &[account], false).await?;
        crate::erase::erase_account_in(&mut tx, state, account).await?;
    }
    tx.commit().await?;
    crate::forget_sessions(state, account);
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
