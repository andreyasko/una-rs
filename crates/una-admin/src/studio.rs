//! What Studio itself keeps and shows: the launcher's order, featured apps
//! and bookmarks, the counts on its tiles, and the dashboard.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use una_acl::Acl;
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Path, Problem, Valid};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{ANY_STUDIO, permissions, require_admin};

/// Counts on tiles stop here; Studio shows `99+`.
const NOTICE_CAP: i64 = 100;
const MODERATE: &str = "social.moderate";
/// The invitations module's queue of requests.
const INVITES: &str = "invites.manage";

/// Who opens Studio's frame (the launcher, its bookmarks and notices): any
/// Studio permission, `social.moderate` for the moderation app, or
/// `admin.assign_roles` for the accounts app.
const STUDIO_USERS: [&str; 3] = [ANY_STUDIO, MODERATE, crate::ASSIGN_ROLES];

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(launcher, set_order))
        .routes(routes!(feature, unfeature))
        .routes(routes!(bookmark, unbookmark))
        .routes(routes!(notices))
        .routes(routes!(dashboard))
}

/// Studio's frame is for accounts with a Studio role, for moderators and
/// for those who give member roles.
fn studio_user(state: &AppState, viewer: &Viewer) -> una_core::Result<crate::Allowed> {
    crate::holds_any(state, viewer, &STUDIO_USERS)
}

fn is_app(app: &str) -> bool {
    (1..=64).contains(&app.len())
        && app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
}

