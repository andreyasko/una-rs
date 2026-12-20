//! Paid terms of roles (docs/payments.md, "One paid role at a time"): what
//! each order gave, in `role_terms`. A profile holds one paid role at a
//! time, as in UNA: a term bought while another paid role runs waits for
//! its end, unless its price is `immediate`, which ends the others now.
//! A refund takes back what is left of its order's term. Only time a term
//! gave is ever taken: never what an admin granted.

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::PgConnection;
use una_acl::{
    Acl, Prolonged, Record, Subject, Term, check_sellable, hold_profile_role_until_in,
    prolong_profile_role_in,
};
use una_core::{Error, Id, Result};
use una_kernel::{AppState, Enqueue};

use crate::jobs::{StartTerm, StopRenewing};
use crate::roles::KIND;
use crate::subscriptions;

/// A term that runs or waits.
#[derive(Debug, Clone)]
pub(crate) struct Running {
    pub(crate) order: Id,
    pub(crate) role: String,
    pub(crate) starts_at: DateTime<Utc>,
    /// `None` for good.
    pub(crate) ends_at: Option<DateTime<Utc>>,
    pub(crate) queued: bool,
}

/// Why a term ended before its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ended {
    Refunded,
    /// A price bought to start at once replaced it.
    Replaced,
    /// It was due to start and its role could no longer be given.
    Refused,
}

impl Ended {
    fn as_str(self) -> &'static str {
        match self {
            Self::Refunded => "refunded",
            Self::Replaced => "replaced",
            Self::Refused => "refused",
        }
    }
}

/// Locks the profile, so that two terms for it are decided one after the
/// other; `404 profile` for one that is gone or holds no member roles.
pub(crate) async fn lock_profile(conn: &mut PgConnection, profile: Id) -> Result<()> {
    sqlx::query_scalar!(
        "SELECT 1 AS one FROM profiles
         WHERE id = $1 AND kind IN ('person', 'organization') FOR NO KEY UPDATE",
        profile.get(),
    )
    .fetch_optional(conn)
    .await?
    .ok_or(Error::not_found("profile"))?;
    Ok(())
}

