//! What the realtime module tells the discovery document, kept here so the
//! HTTP application doesn't depend on the module.

use serde::Serialize;
use utoipa::ToSchema;

/// The WebSocket's limits. A client that stays inside them is never refused
/// for size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct RealtimeLimits {
    /// Largest frame a client may send, in bytes.
    pub max_frame_bytes: u32,
    /// Entities one connection, or one `POST /sync`, may hold.
    pub max_holds: u32,
    /// Topics one connection may subscribe to at once.
    pub max_topics: u32,
    /// Changes one list sends in a round before asking for another.
    pub list_limit: u32,
    /// Longest sync cursor accepted, in bytes.
    pub max_cursor_bytes: u32,
    /// Seconds between the server's pings.
    pub ping_seconds: u32,
    /// Connections one profile may have open on one server; 0 for no
    /// limit. One more is closed at once with 1013.
    pub max_connections_per_profile: u32,
}

/// Registered by the realtime module with `Registrar::extension`.
#[derive(Debug, Clone, Copy)]
pub struct RealtimeInfo {
    /// The socket's path under the API prefix, `/realtime`.
    pub path: &'static str,
    /// Protocol versions spoken, oldest first.
    pub protocols: &'static [u32],
    pub limits: RealtimeLimits,
}
