//! `POST /me/export`, `GET /me/export`, `DELETE /me/export` and the download.

use axum::body::Body;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use futures::TryStreamExt;
use object_store::ObjectStoreExt;
use object_store::path::Path as StorePath;
use serde::{Deserialize, Serialize};
use una_core::{Error, Id};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, ClientIp, Json, Problem, Query};
use una_kernel::{AppState, Enqueue};
use una_media::Storage;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::Exports;
use crate::build::Build;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(my_export, request_export, delete_export))
        .routes(routes!(download_export))
}

/// How often an account may ask for an export: one that didn't fail in the
/// last day keeps it from asking again.
const ONCE_IN_SECS: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "export_state", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ExportState {
    /// Being put together; a mail says when it's ready.
    Building,
    /// Ready to download until `expires_at`.
    Ready,
    /// It couldn't be made; another may be asked for at once.
    Failed,
}

/// An export of the account's data.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DataExport {
    pub id: Id,
    pub state: ExportState,
    pub requested_at: DateTime<Utc>,
    pub ready_at: Option<DateTime<Utc>>,
    /// When it is deleted: `export.keep_days` after it was ready (or
    /// failed); `null` while building.
    pub expires_at: Option<DateTime<Utc>>,
    /// The archive's size in bytes, once ready.
    pub size: Option<i64>,
    /// While ready: a link that downloads the archive (a zip) for this
    /// account's sessions, working for `export.link_ttl_secs` (ten minutes
    /// by default). Ask again for a new one; never stored or mailed.
    pub download_url: Option<String>,
}

/// The account's export, if it has one that hasn't been deleted yet.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MyExport {
    /// The latest, building, ready or failed.
    pub export: Option<DataExport>,
    /// When another may be asked for, if not now: a day after the last
    /// that didn't fail, whether it's kept or was deleted early.
    pub next_request_at: Option<DateTime<Utc>>,
}

struct Row {
    id: Id,
    state: ExportState,
    requested_at: DateTime<Utc>,
    ready_at: Option<DateTime<Utc>>,
    expires_at: Option<DateTime<Utc>>,
    size: Option<i64>,
}

impl Row {
    fn answer(self, state: &AppState, account: Id) -> DataExport {
        let download_url = (self.state == ExportState::Ready).then(|| {
            let exports = state.ext::<Exports>();
            let expires = state.clock().now().timestamp() + exports.config.link_ttl_secs as i64;
            exports.link(self.id, account, expires)
        });
        DataExport {
            id: self.id,
            state: self.state,
            requested_at: self.requested_at,
            ready_at: self.ready_at,
            expires_at: self.expires_at,
            size: self.size,
            download_url,
        }
    }
}

/// The account's latest export with a link to download it when it's
/// ready, and when another may be asked for.
#[utoipa::path(
    get, path = "/me/export", tag = "account", operation_id = "getMyExport",
    extensions(("x-una-secret" = json!(true))),
    responses((status = 200, body = MyExport)),
)]
async fn my_export(State(state): State<AppState>, viewer: Viewer) -> ApiResult<Json<MyExport>> {
    let row = sqlx::query_as!(
        Row,
        r#"SELECT id AS "id: Id", state AS "state: ExportState", requested_at, ready_at, expires_at, size
           FROM exports
           WHERE account_id = $1 AND (expires_at IS NULL OR expires_at > now())
           ORDER BY requested_at DESC LIMIT 1"#,
        viewer.account_id.get(),
    )
    .fetch_optional(state.db().ro())
    .await
    .map_err(Error::from)?;
    // The last that counts toward the day: one that didn't fail, kept or
    // deleted early.
    let counted = sqlx::query_scalar!(
        r#"SELECT max(t.at) AS at FROM (
               SELECT requested_at AS at FROM exports WHERE account_id = $1 AND state <> 'failed'
               UNION ALL
               SELECT requested_at FROM export_deleted WHERE account_id = $1
           ) t"#,
        viewer.account_id.get(),
    )
    .fetch_one(state.db().ro())
    .await
    .map_err(Error::from)?;
    let next_request_at = counted
        .map(|at| at + chrono::Duration::seconds(ONCE_IN_SECS))
        .filter(|at| *at > Utc::now());
    Ok(Json(MyExport {
        export: row.map(|r| r.answer(&state, viewer.account_id)),
        next_request_at,
    }))
}