/// The profile's paid term that ends last, of those that run or wait: what
/// a new one starts after. A term whose role the profile no longer holds
/// (an admin took it) doesn't count.
pub(crate) async fn latest(conn: &mut PgConnection, profile: Id) -> Result<Option<Running>> {
    let row = sqlx::query_as!(
        Running,
        r#"SELECT t.order_id AS "order: Id", t.role, t.starts_at, t.ends_at, t.queued
           FROM role_terms t
           WHERE t.profile_id = $1 AND t.ended_at IS NULL
             AND (t.ends_at IS NULL OR t.ends_at > now())
             AND (t.queued OR EXISTS (
                     SELECT 1 FROM profile_roles r
                     WHERE r.profile_id = t.profile_id AND r.role = t.role
                       AND (r.expires_at IS NULL OR r.expires_at > now())))
           ORDER BY t.ends_at DESC NULLS FIRST, t.starts_at DESC
           LIMIT 1"#,
        profile.get(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(row)
}

/// Records `term` of `role` for `order`, to start at `starts_at`, and
/// queues its start then. Answers what it will give.
pub(crate) async fn queue(
    conn: &mut PgConnection,
    state: &AppState,
    (order, profile): (Id, Id),
    role: &str,
    term: Term,
    starts_at: DateTime<Utc>,
) -> Result<Prolonged> {
    let (unit, count) = match term {
        Term::For(unit, count) => (Some(unit.as_str()), Some(count)),
        Term::Lifetime => (None, None),
    };
    let ends_at = sqlx::query_scalar!(
        r#"INSERT INTO role_terms (order_id, profile_id, role, starts_at, ends_at, queued)
           VALUES ($1, $2, $3, $4::timestamptz,
                   CASE WHEN $6::integer IS NULL THEN NULL
                        ELSE $4::timestamptz + make_interval(
                                 days   => CASE $5::text WHEN 'day'   THEN $6 WHEN 'week' THEN $6 * 7 ELSE 0 END,
                                 months => CASE $5::text WHEN 'month' THEN $6 WHEN 'year' THEN $6 * 12 ELSE 0 END)
                   END,
                   true)
           RETURNING ends_at"#,
        order.get(),
        profile.get(),
        role,
        starts_at,
        unit,
        count,
    )
    .fetch_one(&mut *conn)
    .await?;
    Enqueue::new(&StartTerm { order })?
        .run_at(starts_at)
        .unique_key(format!("payments.start_term:{order}"))
        .send(conn, state.ids())
        .await?;
    Ok(Prolonged { starts_at, ends_at })
}

/// Takes back what is left of `term` from now, in the caller's
/// transaction, the profile locked: a queued term never starts; a running
/// one shortens the hold by what remains of it, so time given otherwise
/// (another term, an admin) stays; one for good ends with the profile's
/// other terms of the role, or now.
pub(crate) async fn end(
    conn: &mut PgConnection,
    profile: Id,
    term: &Running,
    why: Ended,
) -> Result<()> {
    if !term.queued {
        match term.ends_at {
            Some(end) => {
                let from = term.starts_at.max(Utc::now());
                if end > from {
                    sqlx::query!(
                        "UPDATE profile_roles
                         SET expires_at = GREATEST(now(), expires_at - ($3::timestamptz - $4::timestamptz))
                         WHERE profile_id = $1 AND role = $2 AND expires_at IS NOT NULL",
                        profile.get(),
                        term.role,
                        end,
                        from,
                    )
                    .execute(&mut *conn)
                    .await?;
                }
            }
            None => {
                sqlx::query!(
                    "UPDATE profile_roles
                     SET expires_at = GREATEST(now(), COALESCE(
                             (SELECT max(ends_at) FROM role_terms
                              WHERE profile_id = $1 AND role = $2 AND order_id <> $3
                                AND ended_at IS NULL AND NOT queued), now()))
                     WHERE profile_id = $1 AND role = $2 AND expires_at IS NULL",
                    profile.get(),
                    term.role,
                    term.order.get(),
                )
                .execute(&mut *conn)
                .await?;
            }
        }
    }
    sqlx::query!(
        "UPDATE role_terms SET ended_at = now(), ended_why = $2 WHERE order_id = $1",
        term.order.get(),
        why.as_str(),
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Ends the profile's terms of every other role now, those waiting too,
/// and stops their subscriptions: a price bought to start at once
/// replaces them, as UNA's `immediate` levels do.
pub(crate) async fn replace_others(
    conn: &mut PgConnection,
    state: &AppState,
    (order, profile): (Id, Id),
    role: &str,
) -> Result<()> {
    let others = sqlx::query_as!(
        Running,
        r#"SELECT order_id AS "order: Id", role, starts_at, ends_at, queued
           FROM role_terms
           WHERE profile_id = $1 AND role <> $2 AND ended_at IS NULL
             AND (ends_at IS NULL OR ends_at > now())
           ORDER BY order_id
           FOR UPDATE"#,
        profile.get(),
        role,
    )
    .fetch_all(&mut *conn)
    .await?;
    for term in &others {
        end(conn, profile, term, Ended::Replaced).await?;
    }
    let live = sqlx::query_scalar!(
        "SELECT provider_ref FROM payment_subscriptions
         WHERE profile_id = $1 AND item_kind = $2 AND item_group <> $3 AND status <> 'ended'",
        profile.get(),
        KIND,
        role,
    )
    .fetch_all(&mut *conn)
    .await?;
    for reference in &live {
        subscriptions::cancel_later(conn, state, reference).await?;
    }
    if !others.is_empty() || !live.is_empty() {
        let ended: Vec<String> = others.iter().map(|t| t.order.to_string()).collect();
        Record {
            action: "payments.roles_replaced",
            target: order.to_string(),
            details: json!({ "by": "payments", "role": role, "ended_orders": ended, "subscriptions": live.len() }),
            subject: Subject::profile(profile),
            ..Record::default()
        }
        .write_in(conn, state.ids())
        .await?;
    }
    Ok(())
}

/// Stops the profile's subscriptions to every other role from renewing:
/// they end with their paid period, where what was bought now starts.
pub(crate) async fn stop_renewing_others(
    conn: &mut PgConnection,
    state: &AppState,
    profile: Id,
    role: &str,
) -> Result<()> {
    let renewing = sqlx::query_scalar!(
        "SELECT provider_ref FROM payment_subscriptions
         WHERE profile_id = $1 AND item_kind = $2 AND item_group <> $3
           AND status <> 'ended' AND NOT cancel_at_period_end",
        profile.get(),
        KIND,
        role,
    )
    .fetch_all(&mut *conn)
    .await?;
    for subscription in renewing {
        let key = format!("payments.stop_renewing:{subscription}");
        Enqueue::new(&StopRenewing { subscription })?
            .unique_key(key)
            .send(&mut *conn, state.ids())
            .await?;
    }
    Ok(())
}

/// Starts a queued term that is due: holds its role until the term's end.
/// One already started, ended or not yet due is left; a role that can no
/// longer be given ends the term, for staff to refund.
pub(crate) async fn start(state: &AppState, order: Id) -> Result<()> {
    let mut tx = state.db().rw().begin().await?;
    let Some(profile) = sqlx::query_scalar!(
        r#"SELECT profile_id AS "profile: Id" FROM role_terms
           WHERE order_id = $1 AND queued AND ended_at IS NULL AND starts_at <= now()"#,
        order.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(());
    };
    if lock_profile(&mut tx, profile).await.is_err() {
        return Ok(());
    }
    let Some(term) = sqlx::query_as!(
        Running,
        r#"SELECT order_id AS "order: Id", role, starts_at, ends_at, queued
           FROM role_terms
           WHERE order_id = $1 AND queued AND ended_at IS NULL AND starts_at <= now()
           FOR UPDATE"#,
        order.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(());
    };
    if let Err(e) = check_sellable(&state.ext::<Acl>(), &term.role) {
        tracing::error!(order = %order, error = %e, "a queued term's role can no longer be given");
        end(&mut tx, profile, &term, Ended::Refused).await?;
        tx.commit().await?;
        return Ok(());
    }
    let given = match term.ends_at {
        Some(end) => hold_profile_role_until_in(&mut tx, profile, &term.role, end).await?,
        None => prolong_profile_role_in(&mut tx, profile, &term.role, Term::Lifetime).await?,
    };
    sqlx::query!(
        "UPDATE role_terms SET queued = false WHERE order_id = $1",
        order.get()
    )
    .execute(&mut *tx)
    .await?;
    Record {
        action: "payments.role_started",
        target: order.to_string(),
        details: json!({
            "by": "payments", "role": term.role, "starts_at": given.starts_at, "ends_at": given.ends_at,
        }),
        subject: Subject::profile(profile),
        ..Record::default()
    }
    .write_in(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The term an order gave, if it runs, waits, or has passed, and wasn't
/// ended before; locked for the caller's transaction.
pub(crate) async fn of_order(conn: &mut PgConnection, order: Id) -> Result<Option<(Id, Running)>> {
    let row = sqlx::query!(
        r#"SELECT order_id AS "order: Id", profile_id AS "profile: Id", role, starts_at, ends_at,
                  queued
           FROM role_terms WHERE order_id = $1 AND ended_at IS NULL FOR UPDATE"#,
        order.get(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|r| {
        (
            r.profile,
            Running {
                order: r.order,
                role: r.role,
                starts_at: r.starts_at,
                ends_at: r.ends_at,
                queued: r.queued,
            },
        )
    }))
}
