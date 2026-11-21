//! Elevations: using a sensitive permission (docs/access-model.md,
//! "Sensitive permissions and audited access").
//!
//! A sensitive permission ([`una_kernel::PermissionSpec::sensitive`])
//! reaches data its owner didn't share with the holder. Holding it isn't
//! using it: the holder opens it on one session for a while
//! (`elevation.minutes`), with a reason in their own words and, where the
//! site lists reasons (`elevation.reasons`), one of those. The opening is
//! audited (`elevation.open`), and so is each item read under it
//! (`elevation.read`), each row carrying the reason, so the audit answers
//! who read what and why. Only reads: an elevation never lets anyone
//! write what they couldn't before.

use std::net::IpAddr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use una_core::{Error, FieldError, Id, IdGenerator, Result};
use una_db::Db;
use una_kernel::SettingsGroup;
use utoipa::ToSchema;

use crate::audit::{Record, Subject};

/// How long an elevation lasts, and the reasons a site offers for one.
/// Owners only, as how Studio is guarded is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct ElevationSettings {
    /// Minutes an elevation lasts, 1 to 240.
    pub minutes: u32,
    /// Reasons the site offers, in its own words. When there are any, an
    /// elevation names one of them (`reason_choice`) beside the reason
    /// written for it; none, and the written reason alone is asked for.
    pub reasons: Vec<String>,
}

impl Default for ElevationSettings {
    fn default() -> Self {
        Self {
            minutes: DEFAULT_MINUTES,
            reasons: Vec::new(),
        }
    }
}

pub const DEFAULT_MINUTES: u32 = 15;
/// Characters a written reason has, after trimming.
pub const REASON_CHARS: std::ops::RangeInclusive<usize> = 10..=500;

