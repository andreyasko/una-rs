//! The graph's row actions (`una_identity::row_actions`): Follow and the
//! friend control on a person's row, as UNA's snippet menu has `subscribe`
//! and `befriend` (`obj-subscriptions`, `obj-friends`). Both are decided by
//! the acting profile's ties to the page's rows, read in one query.

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use una_acl::{Acl, Limited, RoleSet};
use una_core::{Id, Result};
use una_identity::row_actions::{
    RowActionSource, RowActionSpec, RowActions, RowFacts, RowState, RowSubject, subjects,
};
use una_kernel::{AppState, Registrar};

pub const FOLLOW: &str = "graph.follow";
pub const FRIEND: &str = "graph.friend";

const ACTIONS: &[RowActionSpec] = &[
    // `POST /profiles/{id}/follow`, and `DELETE` once following.
    RowActionSpec {
        name: FOLLOW,
        subject: subjects::PROFILE,
        lists: &[],
        states: &["follow", "following"],
    },
    // `POST /profiles/{id}/friend` to ask or to accept, `DELETE` to cancel
    // the request or end the friendship.
    RowActionSpec {
        name: FRIEND,
        subject: subjects::PROFILE,
        lists: &[],
        states: &["add", "requested", "accept", "friends"],
    },
];

pub(crate) fn install(r: &mut Registrar<'_>) {
    r.install(|state: AppState| async move {
        state.ext::<RowActions>().install(Arc::new(GraphActions));
        Ok(())
    });
}

struct GraphActions;

#[derive(Debug, Clone, Copy, Default)]
struct Ties {
    following: bool,
    friends: bool,
    request_sent: bool,
    request_received: bool,
    /// Either way: nothing to offer across a block.
    blocked: bool,
}

struct PageTies {
    ties: HashMap<Id, Ties>,
    /// Following and asking are offered; taking either back always is.
    may_connect: bool,
}

/// Whether rows offer following and asking to be friends: to whoever may,
/// and to someone who will once their address is confirmed or their profile
/// approved, whom the refusal tells so.
fn offers_connecting(acl: &Acl, roles: &RoleSet) -> bool {
    acl.allows(roles, crate::CONNECT)
        || matches!(
            roles.limited(),
            Some(Limited::Unconfirmed | Limited::Pending)
        )
}

impl RowFacts for PageTies {
    fn decide(&self, action: &str, row: &RowSubject) -> Option<RowState> {
        let ties = self.ties.get(&row.id).copied().unwrap_or_default();
        if row.own || ties.blocked {
            return None;
        }
        let state = |state, icon, pressed| {
            Some(RowState {
                state,
                icon,
                pressed,
            })
        };
        match action {
            FOLLOW if ties.following => state("following", "user-check", Some(true)),
            FOLLOW if self.may_connect => state("follow", "user-plus", Some(false)),
            FRIEND if ties.friends => state("friends", "users", Some(true)),
            FRIEND if ties.request_received && self.may_connect => {
                state("accept", "user-round-check", None)
            }
            FRIEND if ties.request_sent => state("requested", "clock", Some(true)),
            FRIEND if self.may_connect => state("add", "user-round-plus", None),
            _ => None,
        }
    }
}

impl RowActionSource for GraphActions {
    fn module(&self) -> &'static str {
        "graph"
    }

    fn actions(&self) -> &'static [RowActionSpec] {
        ACTIONS
    }

    fn load<'a>(
        &'a self,
        state: &'a AppState,
        acting: Id,
        roles: &'a RoleSet,
        rows: &'a [RowSubject],
    ) -> BoxFuture<'a, Result<Box<dyn RowFacts>>> {
        Box::pin(async move {
            let ids: Vec<i64> = rows.iter().map(|r| r.id.get()).collect();
            let found = sqlx::query!(
                r#"SELECT x.id AS "id!: Id",
                     EXISTS (SELECT 1 FROM follows WHERE follower_id = $1 AND followee_id = x.id) AS "following!",
                     EXISTS (SELECT 1 FROM friendships WHERE a_id = LEAST($1, x.id) AND b_id = GREATEST($1, x.id)) AS "friends!",
                     EXISTS (SELECT 1 FROM friend_requests WHERE from_id = $1 AND to_id = x.id) AS "request_sent!",
                     EXISTS (SELECT 1 FROM friend_requests WHERE from_id = x.id AND to_id = $1) AS "request_received!",
                     EXISTS (SELECT 1 FROM blocks WHERE (blocker_id = $1 AND blocked_id = x.id)
                                                     OR (blocker_id = x.id AND blocked_id = $1)) AS "blocked!"
                   FROM UNNEST($2::int8[]) AS x (id)"#,
                acting.get(),
                &ids,
            )
            .fetch_all(state.db().ro())
            .await?;
            Ok(Box::new(PageTies {
                may_connect: offers_connecting(&state.ext::<Acl>(), roles),
                ties: found
                    .into_iter()
                    .map(|r| {
                        (
                            r.id,
                            Ties {
                                following: r.following,
                                friends: r.friends,
                                request_sent: r.request_sent,
                                request_received: r.request_received,
                                blocked: r.blocked,
                            },
                        )
                    })
                    .collect(),
            }) as Box<dyn RowFacts>)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ties_decide_the_buttons() {
        let row = RowSubject {
            id: Id::from_raw(7),
            own: false,
        };
        let with = |ties: Ties| PageTies {
            ties: HashMap::from([(row.id, ties)]),
            may_connect: true,
        };
        let state = |facts: &PageTies, action| facts.decide(action, &row).map(|s| s.state);
        let none = with(Ties::default());
        assert_eq!(state(&none, FOLLOW), Some("follow"));
        assert_eq!(state(&none, FRIEND), Some("add"));
        let asked = with(Ties {
            request_received: true,
            ..Ties::default()
        });
        assert_eq!(state(&asked, FRIEND), Some("accept"));
        let friends = with(Ties {
            following: true,
            friends: true,
            ..Ties::default()
        });
        assert_eq!(state(&friends, FOLLOW), Some("following"));
        assert_eq!(state(&friends, FRIEND), Some("friends"));
        // Without the permission, only what takes a tie back.
        let bound = |ties: Ties| PageTies {
            may_connect: false,
            ..with(ties)
        };
        let stranger = bound(Ties::default());
        assert_eq!(state(&stranger, FOLLOW), None);
        assert_eq!(state(&stranger, FRIEND), None);
        let tied = bound(Ties {
            following: true,
            request_sent: true,
            request_received: true,
            ..Ties::default()
        });
        assert_eq!(state(&tied, FOLLOW), Some("following"));
        assert_eq!(state(&tied, FRIEND), Some("requested"));
        let blocked = with(Ties {
            blocked: true,
            ..Ties::default()
        });
        assert_eq!(state(&blocked, FOLLOW), None);
        assert_eq!(none.decide(FOLLOW, &RowSubject { own: true, ..row }), None);
        // Every state an action can be in is one it declares.
        for (action, ties) in [
            (FOLLOW, Ties::default()),
            (FRIEND, Ties::default()),
            (
                FRIEND,
                Ties {
                    request_sent: true,
                    ..Ties::default()
                },
            ),
        ] {
            let s = with(ties).decide(action, &row).unwrap().state;
            assert!(
                ACTIONS
                    .iter()
                    .any(|a| a.name == action && a.states.contains(&s))
            );
        }
    }
}
