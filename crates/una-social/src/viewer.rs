//! What the signed-in viewer has done with items and may do with them, in
//! one shape for every kind of item.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use una_acl::{Acl, RoleSet};
use una_content::ViewerCtx;
use una_core::{Id, Result};
use una_kernel::AppState;
use utoipa::ToSchema;

use crate::{permissions, reactions_of};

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

impl ViewerMarks {
    /// Two queries for a signed-in viewer; none for a guest.
    pub async fn load(state: &AppState, ctx: &ViewerCtx, ids: &[Id]) -> Result<Self> {
        let Some(me) = ctx.acting else {
            return Ok(Self {
                signed_in: false,
                reactions: HashMap::new(),
                votes: HashMap::new(),
                favorites: HashSet::new(),
                react: false,
                comment: false,
            });
        };
        let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
        let marks = async {
            let rows = sqlx::query!(
                r#"SELECT 'f' AS "kind!", content_id AS "id!: Id", NULL::smallint AS val
                   FROM favorites WHERE profile_id = $1 AND content_id = ANY($2)
                   UNION ALL
                   SELECT 'v', target_id, value
                   FROM votes WHERE profile_id = $1 AND target_id = ANY($2)"#,
                me.get(),
                &raw,
            )
            .fetch_all(state.db().ro())
            .await?;
            let mut favorites = HashSet::new();
            let mut votes = HashMap::new();
            for row in rows {
                if row.kind == "f" {
                    favorites.insert(row.id);
                } else if let Some(val) = row.val {
                    votes.insert(row.id, val);
                }
            }
            Ok::<_, una_core::Error>((favorites, votes))
        };
        let (reactions, (favorites, votes)) =
            futures::try_join!(reactions_of(state, me, ids), marks)?;
        Ok(Self::from_parts(state, ctx, reactions, favorites, votes))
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
            return Self {
                signed_in: false,
                reactions: HashMap::new(),
                votes: HashMap::new(),
                favorites: HashSet::new(),
                react: false,
                comment: false,
            };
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
