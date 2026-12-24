//! What a profile's new items start from unless they say otherwise: the
//! audience a new item gets when its write names none, one for every kind
//! (UNA's `sys_privacy_defaults` keeps one per action, more than anyone
//! sets). It belongs to the acting profile, as its notification settings
//! do, and composers start from it.

use axum::extract::State;
use serde::{Deserialize, Serialize};
use una_content::Audience;
use una_core::validate::Checks;
use una_core::{FieldError, Id, Result, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Json, Problem, Valid};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(get_defaults, update_defaults))
}

/// The audiences a profile may make its default: those an item outside a
/// group may have and that need nothing more. `context` needs a group and
/// `selected` its picks, so each is chosen for one item at a time.
pub const DEFAULT_AUDIENCES: [Audience; 5] = [
    Audience::Public,
    Audience::Members,
    Audience::Followers,
    Audience::Friends,
    Audience::Private,
];

/// The acting profile's defaults for new items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ContentDefaults {
    /// Who sees a new item whose write names no `audience`, outside a
    /// group: `public`, `members`, `followers`, `friends` or `private`
    /// (`public` until the profile chooses). In a group the group decides,
    /// as it does for an audience named.
    pub audience: Audience,
}

impl Validate for ContentDefaults {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.fail_if(
            !DEFAULT_AUDIENCES.contains(&self.audience),
            "audience",
            "audience_not_allowed",
            "Choose public, members, followers, friends or private.",
        );
        checks.finish(self)
    }
}

/// The audience profile `author`'s new items get outside a group when the
/// write names none.
pub async fn default_audience(state: &AppState, author: Id) -> Result<Audience> {
    Ok(sqlx::query_scalar!(
        r#"SELECT audience AS "audience: Audience" FROM content_defaults WHERE profile_id = $1"#,
        author.get(),
    )
    .fetch_optional(state.db().ro())
    .await?
    .unwrap_or(Audience::Public))
}

/// The acting profile's defaults for new items: the audience an item gets
/// when its write names none, which composers start from.
#[utoipa::path(
    get, path = "/me/content-defaults", tag = "social", operation_id = "getContentDefaults",
    responses((status = 200, body = ContentDefaults)),
)]
async fn get_defaults(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<ContentDefaults>> {
    let profile = viewer.require_profile()?;
    Ok(Json(ContentDefaults {
        audience: default_audience(&state, profile).await?,
    }))
}

/// Changes the acting profile's defaults for new items; answers them. Items
/// already written keep their audiences.
#[utoipa::path(
    put, path = "/me/content-defaults", tag = "social", operation_id = "updateContentDefaults",
    request_body = ContentDefaults,
    responses(
        (status = 200, body = ContentDefaults),
        (status = 422, description = "`audience_not_allowed` (`audience`): `context` or `selected`, which an item takes only with its group or its picks.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_defaults(
    State(state): State<AppState>,
    viewer: Viewer,
    Valid(request): Valid<ContentDefaults>,
) -> ApiResult<Json<ContentDefaults>> {
    let profile = viewer.require_profile()?;
    sqlx::query!(
        "INSERT INTO content_defaults (profile_id, audience) VALUES ($1, $2)
         ON CONFLICT (profile_id) DO UPDATE SET audience = EXCLUDED.audience, updated_at = now()",
        profile.get(),
        request.audience as Audience,
    )
    .execute(state.db().rw())
    .await?;
    Ok(Json(request))
}

/// Drops a deleted profile's defaults, which only it wrote with.
pub(crate) async fn forget(state: &AppState, profile: Id) -> Result<()> {
    sqlx::query!(
        "DELETE FROM content_defaults WHERE profile_id = $1",
        profile.get(),
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}
