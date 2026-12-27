//! The actions an event's row offers in the events list (`event_row`,
//! which Studio's navigation builder edits): the ones every kind of content
//! shares (`una_social::rows`) and an event's own, going to it. Each is
//! decided from what the list read for its page, by the rules its route
//! checks (`PUT /events/{id}/rsvp`), so a row costs no query.

use chrono::{DateTime, Utc};
use una_content::ContentState;
use una_identity::row_actions::{
    EVENT_ROW, RowActionSpec, RowActions, RowFacts, RowMenuSpec, RowState, RowSubject, lists,
    subjects,
};
use una_kernel::{AppState, Registrar};
use una_social::rows::ItemFacts;

use crate::attendance::RsvpStatus;

/// `PUT /events/{id}/rsvp` saying going, or `DELETE` taking it back.
pub const RSVP: &str = "events.rsvp";

/// An event's own actions that take part in it
/// (`una_social::rows::for_reading`).
pub(crate) const TAKING_PART: &[&str] = &[RSVP];

const ACTIONS: &[RowActionSpec] = &[RowActionSpec {
    name: RSVP,
    subject: subjects::CONTENT,
    lists: &[lists::EVENTS],
    states: &["attend", "attending"],
}];

pub(crate) fn install(r: &mut Registrar<'_>) {
    r.install(|state: AppState| async move {
        let rows = state.ext::<RowActions>();
        rows.declare_menu(RowMenuSpec {
            name: EVENT_ROW,
            subject: subjects::CONTENT,
            lists: &[lists::EVENTS],
        });
        rows.declare("events", ACTIONS);
        Ok(())
    });
}

/// What decides an event's row actions for the viewer.
pub(crate) struct Facts<'a> {
    /// What decides the actions every kind shares.
    pub item: ItemFacts<'a>,
    /// The viewer's answer, if they gave one.
    pub rsvp: Option<RsvpStatus>,
    /// They are suspended, and answer nothing.
    pub suspended: bool,
    pub state: ContentState,
    /// When it is over: its end, or its start when it has none.
    pub ends: DateTime<Utc>,
    pub now: DateTime<Utc>,
    pub capacity: Option<i32>,
    pub going_count: i32,
}

impl Facts<'_> {
    /// Whether the viewer may say they are going, as the route decides.
    fn may_attend(&self) -> bool {
        self.item.acting
            && !self.suspended
            && self.state == ContentState::Published
            && self.ends >= self.now
            && self.capacity.is_none_or(|c| self.going_count < c)
    }
}

impl RowFacts for Facts<'_> {
    fn decide(&self, action: &str, _row: &RowSubject) -> Option<RowState> {
        match action {
            // Taking an answer back is always allowed.
            RSVP => {
                let going = self.rsvp == Some(RsvpStatus::Going);
                (going || self.may_attend()).then_some(RowState {
                    state: if going { "attending" } else { "attend" },
                    icon: "calendar-check",
                    pressed: Some(going),
                })
            }
            _ => una_social::rows::decide(action, &self.item),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;
    use una_core::Id;
    use una_social::ItemViewer;

    use super::*;

    fn rsvp(facts: &Facts<'_>) -> Option<(&'static str, Option<bool>)> {
        let row = RowSubject {
            id: Id::from_raw(1),
            own: false,
        };
        facts.decide(RSVP, &row).map(|s| (s.state, s.pressed))
    }

    #[test]
    fn going_is_offered_while_the_route_takes_it_and_taken_back_always() {
        let viewer = ItemViewer::default();
        let now = Utc::now();
        let open = Facts {
            item: ItemFacts {
                viewer: &viewer,
                own: false,
                acting: true,
                may_favorite: true,
                may_report: true,
                may_feature: false,
                featured: false,
            },
            rsvp: None,
            suspended: false,
            state: ContentState::Published,
            ends: now + Duration::hours(1),
            now,
            capacity: Some(2),
            going_count: 1,
        };
        assert_eq!(rsvp(&open), Some(("attend", Some(false))));
        let maybe = Facts {
            rsvp: Some(RsvpStatus::Maybe),
            ..open
        };
        assert_eq!(rsvp(&maybe), Some(("attend", Some(false))));
        let full = Facts {
            going_count: 2,
            ..open
        };
        assert_eq!(rsvp(&full), None);
        let ended = Facts {
            ends: now - Duration::minutes(1),
            ..open
        };
        assert_eq!(rsvp(&ended), None);
        let held = Facts {
            state: ContentState::Draft,
            ..open
        };
        assert_eq!(rsvp(&held), None);
        let going = Facts {
            rsvp: Some(RsvpStatus::Going),
            ..ended
        };
        assert_eq!(rsvp(&going), Some(("attending", Some(true))));
        let unlimited = Facts {
            capacity: None,
            going_count: 500,
            ..open
        };
        assert!(rsvp(&unlimited).is_some());
        // Answering is a profile's: an account acting as none isn't offered it.
        let no_profile = Facts {
            item: ItemFacts {
                acting: false,
                ..open.item
            },
            ..open
        };
        assert_eq!(rsvp(&no_profile), None);
        // Someone suspended takes an answer back and gives none.
        let suspended = Facts {
            suspended: true,
            ..open
        };
        assert_eq!(rsvp(&suspended), None);
        let leaving = Facts {
            suspended: true,
            ..going
        };
        assert_eq!(rsvp(&leaving), Some(("attending", Some(true))));
    }
}
