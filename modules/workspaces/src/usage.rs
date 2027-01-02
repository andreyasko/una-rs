//! What a workspace used in a month, for who runs it. Counted by the database
//! with each write (`migrations/*_workspaces_usage.sql`).

use axum::extract::State;
use chrono::{Datelike, Months, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use una_acl::Acl;
use una_core::{Error, Id};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Query};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::permissions;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(usage))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UsageQuery {
    /// Which month, by any day of it: `2027-01-01`. This one by default.
    /// Months are UTC's.
    pub month: Option<NaiveDate>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkspaceUsage {
    /// The month's first day.
    pub month: NaiveDate,
    /// People who acted in the workspace, its guests and agents apart.
    pub members: i64,
    pub guests: i64,
    /// Everything posted but comments: thread messages, posts, files and the
    /// rest.
    pub items: i64,
    pub comments: i64,
    /// Private messages.
    pub messages: i64,
    pub agent_runs: i64,
    /// Bytes its files held at the end of the month, or hold now.
    pub storage_bytes: i64,
}

/// What the workspace used in a month. Its owners and admins may ask.
#[utoipa::path(
    get, path = "/workspaces/{id}/usage", tag = "workspaces", operation_id = "getWorkspaceUsage",
    params(("id" = Id, Path), UsageQuery),
    responses(
        (status = 200, body = WorkspaceUsage),
        (status = 403, description = "`permission_denied`.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn usage(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Query(query): Query<UsageQuery>,
) -> ApiResult<Json<WorkspaceUsage>> {
    crate::api::acting_in(&viewer, id)?;
    acl.check(&viewer.roles, permissions::MANAGE)?;
    if !viewer.workspace_role.runs() {
        return Err(Error::forbidden("permission_denied").into());
    }
    let day = query.month.unwrap_or_else(|| Utc::now().date_naive());
    let out_of_range = || Error::invalid("month", "out_of_range", "Choose another month.");
    let month = day.with_day(1).ok_or_else(out_of_range)?;
    let next = month
        .checked_add_months(Months::new(1))
        .filter(|next| (1970..=9999).contains(&next.year()))
        .ok_or_else(out_of_range)?;
    let used = sqlx::query!(
        r#"WITH counted AS (
               SELECT day, metric, amount FROM workspace_usage WHERE workspace_id = $1 AND day < $3
               UNION ALL
               SELECT (at AT TIME ZONE 'UTC')::date, metric, amount FROM workspace_usage_pending
               WHERE workspace_id = $1 AND (at AT TIME ZONE 'UTC')::date < $3
           )
           SELECT COALESCE(sum(amount) FILTER (WHERE metric = 'items' AND day >= $2), 0)::bigint AS "items!",
                  COALESCE(sum(amount) FILTER (WHERE metric = 'comments' AND day >= $2), 0)::bigint AS "comments!",
                  COALESCE(sum(amount) FILTER (WHERE metric = 'messages' AND day >= $2), 0)::bigint AS "messages!",
                  COALESCE(sum(amount) FILTER (WHERE metric = 'agent_runs' AND day >= $2), 0)::bigint AS "agent_runs!",
                  GREATEST(COALESCE(sum(amount) FILTER (WHERE metric = 'bytes'), 0), 0)::bigint AS "bytes!",
                  (SELECT count(*) FROM workspace_active a
                   WHERE a.workspace_id = $1 AND a.month = $2 AND a.role <> 'guest') AS "members!",
                  (SELECT count(*) FROM workspace_active a
                   WHERE a.workspace_id = $1 AND a.month = $2 AND a.role = 'guest') AS "guests!"
           FROM counted"#,
        id.get(),
        month,
        next,
    )
    .fetch_one(state.db().ro())
    .await?;
    Ok(Json(WorkspaceUsage {
        month,
        members: used.members,
        guests: used.guests,
        items: used.items,
        comments: used.comments,
        messages: used.messages,
        agent_runs: used.agent_runs,
        storage_bytes: used.bytes,
    }))
}
