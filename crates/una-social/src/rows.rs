//! The actions every kind of content offers on its rows (`row_actions`,
//! docs/web-frame.md, "Row actions"): edit, delete, favorite, feature and
//! report, which the sites' action menus for content (`discussion_row`,
//! `post_row`, `media_row`, `album_row`, `event_row`, `feed_row`) hold
//! beside a kind's own. Lists decide them from what [`crate::kind::load`]
//! read for the page, so they cost no query.

use una_acl::{Acl, RoleSet};
use una_content::ViewerCtx;
use una_core::Id;
use una_identity::row_actions::{
    RowAction, RowActionSpec, RowActions, RowFacts, RowState, RowSubject, subjects,
};
use una_kernel::AppState;

use crate::ItemViewer;

/// Opens the item's edit page.
pub const EDIT: &str = "social.edit";
/// Deletes the item, once asked.
pub const DELETE: &str = "social.delete";
/// `PUT` or `DELETE /content/{id}/favorite`.
pub const FAVORITE: &str = "social.favorite";
/// `PUT` or `DELETE /content/{id}/featured`.
pub const FEATURE: &str = "social.feature";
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
        name: FEATURE,
        subject: subjects::CONTENT,
        lists: &[],
        states: &["feature", "featured"],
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

/// The actions every kind shares that take part in an item
/// ([`una_content::visible_to_take_part`]).
pub const TAKING_PART: &[&str] = &[FAVORITE, REPORT];

/// Keeps of a single item's `actions` those that don't take part in it
/// ([`TAKING_PART`], and `own`, the kind's own that do): for an item the
/// viewer only reads, opened by `content.view_unpublished`, report access
/// or an elevation ([`crate::kind::opened`]), whose routes would refuse
/// them. Taking one back (a pressed toggle: favorited, going, subscribed)
/// stays, as its route doesn't ask.
pub fn for_reading(actions: &mut Vec<RowAction>, own: &[&str]) {
    actions.retain(|a| {
        let name = a.action.as_str();
        a.pressed == Some(true) || (!TAKING_PART.contains(&name) && !own.contains(&name))
    });
}

/// What decides the actions every kind shares on an item.
#[derive(Debug, Clone, Copy)]
pub struct ItemFacts<'a> {
    /// What the viewer has done with it and may do, as the writes decide.
    pub viewer: &'a ItemViewer,
    /// They wrote it.
    pub own: bool,
    /// They act as a profile, which editing, favoriting, reporting and the
    /// like need; deleting and featuring don't.
    pub acting: bool,
    /// They hold `social.react`, which keeping a favorite asks for even
    /// while reactions are switched off.
    pub may_favorite: bool,
    /// They may use `social.report`.
    pub may_report: bool,
    /// They hold `social.feature`.
    pub may_feature: bool,
    /// The item is featured.
    pub featured: bool,
}

impl RowFacts for ItemFacts<'_> {
    fn decide(&self, action: &str, _row: &RowSubject) -> Option<RowState> {
        decide(action, self)
    }
}

/// How one of the actions every kind shares stands on an item: `None` for
/// another action, or one the item doesn't offer the viewer.
pub fn decide(action: &str, facts: &ItemFacts<'_>) -> Option<RowState> {
    let viewer = facts.viewer;
    let plain = |state, icon| RowState {
        state,
        icon,
        pressed: None,
    };
    match action {
        // Posts' and events' edits are a profile's.
        EDIT => (facts.acting && viewer.can_edit).then(|| plain("edit", "pencil")),
        DELETE => viewer.can_delete.then(|| plain("delete", "trash-2")),
        // Taking a favorite back is always allowed.
        FAVORITE => {
            (facts.acting && (facts.may_favorite || viewer.favorited)).then_some(RowState {
                state: if viewer.favorited {
                    "favorited"
                } else {
                    "favorite"
                },
                icon: "star",
                pressed: Some(viewer.favorited),
            })
        }
        FEATURE => facts.may_feature.then_some(RowState {
            state: if facts.featured {
                "featured"
            } else {
                "feature"
            },
            icon: "award",
            pressed: Some(facts.featured),
        }),
        REPORT => (facts.acting && !facts.own && facts.may_report).then(|| plain("report", "flag")),
        _ => None,
    }
}

/// What a list's menu offers the viewer, and the rights that decide the
/// actions every kind shares on its rows: read once for a page, from
/// memory.
#[derive(Debug, Clone, Default)]
pub struct Menu {
    /// The menu's actions for this viewer, in its order; none for guests.
    pub offered: Vec<&'static str>,
    /// They act as a profile.
    pub acting: bool,
    pub may_favorite: bool,
    pub may_report: bool,
    pub may_feature: bool,
}

impl Menu {
    /// `menu` as a list (`list`) offers it to the viewer. Reads nothing.
    /// An account acting as no profile is still offered what needs none,
    /// such as editing and deleting its profiles' items.
    pub fn new(state: &AppState, ctx: &ViewerCtx, menu: &str, list: &str) -> Self {
        if !ctx.signed_in {
            return Self::default();
        }
        let offered = state
            .ext::<RowActions>()
            .offered(state, &ctx.roles, menu, list);
        if offered.is_empty() {
            return Self::default();
        }
        let (acl, roles) = (
            state.ext::<Acl>(),
            RoleSet::from_names(ctx.roles.iter().cloned()),
        );
        Self {
            offered,
            acting: ctx.acting.is_some(),
            may_favorite: acl.holds(&roles, crate::permissions::REACT),
            may_report: acl.allows(&roles, crate::permissions::REPORT),
            may_feature: acl.allows(&roles, crate::permissions::FEATURE),
        }
    }

