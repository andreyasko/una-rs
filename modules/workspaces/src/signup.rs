//! Where new people go: into the workspace they were asked into, or one of
//! their own. With workspaces on, nobody lands among the site's own people.

use futures::future::BoxFuture;
use sqlx::PgConnection;
use una_core::{Error, Id, Result};
use una_identity::{Placed, SignupAttempt, SignupCheck, SignupPlace, WorkspaceRole};
use una_kernel::AppState;

use crate::invitations::{self, Code};

/// Where a sign-up's profile goes.
pub(crate) struct Places;

impl SignupPlace for Places {
    fn asked(&self, code: &str) -> bool {
        Code::read(code).is_some()
    }

    fn makes(&self, state: &AppState) -> bool {
        crate::enabled(state)
    }

    fn place<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        attempt: &'a SignupAttempt,
        display_name: &'a str,
    ) -> BoxFuture<'a, Result<Option<Placed>>> {
        Box::pin(async move {
            if let Some(code) = attempt.invite.as_deref().and_then(Code::read) {
                let invitation = invitations::take(conn, &code).await?;
                invitation.check_address(&attempt.email)?;
                return Ok(Some(Placed {
                    workspace_id: invitation.workspace_id,
                    role: invitation.role,
                    email_proven: invitation.email.is_some(),
                }));
            }
            if !crate::enabled(state) {
                return Ok(None);
            }
            // Named after them until they name it.
            let (workspace_id, _) = crate::name::make(conn, state, display_name, None).await?;
            Ok(Some(Placed {
                workspace_id,
                role: WorkspaceRole::Owner,
                email_proven: false,
            }))
        })
    }
}

/// Refuses a sign-up whose invitation into a workspace can't be used, before
/// anything is written, and uses up the one that could.
pub(crate) struct Invited;

impl SignupCheck for Invited {
    fn check<'a>(
        &'a self,
        state: &'a AppState,
        attempt: &'a SignupAttempt,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(code) = attempt.invite.as_deref().and_then(Code::read) else {
                return Ok(());
            };
            let mut conn = state.db().rw().acquire().await?;
            invitations::find(&mut conn, &code)
                .await?
                .ok_or(Error::forbidden("invitation_ended"))?
                .check_address(&attempt.email)
        })
    }

    fn joined<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        attempt: &'a SignupAttempt,
        _account_id: Id,
        profile_id: Id,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(code) = attempt.invite.as_deref().and_then(Code::read) else {
                return Ok(());
            };
            let invitation = invitations::take(conn, &code).await?;
            invitation.accept(conn, state, profile_id).await
        })
    }
}
