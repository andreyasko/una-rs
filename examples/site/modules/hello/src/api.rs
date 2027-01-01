use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use una_acl::Acl;
use una_core::{Error, Id, Page, PageRequest};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Query};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{LIMIT_REACHED, Limits, permissions};

/// Longest greeting, in characters.
const MAX_BODY: usize = 280;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_greetings, create_greeting))
        .routes(routes!(delete_greeting))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Greeting {
    pub id: Id,
    /// Who left it.
    pub profile_id: Id,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewGreeting {
    /// 1 to 280 characters.
    pub body: String,
}

/// Where the next page starts: the last greeting shown.
#[derive(Debug, Serialize, Deserialize)]
struct After(Id);

/// Greetings in the viewer's workspace, newest first.
#[utoipa::path(
    get, path = "/hello/greetings", tag = "hello", operation_id = "listGreetings",
    params(PageRequest),
    security((), ("session" = []), ("bearer" = [])),
    responses((status = 200, body = Page<Greeting>)),
)]
async fn list_greetings(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<Greeting>>> {
    let after: Option<After> = request.after()?;
    let rows = sqlx::query_as!(
        Greeting,
        r#"SELECT g.id AS "id: Id", g.profile_id AS "profile_id: Id", g.body, g.created_at
           FROM hello_greetings g JOIN profiles p ON p.id = g.profile_id
           WHERE g.id < $1 AND p.workspace_id = $3 ORDER BY g.id DESC LIMIT $2"#,
        after.map_or(i64::MAX, |a| a.0.get()),
        request.fetch_limit(),
        viewer.workspace_id().get(),
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(Json(Page::from_overfetch(rows, request.limit(), |g| {
        After(g.id)
    })))
}

/// Leaves a greeting as the viewer's profile.
#[utoipa::path(
    post, path = "/hello/greetings", tag = "hello", operation_id = "createGreeting",
    request_body = NewGreeting,
    responses(
        (status = 201, body = Greeting),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 409, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_greeting(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(limits): Ext<Limits>,
    viewer: Viewer,
    Json(input): Json<NewGreeting>,
) -> ApiResult<(StatusCode, Json<Greeting>)> {
    let profile = viewer.require_profile()?;
    acl.check(&viewer.roles, permissions::GREET)?;
    let body = input.body.trim();
    if body.is_empty() {
        return Err(Error::invalid("body", "required", "Say something.").into());
    }
    if body.chars().count() > MAX_BODY {
        return Err(Error::invalid("body", "too_long", "At most 280 characters.").into());
    }
    let max = i64::from(limits.0.max_greetings);
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    // Two requests from one profile at once would both count fewer than
    // the limit and both insert; this lock, held until the transaction
    // ends, makes them take turns.
    sqlx::query_scalar!(
        r#"SELECT 1 AS "locked!" FROM pg_advisory_xact_lock(hashtextextended('hello.greetings', $1))"#,
        profile.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    let kept = sqlx::query_scalar!(
        r#"SELECT count(*) AS "kept!" FROM hello_greetings WHERE profile_id = $1"#,
        profile.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if kept >= max {
        return Err(Error::conflict(LIMIT_REACHED).into());
    }
    let created_at = sqlx::query_scalar!(
        "INSERT INTO hello_greetings (id, profile_id, body) VALUES ($1, $2, $3)
         RETURNING created_at",
        id.get(),
        profile.get(),
        body,
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(Greeting {
            id,
            profile_id: profile,
            body: body.to_owned(),
            created_at,
        }),
    ))
}

/// Takes back one of the viewer's greetings.
#[utoipa::path(
    delete, path = "/hello/greetings/{id}", tag = "hello", operation_id = "deleteGreeting",
    params(("id" = Id, Path)),
    responses(
        (status = 204),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_greeting(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let profile = viewer.require_profile()?;
    // Only its author takes a greeting back: the row goes only when both
    // match, and an answer of nothing says which didn't.
    let deleted = sqlx::query!(
        "DELETE FROM hello_greetings WHERE id = $1 AND profile_id = $2",
        id.get(),
        profile.get(),
    )
    .execute(state.db().rw())
    .await?;
    if deleted.rows_affected() == 1 {
        return Ok(StatusCode::NO_CONTENT);
    }
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM hello_greetings g JOIN profiles p ON p.id = g.profile_id
                          WHERE g.id = $1 AND p.workspace_id = $2) AS "exists!""#,
        id.get(),
        viewer.workspace_id.get(),
    )
    .fetch_one(state.db().rw())
    .await?;
    Err(if exists {
        Error::forbidden("not_author")
    } else {
        Error::not_found("greeting")
    }
    .into())
}
