//! Media events other modules react to.

use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::DomainEvent;

/// A video finished processing: its MP4 copy and poster are ready
/// (`ready`), or it couldn't be processed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoProcessed {
    pub media_id: Id,
    /// The content it's attached to, if any yet.
    pub content_id: Option<Id>,
    pub ready: bool,
}

impl DomainEvent for VideoProcessed {
    const TYPE: &'static str = "media.video_processed";
}
