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

    #[error(transparent)]
    Internal(#[from] anyhow::Error),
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

    /// A single-field validation error.
    pub fn invalid(
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::Invalid(vec![FieldError::new(field, code, message)])
    }
}

impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        Self::Internal(e.into())
    }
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
