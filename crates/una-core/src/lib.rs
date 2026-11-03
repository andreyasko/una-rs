//! Domain primitives shared by every una-rs crate: identifiers, time, keyset
//! pagination and the domain error type.

pub mod clock;
pub mod cursor;
pub mod error;
pub mod id;

pub use clock::{Clock, ManualClock, SystemClock};
pub use cursor::{Cursor, Page, PageRequest};
pub use error::{Error, FieldError, Result};
pub use id::{Id, IdGenerator};
