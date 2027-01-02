//! What the signed-in viewer has done with items and may do with them, in
//! one shape for every kind of item.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use una_acl::{Acl, RoleSet};
use una_content::ViewerCtx;
use una_core::{Id, Result};
use una_kernel::AppState;
use utoipa::ToSchema;

use crate::permissions;

/// What the signed-in viewer has done with an item and may do with it.
/// Clients show actions by it; every action is still checked when made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct ItemViewer {
    /// Their reaction, if any.
    pub reaction: Option<String>,
    /// 1, -1 or absent.
    pub vote: Option<i16>,
    pub favorited: bool,
    pub can_react: bool,
    /// The item takes comments and the viewer may comment.
    pub can_comment: bool,
    pub can_edit: bool,
    pub can_delete: bool,
}

/// The viewer's reactions, votes and favorites for a set of items, with the
/// permissions every item shares, loaded once for a page.
pub struct ViewerMarks {
    signed_in: bool,
    reactions: HashMap<Id, String>,
    votes: HashMap<Id, i16>,
    favorites: HashSet<Id>,
    react: bool,
    comment: bool,
}

/// One profile's reactions, favorites and votes, by item.
type Made = (HashMap<Id, String>, HashSet<Id>, HashMap<Id, i16>);

impl ViewerMarks {
    /// Two queries for a signed-in viewer; none for a guest.
    pub async fn load(state: &AppState, ctx: &ViewerCtx, ids: &[Id]) -> Result<Self> {
        let mut all = Self::load_many(state, &[ctx], ids).await?;
        Ok(all.pop().unwrap_or_else(Self::guest))
    }

    /// [`ViewerMarks::load`] of each of `viewers`, in order, in as many
    /// queries as for one.
    pub async fn load_many(
        state: &AppState,
        viewers: &[&ViewerCtx],
        ids: &[Id],
    ) -> Result<Vec<Self>> {
        let acting: Vec<i64> = viewers
            .iter()
            .filter_map(|v| v.acting)
            .map(Id::get)
            .collect();
        if acting.is_empty() {
            return Ok(viewers.iter().map(|_| Self::guest()).collect());
        }
        let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
        let reactions = async {
            let rows = sqlx::query!(
                r#"SELECT profile_id AS "who: Id", target_id AS "id: Id", kind FROM reactions
                   WHERE profile_id = ANY($1) AND target_id = ANY($2)"#,
                &acting,
                &raw,
            )
            .fetch_all(state.db().ro())
            .await?;
            Ok::<_, una_core::Error>(rows)
        };
        let marks = async {
            let rows = sqlx::query!(
                r#"SELECT 'f' AS "kind!", profile_id AS "who!: Id", content_id AS "id!: Id", NULL::smallint AS val
                   FROM favorites WHERE profile_id = ANY($1) AND content_id = ANY($2)
                   UNION ALL
                   SELECT 'v', profile_id, target_id, value
                   FROM votes WHERE profile_id = ANY($1) AND target_id = ANY($2)"#,
                &acting,
                &raw,
            )
            .fetch_all(state.db().ro())
            .await?;
            Ok::<_, una_core::Error>(rows)
        };
        let (reactions, marks) = futures::try_join!(reactions, marks)?;
        let mut by: HashMap<Id, Made> = HashMap::new();
        for row in reactions {
            by.entry(row.who).or_default().0.insert(row.id, row.kind);
        }
        for row in marks {
            let made = by.entry(row.who).or_default();
            if row.kind == "f" {
                made.1.insert(row.id);
            } else if let Some(value) = row.val {
                made.2.insert(row.id, value);
            }
        }
        Ok(viewers
            .iter()
            .map(|ctx| {
                let (reactions, favorites, votes) = ctx
                    .acting
                    .and_then(|me| by.get(&me).cloned())
                    .unwrap_or_default();
                Self::from_parts(state, ctx, reactions, favorites, votes)
            })
            .collect())
    }

    fn guest() -> Self {
        Self {
            signed_in: false,
            reactions: HashMap::new(),
            votes: HashMap::new(),
            favorites: HashSet::new(),
            react: false,
            comment: false,
        }
    }

    /// Marks from reactions, favorites and votes the caller loaded itself,
    /// such as a feed reading the viewer's whole state for a page in one query.
    pub fn from_parts(
        state: &AppState,
        ctx: &ViewerCtx,
        reactions: HashMap<Id, String>,
        favorites: HashSet<Id>,
        votes: HashMap<Id, i16>,
    ) -> Self {
        if ctx.acting.is_none() {
            return Self::guest();
        }
        let roles = RoleSet::from_names(ctx.roles.iter().cloned());
        let acl = state.ext::<Acl>();
        Self {
            signed_in: true,
            reactions,
            votes,
            favorites,
            react: acl.allows(&roles, permissions::REACT),
            comment: acl.allows(&roles, permissions::COMMENT),
        }
    }

    /// The viewer's state for one item; `None` for guests. `comments_open`
    /// is whether the item takes comments now; `can_edit` and `can_delete`
    /// come from the item's own module.
    pub fn viewer(
        &self,
        id: Id,
        comments_open: bool,
        can_edit: bool,
        can_delete: bool,
    ) -> Option<ItemViewer> {
        self.signed_in.then(|| ItemViewer {
            reaction: self.reactions.get(&id).cloned(),
            vote: self.votes.get(&id).copied(),
            favorited: self.favorites.contains(&id),
            can_react: self.react,
            can_comment: self.comment && comments_open,
            can_edit,
            can_delete,
        })
    }
}
