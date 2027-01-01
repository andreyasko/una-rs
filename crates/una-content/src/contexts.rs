//! Groups as content sees them: who belongs, who moderates and what a
//! member may post, answered by whichever module provides contexts.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use una_core::{Error, Id, Result};
use una_identity::{Profile, Viewer, load_profile, profile_to_edit};
use una_kernel::AppState;

use crate::{Audience, ViewerCtx};

/// An active membership of a context.
#[derive(Debug, Clone, Copy)]
pub struct Membership {
    pub context: Id,
    /// The member moderates the context's content.
    pub moderates: bool,
}

/// In what standing a viewer runs a context ([`ContextProvider::administers`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Administers {
    /// By a role of its own there: its owner or an admin.
    Member,
    /// As the site's staff, by a permission to manage any: what they change
    /// is audited.
    Staff,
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

    /// [`ContextProvider::memberships`] of each of `profiles`, for a
    /// fan-out; one with none may be left out. Asks for one after another
    /// unless a provider reads them together.
    fn memberships_of<'a>(
        &'a self,
        state: &'a AppState,
        profiles: &'a [Id],
    ) -> BoxFuture<'a, Result<HashMap<Id, Vec<Membership>>>> {
        Box::pin(async move {
            let mut all = HashMap::with_capacity(profiles.len());
            for profile in profiles {
                all.insert(*profile, self.memberships(state, *profile).await?);
            }
            Ok(all)
        })
    }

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

    /// In what standing the viewer changes how `context` looks to everyone
    /// (its pictures, its tabs). `Forbidden` for one who may not, and
    /// `NotFound` when it may not know the context exists. The standing holds
    /// until `conn`'s transaction ends.
    fn administers<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        viewer: &'a Viewer,
        context: Id,
    ) -> BoxFuture<'a, Result<Administers>>;

    /// Active members of `context` with ids above `after`, in id order.
    fn members<'a>(
        &'a self,
        state: &'a AppState,
        context: Id,
        after: Id,
        limit: i64,
    ) -> BoxFuture<'a, Result<Vec<Id>>>;

    fn member_count<'a>(&'a self, state: &'a AppState, context: Id) -> BoxFuture<'a, Result<i64>>;

    /// Whether `profile` runs `context` by a role of its own there: its
    /// owner or an admin. Nobody does unless a provider says so.
    fn runs<'a>(
        &'a self,
        _state: &'a AppState,
        _profile: Id,
        _context: Id,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    /// Appends the condition under which anyone may read what is posted in
    /// the context whose id is the SQL expression `context`, as one boolean
    /// expression: a public group that is still there. For what a context
    /// holds that isn't an item with an audience of its own. No context is
    /// open unless a provider says so.
    fn push_open(&self, query: &mut QueryBuilder<Postgres>, _context: &str) {
        query.push("FALSE");
    }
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

    pub async fn memberships_of(
        &self,
        state: &AppState,
        profiles: &[Id],
    ) -> Result<HashMap<Id, Vec<Membership>>> {
        match self.provider() {
            Some(provider) => provider.memberships_of(state, profiles).await,
            None => Ok(HashMap::new()),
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

    /// Whether the viewer moderates content in `context`, acting as a member
    /// of it. Someone suspended, unconfirmed or waiting for approval
    /// moderates nothing while that lasts, whatever their role there.
    pub async fn moderates(&self, state: &AppState, viewer: &Viewer, context: Id) -> Result<bool> {
        match (self.provider(), viewer.profile_id) {
            (Some(provider), Some(profile)) if viewer.roles.limited().is_none() => {
                provider.moderates(state, profile, context).await
            }
            _ => Ok(false),
        }
    }

    pub async fn administers(
        &self,
        state: &AppState,
        conn: &mut PgConnection,
        viewer: &Viewer,
        context: Id,
    ) -> Result<Administers> {
        match self.provider() {
            Some(provider) => provider.administers(state, conn, viewer, context).await,
            None => Err(Error::not_found("context")),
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

    /// [`ContextProvider::runs`].
    pub async fn runs(&self, state: &AppState, profile: Id, context: Id) -> Result<bool> {
        match self.provider() {
            Some(provider) => provider.runs(state, profile, context).await,
            None => Ok(false),
        }
    }

    /// [`ContextProvider::push_open`].
    pub fn push_open(&self, query: &mut QueryBuilder<Postgres>, context: &str) {
        match self.provider() {
            Some(provider) => provider.push_open(query, context),
            None => {
                query.push("FALSE");
            }
        }
    }

    /// Whether anyone may read what is posted in `context`
    /// ([`ContextProvider::push_open`]).
    pub async fn is_open(&self, conn: &mut PgConnection, context: Id) -> Result<bool> {
        let mut query = QueryBuilder::new("SELECT COALESCE((");
        self.push_open(&mut query, "x.id");
        query
            .push("), FALSE) FROM (SELECT ")
            .push_bind(context.get())
            .push(" AS id) x");
        Ok(query.build_query_scalar().fetch_one(conn).await?)
    }
}

/// A profile's or a context's page the viewer may change for everyone who
/// sees it, its pictures and its tabs ([`page_to_change`]).
#[derive(Debug)]
pub struct PageToChange {
    pub profile: Profile,
    pub standing: Administers,
    /// Members post into it (a group), so no one account's things are its.
    pub posted_into: bool,
}

/// The page of `id`, when the viewer may change it: a person's or an
/// organization's by its account or staff (`identity.profiles.edit_any`), a
/// context's by its admins or staff ([`ContextProvider::administers`]). The
/// standing holds in the transaction it comes with, where the change is made.
pub async fn page_to_change(
    state: &AppState,
    viewer: &Viewer,
    id: Id,
) -> Result<(sqlx::Transaction<'static, sqlx::Postgres>, PageToChange)> {
    let profile = load_profile(state.db(), viewer.workspace_id, id)
        .await?
        .ok_or(Error::not_found("profile"))?;
    let posted_into = state
        .profile_types()
        .of_kind(profile.kind.as_str())
        .is_some_and(|ty| ty.posted_into);
    if posted_into {
        let mut tx = state.db().rw().begin().await?;
        let standing = state
            .ext::<Contexts>()
            .administers(state, &mut tx, viewer, id)
            .await
            // Worded as a profile that isn't there: a secret group isn't
            // given away by which of the two is said.
            .map_err(|e| match e {
                Error::NotFound { .. } => Error::not_found("profile"),
                e => e,
            })?;
        let page = PageToChange {
            profile,
            standing,
            posted_into,
        };
        return Ok((tx, page));
    }
    let profile = profile_to_edit(state, viewer, id).await?;
    let standing = if profile.account_id == viewer.account_id {
        Administers::Member
    } else {
        Administers::Staff
    };
    let page = PageToChange {
        profile,
        standing,
        posted_into,
    };
    Ok((state.db().rw().begin().await?, page))
}

impl PageToChange {
    /// Audits what staff did to a page that isn't theirs, in the change's
    /// transaction. The page's own people record nothing.
    pub async fn audit_in(
        &self,
        conn: &mut PgConnection,
        state: &AppState,
        viewer: &Viewer,
        ip: Option<IpAddr>,
        action: &str,
        details: serde_json::Value,
    ) -> Result<()> {
        if self.standing == Administers::Member {
            return Ok(());
        }
        una_acl::Record {
            action,
            target: self.profile.id.to_string(),
            details,
            account: Some(viewer.account_id),
            profile: viewer.profile_id,
            ip,
            // A group is the item too, as in every row of what staff do there.
            subject: una_acl::Subject {
                item: self.posted_into.then_some(self.profile.id),
                ..una_acl::Subject::profile(self.profile.id)
            },
            elevation: None,
        }
        .write_in(conn, state.ids())
        .await?;
        Ok(())
    }
}
