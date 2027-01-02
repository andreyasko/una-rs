//! Items whose readers a module decides, in place of an audience.
//!
//! An audience says who may see one item. Some items belong to a place that
//! says it for all of them (a channel), and changing who may read the place
//! can't mean rewriting every item in it. Such an item names a gate in
//! `content.gate`, and the module that installed the gate answers for it.
//!
//! The database holds an item behind a gate to the audience `private`, in
//! no context and without comments, so whatever doesn't know of gates shows
//! it to nobody but its author. Lists of every kind leave it out even for
//! its author ([`crate::push_visible`]): the module lists its own. Opened by
//! id, it is seen when the gate opens; its state, its moderation, the roles
//! it is limited to and blocks are decided first, as for any item. A gate
//! nobody installed never opens.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use una_core::{Error, Id, Result};
use una_kernel::AppState;

use crate::{ContentMeta, ViewerCtx, ViewerValues};

/// Who may read the items of one module, and where they are.
pub trait Gate: Send + Sync + 'static {
    /// What `content.gate` says of its items.
    fn name(&self) -> &'static str;

    /// Appends the condition under which the viewer may read the item, a
    /// row of `content` aliased `item`, as one SQL boolean expression. Every
    /// value is bound or one of the viewer's ([`ViewerValues`]), so that one
    /// query answers for many items and many viewers. Null is a no. A guest of
    /// the workspace ([`ViewerValues::push_guest`]) is let in only as a member
    /// of the context: nothing else keeps them out of what is behind a gate.
    fn push_opens(&self, query: &mut QueryBuilder<Postgres>, item: &str, viewer: ViewerValues<'_>);

    /// The context (a group) the item is in, whose moderators moderate it.
    fn context_of<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        item: Id,
    ) -> BoxFuture<'a, Result<Option<Id>>>;

    /// Whether the item's author may still change it where it is, as
    /// [`crate::Contexts::posting_audience`] answers for a group: refused to
    /// one who may no longer write there.
    fn check_author<'a>(
        &'a self,
        state: &'a AppState,
        item: &'a ContentMeta,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The gates modules install (in `Registrar::install`).
#[derive(Default)]
pub struct Gates(RwLock<BTreeMap<&'static str, Arc<dyn Gate>>>);

impl Gates {
    pub fn install(&self, gate: Arc<dyn Gate>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(gate.name(), gate);
    }

    fn all(&self) -> Vec<Arc<dyn Gate>> {
        let gates = self.0.read().unwrap_or_else(|e| e.into_inner());
        gates.values().cloned().collect()
    }

    fn of(&self, item: &ContentMeta) -> Option<Arc<dyn Gate>> {
        let gates = self.0.read().unwrap_or_else(|e| e.into_inner());
        gates.get(item.gate.as_deref()?).cloned()
    }

    /// Appends, for each gate, ` OR` that the item is behind it and it opens.
    pub(crate) fn push_opens(
        &self,
        query: &mut QueryBuilder<Postgres>,
        item: &str,
        viewer: ViewerValues<'_>,
    ) {
        for gate in self.all() {
            query.push(format!(" OR ({item}.gate = "));
            query.push_bind(gate.name());
            query.push(" AND COALESCE((");
            gate.push_opens(query, item, viewer);
            query.push("), FALSE))");
        }
    }

    /// Whether the item's gate opens to the viewer, nothing else about the
    /// item being asked: [`crate::Ties::gate`].
    pub async fn opens(
        &self,
        conn: &mut PgConnection,
        viewer: &ViewerCtx,
        item: &ContentMeta,
    ) -> Result<bool> {
        let Some(gate) = self.of(item) else {
            return Ok(false);
        };
        let mut query = QueryBuilder::new("SELECT COALESCE((");
        gate.push_opens(&mut query, "c", ViewerValues::Bound(viewer));
        query
            .push("), FALSE) FROM content c WHERE c.id = ")
            .push_bind(item.id.get());
        let opens: Option<bool> = query.build_query_scalar().fetch_optional(conn).await?;
        Ok(opens.unwrap_or(false))
    }

    /// The context the item is in: its own, or the one its gate says.
    pub async fn context_of(&self, state: &AppState, item: &ContentMeta) -> Result<Option<Id>> {
        if item.gate.is_none() {
            return Ok(item.context_id);
        }
        let mut conn = state.db().ro().acquire().await?;
        self.context_in(&mut conn, item).await
    }

    /// [`Gates::context_of`] in a transaction that changes the item.
    pub async fn context_in(
        &self,
        conn: &mut PgConnection,
        item: &ContentMeta,
    ) -> Result<Option<Id>> {
        match self.of(item) {
            Some(gate) => gate.context_of(conn, item.id).await,
            None => Ok(item.context_id),
        }
    }

    /// Whether the author of an item behind a gate may still change it where
    /// it is. Nobody changes one whose gate isn't installed.
    pub async fn check_author(&self, state: &AppState, item: &ContentMeta) -> Result<()> {
        match self.of(item) {
            Some(gate) => gate.check_author(state, item).await,
            None => Err(Error::not_found("content")),
        }
    }
}
