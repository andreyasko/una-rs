//! The domain error type.
//!
//! Services return [`Error`]; the HTTP layer maps each variant to a status
//! and an RFC 9457 problem document. Reasons are stable machine-readable
//! codes; clients localize them, the server never sends translated prose.

use serde::Serialize;
use utoipa::ToSchema;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{entity} not found")]
    NotFound { entity: &'static str },

    /// Missing or failed authentication: `unauthenticated`,
    /// `invalid_credentials`, `invalid_token`, ...
    #[error("not authenticated: {reason}")]
    Unauthenticated { reason: &'static str },

    #[error("forbidden: {reason}")]
    Forbidden { reason: &'static str },

    #[error("conflict: {reason}")]
    Conflict { reason: &'static str },

    #[error("invalid input")]
    Invalid(Vec<FieldError>),

    #[error("rate limited, retry after {retry_after_secs}s")]
    RateLimited { retry_after_secs: u64 },

    /// The server can't do this right now and the same request may
    /// succeed in a moment: `ids_unavailable`, `overloaded`.
    #[error("unavailable: {reason}")]
    Unavailable { reason: &'static str },

    #[error(transparent)]
    Internal(anyhow::Error),
}

/// A helper that answers `anyhow::Result` (recording an event, queueing an
/// email) must not turn "try again in a moment" into a fault of the
/// server's, nor a text the database can't hold: those are found again under
/// whatever context they got.
impl From<anyhow::Error> for Error {
    fn from(e: anyhow::Error) -> Self {
        for cause in e.chain() {
            if let Some(Self::Unavailable { reason }) = cause.downcast_ref::<Self>() {
                return Self::Unavailable { reason };
            }
            if let Some(no_id) = cause.downcast_ref::<crate::id::NoId>() {
                return (*no_id).into();
            }
            if let Some(known) = cause.downcast_ref::<sqlx::Error>().and_then(Self::known) {
                return known;
            }
        }
        Self::Internal(e)
    }
}

impl Error {
    pub fn not_found(entity: &'static str) -> Self {
        Self::NotFound { entity }
    }

    /// No valid credentials were presented.
    pub fn unauthenticated() -> Self {
        Self::Unauthenticated {
            reason: "unauthenticated",
        }
    }

    pub fn unauthenticated_because(reason: &'static str) -> Self {
        Self::Unauthenticated { reason }
    }

    pub fn forbidden(reason: &'static str) -> Self {
        Self::Forbidden { reason }
    }

    pub fn conflict(reason: &'static str) -> Self {
        Self::Conflict { reason }
    }

    /// A database error as the conflict `reason` when it is a unique
    /// violation (a slug or address someone else has), else as it is.
    pub fn taken(e: sqlx::Error, reason: &'static str) -> Self {
        match &e {
            sqlx::Error::Database(db) if db.is_unique_violation() => Self::conflict(reason),
            _ => e.into(),
        }
    }

    /// A database error that isn't a fault of the server's.
    fn known(e: &sqlx::Error) -> Option<Self> {
        match e {
            // Nothing is broken and nothing was done: the next try may
            // find a connection free.
            sqlx::Error::PoolTimedOut => Some(Self::overloaded()),
            sqlx::Error::Database(db) if holds_nul(&**db) => Some(Self::invalid(
                "text",
                "invalid_characters",
                "Text can't have a NUL character.",
            )),
            _ => None,
        }
    }

    /// Every database connection stayed busy for as long as the pool
    /// waits: the server has more work than it can do.
    fn overloaded() -> Self {
        Self::Unavailable {
            reason: "overloaded",
        }
    }

    /// A single-field validation error.
    pub fn invalid(
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::Invalid(vec![FieldError::new(field, code, message)])
    }
}

impl From<crate::id::NoId> for Error {
    fn from(_: crate::id::NoId) -> Self {
        Self::Unavailable {
            reason: "ids_unavailable",
        }
    }
}

impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        Self::known(&e).unwrap_or_else(|| Self::Internal(e.into()))
    }
}

/// Whether Postgres refused a value for the character no text or JSON of
/// its can hold: what someone sent, whichever field it was in, and not a
/// fault of the server's.
fn holds_nul(e: &dyn sqlx::error::DatabaseError) -> bool {
    matches!(e.code().as_deref(), Some("22021" | "22P05"))
}

/// One invalid input field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FieldError {
    /// Path of the field, for example `title` or `options[2].text`.
    pub field: String,
    /// Stable machine-readable code, for example `too_long`.
    pub code: String,
    /// Developer-facing explanation in English.
    pub message: String,
}

impl FieldError {
    pub fn new(
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            field: field.into(),
            code: code.into(),
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Context;

    use super::*;
    use crate::id::NoId;

    /// "Try again" stays that through a helper that answers `anyhow`;
    /// everything else that comes that way is a fault, as before.
    #[test]
    fn unavailable_survives_anyhow() {
        let no_id: anyhow::Result<()> = Err(NoId::Exhausted).context("recording an event");
        assert!(matches!(
            Error::from(no_id.unwrap_err()),
            Error::Unavailable {
                reason: "ids_unavailable"
            }
        ));
        let wrapped = anyhow::Error::from(Error::from(NoId::NoNode)).context("queueing");
        assert!(matches!(
            Error::from(wrapped),
            Error::Unavailable {
                reason: "ids_unavailable"
            }
        ));
        let no_connection =
            anyhow::Error::from(sqlx::Error::PoolTimedOut).context("loading the page");
        assert!(matches!(
            Error::from(no_connection),
            Error::Unavailable {
                reason: "overloaded"
            }
        ));
        let not_found = anyhow::Error::from(Error::not_found("post"));
        assert!(matches!(Error::from(not_found), Error::Internal(_)));
        assert!(matches!(
            Error::from(anyhow::anyhow!("broken")),
            Error::Internal(_)
        ));
    }

    /// A pool with no connection to give is the server being busy, not
    /// broken; any other database error is still a fault.
    #[test]
    fn a_pool_timeout_is_overload() {
        assert!(matches!(
            Error::from(sqlx::Error::PoolTimedOut),
            Error::Unavailable {
                reason: "overloaded"
            }
        ));
        assert!(matches!(
            Error::from(sqlx::Error::PoolClosed),
            Error::Internal(_)
        ));
        assert!(matches!(
            Error::from(sqlx::Error::RowNotFound),
            Error::Internal(_)
        ));
    }
}