    /// The facts for an item of the page.
    pub fn facts<'a>(&self, viewer: &'a ItemViewer, own: bool, featured: bool) -> ItemFacts<'a> {
        ItemFacts {
            viewer,
            own,
            acting: self.acting,
            may_favorite: self.may_favorite,
            may_report: self.may_report,
            may_feature: self.may_feature,
            featured,
        }
    }

    /// What the item `id` offers the viewer, in the menu's order, as
    /// `facts` decide.
    pub fn decide(&self, facts: &dyn RowFacts, id: Id, own: bool) -> Vec<RowAction> {
        RowActions::decide(&self.offered, facts, &RowSubject { id, own })
    }

    /// What an item of a kind with no actions of its own offers the
    /// viewer: nothing for a guest (no `viewer`).
    pub fn shared(
        &self,
        viewer: Option<&ItemViewer>,
        id: Id,
        own: bool,
        featured: bool,
    ) -> Vec<RowAction> {
        match viewer {
            Some(viewer) if !self.offered.is_empty() => {
                self.decide(&self.facts(viewer, own, featured), id, own)
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(viewer: &ItemViewer) -> ItemFacts<'_> {
        ItemFacts {
            viewer,
            own: false,
            acting: true,
            may_favorite: true,
            may_report: true,
            may_feature: false,
            featured: false,
        }
    }

    #[test]
    fn shared_actions_follow_what_the_viewer_may_do() {
        let member = ItemViewer {
            can_react: true,
            ..ItemViewer::default()
        };
        let theirs = facts(&member);
        assert_eq!(decide(EDIT, &theirs), None);
        assert_eq!(decide(DELETE, &theirs), None);
        assert_eq!(decide(FAVORITE, &theirs).map(|s| s.state), Some("favorite"));
        assert_eq!(decide(REPORT, &theirs).map(|s| s.state), Some("report"));
        // Their own item: no report; a member without the permission: none either.
        let own = ItemFacts {
            own: true,
            ..theirs
        };
        assert_eq!(decide(REPORT, &own), None);
        let unable = ItemFacts {
            may_report: false,
            ..theirs
        };
        assert_eq!(decide(REPORT, &unable), None);
        let author = ItemViewer {
            can_edit: true,
            can_delete: true,
            favorited: true,
            ..ItemViewer::default()
        };
        let mine = ItemFacts {
            own: true,
            ..facts(&author)
        };
        assert!(decide(EDIT, &mine).is_some());
        assert!(decide(DELETE, &mine).is_some());
        let favorite = decide(FAVORITE, &mine).expect("taken back");
        assert_eq!(
            (favorite.state, favorite.pressed),
            ("favorited", Some(true))
        );
        assert_eq!(decide("discussions.pin", &mine), None);
        // An account acting as no profile deletes its profiles' items, and
        // edits, favorites and reports nothing: those need a profile.
        let no_profile = ItemFacts {
            acting: false,
            ..mine
        };
        assert_eq!(decide(EDIT, &no_profile), None);
        assert!(decide(DELETE, &no_profile).is_some());
        assert_eq!(decide(FAVORITE, &no_profile), None);
        let not_theirs = ItemFacts {
            acting: false,
            ..theirs
        };
        assert_eq!(decide(REPORT, &not_theirs), None);
    }

    #[test]
    fn an_item_only_read_offers_nothing_that_takes_part() {
        let named = |action: &str| {
            let state = RowState {
                state: "x",
                icon: "x",
                pressed: None,
            };
            RowAction::new(action, state)
        };
        let mut actions: Vec<RowAction> = [EDIT, FAVORITE, FEATURE, "events.rsvp", REPORT, DELETE]
            .into_iter()
            .map(named)
            .collect();
        // Subscribed: taken back without taking part.
        let mut subscribed = named("discussions.subscribe");
        subscribed.pressed = Some(true);
        actions.push(subscribed);
        for_reading(&mut actions, &["events.rsvp", "discussions.subscribe"]);
        let left: Vec<&str> = actions.iter().map(|a| a.action.as_str()).collect();
        assert_eq!(left, [EDIT, FEATURE, DELETE, "discussions.subscribe"]);
    }

    #[test]
    fn featuring_is_for_those_who_may_and_says_where_the_item_stands() {
        let member = ItemViewer {
            can_react: true,
            ..ItemViewer::default()
        };
        // Without `social.feature`, featured or not: nothing.
        assert_eq!(decide(FEATURE, &facts(&member)), None);
        let featured = ItemFacts {
            featured: true,
            ..facts(&member)
        };
        assert_eq!(decide(FEATURE, &featured), None);
        let staff = ItemFacts {
            may_feature: true,
            ..facts(&member)
        };
        let feature = decide(FEATURE, &staff).expect("offered");
        assert_eq!((feature.state, feature.pressed), ("feature", Some(false)));
        let unfeature = decide(
            FEATURE,
            &ItemFacts {
                featured: true,
                ..staff
            },
        )
        .expect("taken back");
        assert_eq!(
            (unfeature.state, unfeature.pressed),
            ("featured", Some(true))
        );
        // Their own item too: featuring isn't reporting.
        assert!(decide(FEATURE, &ItemFacts { own: true, ..staff }).is_some());
    }
}
