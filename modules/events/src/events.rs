//! Event lifecycle events. Publication is the shared
//! `una_content::ItemPublished`, which the timeline records; these are for
//! modules that care about events in particular.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventUpdated {
    pub event_id: Id,
}

impl DomainEvent for EventUpdated {
    const TYPE: &'static str = "events.updated";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventDeleted {
    pub event_id: Id,
}

impl DomainEvent for EventDeleted {
    const TYPE: &'static str = "events.deleted";
}

/// A profile answered an event, changed its answer or withdrew it
/// (`status: None`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttendanceChanged {
    pub event_id: Id,
    pub profile_id: Id,
    pub status: Option<crate::RsvpStatus>,
}

impl DomainEvent for AttendanceChanged {
    const TYPE: &'static str = "events.attendance_changed";
}