/// Asks for an export of the account's data: everything the site holds
/// about the account and its profiles, built in the background and mailed
/// about when ready. Needs this session's recent confirmation; once a day
/// (a failed one doesn't count).
#[utoipa::path(
    post, path = "/me/export", tag = "account", operation_id = "requestExport",
    responses(
        (status = 202, body = DataExport),
        (status = 403, description = "`confirmation_required`: this session hasn't confirmed it's the account's owner in the last ten minutes.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`export_in_progress`: one is being built.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "One was asked for in the last day; `Retry-After` says when another may be.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn request_export(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
) -> ApiResult<(StatusCode, Json<DataExport>)> {
    if !una_identity::recently_confirmed(&state, viewer.session_id).await? {
        return Err(Error::forbidden("confirmation_required").into());
    }
    let account = viewer.account_id;
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    // Locked, so two requests at once can't both pass the check.
    sqlx::query!(
        "SELECT id FROM accounts WHERE id = $1 FOR UPDATE",
        account.get()
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(Error::from)?;
    let last = sqlx::query_scalar!(
        r#"SELECT ceil(extract(epoch FROM t.at + make_interval(secs => $2) - now()))::bigint
                  AS "wait!"
           FROM (SELECT requested_at AS at FROM exports WHERE account_id = $1 AND state <> 'failed'
                 UNION ALL
                 SELECT requested_at FROM export_deleted WHERE account_id = $1) t
           WHERE t.at > now() - make_interval(secs => $2)
           ORDER BY t.at DESC LIMIT 1"#,
        account.get(),
        ONCE_IN_SECS as f64,
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(Error::from)?;
    if let Some(wait) = last {
        return Err(Error::RateLimited {
            retry_after_secs: wait.max(1) as u64,
        }
        .into());
    }
    let id = state.new_id()?;
    let row = sqlx::query_as!(
        Row,
        r#"INSERT INTO exports (id, account_id) VALUES ($1, $2)
           RETURNING id AS "id: Id", state AS "state: ExportState", requested_at, ready_at,
                     expires_at, size"#,
        id.get(),
        account.get(),
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "export_in_progress"))?;
    Enqueue::new(&Build { export: id })
        .map_err(Error::Internal)?
        .send(&mut tx, state.ids())
        .await?;
    una_acl::Record {
        action: "account.export",
        target: account.to_string(),
        details: serde_json::json!({ "export": id }),
        account: Some(account),
        profile: viewer.profile_id,
        ip: ip.0,
        subject: una_acl::Subject::account(account),
        elevation: None,
    }
    .write_in(&mut tx, state.ids())
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok((StatusCode::ACCEPTED, Json(row.answer(&state, account))))
}

/// Deletes the account's copies of its data before their time: every
/// export that is ready or failed, its archive first, then its row, and
/// the links given for it stop working. Only the account's own copy goes,
/// so no confirmation is asked for; the deletion is recorded in the
/// account's audit log. One deleted still counts toward the day it was
/// asked for.
#[utoipa::path(
    delete, path = "/me/export", tag = "account", operation_id = "deleteMyExport",
    responses(
        (status = 204, description = "Deleted, with its archive."),
        (status = 404, description = "The account has no export kept.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`export_in_progress`: one is being built; it can be deleted once it's ready.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_export(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
) -> ApiResult<StatusCode> {
    let account = viewer.account_id;
    let db = state.db().rw();
    let mine = sqlx::query!(
        r#"SELECT id AS "id: Id", state AS "state: ExportState",
                  coalesce(expires_at > now(), true) AS "kept!"
           FROM exports WHERE account_id = $1"#,
        account.get(),
    )
    .fetch_all(db)
    .await
    .map_err(Error::from)?;
    // A build writes its archive before it's marked ready: deleting it
    // meanwhile would leave the archive with no row to find it by.
    if mine.iter().any(|e| e.state == ExportState::Building) {
        return Err(Error::conflict("export_in_progress").into());
    }
    if !mine.iter().any(|e| e.kept) {
        return Err(Error::not_found("export").into());
    }
    // Files first: one whose files couldn't go keeps its row, for the
    // next try or the prune.
    for export in &mine {
        crate::build::delete_objects(&state, export.id)
            .await
            .map_err(Error::Internal)?;
    }
    let ids: Vec<i64> = mine.iter().map(|e| e.id.get()).collect();
    let mut tx = db.begin().await.map_err(Error::from)?;
    let gone = sqlx::query!(
        r#"DELETE FROM exports WHERE id = ANY($1) AND account_id = $2 AND state <> 'building'
           RETURNING id AS "id: Id", state AS "state: ExportState", requested_at"#,
        &ids,
        account.get(),
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(Error::from)?;
    if let Some(counted) = gone
        .iter()
        .filter(|e| e.state != ExportState::Failed)
        .map(|e| e.requested_at)
        .max()
    {
        sqlx::query!(
            "INSERT INTO export_deleted (account_id, requested_at) VALUES ($1, $2)
             ON CONFLICT (account_id) DO UPDATE
             SET requested_at = greatest(export_deleted.requested_at, EXCLUDED.requested_at)",
            account.get(),
            counted,
        )
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;
    }
    una_acl::Record {
        action: "account.export_delete",
        target: account.to_string(),
        details: serde_json::json!({ "exports": gone.iter().map(|e| e.id).collect::<Vec<_>>() }),
        account: Some(account),
        profile: viewer.profile_id,
        ip: ip.0,
        subject: una_acl::Subject::account(account),
        elevation: None,
    }
    .write_in(&mut tx, state.ids())
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DownloadLink {
    pub id: Id,
    pub expires: i64,
    pub signature: String,
}

/// Sends the archive of a ready export, from the link `getMyExport` gave:
/// only to the account's own sessions, only while the link works and the
/// export is kept. Each download is recorded in the account's audit log.
#[utoipa::path(
    get, path = "/me/export/download", tag = "account", operation_id = "downloadExport",
    params(DownloadLink),
    responses(
        (status = 200, description = "The archive, a zip.", content_type = "application/zip"),
        (status = 404, description = "No such export of this account's, or the link has expired.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn download_export(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Query(link): Query<DownloadLink>,
) -> ApiResult<Response> {
    let exports = state.ext::<Exports>();
    let now = state.clock().now().timestamp();
    if !exports.verify(
        link.id,
        viewer.account_id,
        link.expires,
        &link.signature,
        now,
    ) {
        return Err(Error::not_found("export").into());
    }
    // From the primary: an export deleted a moment ago isn't sent.
    let row = sqlx::query!(
        r#"SELECT storage_key AS "storage_key!", requested_at FROM exports
           WHERE id = $1 AND account_id = $2 AND state = 'ready' AND expires_at > now()"#,
        link.id.get(),
        viewer.account_id.get(),
    )
    .fetch_optional(state.db().rw())
    .await
    .map_err(Error::from)?
    .ok_or(Error::not_found("export"))?;
    let object = state
        .ext::<Storage>()
        .objects()
        .get(&StorePath::from(row.storage_key.as_str()))
        .await
        .map_err(|e| match e {
            object_store::Error::NotFound { .. } => Error::not_found("export"),
            e => Error::Internal(e.into()),
        })?;
    // Recorded before a byte is sent: an archive of everything is what a
    // session someone took would want.
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    una_acl::Record {
        action: "account.export_download",
        target: viewer.account_id.to_string(),
        details: serde_json::json!({ "export": link.id }),
        account: Some(viewer.account_id),
        profile: viewer.profile_id,
        ip: ip.0,
        subject: una_acl::Subject::account(viewer.account_id),
        elevation: None,
    }
    .write_in(&mut tx, state.ids())
    .await?;
    tx.commit().await.map_err(Error::from)?;
    let length = object.meta.size;
    let stream = object.into_stream().map_err(std::io::Error::other);
    let name = format!("data-{}.zip", row.requested_at.format("%Y-%m-%d"));
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (header::CONTENT_LENGTH, length.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}
