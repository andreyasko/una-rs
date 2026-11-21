//! Reading the audit log: `listAudit`, newest first a keyset page at a
//! time, narrowed on the server by action, actor, subject and time.
//!
//! The subject filters answer a data access request: everything recorded
//! about one account (changes to it, and each read of its private data
//! under an elevation, with the reason) or about one item.

use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use una_core::{Error, Id, Page, PageRequest};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Problem, Query};
use utoipa::{IntoParams, ToSchema};

use crate::{permissions, require_admin};

#[derive(Debug, Serialize, ToSchema)]
pub struct AuditEntry {
    pub id: Id,
    /// The account that acted; `null` for the command line, an import or
    /// the site, which `details.by` names.
    pub account_id: Option<Id>,
    /// The profile it acted as, where one acted.
    pub profile_id: Option<Id>,
    /// `<family>.<what>`: `role.grant`, `moderation.approve`,
    /// `elevation.read`.
    pub action: String,
    pub target: String,
    pub details: Value,
    pub ip: Option<String>,
    /// Whom the entry is about: an account (the account of the profile or
    /// the item's author too), a profile, an item.
    pub subject_account_id: Option<Id>,
    pub subject_profile_id: Option<Id>,
    pub subject_item_id: Option<Id>,
    /// The elevation a read of private data was made under; its reason is
    /// in `details`.
    pub elevation_id: Option<Id>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuditQuery {
    /// Opaque cursor from a previous page's `next_cursor`. Send the same
    /// filters with it.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    /// One action (`role.grant`), or a family of them: the part before the
    /// first dot (`role`, `moderation`, `elevation`).
    pub action: Option<String>,
    /// The account that acted.
    pub actor: Option<Id>,
    /// Everything recorded about one account: what was done to it or to
    /// one of its profiles, and each read of its private data.
    pub subject_account: Option<Id>,
    /// Everything recorded about one item. Not with `subject_account`.
    pub subject_item: Option<Id>,
    /// Entries from this time on.
    pub since: Option<DateTime<Utc>>,
    /// Entries before this time.
    pub until: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Characters an `action` filter has.
const ACTION_CHARS: std::ops::RangeInclusive<usize> = 1..=100;

fn check_action(action: &str) -> una_core::Result<()> {
    if ACTION_CHARS.contains(&action.chars().count())
        && action
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
    {
        Ok(())
    } else {
        Err(Error::invalid(
            "action",
            "invalid",
            "An action or a family: lowercase letters, digits, `_` and `.`.",
        ))
    }
}

/// The audit log, newest first: every change made in Studio, on the
/// command line and by an import, moderation decisions, staff changes to
/// others' items, elevations and each read made under one. Filters narrow
/// it on the server and keep the keyset: `action` (one or a family),
/// `actor`, a subject (`subject_account` or `subject_item`) and a time
/// range (`since`, `until`). Rows are append-only and kept for
/// `audit.retention_days`.
#[utoipa::path(
    get, path = "/admin/audit", tag = "admin", operation_id = "listAudit",
    extensions(("x-una-permission" = json!(["studio.extensions"]))),
    params(AuditQuery),
    responses(
        (status = 200, body = Page<AuditEntry>),
        (status = 422, description = "`invalid` (`action`), `one_subject` (both subjects), `invalid_range` (`since` after `until`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn list_audit(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Json<Page<AuditEntry>>> {
    require_admin(&state, &viewer, permissions::EXTENSIONS).await?;
    let request = PageRequest {
        cursor: query.cursor.clone(),
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    if let Some(action) = &query.action {
        check_action(action)?;
    }
    if query.subject_account.is_some() && query.subject_item.is_some() {
        return Err(Error::invalid(
            "subject_item",
            "one_subject",
            "Ask about an account or an item, not both.",
        )
        .into());
    }
    if let (Some(since), Some(until)) = (query.since, query.until)
        && since > until
    {
        return Err(Error::invalid("since", "invalid_range", "Start before the end.").into());
    }
    // The time is the row's own (`created_at`, the database's clock), on
    // the page's keyset by id.
    let upper = after.map_or(i64::MAX, |c| c.0.get());
    let (since, until) = (query.since, query.until);
    let action = query.action.as_deref();
    let actor = query.actor.map(Id::get);
    let rows = if query.subject_account.is_some() || query.subject_item.is_some() {
        // Only one of the two is given; the other compares with null and
        // matches nothing, and each is read through its own index.
        sqlx::query_as!(
            AuditEntry,
            r#"SELECT id AS "id: Id", account_id AS "account_id: Id", profile_id AS "profile_id: Id",
                      action, target, details, ip,
                      subject_account_id AS "subject_account_id: Id", subject_profile_id AS "subject_profile_id: Id",
                      subject_item_id AS "subject_item_id: Id", elevation_id AS "elevation_id: Id", created_at
               FROM admin_audit
               WHERE (subject_account_id = $1 OR subject_item_id = $2)
                 AND id < $3
                 AND ($4::timestamptz IS NULL OR created_at >= $4)
                 AND ($8::timestamptz IS NULL OR created_at < $8)
                 AND ($5::bigint IS NULL OR account_id = $5)
                 AND ($6::text IS NULL OR (split_part(action, '.', 1) = split_part($6, '.', 1)
                                           AND (action = $6 OR strpos($6, '.') = 0)))
               ORDER BY id DESC LIMIT $7"#,
            query.subject_account.map(Id::get),
            query.subject_item.map(Id::get),
            upper,
            since,
            actor,
            action,
            request.fetch_limit(),
            until,
        )
        .fetch_all(state.db().ro())
        .await
    } else {
        sqlx::query_as!(
            AuditEntry,
            r#"SELECT id AS "id: Id", account_id AS "account_id: Id", profile_id AS "profile_id: Id",
                      action, target, details, ip,
                      subject_account_id AS "subject_account_id: Id", subject_profile_id AS "subject_profile_id: Id",
                      subject_item_id AS "subject_item_id: Id", elevation_id AS "elevation_id: Id", created_at
               FROM admin_audit
               WHERE id < $1
                 AND ($2::timestamptz IS NULL OR created_at >= $2)
                 AND ($6::timestamptz IS NULL OR created_at < $6)
                 AND ($3::bigint IS NULL OR account_id = $3)
                 AND ($4::text IS NULL OR (split_part(action, '.', 1) = split_part($4, '.', 1)
                                           AND (action = $4 OR strpos($4, '.') = 0)))
               ORDER BY id DESC LIMIT $5"#,
            upper,
            since,
            actor,
            action,
            request.fetch_limit(),
            until,
        )
        .fetch_all(state.db().ro())
        .await
    }
    .map_err(Error::from)?;
    Ok(Json(Page::from_overfetch(
        rows,
        request.limit(),
        |e: &AuditEntry| Cursor(e.id),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_are_plain_names() {
        for good in ["role", "role.grant", "studio_role.revoke", "elevation.read"] {
            assert!(check_action(good).is_ok(), "{good}");
        }
        for bad in ["", "Role", "role%", "role grant", "a'b", &"a".repeat(101)] {
            assert!(check_action(bad).is_err(), "{bad}");
        }
    }
}
