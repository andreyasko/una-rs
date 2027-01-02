//! The groups' row action (`una_identity::row_actions`): Join on a group's
//! row of the groups list, as UNA's group snippets have Join, decided by
//! the group's join policy and the acting profile's membership, read for
//! the whole page in one query. The `group_row` menu is declared here.

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use una_acl::RoleSet;
use una_core::{Id, Result};
use una_identity::row_actions::{
    GROUP_ROW, RowActionSource, RowActionSpec, RowActions, RowFacts, RowMenuSpec, RowState,
    RowSubject, lists, subjects,
};
use una_kernel::{AppState, Registrar};

use crate::model::{JoinPolicy, Status};

pub const JOIN: &str = "groups.join";

const ACTIONS: &[RowActionSpec] = &[
    // `POST /groups/{id}/membership`: joins an open group, asks to join one
    // that approves members, accepts an invitation; `DELETE` withdraws a
    // request.
    RowActionSpec {
        name: JOIN,
        subject: subjects::GROUP,
        lists: &[lists::GROUPS],
        states: &["join", "ask", "requested", "accept"],
    },
];

pub(crate) fn install(r: &mut Registrar<'_>) {
    r.install(|state: AppState| async move {
        let rows = state.ext::<RowActions>();
        rows.declare_menu(RowMenuSpec {
            name: GROUP_ROW,
            subject: subjects::GROUP,
            lists: &[lists::GROUPS],
        });
        rows.install(Arc::new(GroupActions));
        Ok(())
    });
}

struct GroupActions;

#[derive(Debug, Clone, Copy)]
struct Standing {
    policy: JoinPolicy,
    status: Option<Status>,
}

struct PageStanding {
    groups: HashMap<Id, Standing>,
    /// They are suspended, and join nothing.
    suspended: bool,
}

/// Join's state for a group and the acting profile's place in it: nothing
/// for a member (the row says so already) or someone banned, nor for a
/// group joined only by invitation without one.
fn join_state(s: Standing) -> Option<RowState> {
    let state = |state, icon, pressed| {
        Some(RowState {
            state,
            icon,
            pressed,
        })
    };
    match (s.status, s.policy) {
        (Some(Status::Active | Status::Banned), _) => None,
        (Some(Status::Pending), _) => state("requested", "clock", Some(true)),
        (Some(Status::Invited), _) => state("accept", "mail-check", None),
        (None, JoinPolicy::Open) => state("join", "log-in", None),
        (None, JoinPolicy::Approval) => state("ask", "hand", None),
        (None, JoinPolicy::Invite) => None,
    }
}

impl RowFacts for PageStanding {
    fn decide(&self, action: &str, row: &RowSubject) -> Option<RowState> {
        (action == JOIN)
            .then(|| self.groups.get(&row.id).copied())
            .flatten()
            .and_then(join_state)
            // A request that waits is still theirs to take back.
            .filter(|s| !self.suspended || s.pressed == Some(true))
    }
}

impl RowActionSource for GroupActions {
    fn module(&self) -> &'static str {
        "groups"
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
                r#"SELECT g.id AS "id: Id", g.join_policy AS "policy: JoinPolicy", m.status AS "status?: Status"
                   FROM groups g
                   LEFT JOIN group_members m ON m.group_id = g.id AND m.profile_id = $1
                   WHERE g.id = ANY($2)"#,
                acting.get(),
                &ids,
            )
            .fetch_all(state.db().ro())
            .await?;
            Ok(Box::new(PageStanding {
                suspended: roles.suspended(),
                groups: found
                    .into_iter()
                    .map(|r| {
                        (
                            r.id,
                            Standing {
                                policy: r.policy,
                                status: r.status,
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
    fn standing_decides_join() {
        let s = |policy, status| join_state(Standing { policy, status }).map(|s| s.state);
        assert_eq!(s(JoinPolicy::Open, None), Some("join"));
        assert_eq!(s(JoinPolicy::Approval, None), Some("ask"));
        assert_eq!(s(JoinPolicy::Invite, None), None);
        assert_eq!(
            s(JoinPolicy::Approval, Some(Status::Pending)),
            Some("requested")
        );
        assert_eq!(s(JoinPolicy::Invite, Some(Status::Invited)), Some("accept"));
        assert_eq!(s(JoinPolicy::Open, Some(Status::Active)), None);
        assert_eq!(s(JoinPolicy::Open, Some(Status::Banned)), None);
    }
}
