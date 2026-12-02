//! Request bodies that check themselves.

use crate::error::FieldError;

/// A request body with rules that need nothing but the body: lengths,
/// required fields, values that go together. A handler takes it as
/// `una_kernel::http::Valid<T>`, which answers `422 invalid_input` with
/// every field that failed before the handler runs, so the handler only
/// sees what passed. Rules that need the database, settings, the clock or
/// the viewer stay in the handler or its service.
///
/// Checking may make something the handler needs (sanitized text, a
/// trimmed name): `Checked` is that, or `Self` when checking changes
/// nothing.
pub trait Validate: Sized {
    type Checked;

    /// The checked body, or every field that failed, never an empty list.
    fn validate(self) -> Result<Self::Checked, Vec<FieldError>>;
}
