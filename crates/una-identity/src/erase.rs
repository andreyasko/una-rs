//! What is erased of a person once their account or profile is deleted,
//! beside what the deletion takes at once ([`crate::events::ProfileDeleted`]).
//!
//! The rows stay: what a profile wrote names its author, and others go on
//! reading it. So the profile's row loses its words: no handle, no about
//! text, a name that says only that it was deleted, in the site's language,
//! which clients show as any author's. Its handle is refused to everyone
//! else (`retired_handles` keeps a hash of it): texts others wrote still say
//! `@handle`, and would name whoever took it. Its information goes, with who
//! it dismissed and who dismissed it.
//!
//! A deleted account loses its ways in and its roles, and the modules that
//! keep rows by account hear of it ([`AccountDeleted`]), once.
//!
//! Accounts and profiles deleted before this was erased have no
//! `erased_at`. [`EraseEarlier`] finds them, and tells every module of them
//! again as if they went now, so each erases what it keeps by the code that
//! erases it today. It also catches one that a server of an older release
//! deleted during an upgrade.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::{Id, Result};
use una_kernel::{AppState, Envelope, Job, Registrar, publish};

use crate::events::{AccountDeleted, ProfileDeleted};
use crate::fields::ProfileFields;
use crate::service;

/// Rows of others' dropped per statement.
const BATCH: i64 = 500;
/// Earlier deletions told of per transaction, each with an event or a few.
const EARLIER_BATCH: i64 = 100;
/// How long a job goes on; what's left waits for the next run.
const BUDGET: Duration = Duration::from_mins(1);

pub(crate) fn register(r: &mut Registrar<'_>) {
    r.on(
        "forget_profile",
        |state: AppState, e: Envelope<ProfileDeleted>| async move {
            forget_profile(&state, e.event.profile_id).await?;
            if e.event.account_deleted {
                forget_account(&state, e.event.account_id).await?;
            }
            Ok(())
        },
    );
    r.job::<EraseEarlier>();
    r.cron("identity.erase_earlier", "0 35 * * * *", EraseEarlier);
}

/// The name a deleted profile is shown under: a row's own, so one for
/// every viewer, in the site's language.
fn neutral_name(state: &AppState) -> String {
    let name = state
        .i18n()
        .translate(&state.site_locale(), "identity.deleted_profile", &[]);
    // What the column takes, whatever a site made of the words.
    let name: String = name.trim().chars().take(100).collect();
    if name.is_empty() { "-".into() } else { name }
}

/// Takes the words about the person off a profile that is gone, and the
/// rows that say whom it dismissed. Again, it changes nothing.
async fn forget_profile(state: &AppState, profile: Id) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    // Only one that is gone: a group outlives the account that made it.
    let held = sqlx::query!(
        r#"SELECT p.handle::text AS handle, p.workspace_id
           FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.id = $1 AND p.kind <> 'group' AND (p.status = 'deleted' OR a.status = 'deleted')
           FOR NO KEY UPDATE OF p"#,
        profile.get(),
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(held) = held else {
        return Ok(());
    };
    if let Some(handle) = held.handle {
        sqlx::query!(
            "INSERT INTO retired_handles (hash, workspace_id) VALUES (identity_handle_hash($1), $2)
             ON CONFLICT DO NOTHING",
            handle,
            held.workspace_id,
        )
        .execute(&mut *tx)
        .await?;
    }
    // One an import marked gone with its account may still be active.
    sqlx::query!(
        "UPDATE profiles
         SET handle = NULL, about = '', display_name = $2, featured_at = NULL,
             status = CASE WHEN status IN ('active', 'pending') THEN 'suspended' ELSE status END,
             erased_at = COALESCE(erased_at, now()), updated_at = now()
         WHERE id = $1 AND (handle IS NOT NULL OR about <> '' OR display_name <> $2
                            OR featured_at IS NOT NULL OR status IN ('active', 'pending')
                            OR erased_at IS NULL)",
        profile.get(),
        neutral_name(state),
    )
    .execute(&mut *tx)
    .await?;
    state
        .ext::<ProfileFields>()
        .forget(&mut tx, &[profile])
        .await?;
    una_acl::forget_profile_in(&mut tx, profile).await?;
    tx.commit().await?;

    una_kernel::jobs::in_batches(BATCH as u64, Duration::MAX, || async {
        let done = sqlx::query!(
            "DELETE FROM dismissed_profiles WHERE (profile_id, dismissed_id) IN (
                 SELECT profile_id, dismissed_id FROM dismissed_profiles
                 WHERE profile_id = $1 OR dismissed_id = $1 LIMIT $2)",
            profile.get(),
            BATCH,
        )
        .execute(state.db().rw())
        .await?;
        Ok(done.rows_affected())
    })
    .await?;
    Ok(())
}

async fn forget_account(state: &AppState, account: Id) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    if erase_account_in(&mut tx, state, account).await? {
        tx.commit().await?;
        crate::forget_sessions(state, account);
    }
    Ok(())
}

