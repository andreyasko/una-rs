//! The actions a discussion's row offers in the discussions list
//! (`discussion_row`, which Studio's navigation builder edits): the ones
//! every kind of content shares (`una_social::rows`) and a discussion's
//! own: pin, lock, resolve, subscribe and mark as read. Each is decided from
//! what the list read for its page, by the rules its route checks, so a
//! row costs no query.

use una_identity::row_actions::{
    DISCUSSION_ROW, RowActionSpec, RowActions, RowFacts, RowMenuSpec, RowState, RowSubject, lists,
    subjects,
};
use una_kernel::{AppState, Registrar};
use una_social::rows::ItemFacts;

/// `POST` or `DELETE /discussions/{id}/pin`.
pub const PIN: &str = "discussions.pin";
/// `POST` or `DELETE /discussions/{id}/lock`.
pub const LOCK: &str = "discussions.lock";
/// `POST` or `DELETE /discussions/{id}/resolution`.
pub const RESOLVE: &str = "discussions.resolve";
/// `PUT` or `DELETE /discussions/{id}/subscription`.
pub const SUBSCRIBE: &str = "discussions.subscribe";
/// `PUT /discussions/{id}/read`.
pub const MARK_READ: &str = "discussions.mark_read";

/// A discussion's own actions that take part in it
/// (`una_social::rows::for_reading`).
pub(crate) const TAKING_PART: &[&str] = &[SUBSCRIBE];

const ACTIONS: &[RowActionSpec] = &[
    RowActionSpec {
        name: SUBSCRIBE,
        subject: subjects::CONTENT,
        lists: &[lists::DISCUSSIONS],
        states: &["subscribe", "subscribed"],
    },
    RowActionSpec {
        name: MARK_READ,
        subject: subjects::CONTENT,
        lists: &[lists::DISCUSSIONS],
        states: &["mark_read"],
    },
    RowActionSpec {
        name: RESOLVE,
        subject: subjects::CONTENT,
        lists: &[lists::DISCUSSIONS],
        states: &["resolve", "resolved"],
    },
    RowActionSpec {
        name: PIN,
        subject: subjects::CONTENT,
        lists: &[lists::DISCUSSIONS],
        states: &["pin", "pinned"],
    },
    RowActionSpec {
        name: LOCK,
        subject: subjects::CONTENT,
        lists: &[lists::DISCUSSIONS],
        states: &["lock", "locked"],
    },
];

pub(crate) fn install(r: &mut Registrar<'_>) {
    r.install(|state: AppState| async move {
        let rows = state.ext::<RowActions>();
        rows.declare_menu(RowMenuSpec {
            name: DISCUSSION_ROW,
            subject: subjects::CONTENT,
            lists: &[lists::DISCUSSIONS],
        });
        rows.declare("discussions", ACTIONS);
        Ok(())
    });
}

/// What decides a discussion's row actions for the viewer.
pub(crate) struct Facts<'a> {
    /// What decides the actions every kind shares.
    pub item: ItemFacts<'a>,
    /// Staff, or a moderator of its group: pin, lock, resolve.
    pub moderates: bool,
    /// They wrote it and may still change it.
    pub author: bool,
    pub pinned: bool,
    pub locked: bool,
    pub resolvable: bool,
    pub resolved: bool,
    pub subscribed: bool,
    /// They have opened it, and how many replies came since.
    pub seen: bool,
    pub unread: i64,
}