impl SettingsGroup for ElevationSettings {
    const KEY: &'static str = "elevation";

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if !(1..=240).contains(&self.minutes) {
            errors.push(FieldError::new(
                "minutes",
                "out_of_range",
                "Must be 1 to 240.",
            ));
        }
        if self.reasons.len() > 20 {
            errors.push(FieldError::new(
                "reasons",
                "too_many",
                "List at most 20 reasons.",
            ));
        }
        for (i, reason) in self.reasons.iter().enumerate() {
            let chars = reason.trim().chars().count();
            if chars == 0 || chars > 100 || reason.chars().any(char::is_control) {
                errors.push(FieldError::new(
                    format!("reasons[{i}]"),
                    "invalid",
                    "A reason is 1 to 100 characters on one line.",
                ));
            } else if self.reasons[..i].iter().any(|r| r.trim() == reason.trim()) {
                errors.push(FieldError::new(
                    format!("reasons[{i}]"),
                    "duplicate",
                    "Each reason once.",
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

/// An open elevation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Elevation {
    pub id: Id,
    pub permission: String,
    /// The reason written for it.
    pub reason: String,
    /// The site's reason it names, where the site lists reasons.
    pub reason_choice: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// Who reads under an elevation: the account, the profile it acts as and
/// the session the elevation is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reader {
    pub account: Id,
    pub profile: Option<Id>,
    pub session: Id,
}

/// An elevation to open, its reason checked ([`check_reason`]).
#[derive(Debug, Clone)]
pub struct Opening<'a> {
    pub permission: &'a str,
    pub reason: &'a str,
    pub reason_choice: Option<&'a str>,
    pub minutes: u32,
    pub ip: Option<IpAddr>,
}

/// Checks a reason against the site's settings: the written reason
/// trimmed, and the choice one of the site's reasons when it lists any
/// (and absent when it lists none).
pub fn check_reason(
    settings: &ElevationSettings,
    reason: &str,
    choice: Option<&str>,
) -> Result<(String, Option<String>)> {
    let reason = reason.trim();
    if reason.contains('\0') {
        return Err(Error::invalid(
            "reason",
            "invalid",
            "Write the reason as text.",
        ));
    }
    if !REASON_CHARS.contains(&reason.chars().count()) {
        return Err(Error::invalid(
            "reason",
            "length",
            "Say why in 10 to 500 characters.",
        ));
    }
    let choice = match (choice.map(str::trim), settings.reasons.is_empty()) {
        (None, true) => None,
        (Some(_), true) => {
            return Err(Error::invalid(
                "reason_choice",
                "no_reasons",
                "The site lists no reasons to choose from.",
            ));
        }
        (None, false) => {
            return Err(Error::invalid(
                "reason_choice",
                "required",
                "Choose one of the site's reasons.",
            ));
        }
        (Some(c), false) => Some(
            settings
                .reasons
                .iter()
                .map(|r| r.trim())
                .find(|r| *r == c)
                .ok_or_else(|| {
                    Error::invalid(
                        "reason_choice",
                        "unknown_reason",
                        "Choose one of the site's reasons.",
                    )
                })?
                .to_owned(),
        ),
    };
    Ok((reason.to_owned(), choice))
}

/// Opens an elevation on the reader's session for its minutes, in the
/// caller's transaction, and audits it (`elevation.open`). One already
/// open on the session for the same permission ends with it
/// (`replaces` in the record). Callers check that the reader holds the
/// permission, that it is sensitive, and the reason ([`check_reason`]).
pub async fn open_in(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    reader: Reader,
    opening: &Opening<'_>,
) -> Result<Elevation> {
    let (reason, reason_choice) = (opening.reason, opening.reason_choice);
    let replaced = sqlx::query_scalar!(
        r#"UPDATE elevations SET ended_at = now()
           WHERE session_id = $1 AND permission = $2 AND ended_at IS NULL AND expires_at > now()
           RETURNING id AS "id: Id""#,
        reader.session.get(),
        opening.permission,
    )
    .fetch_all(&mut *conn)
    .await?;
    let id = ids.next_id()?;
    let row = sqlx::query!(
        r#"INSERT INTO elevations (id, account_id, session_id, profile_id, permission, reason, reason_choice, expires_at)
           VALUES ($1, $2, $3, $4, $5, $6, $7, now() + make_interval(mins => $8))
           RETURNING created_at, expires_at"#,
        id.get(),
        reader.account.get(),
        reader.session.get(),
        reader.profile.map(Id::get),
        opening.permission,
        reason,
        reason_choice,
        i32::try_from(opening.minutes).unwrap_or(i32::MAX),
    )
    .fetch_one(&mut *conn)
    .await?;
    let elevation = Elevation {
        id,
        permission: opening.permission.to_owned(),
        reason: reason.to_owned(),
        reason_choice: reason_choice.map(str::to_owned),
        created_at: row.created_at,
        expires_at: row.expires_at,
    };
    Record {
        action: "elevation.open",
        target: opening.permission.to_owned(),
        details: json!({
            "permission": opening.permission,
            "reason": reason,
            "reason_choice": reason_choice,
            "expires_at": elevation.expires_at,
            "replaces": replaced,
        }),
        account: Some(reader.account),
        profile: reader.profile,
        ip: opening.ip,
        subject: Subject::default(),
        elevation: Some(id),
    }
    .write_in(conn, ids)
    .await?;
    Ok(elevation)
}

/// Ends one of the reader's open elevations before its time, audited
/// (`elevation.close`). Answers whether one was open.
pub async fn close_in(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    reader: Reader,
    id: Id,
    ip: Option<IpAddr>,
) -> Result<bool> {
    let closed = sqlx::query_scalar!(
        r#"UPDATE elevations SET ended_at = now()
           WHERE id = $1 AND session_id = $2 AND ended_at IS NULL AND expires_at > now()
           RETURNING permission"#,
        id.get(),
        reader.session.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(permission) = closed else {
        return Ok(false);
    };
    Record {
        action: "elevation.close",
        target: permission.clone(),
        details: json!({ "permission": permission }),
        account: Some(reader.account),
        profile: reader.profile,
        ip,
        subject: Subject::default(),
        elevation: Some(id),
    }
    .write_in(conn, ids)
    .await?;
    Ok(true)
}

/// The elevations open on `session` now, oldest first, read from the
/// primary: one opened a moment ago counts at once.
pub async fn open_on(db: &Db, session: Id) -> Result<Vec<Elevation>> {
    Ok(sqlx::query_as!(
        Elevation,
        r#"SELECT id AS "id: Id", permission, reason, reason_choice, created_at, expires_at
           FROM elevations
           WHERE session_id = $1 AND ended_at IS NULL AND expires_at > now()
           ORDER BY id"#,
        session.get(),
    )
    .fetch_all(db.rw())
    .await?)
}

/// The elevation of `permission` open on `session`, if any.
pub async fn open_for(db: &Db, session: Id, permission: &str) -> Result<Option<Elevation>> {
    Ok(open_on(db, session)
        .await?
        .into_iter()
        .find(|e| e.permission == permission))
}

/// [`record_read`] for several items at once, in one statement: a page
/// of items read under one elevation. `reads` are each item's target and
/// subject; `details` are the same for every row.
pub async fn record_reads(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    reader: Reader,
    elevation: &Elevation,
    reads: &[(String, Subject)],
    details: Value,
) -> Result<()> {
    if reads.is_empty() {
        return Ok(());
    }
    let mut all = json!({
        "permission": elevation.permission,
        "reason": elevation.reason,
        "reason_choice": elevation.reason_choice,
    });
    if let (Value::Object(all), Value::Object(more)) = (&mut all, details) {
        all.extend(more);
    }
    let mut row_ids = Vec::with_capacity(reads.len());
    for _ in reads {
        row_ids.push(ids.next_id()?.get());
    }
    let targets: Vec<String> = reads.iter().map(|(t, _)| t.clone()).collect();
    let accounts: Vec<Option<i64>> = reads.iter().map(|(_, s)| s.account.map(Id::get)).collect();
    let profiles: Vec<Option<i64>> = reads.iter().map(|(_, s)| s.profile.map(Id::get)).collect();
    let items: Vec<Option<i64>> = reads.iter().map(|(_, s)| s.item.map(Id::get)).collect();
    sqlx::query!(
        r#"INSERT INTO admin_audit
               (id, account_id, profile_id, action, target, details,
                subject_account_id, subject_profile_id, subject_item_id, elevation_id)
           SELECT r.id, $5, $6, 'elevation.read', r.target, $7,
                  COALESCE(r.account, (SELECT account_id FROM profiles p WHERE p.id = r.profile)),
                  r.profile, r.item, $8
           FROM UNNEST($1::bigint[], $2::text[], $3::bigint[], $4::bigint[], $9::bigint[])
                AS r(id, target, profile, item, account)"#,
        &row_ids,
        &targets,
        &profiles as &[Option<i64>],
        &items as &[Option<i64>],
        reader.account.get(),
        reader.profile.map(Id::get),
        all,
        elevation.id.get(),
        &accounts as &[Option<i64>],
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Records a read made under `elevation` (`elevation.read`), in the
/// caller's transaction or on its own connection: the row carries the
/// permission and the reason, so it says why by itself. Write it before
/// serving what was read: a read whose record fails isn't served.
pub async fn record_read(
    conn: &mut PgConnection,
    ids: &IdGenerator,
    reader: Reader,
    elevation: &Elevation,
    target: String,
    subject: Subject,
    details: Value,
) -> Result<()> {
    let mut all = json!({
        "permission": elevation.permission,
        "reason": elevation.reason,
        "reason_choice": elevation.reason_choice,
    });
    if let (Value::Object(all), Value::Object(more)) = (&mut all, details) {
        all.extend(more);
    }
    Record {
        action: "elevation.read",
        target,
        details: all,
        account: Some(reader.account),
        profile: reader.profile,
        ip: None,
        subject,
        elevation: Some(elevation.id),
    }
    .write_in(conn, ids)
    .await?;
    Ok(())
}
