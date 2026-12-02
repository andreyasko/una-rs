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

/// Collects every failed field of a body, so one answer names them all.
///
/// ```
/// use una_core::validate::Checks;
///
/// fn name(raw: &str) -> Result<String, Vec<una_core::FieldError>> {
///     let mut checks = Checks::default();
///     let name = raw.trim();
///     checks.fail_if(name.is_empty(), "name", "required", "Give a name.");
///     checks.finish(name.to_owned())
/// }
/// assert!(name(" ").is_err());
/// assert_eq!(name(" Ann ").unwrap(), "Ann");
/// ```
#[derive(Debug, Default)]
#[must_use = "a check that is never finished answers nothing"]
pub struct Checks(Vec<FieldError>);

impl Checks {
    pub fn fail(
        &mut self,
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) {
        self.0.push(FieldError::new(field, code, message));
    }

    pub fn fail_if(
        &mut self,
        failed: bool,
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) {
        if failed {
            self.fail(field, code, message);
        }
    }

    /// Adds the fields another check failed.
    pub fn extend(&mut self, errors: impl IntoIterator<Item = FieldError>) {
        self.0.extend(errors);
    }

    /// What a part's check made, keeping its failures with the rest.
    pub fn take<T>(&mut self, checked: Result<T, Vec<FieldError>>) -> Option<T> {
        checked.map_err(|errors| self.0.extend(errors)).ok()
    }

    /// The failures alone, for a part another body's check takes in.
    pub fn into_errors(self) -> Vec<FieldError> {
        self.0
    }

    /// `checked` when nothing failed, otherwise every failure.
    pub fn finish<T>(self, checked: T) -> Result<T, Vec<FieldError>> {
        if self.0.is_empty() {
            Ok(checked)
        } else {
            Err(self.0)
        }
    }

    /// Like `finish`, for a value made by `take`, which is `None` only
    /// when its part failed.
    pub fn finish_taken<T>(self, checked: Option<T>) -> Result<T, Vec<FieldError>> {
        match checked {
            Some(checked) => self.finish(checked),
            None => Err(self.0),
        }
    }
}
