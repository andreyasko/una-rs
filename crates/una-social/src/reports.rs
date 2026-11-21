//! Reports to moderators and their resolution.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use una_acl::Acl;
use una_content::{Card, Cards, ContentState, Moderation, ViewerCtx};
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{MaybeViewer, Profile, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Json, Path, Problem, Query};
use una_kernel::{AppState, publish};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::Reported;
use crate::{ModerationRegistry, item_to_take_part, permissions};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(report))
        .routes(routes!(open_reports))
        .routes(routes!(pending))
        .routes(routes!(decide))
        .routes(routes!(resolve))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "report_reason", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ReportReason {
    Spam,
    Abuse,
    Harassment,
    Sexual,
    Violence,
    Illegal,
    Misinformation,
    Other,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReportRequest {
    pub reason: ReportReason,
    #[serde(default)]
    pub note: String,
}

/// Reports an item to moderators. Once per profile per item. One the
/// viewer can't see is `404`, but one it would see if it didn't block its
/// author: a block doesn't stop its maker from reporting.
#[utoipa::path(
    post, path = "/content/{id}/report", tag = "social", operation_id = "report",
    params(("id" = Id, Path)), request_body = ReportRequest,
    responses((status = 202), (status = 409, description = "`already_reported`.", body = Problem, content_type = "application/problem+json")),
)]
async fn report(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<ReportRequest>,
) -> ApiResult<StatusCode> {
    let reporter = viewer.require_profile()?;
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    // Only what the reporter's audience shows them (or would, but for
    // their own block): an item read through report access or an
    // elevation can't be reported, or a moderator's report would open it
    // to every moderator, with no reason, for as long as it stays open.
    let item = match item_to_take_part(&state, &ctx, id).await {
        Err(Error::NotFound { .. }) => hidden_by_own_block(&state, &ctx, id).await?,
        found => found?,
    };
    if ctx.owns(item.author_id) {
        return Err(
            Error::invalid("id", "own_content", "You can't report your own content.").into(),
        );
    }
    let note = request.note.trim().to_owned();
    if note.chars().count() > 1_000 {
        return Err(Error::invalid("note", "too_long", "Use at most 1000 characters.").into());
    }
    state
        .ext::<Acl>()
        .consume(
            state.db(),
            viewer.account_id,
            &viewer.roles,
            permissions::REPORT,
        )
        .await?;

    let report_id = state.new_id()?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let inserted = sqlx::query!(
        "INSERT INTO reports (id, target_id, reporter_id, reason, note) VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
        report_id.get(),
        id.get(),
        reporter.get(),
        request.reason as ReportReason,
        note,
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    if inserted.rows_affected() == 0 {
        return Err(Error::conflict("already_reported").into());
    }
    sqlx::query!(
        "UPDATE content_stats SET reports = reports + 1 WHERE content_id = $1",
        id.get()
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    publish(
        &mut tx,
        state.ids(),
        &Reported {
            report_id,
            target_id: id,
        },
    )
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::ACCEPTED)
}

/// An item the viewer may report though it can't see it: one it would see
/// but for blocking its author, so someone who blocked a harasser can still
/// report what they wrote. `404 content` for anything else, as before.
async fn hidden_by_own_block(
    state: &AppState,
    ctx: &ViewerCtx,
    id: Id,
) -> una_core::Result<una_content::ContentMeta> {
    let hidden = Error::not_found("content");
    let Some(me) = ctx.acting else {
        return Err(hidden);
    };
    let mut conn = state.db().ro().acquire().await?;
    let Some(item) = una_content::load(&mut conn, id).await? else {
        return Err(hidden);
    };
    // Read without the pair's lock: an unblock meanwhile makes the item
    // visible, and a report of it is as it would be then.
    if !una_graph::blocking_now(&mut conn, me, item.author_id)
        .await?
        .blocks
    {
        return Err(hidden);
    }
    let ties = una_identity::ties(&mut *conn, me, &[item.author_id])
        .await?
        .remove(&item.author_id)
        .unwrap_or_default();
    let picked = item.audience == una_content::Audience::Selected
        && una_content::picked(&mut conn, item.id, me).await?;
    let seen = una_content::can_view(
        ctx,
        &item,
        &una_content::Ties {
            follows_author: ties.follows,
            friends_with_author: ties.friends,
            blocked: false,
            picked,
        },
    );
    if !seen {
        return Err(hidden);
    }
    drop(conn);
    // A comment is reported only where its item can be seen.
    if item.kind == "comment" {
        let target = sqlx::query_scalar!(
            r#"SELECT target_id AS "id: Id" FROM comments WHERE id = $1"#,
            id.get()
        )
        .fetch_optional(state.db().ro())
        .await?
        .ok_or(Error::not_found("content"))?;
        una_content::visible_to_take_part(state, ctx, target).await?;
    }
    Ok(item)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OpenReport {
    pub id: Id,
    pub target_id: Id,
    pub target_kind: String,
    pub reporter_id: Id,
    pub reason: ReportReason,
    pub note: String,
    /// Open reports on the same item.
    pub reports_on_target: i64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Open reports, oldest first. Moderators only.
#[utoipa::path(get, path = "/moderation/reports", tag = "moderation", operation_id = "listOpenReports", params(PageRequest), responses((status = 200, body = Page<OpenReport>)))]
async fn open_reports(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<OpenReport>>> {
    state
        .ext::<Acl>()
        .check(&viewer.roles, permissions::MODERATE)?;
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query_as!(
        OpenReport,
        r#"SELECT r.id AS "id: Id", r.target_id AS "target_id: Id", c.kind AS target_kind,
                  r.reporter_id AS "reporter_id: Id", r.reason AS "reason: ReportReason", r.note,
                  (SELECT count(*) FROM reports o WHERE o.target_id = r.target_id AND o.status = 'open') AS "reports_on_target!",
                  r.created_at
           FROM reports r JOIN content c ON c.id = r.target_id
           WHERE r.status = 'open' AND r.id > $1
           ORDER BY r.id LIMIT $2"#,
        after.map_or(0, |c| c.0.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    Ok(Json(Page::from_overfetch(
        rows,
        request.limit(),
        |r: &OpenReport| Cursor(r.id),
    )))
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ReportResolution)]
pub enum Resolution {
    /// Nothing wrong; close the reports.
    Dismiss,
    /// Reject the item: only its author and staff still see it.
    Reject,
    /// Delete the item.
    Delete,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ResolveRequest {
    pub action: Resolution,
}

/// Resolves a report, and every other open report on the same item.
#[utoipa::path(
    post, path = "/moderation/reports/{id}/resolve", tag = "moderation", operation_id = "resolveReport",
    params(("id" = Id, Path)), request_body = ResolveRequest,
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn resolve(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<ResolveRequest>,
) -> ApiResult<StatusCode> {
    state
        .ext::<Acl>()
        .check(&viewer.roles, permissions::MODERATE)?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let report = sqlx::query!(
        r#"SELECT r.target_id AS "id: Id", c.author_id AS "author: Id", c.kind
           FROM reports r JOIN content c ON c.id = r.target_id
           WHERE r.id = $1 AND r.status = 'open'"#,
        id.get()
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(Error::from)?
    .ok_or(Error::not_found("report"))?;
    let target = report.id;
    match request.action {
        Resolution::Dismiss => {}
        Resolution::Reject => {
            sqlx::query!(
                "UPDATE content SET moderation = $2, updated_at = now() WHERE id = $1",
                target.get(),
                Moderation::Rejected as Moderation
            )
            .execute(&mut *tx)
            .await
            .map_err(Error::from)?;
        }
        Resolution::Delete => {
            una_content::set_state(&mut tx, target, ContentState::Deleted).await?
        }
    }
    let status = if matches!(request.action, Resolution::Dismiss) {
        "dismissed"
    } else {
        "actioned"
    };
    sqlx::query!(
        "UPDATE reports SET status = $2::text::report_status, handled_by = $3, handled_at = now()
         WHERE target_id = $1 AND status = 'open'",
        target.get(),
        status,
        viewer.account_id.get(),
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    una_acl::Record {
        action: match request.action {
            Resolution::Dismiss => "moderation.report_dismiss",
            Resolution::Reject => "moderation.report_reject",
            Resolution::Delete => "moderation.report_delete",
        },
        target: target.to_string(),
        details: serde_json::json!({ "report": id, "kind": report.kind }),
        account: Some(viewer.account_id),
        profile: viewer.profile_id,
        ip: ip.0,
        subject: una_acl::Subject::item(target, Some(report.author)),
        elevation: None,
    }
    .write_in(&mut tx, state.ids())
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PendingItem {
    pub id: Id,
    /// `post`, `discussion`, …; approve or reject it through its module.
    pub kind: String,
    pub author: Option<Profile>,
    pub card: Card,
    pub state: ContentState,
    pub created_at: DateTime<Utc>,
}

/// Items of every kind waiting for a moderator, oldest first. Moderators
/// only.
#[utoipa::path(get, path = "/moderation/pending", tag = "moderation", operation_id = "listPendingContent", params(PageRequest), responses((status = 200, body = Page<PendingItem>)))]
async fn pending(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<PendingItem>>> {
    state
        .ext::<Acl>()
        .check(&viewer.roles, permissions::MODERATE)?;
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query!(
        r#"SELECT id AS "id: Id", kind, author_id AS "author_id: Id", state AS "state: ContentState", created_at
           FROM content
           WHERE moderation = 'pending' AND state <> 'deleted' AND id > $1
           ORDER BY id LIMIT $2"#,
        after.map_or(0, |c| c.0.get()),
        request.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await
    .map_err(Error::from)?;
    let page = Page::from_overfetch(rows, request.limit(), |r| Cursor(r.id));
    let items: Vec<(Id, String)> = page.items.iter().map(|r| (r.id, r.kind.clone())).collect();
    // Moderators judge what waits by reading it, whatever its audience:
    // the queue is the reason, as a report is. An item whose audience
    // leaves the moderator out (private, friends', a group they aren't
    // in) is read with a record, one statement for the page, written
    // before the cards are served.
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let ids: Vec<Id> = page.items.iter().map(|r| r.id).collect();
    let shown = una_content::audience_shows(state.db(), &ctx, &ids).await?;
    let past: Vec<(String, una_acl::Subject)> = page
        .items
        .iter()
        .filter(|r| !shown.contains(&r.id))
        .map(|r| {
            (
                r.id.to_string(),
                una_acl::Subject::item(r.id, Some(r.author_id)),
            )
        })
        .collect();
    if !past.is_empty() {
        let reader = una_acl::Reader {
            account: viewer.account_id,
            profile: viewer.profile_id,
            session: viewer.session_id,
        };
        let mut conn = state.db().rw().acquire().await.map_err(Error::from)?;
        una_acl::audit::record_all_in(
            &mut conn,
            state.ids(),
            "moderation.read",
            reader,
            &past,
            serde_json::json!({ "via": "pending" }),
        )
        .await?;
    }
    let mut cards = state.ext::<Cards>().load(&state, &items).await?;
    let authors: Vec<Id> = page.items.iter().map(|r| r.author_id).collect();
    let profiles = una_identity::load_profiles_by_ids(&state, &authors).await?;
    Ok(Json(Page {
        items: page
            .items
            .into_iter()
            .map(|r| PendingItem {
                author: profiles.iter().find(|p| p.id == r.author_id).cloned(),
                card: cards.remove(&r.id).unwrap_or_default(),
                id: r.id,
                kind: r.kind,
                state: r.state,
                created_at: r.created_at,
            })
            .collect(),
        next_cursor: page.next_cursor,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ModerationDecision)]
pub enum Decision {
    Approve,
    Reject,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DecisionRequest {
    pub decision: Decision,
}

/// Approves or rejects an item of any kind waiting for a moderator, such as
/// one the spam check held. Its module learns of an approval through its
/// moderation hook. Moderators only.
#[utoipa::path(
    post, path = "/moderation/content/{id}", tag = "moderation", operation_id = "decidePendingContent",
    params(("id" = Id, Path)), request_body = DecisionRequest,
    responses(
        (status = 204, description = "Decided."),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`not_pending`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn decide(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<DecisionRequest>,
) -> ApiResult<StatusCode> {
    state
        .ext::<Acl>()
        .check(&viewer.roles, permissions::MODERATE)?;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    let item = una_content::load(&mut tx, id)
        .await?
        .filter(|item| item.state != ContentState::Deleted)
        .ok_or(Error::not_found("content"))?;
    if item.moderation != Moderation::Pending {
        return Err(Error::conflict("not_pending").into());
    }
    let decision = match request.decision {
        Decision::Approve => Moderation::Approved,
        Decision::Reject => Moderation::Rejected,
    };
    sqlx::query!(
        "UPDATE content SET moderation = $2, updated_at = now() WHERE id = $1",
        id.get(),
        decision as Moderation
    )
    .execute(&mut *tx)
    .await
    .map_err(Error::from)?;
    if decision == Moderation::Approved {
        let announce = match state.ext::<ModerationRegistry>().hooks(&item.kind) {
            Some(hooks) => hooks.approved(&state, &mut tx, &item).await?,
            // A kind without hooks, such as comments, isn't announced.
            None => false,
        };
        if announce && item.state == ContentState::Published {
            let event = una_content::ItemPublished::of(&item);
            una_kernel::publish(&mut tx, state.ids(), &event).await?;
        }
    }
    una_acl::Record {
        action: match request.decision {
            Decision::Approve => "moderation.approve",
            Decision::Reject => "moderation.reject",
        },
        target: id.to_string(),
        details: serde_json::json!({ "kind": item.kind }),
        account: Some(viewer.account_id),
        profile: viewer.profile_id,
        ip: ip.0,
        subject: una_acl::Subject::item(id, Some(item.author_id)),
        elevation: None,
    }
    .write_in(&mut tx, state.ids())
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}
