//! Workspaces: who and what is kept apart on one server. A profile is in one
//! for good, and a request sees the one its acting profile is in
//! ([`crate::Viewer::workspace_id`]): nothing names a workspace to look into.

use sqlx::PgExecutor;
use una_core::{Id, Result};

/// The site's own workspace, which every site has and a community has alone.
/// Guests and accounts with no profile yet see this one.
pub const HOME_WORKSPACE: Id = Id::from_raw(1);

/// The workspace `profile` is in; `None` when there is no such profile.
pub async fn workspace_of(db: impl PgExecutor<'_>, profile: Id) -> Result<Option<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT workspace_id AS "id: Id" FROM profiles WHERE id = $1"#,
        profile.get(),
    )
    .fetch_optional(db)
    .await?)
}