fn valid_app(app: &str) -> una_core::Result<()> {
    if is_app(app) {
        Ok(())
    } else {
        Err(Error::invalid("app", "invalid_app", "Name an app."))
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Launcher {
    /// Apps in the site's order; apps not listed follow in Studio's own order.
    pub order: Vec<String>,
    /// Apps pinned to every admin's dock.
    pub featured: Vec<String>,
    /// The viewer's own pins.
    pub bookmarks: Vec<String>,
}

/// The launcher's order, the site's featured apps and the viewer's bookmarks.
#[utoipa::path(get, path = "/admin/studio/launcher", tag = "admin", operation_id = "getLauncher", extensions(("x-una-permission" = json!(["studio", "social.moderate", "admin.assign_roles"]))), responses((status = 200, body = Launcher)))]
async fn launcher(State(state): State<AppState>, viewer: Viewer) -> ApiResult<Json<Launcher>> {
    studio_user(&state, &viewer)?;
    let db = state.db().ro();
    let apps = sqlx::query!("SELECT app, featured FROM studio_apps ORDER BY position, app")
        .fetch_all(db)
        .await?;
    let bookmarks = sqlx::query_scalar!(
        "SELECT app FROM studio_bookmarks WHERE account_id = $1 ORDER BY created_at",
        viewer.account_id.get(),
    )
    .fetch_all(db)
    .await?;
    Ok(Json(Launcher {
        featured: apps
            .iter()
            .filter(|a| a.featured)
            .map(|a| a.app.clone())
            .collect(),
        order: apps.into_iter().map(|a| a.app).collect(),
        bookmarks,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LauncherOrder {
    /// Every app, in the new order.
    pub apps: Vec<String>,
}

impl Validate for LauncherOrder {
    type Checked = Self;

    fn validate(self) -> Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        if self.apps.len() > 200 {
            checks.fail("apps", "too_many", "At most 200 apps.");
        } else if !self.apps.iter().all(|app| is_app(app)) {
            checks.fail("app", "invalid_app", "Name an app.");
        }
        checks.finish(self)
    }
}

/// Sets the launcher's order for everyone.
#[utoipa::path(
    put, path = "/admin/studio/launcher", tag = "admin", operation_id = "setLauncherOrder", request_body = LauncherOrder,
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    responses((status = 204), (status = 403, body = Problem, content_type = "application/problem+json")),
)]
async fn set_order(
    State(state): State<AppState>,
    viewer: Viewer,
    Valid(order): Valid<LauncherOrder>,
) -> ApiResult<StatusCode> {
    require_admin(&state, &viewer, permissions::APPS).await?;
    let positions: Vec<i32> = (0..order.apps.len() as i32).collect();
    // In app order, so two admins reordering at once lock the rows in the
    // same order rather than each waiting for the other.
    sqlx::query!(
        "INSERT INTO studio_apps (app, position)
         SELECT * FROM unnest($1::text[], $2::int[]) AS a(app, position) ORDER BY a.app
         ON CONFLICT (app) DO UPDATE SET position = EXCLUDED.position",
        &order.apps,
        &positions,
    )
    .execute(state.db().rw())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_featured(
    state: &AppState,
    viewer: &Viewer,
    app: &str,
    on: bool,
) -> ApiResult<StatusCode> {
    require_admin(state, viewer, permissions::APPS).await?;
    valid_app(app)?;
    sqlx::query!(
        "INSERT INTO studio_apps (app, position, featured)
         VALUES ($1, (SELECT coalesce(max(position) + 1, 0) FROM studio_apps), $2)
         ON CONFLICT (app) DO UPDATE SET featured = EXCLUDED.featured",
        app,
        on,
    )
    .execute(state.db().rw())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Pins an app to every admin's dock.
#[utoipa::path(put, path = "/admin/studio/featured/{app}", tag = "admin", operation_id = "featureApp", extensions(("x-una-permission" = json!(["studio.apps"]))), params(("app" = String, Path)), responses((status = 204)))]
async fn feature(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(app): Path<String>,
) -> ApiResult<StatusCode> {
    set_featured(&state, &viewer, &app, true).await
}

#[utoipa::path(delete, path = "/admin/studio/featured/{app}", tag = "admin", operation_id = "unfeatureApp", extensions(("x-una-permission" = json!(["studio.apps"]))), params(("app" = String, Path)), responses((status = 204)))]
async fn unfeature(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(app): Path<String>,
) -> ApiResult<StatusCode> {
    set_featured(&state, &viewer, &app, false).await
}

/// Pins an app to the viewer's own dock.
#[utoipa::path(put, path = "/admin/studio/bookmarks/{app}", tag = "admin", operation_id = "bookmarkApp", extensions(("x-una-permission" = json!(["studio", "social.moderate", "admin.assign_roles"]))), params(("app" = String, Path)), responses((status = 204)))]
async fn bookmark(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(app): Path<String>,
) -> ApiResult<StatusCode> {
    studio_user(&state, &viewer)?;
    valid_app(&app)?;
    // A dock has room for ten.
    sqlx::query!(
        "INSERT INTO studio_bookmarks (account_id, app)
         SELECT $1, $2 WHERE (SELECT count(*) FROM studio_bookmarks WHERE account_id = $1) < 10
         ON CONFLICT DO NOTHING",
        viewer.account_id.get(),
        app,
    )
    .execute(state.db().rw())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/admin/studio/bookmarks/{app}", tag = "admin", operation_id = "unbookmarkApp", extensions(("x-una-permission" = json!(["studio", "social.moderate", "admin.assign_roles"]))), params(("app" = String, Path)), responses((status = 204)))]
async fn unbookmark(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(app): Path<String>,
) -> ApiResult<StatusCode> {
    studio_user(&state, &viewer)?;
    sqlx::query!(
        "DELETE FROM studio_bookmarks WHERE account_id = $1 AND app = $2",
        viewer.account_id.get(),
        app,
    )
    .execute(state.db().rw())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Notices {
    /// Open reports and items waiting for approval, up to 100.
    pub moderation: i64,
    /// Requests for an invitation waiting for a decision, up to 100.
    pub invite_requests: i64,
    /// Background jobs that gave up, up to 100.
    pub failed_jobs: i64,
}

/// Counts for the launcher's tiles, each capped so a long queue costs nothing.
#[utoipa::path(get, path = "/admin/studio/notices", tag = "admin", operation_id = "getStudioNotices", extensions(("x-una-permission" = json!(["studio", "social.moderate", "admin.assign_roles"]))), responses((status = 200, body = Notices)))]
async fn notices(State(state): State<AppState>, viewer: Viewer) -> ApiResult<Json<Notices>> {
    let allowed = studio_user(&state, &viewer)?;
    let acl = state.ext::<Acl>();
    let moderator = allowed.holds(MODERATE);
    let studio = viewer.studio_permissions(&state);
    let configuration = studio.contains(permissions::CONFIGURATION);
    // Whoever the request routes let in: Invitations' part of Studio, or
    // member staff with `invites.manage`.
    let invites = state.modules().is_enabled("invites")
        && (studio.contains(permissions::EXTENSIONS) || acl.allows(&viewer.roles, INVITES));
    let row = sqlx::query!(
        r#"SELECT
             (SELECT count(*) FROM (SELECT 1 FROM reports WHERE status = 'open' LIMIT $1) r)
             + (SELECT count(*) FROM (SELECT 1 FROM content WHERE moderation = 'pending' AND state <> 'deleted' LIMIT $1) c)
               AS "moderation!",
             (SELECT count(*) FROM (SELECT 1 FROM invite_requests WHERE status = 'pending' LIMIT $1) i) AS "invites!",
             (SELECT count(*) FROM (SELECT 1 FROM jobs WHERE status = 'dead' LIMIT $1) j) AS "jobs!""#,
        NOTICE_CAP,
    )
    .fetch_one(state.db().ro())
    .await?;
    Ok(Json(Notices {
        moderation: if moderator {
            row.moderation.min(NOTICE_CAP)
        } else {
            0
        },
        invite_requests: if invites { row.invites } else { 0 },
        failed_jobs: if configuration { row.jobs } else { 0 },
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Dashboard {
    pub server: ServerInfo,
    pub users: UserCounts,
    /// Items by kind (posts, discussions, photos...), not counting deleted ones.
    pub content: Vec<KindCount>,
    pub storage: StorageUse,
    pub queues: QueueState,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ServerInfo {
    pub version: &'static str,
    /// The node id this process stamps into the ids it makes; no two
    /// running processes of a site share one. 0 in the moment it has none.
    pub node_id: u16,
    pub database: String,
    pub migrations: i64,
    pub last_migration: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserCounts {
    /// Exact below 100,000, an estimate above.
    pub accounts: i64,
    pub new_this_week: i64,
    /// Accounts with a session seen in the last five minutes.
    pub online: i64,
    /// Accounts with a session seen in the last day.
    pub active_today: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct KindCount {
    pub kind: String,
    pub count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorageUse {
    /// Uploaded files' bytes, originals only.
    pub files_bytes: i64,
    pub files: i64,
    pub database_bytes: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QueueState {
    pub jobs_waiting: i64,
    pub jobs_running: i64,
    pub jobs_failed: i64,
    /// Events not yet handed to their subscribers.
    pub events_waiting: i64,
    /// How long the oldest of those has waited, in seconds.
    pub oldest_event_secs: Option<i64>,
}

/// The site at a glance: the server, people, content, storage and queues.
#[utoipa::path(get, path = "/admin/dashboard", tag = "admin", operation_id = "getDashboard", extensions(("x-una-permission" = json!(["studio"]))), responses((status = 200, body = Dashboard)))]
async fn dashboard(State(state): State<AppState>, viewer: Viewer) -> ApiResult<Json<Dashboard>> {
    require_admin(&state, &viewer, ANY_STUDIO).await?;
    Ok(Json(load_dashboard(&state).await?))
}

/// The topic Studio's dashboard subscribes to: the dashboard again whenever
/// it changes, read every ten seconds by each node while anyone on it watches.
pub(crate) const DASHBOARD_TOPIC: &str = "admin.dashboard";

pub(crate) async fn live_dashboard(state: AppState, shutdown: tokio_util::sync::CancellationToken) {
    let mut last: Option<serde_json::Value> = None;
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(10));
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            () = shutdown.cancelled() => return,
        }
        let Some(hub) = state.try_ext::<una_realtime::Hub>() else {
            continue;
        };
        if !hub.listening(DASHBOARD_TOPIC) {
            last = None;
            continue;
        }
        match load_dashboard(&state).await {
            Ok(dashboard) => {
                let value = serde_json::to_value(&dashboard).unwrap_or_default();
                if last.as_ref() != Some(&value) {
                    hub.deliver_topic(DASHBOARD_TOPIC, &value);
                    last = Some(value);
                }
            }
            Err(e) => tracing::warn!(error = %e, "couldn't read the dashboard"),
        }
    }
}

async fn load_dashboard(state: &AppState) -> una_core::Result<Dashboard> {
    let db = state.db().ro();
    let week_ago = Id::min_at((state.clock().now() - Duration::days(7)).timestamp_millis());
    let row = sqlx::query!(
        r#"SELECT
             (SELECT CASE WHEN reltuples > 100000 THEN reltuples::bigint
                          ELSE (SELECT count(*) FROM accounts) END
              FROM pg_class WHERE oid = 'accounts'::regclass) AS "accounts!",
             (SELECT count(*) FROM accounts WHERE id >= $1) AS "new_week!",
             (SELECT count(DISTINCT account_id) FROM sessions
              WHERE last_seen_at > now() - interval '5 minutes' AND revoked_at IS NULL) AS "online!",
             (SELECT count(DISTINCT account_id) FROM sessions
              WHERE last_seen_at > now() - interval '1 day' AND revoked_at IS NULL) AS "today!",
             (SELECT coalesce(sum(bytes), 0)::bigint FROM account_storage) AS "files_bytes!",
             (SELECT coalesce(sum(files), 0)::bigint FROM account_storage) AS "files!",
             pg_database_size(current_database()) AS "db_bytes!",
             (SELECT count(*) FILTER (WHERE status = 'queued') FROM jobs) AS "queued!",
             (SELECT count(*) FILTER (WHERE status = 'running') FROM jobs) AS "running!",
             (SELECT count(*) FILTER (WHERE status = 'dead') FROM jobs) AS "dead!",
             (SELECT count(*) FROM outbox WHERE dispatched_at IS NULL) AS "events!",
             (SELECT extract(epoch FROM now() - min(created_at))::bigint FROM outbox WHERE dispatched_at IS NULL) AS oldest_event,
             current_setting('server_version') AS "pg!",
             (SELECT count(*) FROM _sqlx_migrations WHERE success) AS "migrations!",
             (SELECT max(installed_on) FROM _sqlx_migrations) AS last_migration"#,
        week_ago.get(),
    )
    .fetch_one(db)
    .await?;
    let content = sqlx::query_as!(
        KindCount,
        r#"SELECT kind, count(*) AS "count!" FROM content WHERE state <> 'deleted' GROUP BY kind ORDER BY 2 DESC"#
    )
    .fetch_all(db)
    .await?;
    Ok(Dashboard {
        server: ServerInfo {
            version: env!("CARGO_PKG_VERSION"),
            node_id: state.ids().node().unwrap_or_default(),
            database: format!("PostgreSQL {}", row.pg),
            migrations: row.migrations,
            last_migration: row.last_migration,
        },
        users: UserCounts {
            accounts: row.accounts,
            new_this_week: row.new_week,
            online: row.online,
            active_today: row.today,
        },
        content,
        storage: StorageUse {
            files_bytes: row.files_bytes,
            files: row.files,
            database_bytes: row.db_bytes,
        },
        queues: QueueState {
            jobs_waiting: row.queued,
            jobs_running: row.running,
            jobs_failed: row.dead,
            events_waiting: row.events,
            oldest_event_secs: row.oldest_event,
        },
    })
}
