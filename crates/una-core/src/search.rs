//! The words a search is for, by one rule wherever they are typed: the search
//! page, a section's list and the page that shows it.

use crate::{Error, Result};

/// `words` as they stand in an `ILIKE` pattern: its wildcards and its escape
/// are characters to find.
pub fn escape_like(words: &str) -> String {
    words
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// The words to find, trimmed, or `None` when there are none. Fails with
/// `invalid_length` on `q` unless there are 2 to 200 characters, and with
/// `invalid` for a NUL, which the database takes in no text.
pub fn search_words(q: Option<&str>) -> Result<Option<String>> {
    let q = q.unwrap_or_default().trim();
    if q.contains('\0') {
        Err(Error::invalid("q", "invalid", "Search for words as text."))
    } else if q.is_empty() {
        Ok(None)
    } else if (2..=200).contains(&q.chars().count()) {
        Ok(Some(q.to_owned()))
    } else {
        Err(Error::invalid(
            "q",
            "invalid_length",
            "Search for 2 to 200 characters.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::search_words;

    #[test]
    fn words_are_trimmed_and_two_to_two_hundred_characters() {
        assert_eq!(search_words(None).unwrap(), None);
        assert_eq!(search_words(Some("  ")).unwrap(), None);
        assert_eq!(search_words(Some(" да ")).unwrap().as_deref(), Some("да"));
        assert!(search_words(Some(" a ")).is_err());
        assert!(search_words(Some(&"й".repeat(200))).is_ok());
        assert!(search_words(Some(&"a".repeat(201))).is_err());
        assert!(search_words(Some("ab\0")).is_err());
    }
}
