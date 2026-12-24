//! Domain primitives shared by every una-rs crate: identifiers, time, keyset
//! pagination and the domain error type.

pub mod clock;
pub mod cursor;
pub mod error;
pub mod id;
pub mod money;
pub mod search;
pub mod validate;

pub use clock::{Clock, ManualClock, SystemClock};
pub use cursor::{Cursor, Page, PageRequest};
pub use error::{Error, FieldError, Result};
pub use id::{Id, IdGenerator, NoId};
pub use money::format_money;
pub use search::{escape_like, search_words};
pub use validate::Validate;

/// For a field of a `PATCH` body that can be cleared: absent leaves it as it
/// is (`None`), `null` clears it (`Some(None)`), a value sets it. Use with
/// `#[serde(default, deserialize_with = "una_core::nullable")]`.
pub fn nullable<'de, D, T>(d: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(d).map(Some)
}
