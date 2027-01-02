//! What Studio itself keeps and shows: the launcher's order, featured apps,
//! categories, bookmarks, the counts on its tiles, and the dashboard.

use std::collections::BTreeSet;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_acl::Acl;
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Valid};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{ANY_STUDIO, audit_in, permissions, require_admin, require_admin_change};

/// The seven canonical single-word Launcher categories. A row in
/// `studio_categories` with one of these keys overrides that built-in
/// category's order, optional title, or Studio-role visibility; leaving
/// `title` empty (`null`) keeps its localized built-in name.
const BUILTIN_CATEGORIES: [&str; 7] = [
    "appearance",
    "structure",
    "content",
    "actors",
    "system",
    "agents",
    "extensions",
];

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
        .routes(routes!(create_category))
        .routes(routes!(update_category, delete_category))
        .routes(routes!(set_app_category))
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

fn builtin_position(key: &str) -> Option<i32> {
    BUILTIN_CATEGORIES
        .iter()
        .position(|k| *k == key)
        .and_then(|i| i32::try_from(i).ok())
}

fn is_category_key(key: &str) -> bool {
    (1..=48).contains(&key.len())
        && key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn is_role_key(key: &str) -> bool {
    (2..=32).contains(&key.len())
        && key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn check_category_title(checks: &mut Checks, title: &str) {
    let trimmed = title.trim();
    checks.fail_if(
        trimmed.is_empty() || trimmed.chars().count() > 64,
        "title",
        "invalid_title",
        "Use 1 to 64 characters.",
    );
}

fn check_visible_roles(checks: &mut Checks, roles: &[String]) {
    checks.fail_if(
        roles.len() > 50 || !roles.iter().all(|r| is_role_key(r)),
        "visible_to_roles",
        "invalid_role",
        "Name up to 50 Studio role keys.",
    );
}

async fn normalize_roles(
    tx: &mut sqlx::PgConnection,
    roles: Vec<String>,
) -> una_core::Result<Vec<String>> {
    let list: Vec<String> = roles
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if list.is_empty() {
        return Ok(list);
    }
    let found = sqlx::query_scalar!("SELECT key FROM studio_roles WHERE key = ANY($1)", &list)
        .fetch_all(&mut *tx)
        .await?;
    if found.len() != list.len() {
        return Err(Error::not_found("studio role"));
    }
    Ok(list)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LauncherCategory {
    pub key: String,
    /// Custom category label; `null` on a built-in category key keeps its
    /// localized built-in title.
    pub title: Option<String>,
    pub position: i32,
    /// Studio roles that see this category in Studio's Launcher and App
    /// Switcher. Empty means every operator with access to Studio sees it.
    /// Always a UI grouping hint; API authorization stays on each route's
    /// `x-una-permission`.
    pub visible_to_roles: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AppCategory {
    pub app: String,
    pub category: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Launcher {
    /// Apps in the site's order; apps not listed follow in Studio's own order.
    pub order: Vec<String>,
    /// Apps pinned to every admin's dock.
    pub featured: Vec<String>,
    /// The viewer's own pins.
    pub bookmarks: Vec<String>,
    /// Custom categories (and any built-in categories given custom order,
    /// title, or role visibility), filtered to what this viewer sees.
    /// Operators holding `studio.apps` receive every category so they can
    /// manage them.
    pub categories: Vec<LauncherCategory>,
    /// Explicit app-to-category placements; apps not listed stay in their
    /// built-in category.
    pub app_categories: Vec<AppCategory>,
    /// Keys of categories hidden from this viewer by `visible_to_roles`
    /// (always empty for operators holding `studio.apps`).
    pub hidden_categories: Vec<String>,
}

/// The launcher's order, featured apps, bookmarks, categories and role visibility.
#[utoipa::path(get, path = "/admin/studio/launcher", tag = "admin", operation_id = "getLauncher", extensions(("x-una-permission" = json!(["studio", "social.moderate", "admin.assign_roles"]))), responses((status = 200, body = Launcher)))]
async fn launcher(State(state): State<AppState>, viewer: Viewer) -> ApiResult<Json<Launcher>> {
    studio_user(&state, &viewer)?;
    let can_manage = viewer
        .studio_permissions(&state)
        .contains(permissions::APPS);
    let db = state.db().ro();
    let apps =
        sqlx::query!("SELECT app, featured, category FROM studio_apps ORDER BY position, app")
            .fetch_all(db)
            .await?;
    let bookmarks = sqlx::query_scalar!(
        "SELECT app FROM studio_bookmarks WHERE account_id = $1 ORDER BY created_at",
        viewer.account_id.get(),
    )
    .fetch_all(db)
    .await?;
    let raw_categories = sqlx::query!(
        "SELECT key, title, position, visible_to_roles
         FROM studio_categories
         ORDER BY position, key"
    )
    .fetch_all(db)
    .await?;
    let mut categories = Vec::with_capacity(raw_categories.len());
    let mut hidden_categories = Vec::new();
    for row in raw_categories {
        let visible = can_manage
            || row.visible_to_roles.is_empty()
            || row
                .visible_to_roles
                .iter()
                .any(|role| viewer.studio_roles.contains(role));
        if visible {
            categories.push(LauncherCategory {
                key: row.key,
                title: row.title,
                position: row.position,
                visible_to_roles: row.visible_to_roles,
            });
        } else {
            hidden_categories.push(row.key);
        }
    }
    let app_categories = apps
        .iter()
        .filter_map(|a| {
            a.category.as_ref().map(|category| AppCategory {
                app: a.app.clone(),
                category: category.clone(),
            })
        })
        .collect();
    Ok(Json(Launcher {
        featured: apps
            .iter()
            .filter(|a| a.featured)
            .map(|a| a.app.clone())
            .collect(),
        order: apps.into_iter().map(|a| a.app).collect(),
        bookmarks,
        categories,
        app_categories,
        hidden_categories,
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

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewStudioCategory {
    /// Lowercase letters, digits, `_` and `-`, starting with a letter (`system`, `operations`).
    #[schema(example = "system")]
    pub key: String,
    /// Display title (1 to 64 characters). May be `null` only when overriding a
    /// built-in category key, which keeps its localized built-in title.
    #[serde(default)]
    #[schema(example = "Operations")]
    pub title: Option<String>,
    #[serde(default)]
    pub position: i32,
    /// Studio role keys that see this category; empty shows it to everyone.
    #[serde(default)]
    #[schema(example = json!([]))]
    pub visible_to_roles: Vec<String>,
}

impl Validate for NewStudioCategory {
    type Checked = Self;

    fn validate(self) -> Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            !is_category_key(&self.key),
            "key",
            "invalid_key",
            "Use 1 to 48 lowercase letters, digits, _ and -, starting with a letter.",
        );
        match self.title.as_deref() {
            Some(title) => check_category_title(&mut checks, title),
            None if builtin_position(&self.key).is_none() => {
                checks.fail("title", "invalid_title", "Use 1 to 64 characters.");
            }
            None => {}
        }
        check_visible_roles(&mut checks, &self.visible_to_roles);
        checks.finish(self)
    }
}

/// Adds a custom Launcher category (or records custom order, title or role
/// visibility for a built-in category).
#[utoipa::path(
    post, path = "/admin/studio/categories", tag = "admin", operation_id = "createStudioCategory",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    request_body = NewStudioCategory,
    responses(
        (status = 201, body = LauncherCategory),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "An unknown Studio role in `visible_to_roles`.", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`category_taken`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(input): Valid<NewStudioCategory>,
) -> ApiResult<(StatusCode, Json<LauncherCategory>)> {
    let by = require_admin_change(&state, &viewer, permissions::APPS).await?;
    let title = input.title.map(|t| t.trim().to_owned());
    let mut tx = state.db().rw().begin().await?;
    let roles = normalize_roles(&mut tx, input.visible_to_roles).await?;
    sqlx::query!(
        "INSERT INTO studio_categories (key, title, position, visible_to_roles)
         VALUES ($1, $2, $3, $4)",
        input.key,
        title,
        input.position,
        &roles,
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| Error::taken(e, "category_taken"))?;
    let details = json!({
        "title": title,
        "position": input.position,
        "visible_to_roles": roles,
    });
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "studio_category.create",
        &input.key,
        details,
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(LauncherCategory {
            key: input.key,
            title,
            position: input.position,
            visible_to_roles: roles,
        }),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateStudioCategory {
    /// New title; `null` clears a built-in category's custom label back to its
    /// localized default.
    #[serde(default, deserialize_with = "una_core::nullable")]
    #[schema(value_type = Option<String>, example = "Operations")]
    pub title: Option<Option<String>>,
    pub position: Option<i32>,
    /// Studio role keys that see this category; `[]` shows it to everyone.
    #[schema(example = json!([]))]
    pub visible_to_roles: Option<Vec<String>>,
}

impl Validate for UpdateStudioCategory {
    type Checked = Self;

    fn validate(self) -> Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        if let Some(Some(title)) = &self.title {
            check_category_title(&mut checks, title);
        }
        if let Some(roles) = &self.visible_to_roles {
            check_visible_roles(&mut checks, roles);
        }
        checks.finish(self)
    }
}

/// Updates a Launcher category's title, position or Studio-role visibility.
#[utoipa::path(
    patch, path = "/admin/studio/categories/{key}", tag = "admin", operation_id = "updateStudioCategory",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    params(("key" = String, Path)),
    request_body = UpdateStudioCategory,
    responses(
        (status = 200, body = LauncherCategory),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Valid(input): Valid<UpdateStudioCategory>,
) -> ApiResult<Json<LauncherCategory>> {
    let by = require_admin_change(&state, &viewer, permissions::APPS).await?;
    let mut tx = state.db().rw().begin().await?;
    let current = sqlx::query!(
        "SELECT title, position, visible_to_roles
         FROM studio_categories WHERE key = $1 FOR UPDATE",
        key,
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("studio category"))?;
    let title = match input.title {
        None => current.title,
        Some(None) if builtin_position(&key).is_some() => None,
        Some(None) => {
            return Err(Error::invalid("title", "invalid_title", "Name the category.").into());
        }
        Some(Some(t)) => Some(t.trim().to_owned()),
    };
    let position = input.position.unwrap_or(current.position);
    let roles = match input.visible_to_roles {
        Some(roles) => normalize_roles(&mut tx, roles).await?,
        None => current.visible_to_roles,
    };
    sqlx::query!(
        "UPDATE studio_categories
         SET title = $2, position = $3, visible_to_roles = $4
         WHERE key = $1",
        key,
        title,
        position,
        &roles,
    )
    .execute(&mut *tx)
    .await?;
    let details = json!({
        "title": title,
        "position": position,
        "visible_to_roles": roles,
    });
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "studio_category.update",
        &key,
        details,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(LauncherCategory {
        key,
        title,
        position,
        visible_to_roles: roles,
    }))
}

/// Removes a custom category (or resets a built-in category's overrides),
/// returning any apps assigned to it back to their built-in defaults.
#[utoipa::path(
    delete, path = "/admin/studio/categories/{key}", tag = "admin", operation_id = "deleteStudioCategory",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    params(("key" = String, Path)),
    responses(
        (status = 204),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::APPS).await?;
    let mut tx = state.db().rw().begin().await?;
    let deleted = sqlx::query!(
        "DELETE FROM studio_categories WHERE key = $1 RETURNING title",
        key,
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("studio category"))?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "studio_category.delete",
        &key,
        json!({ "title": deleted.title }),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetAppCategory {
    /// Target category key (a row in `studio_categories` or one of the seven
    /// built-in categories); `null` returns the app to its built-in default.
    #[serde(default)]
    #[schema(example = "system")]
    pub category: Option<String>,
}

impl Validate for SetAppCategory {
    type Checked = Self;

    fn validate(self) -> Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        if let Some(category) = &self.category {
            checks.fail_if(
                !is_category_key(category),
                "category",
                "invalid_key",
                "Use 1 to 48 lowercase letters, digits, _ and -, starting with a letter.",
            );
        }
        checks.finish(self)
    }
}

/// Moves a Studio app into a Launcher category (or resets it to its built-in
/// default when `category` is `null`).
#[utoipa::path(
    put, path = "/admin/studio/apps/{app}/category", tag = "admin", operation_id = "setAppCategory",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    params(("app" = String, Path)),
    request_body = SetAppCategory,
    responses(
        (status = 204),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Unknown category key.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_app_category(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(app): Path<String>,
    Valid(input): Valid<SetAppCategory>,
) -> ApiResult<StatusCode> {
    let by = require_admin_change(&state, &viewer, permissions::APPS).await?;
    valid_app(&app)?;
    let mut tx = state.db().rw().begin().await?;
    if let Some(category) = &input.category {
        let exists = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM studio_categories WHERE key = $1) AS "exists!""#,
            category,
        )
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            let Some(pos) = builtin_position(category) else {
                return Err(Error::not_found("studio category").into());
            };
            sqlx::query!(
                "INSERT INTO studio_categories (key, title, position)
                 VALUES ($1, NULL, $2)
                 ON CONFLICT (key) DO NOTHING",
                category,
                pos,
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    sqlx::query!(
        "INSERT INTO studio_apps (app, position, category)
         VALUES ($1, (SELECT coalesce(max(position) + 1, 0) FROM studio_apps), $2)
         ON CONFLICT (app) DO UPDATE SET category = EXCLUDED.category",
        app,
        input.category,
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "studio_app.categorize",
        &app,
        json!({ "category": input.category }),
    )
    .await?;
    tx.commit().await?;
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

/// Drops a deleted account's own dock.
pub(crate) async fn forget_bookmarks(state: &AppState, account: Id) -> anyhow::Result<()> {
    sqlx::query!(
        "DELETE FROM studio_bookmarks WHERE account_id = $1",
        account.get(),
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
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
async fn notices(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
) -> ApiResult<Json<Notices>> {
    let allowed = studio_user(&state, &viewer)?;
    let moderator = allowed.holds(MODERATE);
    let studio = viewer.studio_permissions(&state);
    let configuration = studio.contains(permissions::CONFIGURATION);
    // Whoever the request routes let in: Invitations' part of Studio, or
    // member staff with `invites.manage`.
    let invites = state.modules().is_enabled("invites")
        && (studio.contains(permissions::EXTENSIONS) || acl.allows(&viewer.roles, INVITES));
    let row = sqlx::query!(
        r#"SELECT
             (SELECT count(*) FROM (SELECT 1 FROM reports o JOIN profiles p ON p.id = o.reporter_id
                                    WHERE o.status = 'open' AND p.workspace_id = $2 LIMIT $1) r)
             + (SELECT count(*) FROM (SELECT 1 FROM content WHERE moderation = 'pending' AND state <> 'deleted'
                                      AND workspace_id = $2 LIMIT $1) c)
               AS "moderation!",
             (SELECT count(*) FROM (SELECT 1 FROM invite_requests WHERE status = 'pending' LIMIT $1) i) AS "invites!",
             (SELECT count(*) FROM (SELECT 1 FROM jobs WHERE status = 'dead' LIMIT $1) j) AS "jobs!""#,
        NOTICE_CAP,
        viewer.workspace_id.get(),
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
