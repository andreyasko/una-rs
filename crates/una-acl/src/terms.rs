//! Terms of a role that add time and never take it: what a purchase gives
//! (docs/payments.md, "Paid roles").

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::{Error, Id, Result};
use una_kernel::roles;
use utoipa::ToSchema;

/// How long a term runs: a number of days, weeks, months or years.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum PeriodUnit {
    Day,
    Week,
    Month,
    Year,
}

impl PeriodUnit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Year => "year",
        }
    }

    pub fn parse(unit: &str) -> Option<Self> {
        match unit {
            "day" => Some(Self::Day),
            "week" => Some(Self::Week),
            "month" => Some(Self::Month),
            "year" => Some(Self::Year),
            _ => None,
        }
    }
}

/// A term of `count` units, or for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Term {
    For(PeriodUnit, i32),
    Lifetime,
}

impl Term {
    /// The term a stored unit and count say; both absent is for good.
    pub fn from_parts(unit: Option<&str>, count: Option<i32>) -> Result<Self> {
        match (unit, count) {
            (None, None) => Ok(Self::Lifetime),
            (Some(unit), Some(count)) if count > 0 => PeriodUnit::parse(unit)
                .map(|unit| Self::For(unit, count))
                .ok_or_else(|| Error::Internal(anyhow::anyhow!("unknown period unit {unit}"))),
            _ => Err(Error::Internal(anyhow::anyhow!(
                "a term needs a unit and a count"
            ))),
        }
    }

    /// The unit and count to pass to SQL; `None` for good.
    fn parts(self) -> (Option<&'static str>, Option<i32>) {
        match self {
            Self::For(unit, count) => (Some(unit.as_str()), Some(count)),
            Self::Lifetime => (None, None),
        }
    }
}

/// What [`prolong_profile_role_in`] gave: the term from `starts_at` to
/// `ends_at` (`None` for good).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prolonged {
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
}

/// Whether a role may be sold or given by a purchase: not one that follows
/// from an account's state, not a staff role, not one holding a sensitive
/// permission, and turned on. `422 role_not_for_sale` otherwise.
pub fn check_sellable(acl: &crate::Acl, role: &str) -> Result<()> {
    let sensitive = acl.sensitive_held(&crate::RoleSet::from_names([role.to_owned()]));
    if roles::DERIVED.contains(&role) || roles::STAFF.contains(&role) || !sensitive.is_empty() {
        return Err(Error::invalid(
            "role",
            "role_not_for_sale",
            "This role can't be sold.",
        ));
    }
    Ok(())
}

/// Adds `term` to a profile's hold on `role`, on the caller's transaction:
/// from now when it doesn't hold the role or its hold has ended, after the
/// hold's end when it runs until a date, and nothing when it holds the role
/// for good (the answer then runs from now for good). Never shortens a
/// hold, whoever granted it. The holder is reminded again before the new
/// end.
///
/// The caller checks the role with [`check_sellable`] first.
pub async fn prolong_profile_role_in(
    conn: &mut PgConnection,
    profile: Id,
    role: &str,
    term: Term,
) -> Result<Prolonged> {
    // Only a person's or an organization's profile holds member roles. The
    // profile is locked so that two terms for it add up even when neither
    // finds a row to lock below; `NO KEY UPDATE` leaves rows that refer to
    // the profile free to be written.
    let now = sqlx::query_scalar!(
        r#"SELECT now() AS "now!" FROM profiles
           WHERE id = $1 AND kind IN ('person', 'organization') FOR NO KEY UPDATE"#,
        profile.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::not_found("profile"))?;
    let (unit, count) = term.parts();
    // Locked too, against a grant made outside a purchase.
    let held = sqlx::query!(
        "SELECT expires_at FROM profile_roles WHERE profile_id = $1 AND role = $2 FOR UPDATE",
        profile.get(),
        role,
    )
    .fetch_optional(&mut *conn)
    .await?;
    if held.as_ref().is_some_and(|h| h.expires_at.is_none()) {
        return Ok(Prolonged {
            starts_at: now,
            ends_at: None,
        });
    }
    let row = sqlx::query!(
        r#"WITH span AS (
               SELECT CASE WHEN $3::timestamptz > now() THEN $3 ELSE now() END
                          AS starts_at
           )
           INSERT INTO profile_roles (profile_id, role, expires_at, granted_by)
           SELECT $1, $2,
                  CASE WHEN $5::integer IS NULL THEN NULL
                       ELSE span.starts_at + make_interval(
                                days   => CASE $4::text WHEN 'day'   THEN $5 WHEN 'week' THEN $5 * 7 ELSE 0 END,
                                months => CASE $4::text WHEN 'month' THEN $5 WHEN 'year' THEN $5 * 12 ELSE 0 END)
                  END,
                  NULL
           FROM span
           ON CONFLICT (profile_id, role) DO UPDATE
               SET expires_at = EXCLUDED.expires_at, granted_at = now(), reminded_at = NULL
           RETURNING (SELECT starts_at FROM span) AS "starts_at!", expires_at"#,
        profile.get(),
        role,
        held.and_then(|h| h.expires_at),
        unit,
        count,
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(Prolonged {
        starts_at: row.starts_at,
        ends_at: row.expires_at,
    })
}

/// Holds a profile's `role` until at least `until`, on the caller's
/// transaction: what a subscription's paid period gives, set from the
/// period's end rather than added, so a renewal told twice or late gives
/// nothing more. Never shortens a hold, whoever granted it; one for good
/// stays for good. The answer runs from the hold's old end (or now) to its
/// end now. The caller checks the role with [`check_sellable`] first.
pub async fn hold_profile_role_until_in(
    conn: &mut PgConnection,
    profile: Id,
    role: &str,
    until: DateTime<Utc>,
) -> Result<Prolonged> {
    let now = sqlx::query_scalar!(
        r#"SELECT now() AS "now!" FROM profiles
           WHERE id = $1 AND kind IN ('person', 'organization') FOR NO KEY UPDATE"#,
        profile.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::not_found("profile"))?;
    let held = sqlx::query!(
        "SELECT expires_at FROM profile_roles WHERE profile_id = $1 AND role = $2 FOR UPDATE",
        profile.get(),
        role,
    )
    .fetch_optional(&mut *conn)
    .await?;
    let from = match &held {
        Some(h) => match h.expires_at {
            None => {
                return Ok(Prolonged {
                    starts_at: now,
                    ends_at: None,
                });
            }
            Some(end) => end.max(now),
        },
        None => now,
    };
    if held.is_some() && from >= until {
        return Ok(Prolonged {
            starts_at: from,
            ends_at: Some(from),
        });
    }
    let ends_at = until.max(now);
    sqlx::query!(
        "INSERT INTO profile_roles (profile_id, role, expires_at, granted_by)
         VALUES ($1, $2, $3, NULL)
         ON CONFLICT (profile_id, role) DO UPDATE
             SET expires_at = EXCLUDED.expires_at, granted_at = now(), reminded_at = NULL",
        profile.get(),
        role,
        ends_at,
    )
    .execute(&mut *conn)
    .await?;
    Ok(Prolonged {
        starts_at: from,
        ends_at: Some(ends_at),
    })
}
