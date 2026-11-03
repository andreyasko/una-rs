//! Checks other modules make on sign-ups: the spam check refuses throwaway
//! addresses, invites can require an invitation. Identity runs them in the
//! order they were installed, before anything is written.

use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use sqlx::PgConnection;
use una_core::{Id, Result};
use una_kernel::AppState;

/// A sign-up being made.
#[derive(Debug, Clone)]
pub struct SignupAttempt {
    pub email: String,
    pub ip: Option<String>,
    /// The invitation code given with it, if any.
    pub invite: Option<String>,
}

pub trait SignupCheck: Send + Sync + 'static {
    /// `Err` refuses the sign-up with that error.
    fn check<'a>(
        &'a self,
        state: &'a AppState,
        attempt: &'a SignupAttempt,
    ) -> BoxFuture<'a, Result<()>>;

    /// In the transaction that creates the account, after it's inserted.
    fn joined<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _attempt: &'a SignupAttempt,
        _account_id: Id,
        _profile_id: Id,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Default)]
pub struct SignupChecks(RwLock<Vec<Arc<dyn SignupCheck>>>);

impl SignupChecks {
    pub fn install(&self, check: Arc<dyn SignupCheck>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(check);
    }

    fn all(&self) -> Vec<Arc<dyn SignupCheck>> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) async fn check(&self, state: &AppState, attempt: &SignupAttempt) -> Result<()> {
        for check in self.all() {
            check.check(state, attempt).await?;
        }
        Ok(())
    }

    pub(crate) async fn joined(
        &self,
        state: &AppState,
        conn: &mut PgConnection,
        attempt: &SignupAttempt,
        account_id: Id,
        profile_id: Id,
    ) -> Result<()> {
        for check in self.all() {
            check
                .joined(state, conn, attempt, account_id, profile_id)
                .await?;
        }
        Ok(())
    }
}