/// Erases what identity keeps of a deleted account and tells the modules
/// ([`AccountDeleted`]), in one transaction; whether it was still to do.
pub(crate) async fn erase_account_in(
    conn: &mut PgConnection,
    state: &AppState,
    account: Id,
) -> anyhow::Result<bool> {
    // Before the account's row, as the deletion does. Its address and ways
    // in went with it, but for one an import only marked deleted.
    service::retire_all_tokens(&mut *conn, account).await?;
    let erased = sqlx::query!(
        "UPDATE accounts
         SET erased_at = now(), password_hash = NULL, password_changed_at = NULL, email_verified_at = NULL,
             email = ('deleted-' || id || '@deleted.invalid')::citext,
             pending_email = NULL, pending_email_until = NULL, last_login_at = NULL,
             email_notifications = false, email_news = false
         WHERE id = $1 AND status = 'deleted' AND erased_at IS NULL",
        account.get(),
    )
    .execute(&mut *conn)
    .await?;
    if erased.rows_affected() == 0 {
        return Ok(false);
    }
    service::forget_second_factor(&mut *conn, account).await?;
    service::revoke_sessions(&mut *conn, account, None).await?;
    una_acl::forget_account_in(&mut *conn, account).await?;
    publish(
        &mut *conn,
        state.ids(),
        &AccountDeleted {
            account_id: account,
        },
    )
    .await?;
    Ok(true)
}

/// Goes over the accounts and profiles deleted before their erasure was
/// built. One deleted within the hour is left to its own event, which may
/// ask for what it wrote to go too.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct EraseEarlier;

impl Job for EraseEarlier {
    const KIND: &'static str = "identity.erase_earlier";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let started = Instant::now();
        loop {
            let accounts = earlier_accounts(&state).await?;
            for account in &accounts {
                crate::forget_sessions(&state, *account);
            }
            if accounts.len() < EARLIER_BATCH as usize {
                break;
            }
            if started.elapsed() >= BUDGET {
                return Ok(());
            }
        }
        while earlier_profiles(&state).await? == EARLIER_BATCH as usize
            && started.elapsed() < BUDGET
        {}
        Ok(())
    }
}

/// A batch of accounts deleted before, erased, and each of their profiles
/// told of; which they were.
async fn earlier_accounts(state: &AppState) -> anyhow::Result<Vec<Id>> {
    let mut tx = state.db().rw().begin().await?;
    let accounts = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM accounts
           WHERE status = 'deleted' AND erased_at IS NULL AND updated_at < now() - interval '1 hour'
           ORDER BY id LIMIT $1 FOR NO KEY UPDATE SKIP LOCKED"#,
        EARLIER_BATCH,
    )
    .fetch_all(&mut *tx)
    .await?;
    for account in &accounts {
        erase_account_in(&mut tx, state, *account).await?;
    }
    let ids: Vec<i64> = accounts.iter().map(|id| id.get()).collect();
    let profiles = sqlx::query!(
        r#"UPDATE profiles SET erased_at = now()
           WHERE account_id = ANY($1) AND kind <> 'group' AND erased_at IS NULL
           RETURNING id AS "id: Id", account_id AS "account_id: Id""#,
        &ids,
    )
    .fetch_all(&mut *tx)
    .await?;
    for profile in profiles {
        tell(&mut tx, state, profile.id, profile.account_id, true).await?;
    }
    tx.commit().await?;
    Ok(accounts)
}

/// The same for a batch of profiles deleted alone; how many.
async fn earlier_profiles(state: &AppState) -> anyhow::Result<usize> {
    let mut tx = state.db().rw().begin().await?;
    let profiles = sqlx::query!(
        r#"UPDATE profiles SET erased_at = now()
           WHERE id IN (SELECT id FROM profiles
                        WHERE status = 'deleted' AND erased_at IS NULL AND kind <> 'group'
                          AND updated_at < now() - interval '1 hour'
                        ORDER BY id LIMIT $1 FOR NO KEY UPDATE SKIP LOCKED)
           RETURNING id AS "id: Id", account_id AS "account_id: Id""#,
        EARLIER_BATCH,
    )
    .fetch_all(&mut *tx)
    .await?;
    for profile in &profiles {
        tell(&mut tx, state, profile.id, profile.account_id, false).await?;
    }
    tx.commit().await?;
    Ok(profiles.len())
}

/// Publishes a profile's deletion again. What it wrote stays: whether that
/// went too was its owner's to ask, when they deleted it.
async fn tell(
    conn: &mut PgConnection,
    state: &AppState,
    profile: Id,
    account: Id,
    account_deleted: bool,
) -> Result<()> {
    let event = ProfileDeleted {
        profile_id: profile,
        account_id: account,
        delete_content: false,
        account_deleted,
    };
    publish(conn, state.ids(), &event).await?;
    Ok(())
}

/// Of `handles`, those a deleted profile of the workspace had, which can't be
/// taken there: for writes that give a profile no handle rather than fail
/// (the importer).
pub async fn retired_handles(
    conn: &mut PgConnection,
    workspace: Id,
    handles: &[String],
) -> Result<HashSet<String>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT h AS "h!" FROM UNNEST($1::text[]) AS h
           WHERE EXISTS (SELECT 1 FROM retired_handles r
                         WHERE r.hash = identity_handle_hash(h) AND r.workspace_id = $2)"#,
        handles,
        workspace.get(),
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .collect())
}