impl RowFacts for Facts<'_> {
    fn decide(&self, action: &str, _row: &RowSubject) -> Option<RowState> {
        let toggle = |on: bool, off_state, on_state, icon| RowState {
            state: if on { on_state } else { off_state },
            icon,
            pressed: Some(on),
        };
        match action {
            PIN => self
                .moderates
                .then(|| toggle(self.pinned, "pin", "pinned", "pin")),
            LOCK => self
                .moderates
                .then(|| toggle(self.locked, "lock", "locked", "lock")),
            // Resolving, following and marking read are a profile's.
            RESOLVE => (self.item.acting && self.resolvable && (self.author || self.moderates))
                .then(|| toggle(self.resolved, "resolve", "resolved", "circle-check")),
            // Following replies is taking part; stopping is always allowed.
            SUBSCRIBE => (self.item.acting && (self.subscribed || self.item.viewer.can_comment))
                .then(|| toggle(self.subscribed, "subscribe", "subscribed", "bell")),
            MARK_READ => {
                (self.item.acting && (!self.seen || self.unread > 0)).then_some(RowState {
                    state: "mark_read",
                    icon: "check-check",
                    pressed: None,
                })
            }
            _ => una_social::rows::decide(action, &self.item),
        }
    }
}

#[cfg(test)]
mod tests {
    use una_core::Id;
    use una_social::ItemViewer;

    use super::*;

    fn decided(facts: &Facts<'_>) -> Vec<&'static str> {
        let row = RowSubject {
            id: Id::from_raw(1),
            own: facts.item.own,
        };
        [
            una_social::rows::EDIT,
            SUBSCRIBE,
            MARK_READ,
            RESOLVE,
            PIN,
            LOCK,
            una_social::rows::FAVORITE,
            una_social::rows::REPORT,
            una_social::rows::DELETE,
        ]
        .into_iter()
        .filter_map(|a| facts.decide(a, &row).map(|s| s.state))
        .collect()
    }

    fn facts(viewer: &ItemViewer) -> Facts<'_> {
        Facts {
            item: ItemFacts {
                viewer,
                own: false,
                acting: true,
                may_favorite: true,
                may_report: true,
                may_feature: false,
                featured: false,
            },
            moderates: false,
            author: false,
            pinned: false,
            locked: false,
            resolvable: true,
            resolved: false,
            subscribed: false,
            seen: true,
            unread: 0,
        }
    }

    #[test]
    fn a_member_manages_only_what_is_theirs() {
        let member = ItemViewer {
            can_react: true,
            can_comment: true,
            ..ItemViewer::default()
        };
        assert_eq!(
            decided(&facts(&member)),
            ["subscribe", "favorite", "report"]
        );
        let unread = Facts {
            unread: 3,
            subscribed: true,
            ..facts(&member)
        };
        assert_eq!(
            decided(&unread),
            ["subscribed", "mark_read", "favorite", "report"]
        );
    }

    #[test]
    fn an_author_resolves_and_edits_but_does_not_pin() {
        let author = ItemViewer {
            can_react: true,
            can_comment: true,
            can_edit: true,
            can_delete: true,
            ..ItemViewer::default()
        };
        let theirs = facts(&author);
        let mine = Facts {
            item: ItemFacts {
                own: true,
                ..theirs.item
            },
            author: true,
            subscribed: true,
            ..theirs
        };
        assert_eq!(
            decided(&mine),
            ["edit", "subscribed", "resolve", "favorite", "delete"]
        );
        let plain = Facts {
            resolvable: false,
            ..mine
        };
        assert!(!decided(&plain).contains(&"resolve"));
        // Acting as no profile: what needs one goes, deleting stays.
        let no_profile = Facts {
            item: ItemFacts {
                acting: false,
                ..mine.item
            },
            unread: 2,
            ..mine
        };
        assert_eq!(decided(&no_profile), ["delete"]);
    }

    #[test]
    fn a_moderator_pins_locks_and_resolves_any() {
        let staff = ItemViewer {
            can_react: true,
            can_edit: true,
            can_delete: true,
            ..ItemViewer::default()
        };
        let locked = Facts {
            moderates: true,
            pinned: true,
            locked: true,
            resolved: true,
            ..facts(&staff)
        };
        // Locked: no replies to follow, so nothing to subscribe to.
        assert_eq!(
            decided(&locked),
            [
                "edit", "resolved", "pinned", "locked", "favorite", "report", "delete"
            ]
        );
    }
}
