//! What other modules say before a profile is deleted (`DELETE
//! /profiles/{id}`): the groups module refuses while the profile owns
//! groups, which would be left with no owner. Identity asks each in the
//! order they were installed, in the deletion's transaction, after its own
//! checks.

use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use sqlx::PgConnection;
use una_core::{Id, Result};
use una_kernel::AppState;

/// Something a profile holds that keeps it from being deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holding {
    /// The problem's `code` (`owns_groups`), a `409`: declared in the
    /// problem codes as any other.
    pub code: &'static str,
    /// How many it holds, which the problem's `detail` says.
    pub count: i64,
}

pub trait ProfileDeletionCheck: Send + Sync + 'static {
    /// What `profile` holds that must be handed over first; `None` when
    /// nothing. Runs in the deletion's transaction, which holds the
    /// account's row.
    fn holds<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        profile: Id,
    ) -> BoxFuture<'a, Result<Option<Holding>>>;
}

/// The checks modules install (in `Registrar::install`).
#[derive(Default)]
pub struct ProfileDeletionChecks(RwLock<Vec<Arc<dyn ProfileDeletionCheck>>>);

impl ProfileDeletionChecks {
    pub fn install(&self, check: Arc<dyn ProfileDeletionCheck>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(check);
    }

    /// The first holding a check finds.
    pub(crate) async fn holding(
        &self,
        state: &AppState,
        conn: &mut PgConnection,
        profile: Id,
    ) -> Result<Option<Holding>> {
        let all = self.0.read().unwrap_or_else(|e| e.into_inner()).clone();
        for check in all {
            if let Some(held) = check.holds(state, conn, profile).await? {
                return Ok(Some(held));
            }
        }
        Ok(None)
    }
}
