//! The actions every kind of content offers on its rows (`row_actions`,
//! docs/web-frame.md, "Row actions"): edit, delete, favorite and report,
//! which the sites' action menus for content (`discussion_row`) hold beside
//! a kind's own. Lists decide them from what [`crate::kind::load`] read for
//! the page, so they cost no query.

use una_identity::row_actions::{RowActionSpec, RowState, subjects};

use crate::ItemViewer;

/// Opens the item's edit page.
pub const EDIT: &str = "social.edit";
/// Deletes the item, once asked.
pub const DELETE: &str = "social.delete";
/// `PUT` or `DELETE /content/{id}/favorite`.
pub const FAVORITE: &str = "social.favorite";
/// Opens the report form for the item (`POST /content/{id}/report`).
pub const REPORT: &str = "social.report";

pub(crate) const ACTIONS: &[RowActionSpec] = &[
    RowActionSpec {
        name: EDIT,
        subject: subjects::CONTENT,
        lists: &[],
        states: &["edit"],
    },
    RowActionSpec {
        name: FAVORITE,
        subject: subjects::CONTENT,
        lists: &[],
        states: &["favorite", "favorited"],
    },
    RowActionSpec {
        name: REPORT,
        subject: subjects::CONTENT,
        lists: &[],
        states: &["report"],
    },
    RowActionSpec {
        name: DELETE,
        subject: subjects::CONTENT,
        lists: &[],
        states: &["delete"],
    },
];

/// How one of the actions every kind shares stands on an item, by what the
/// viewer may do with it (`viewer`, as the writes decide), whether they wrote
/// it, and whether they may report: `None` for another action, or one the
/// item doesn't offer them.
pub fn decide(action: &str, viewer: &ItemViewer, own: bool, may_report: bool) -> Option<RowState> {
    let plain = |state, icon| RowState {
        state,
        icon,
        pressed: None,
    };
    match action {
        EDIT => viewer.can_edit.then(|| plain("edit", "pencil")),
        DELETE => viewer.can_delete.then(|| plain("delete", "trash-2")),
        // Taking a favorite back is always allowed.
        FAVORITE => (viewer.can_react || viewer.favorited).then_some(RowState {
            state: if viewer.favorited {
                "favorited"
            } else {
                "favorite"
            },
            icon: "star",
            pressed: Some(viewer.favorited),
        }),
        REPORT => (!own && may_report).then(|| plain("report", "flag")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_actions_follow_what_the_viewer_may_do() {
        let member = ItemViewer {
            can_react: true,
            ..ItemViewer::default()
        };
        assert_eq!(decide(EDIT, &member, false, true), None);
        assert_eq!(decide(DELETE, &member, false, true), None);
        assert_eq!(
            decide(FAVORITE, &member, false, true).map(|s| s.state),
            Some("favorite")
        );
        assert_eq!(
            decide(REPORT, &member, false, true).map(|s| s.state),
            Some("report")
        );
        // Their own item: no report; a member without the permission: none either.
        assert_eq!(decide(REPORT, &member, true, true), None);
        assert_eq!(decide(REPORT, &member, false, false), None);
        let author = ItemViewer {
            can_edit: true,
            can_delete: true,
            favorited: true,
            ..ItemViewer::default()
        };
        assert!(decide(EDIT, &author, true, true).is_some());
        assert!(decide(DELETE, &author, true, true).is_some());
        let favorite = decide(FAVORITE, &author, true, true).expect("taken back");
        assert_eq!(
            (favorite.state, favorite.pressed),
            ("favorited", Some(true))
        );
        assert_eq!(decide("discussions.pin", &author, true, true), None);
    }
}
