//! Groups as content sees them: who belongs, who moderates and what a
//! member may post, answered by whichever module provides contexts.

use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use una_core::{Error, Id, Result};
use una_kernel::AppState;

use crate::{Audience, ViewerCtx};

/// An active membership of a context.
#[derive(Debug, Clone, Copy)]
pub struct Membership {
    pub context: Id,
    /// The member moderates the context's content.
    pub moderates: bool,
}

/// Context memberships, provided by the module that owns contexts (groups).
pub trait ContextProvider: Send + Sync + 'static {
    /// Contexts `profile` is an active member of. Read from the primary:
    /// the result is kept in memory.
    fn memberships<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
    ) -> BoxFuture<'a, Result<Vec<Membership>>>;

    /// The audience content posted by `profile` into `context` gets, given
    /// the one requested, or `Forbidden` when `profile` may not post there.
    fn posting_audience<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
        context: Id,
        requested: Audience,
    ) -> BoxFuture<'a, Result<Audience>>;

    /// Whether `profile` moderates content in `context`.
    fn moderates<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
        context: Id,
    ) -> BoxFuture<'a, Result<bool>>;

    /// Active members of `context` with ids above `after`, in id order.
    fn members<'a>(
        &'a self,
        state: &'a AppState,
        context: Id,
        after: Id,
        limit: i64,
    ) -> BoxFuture<'a, Result<Vec<Id>>>;

    fn member_count<'a>(&'a self, state: &'a AppState, context: Id) -> BoxFuture<'a, Result<i64>>;
}

/// Where content modules ask about contexts (groups). Until a module
/// installs a provider there are no memberships and nothing can be posted
/// into a context.
#[derive(Default)]
pub struct Contexts(RwLock<Option<Arc<dyn ContextProvider>>>);

impl Contexts {
    pub fn install(&self, provider: Arc<dyn ContextProvider>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Some(provider);
    }

    fn provider(&self) -> Option<Arc<dyn ContextProvider>> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub async fn memberships(&self, state: &AppState, profile: Id) -> Result<Vec<Membership>> {
        match self.provider() {
            Some(provider) => provider.memberships(state, profile).await,
            None => Ok(Vec::new()),
        }
    }

    pub async fn posting_audience(
        &self,
        state: &AppState,
        profile: Id,
        context: Id,
        requested: Audience,
    ) -> Result<Audience> {
        match self.provider() {
            Some(provider) => {
                provider
                    .posting_audience(state, profile, context, requested)
                    .await
            }
            None => Err(Error::not_found("context")),
        }
    }

    pub async fn moderates(&self, state: &AppState, profile: Id, context: Id) -> Result<bool> {
        match self.provider() {
            Some(provider) => provider.moderates(state, profile, context).await,
            None => Ok(false),
        }
    }

    /// The contexts of a page of items whose content the viewer moderates,
    /// for the delete actions items show (the server checks each delete).
    /// Answered from the viewer's context, without a query.
    pub async fn moderated(
        &self,
        _state: &AppState,
        ctx: &ViewerCtx,
        contexts: impl IntoIterator<Item = Option<Id>>,
    ) -> Result<HashSet<Id>> {
        Ok(contexts
            .into_iter()
            .flatten()
            .filter(|c| ctx.moderates.contains(c))
            .collect())
    }

    pub async fn members(
        &self,
        state: &AppState,
        context: Id,
        after: Id,
        limit: i64,
    ) -> Result<Vec<Id>> {
        match self.provider() {
            Some(provider) => provider.members(state, context, after, limit).await,
            None => Ok(Vec::new()),
        }
    }

    pub async fn member_count(&self, state: &AppState, context: Id) -> Result<i64> {
        match self.provider() {
            Some(provider) => provider.member_count(state, context).await,
            None => Ok(0),
        }
    }
}
