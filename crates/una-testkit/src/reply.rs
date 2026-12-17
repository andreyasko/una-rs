//! Assertions on an answer, each naming the body when it fails, so a test
//! reads as what it expects rather than as `assert_eq!` on a status and a
//! code with the body repeated in every message.

use axum::http::StatusCode;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::Reply;

impl Reply {
    /// The problem document's `code`, if the answer is one.
    pub fn code(&self) -> Option<&str> {
        self.body["code"].as_str()
    }

    /// The body as `T`.
    #[track_caller]
    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_value(self.body.clone())
            .unwrap_or_else(|e| panic!("the body isn't the type asked for ({e}): {}", self.body))
    }

    /// Fails unless the answer has `status`.
    #[track_caller]
    pub fn assert_status(&self, status: StatusCode) -> &Self {
        assert_eq!(self.status, status, "{}", self.body);
        self
    }

    /// Fails unless the answer is a success (2xx); returns the body.
    #[track_caller]
    pub fn assert_ok(&self) -> &Value {
        assert!(
            self.status.is_success(),
            "expected a success, got {}: {}",
            self.status,
            self.body
        );
        &self.body
    }

    /// Fails unless the answer is a problem with `status` and `code`.
    #[track_caller]
    pub fn assert_problem(&self, status: StatusCode, code: &str) -> &Self {
        assert_eq!(
            (self.status, self.code()),
            (status, Some(code)),
            "{}",
            self.body
        );
        self
    }

    /// Fails unless the answer is a page of `len` items; returns them.
    #[track_caller]
    pub fn assert_page_len(&self, len: usize) -> &[Value] {
        self.assert_ok();
        let items = self.body["items"]
            .as_array()
            .unwrap_or_else(|| panic!("not a page: {}", self.body));
        assert_eq!(items.len(), len, "{}", self.body);
        items
    }

    /// The `next_cursor` of a page, `None` on the last one.
    #[track_caller]
    pub fn next_cursor(&self) -> Option<&str> {
        let cursor = &self.body["next_cursor"];
        assert!(
            cursor.is_null() || cursor.is_string(),
            "not a page: {}",
            self.body
        );
        cursor.as_str()
    }
}
