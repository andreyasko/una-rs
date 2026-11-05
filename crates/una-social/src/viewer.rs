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
    pub favorited: bool,
    pub can_react: bool,
    /// The item takes comments and the viewer may comment.
    pub can_comment: bool,
    pub can_edit: bool,
    pub can_delete: bool,
}

/// The viewer's reactions and favorites for a set of items, with the
/// permissions every item shares, loaded once for a page.
pub struct ViewerMarks {
    signed_in: bool,
    reactions: HashMap<Id, String>,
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
                favorites: HashSet::new(),
                react: false,
                comment: false,
            });
        };
        let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
        let favorites = async {
            Ok::<_, una_core::Error>(
                sqlx::query_scalar!(
                    r#"SELECT content_id AS "id: Id" FROM favorites WHERE profile_id = $1 AND content_id = ANY($2)"#,
                    me.get(),
                    &raw,
                )
                .fetch_all(state.db().ro())
                .await?
                .into_iter()
                .collect::<HashSet<Id>>(),
            )
        };
        let (reactions, favorites) = futures::try_join!(reactions_of(state, me, ids), favorites)?;
        Ok(Self::from_parts(state, ctx, reactions, favorites))
    }

    /// Marks from reactions and favorites the caller loaded itself, such as
    /// a feed reading the viewer's whole state for a page in one query.
    pub fn from_parts(
        state: &AppState,
        ctx: &ViewerCtx,
        reactions: HashMap<Id, String>,
        favorites: HashSet<Id>,
    ) -> Self {
        if ctx.acting.is_none() {
            return Self {
                signed_in: false,
                reactions: HashMap::new(),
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
            favorited: self.favorites.contains(&id),
            can_react: self.react,
            can_comment: self.comment && comments_open,
            can_edit,
            can_delete,
        })
    }
}
