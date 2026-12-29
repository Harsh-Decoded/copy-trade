//! Errors in the RFC 9457 "problem details" shape. Each carries a stable module code and the trace id, so a reported
//! error leads to its log lines (standard 9.10, 12.3). JSON field names are snake_case in every contract of this
//! project.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// No problem-type pages exist, so this is always `about:blank` and `title` is the HTTP status phrase.
    #[serde(rename = "type")]
    pub problem_type: &'static str,
    pub title: &'static str,
    pub status: u16,
    /// A plain sentence for the person reading it: what went wrong and what to do.
    pub detail: String,
    /// Stable machine-readable code, `<module>.<reason>`, such as `users.last_admin`.
    pub code: String,
    /// Written as 32 hex digits, the way every log line writes it, so the two can be matched.
    #[serde(with = "uuid::serde::simple")]
    pub trace_id: Uuid,
    /// Extension members of RFC 9457. Boxed, so every result that can fail with a problem stays small.
    #[serde(flatten)]
    pub extra: Option<Box<Extra>>,
}

/// What only some problems carry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Extra {
    /// A form's problems, field by field, in the words shown next to each field.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    /// On a log in refused by the lock: when the user ID opens again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked_until: Option<Timestamp>,
}

impl Problem {
    pub fn new(status: u16, code: impl Into<String>, detail: impl Into<String>, trace_id: Uuid) -> Self {
        Self {
            problem_type: "about:blank",
            title: status_phrase(status),
            status,
            detail: detail.into(),
            code: code.into(),
            trace_id,
            extra: None,
        }
    }

    /// The same problem with a form's field problems.
    #[must_use]
    pub fn with_fields(mut self, fields: BTreeMap<String, String>) -> Self {
        self.extra = Some(Box::new(Extra { fields, locked_until: None }));
        self
    }

    /// The same problem with one field's problem.
    #[must_use]
    pub fn with_field(self, field: &str, words: impl Into<String>) -> Self {
        self.with_fields(BTreeMap::from([(field.to_owned(), words.into())]))
    }
}

impl Problem {
    /// What is wrong with one field of a form.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.extra.as_ref()?.fields.get(name).map(String::as_str)
    }

    pub fn locked_until(&self) -> Option<Timestamp> {
        self.extra.as_ref()?.locked_until
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({}, trace id {})", self.detail, self.code, self.trace_id.simple())
    }
}

impl std::error::Error for Problem {}

const fn status_phrase(status: u16) -> &'static str {
    match status {
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        422 => "Unprocessable Content",
        423 => "Locked",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    }
}
