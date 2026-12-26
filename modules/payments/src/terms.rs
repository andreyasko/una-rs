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
    /// It was due to start and its role could no longer be given, or its
    /// profile was gone.
    Refused,
    /// A trial its buyer cancelled.
    Cancelled,
}

impl Ended {
    fn as_str(self) -> &'static str {
        match self {
            Self::Refunded => "refunded",
            Self::Replaced => "replaced",
            Self::Refused => "refused",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Locks the profile, so that two terms for it are decided one after the
/// other; `404 profile` for one that holds no member roles. A deleted one
/// is still there, and its terms may be ended.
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

/// [`lock_profile`] for giving something to the profile: `404 profile` also
/// for one deleted, alone or with its account, whose roles are erased and
/// which none may come back to.
pub(crate) async fn lock_recipient(conn: &mut PgConnection, profile: Id) -> Result<()> {
    lock_profile(conn, profile).await?;
    // Read once the lock is held, which a deletion under way holds until
    // it is over.
    let gone = sqlx::query_scalar!(
        r#"SELECT p.status = 'deleted' OR a.status = 'deleted' AS "gone!"
           FROM profiles p JOIN accounts a ON a.id = p.account_id WHERE p.id = $1"#,
        profile.get(),
    )
    .fetch_one(conn)
    .await?;
    if gone {
        return Err(Error::not_found("profile"));
    }
    Ok(())
}

/// The profile's paid term that ends last, of those that run or wait: what
/// a new one starts after. A term whose role the profile no longer holds
/// (an admin took it) doesn't count, nor one that added nothing to a longer
/// grant.
pub(crate) async fn latest(conn: &mut PgConnection, profile: Id) -> Result<Option<Running>> {
    let row = sqlx::query_as!(
        Running,
        "SELECT t.role, t.starts_at, t.ends_at, t.queued
         FROM role_terms t
         WHERE t.profile_id = $1 AND t.ended_at IS NULL
           AND (t.ends_at IS NULL OR t.ends_at > GREATEST(now(), t.starts_at))
           AND (t.queued OR EXISTS (
                   SELECT 1 FROM profile_roles r
                   WHERE r.profile_id = t.profile_id AND r.role = t.role
                     AND (r.expires_at IS NULL OR r.expires_at > now())))
         ORDER BY t.ends_at DESC NULLS FIRST, t.starts_at DESC
         LIMIT 1",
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

/// What a term gives: time after the hold's end, or the hold until a
/// moment (a subscription's period, or a term that waited).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Give {
    Add(Term),
    Until(DateTime<Utc>),
}

/// Gives the profile `role`, and answers what that added, which is what a
/// refund takes back. Over a hold for good a term adds nothing, and ends
/// where it starts; a purchase for good beside another for good counts, so
/// that either may be refunded and the other stands.
pub(crate) async fn give(
    conn: &mut PgConnection,
    profile: Id,
    role: &str,
    what: Give,
) -> Result<Prolonged> {
    let granted_for_good = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM profile_roles
                          WHERE profile_id = $1 AND role = $2 AND expires_at IS NULL)
              AND NOT EXISTS (SELECT 1 FROM role_terms
                              WHERE profile_id = $1 AND role = $2 AND ends_at IS NULL
                                AND ended_at IS NULL AND NOT queued) AS "granted!""#,
        profile.get(),
        role,
    )
    .fetch_one(&mut *conn)
    .await?;
    let given = match what {
        Give::Add(term) => prolong_profile_role_in(conn, profile, role, term).await?,
        Give::Until(until) => hold_profile_role_until_in(conn, profile, role, until).await?,
    };
    let counts = matches!(what, Give::Add(Term::Lifetime)) && !granted_for_good;
    Ok(Prolonged {
        starts_at: given.starts_at,
        ends_at: if counts {
            given.ends_at
        } else {
            given.ends_at.or(Some(given.starts_at))
        },
    })
}

/// Takes back what is left of an order's term from now, in the caller's
/// transaction, the profile locked: a queued term never starts; a running
/// one shortens the hold by what remains of it, and the role's terms after
/// it move up by as much, so time given otherwise (another term, an admin)
/// stays; one for good leaves the hold it was bought over and the
/// profile's other terms of the role. Answers whose term it was, and the
/// term; `None` for one that ended before or never was.
pub(crate) async fn end(
    conn: &mut PgConnection,
    order: Id,
    why: Ended,
) -> Result<Option<(Id, Running)>> {
    let Some((profile, term)) = of_order(conn, order).await? else {
        return Ok(None);
    };
    match term.ends_at {
        _ if term.queued => {}
        Some(end) => shorten(conn, profile, &term, end).await?,
        None => {
            sqlx::query!(
                "UPDATE profile_roles
                 SET expires_at = GREATEST(now(), $4::timestamptz,
                         (SELECT max(ends_at) FROM role_terms
                          WHERE profile_id = $1 AND role = $2 AND order_id <> $3
                            AND ended_at IS NULL AND NOT queued))
                 WHERE profile_id = $1 AND role = $2 AND expires_at IS NULL
                   AND NOT EXISTS (SELECT 1 FROM role_terms
                                   WHERE profile_id = $1 AND role = $2 AND order_id <> $3
                                     AND ends_at IS NULL AND ended_at IS NULL AND NOT queued)",
                profile.get(),
                term.role,
                order.get(),
                term.starts_at,
            )
            .execute(&mut *conn)
            .await?;
        }
    }
    sqlx::query!(
        "UPDATE role_terms SET ended_at = now(), ended_why = $2 WHERE order_id = $1",
        order.get(),
        why.as_str(),
    )
    .execute(conn)
    .await?;
    Ok(Some((profile, term)))
}

/// Takes what is left of a running `term`, which ends at `end`, from the
/// hold and from the dates of the role's terms after it.
async fn shorten(
    conn: &mut PgConnection,
    profile: Id,
    term: &Running,
    end: DateTime<Utc>,
) -> Result<()> {
    let from = sqlx::query_scalar!(
        r#"SELECT GREATEST(now(), $1::timestamptz) AS "from!""#,
        term.starts_at,
    )
    .fetch_one(&mut *conn)
    .await?;
    if end <= from {
        return Ok(());
    }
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
    sqlx::query!(
        "UPDATE role_terms
         SET starts_at = starts_at - ($3::timestamptz - $4::timestamptz),
             ends_at = ends_at - ($3::timestamptz - $4::timestamptz)
         WHERE profile_id = $1 AND role = $2 AND starts_at >= $3
           AND ended_at IS NULL AND NOT queued",
        profile.get(),
        term.role,
        end,
        from,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Ends the term of a trial its buyer cancelled, which took the role back
/// itself, so that nothing bought later waits for the trial's end.
pub(crate) async fn trial_ended(conn: &mut PgConnection, subscription: Id) -> Result<()> {
    sqlx::query!(
        "UPDATE role_terms SET ended_at = now(), ended_why = $2
         WHERE order_id = (SELECT order_id FROM payment_subscriptions WHERE id = $1)
           AND ended_at IS NULL",
        subscription.get(),
        Ended::Cancelled.as_str(),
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
    let others = sqlx::query_scalar!(
        r#"SELECT order_id AS "order: Id" FROM role_terms
           WHERE profile_id = $1 AND role <> $2 AND ended_at IS NULL
             AND (ends_at IS NULL OR ends_at > now())
           ORDER BY order_id
           FOR UPDATE"#,
        profile.get(),
        role,
    )
    .fetch_all(&mut *conn)
    .await?;
    for other in &others {
        end(conn, *other, Ended::Replaced).await?;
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
        let ended: Vec<String> = others.iter().map(Id::to_string).collect();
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
/// longer be given, or a profile deleted since, ends the term, for staff to
/// refund.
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
    match lock_recipient(&mut tx, profile).await {
        Err(Error::NotFound { .. }) => {
            end(&mut tx, order, Ended::Refused).await?;
            tx.commit().await?;
            return Ok(());
        }
        locked => locked?,
    }
    let Some(term) = sqlx::query_as!(
        Running,
        "SELECT role, starts_at, ends_at, queued
         FROM role_terms
         WHERE order_id = $1 AND queued AND ended_at IS NULL AND starts_at <= now()
         FOR UPDATE",
        order.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(());
    };
    if let Err(e) = check_sellable(&state.ext::<Acl>(), &term.role) {
        tracing::error!(order = %order, error = %e, "a queued term's role can no longer be given");
        end(&mut tx, order, Ended::Refused).await?;
        tx.commit().await?;
        return Ok(());
    }
    let what = term.ends_at.map_or(Give::Add(Term::Lifetime), Give::Until);
    let given = give(&mut tx, profile, &term.role, what).await?;
    sqlx::query!(
        "UPDATE role_terms SET queued = false, starts_at = $2, ends_at = $3 WHERE order_id = $1",
        order.get(),
        given.starts_at,
        given.ends_at,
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
async fn of_order(conn: &mut PgConnection, order: Id) -> Result<Option<(Id, Running)>> {
    let row = sqlx::query!(
        r#"SELECT profile_id AS "profile: Id", role, starts_at, ends_at, queued
           FROM role_terms WHERE order_id = $1 AND ended_at IS NULL FOR UPDATE"#,
        order.get(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|r| {
        (
            r.profile,
            Running {
                role: r.role,
                starts_at: r.starts_at,
                ends_at: r.ends_at,
                queued: r.queued,
            },
        )
    }))
}
