//! Hiding inside JSON, which most of the problem file is. Only the text of a value is changed: a number or a word of
//! the app that reads like a code stays, and every line can still be read as JSON.

use jiff::Timestamp;
use serde_json::Value;

use super::hidden::Hidden;

/// Fields that only the app fills, with its own words and numbers, such as "test" for the mode.
const OWN_FIELDS: [&str; 9] =
    ["action", "environment", "event", "level", "mode", "service", "target", "trace_id", "version"];

impl Hidden {
    /// Hides what must not leave this PC in every text of a value.
    pub fn hide_in(&self, value: &mut Value) {
        match value {
            Value::String(text) if !is_a_moment(text) => *text = self.replaced(text),
            Value::Array(values) => values.iter_mut().for_each(|value| self.hide_in(value)),
            Value::Object(fields) => {
                let fields = fields.iter_mut().filter(|(name, _)| !is_own(name));
                fields.for_each(|(_, value)| self.hide_in(value));
            }
            _ => {}
        }
    }

    /// Whether a text of a finished value still holds a key, a password, a code or a server that the app knows.
    pub fn is_left_in_value(&self, value: &Value) -> bool {
        any_text(value, &mut |text| self.is_left_in(text))
    }

    /// A line of a log as it goes into the file.
    pub fn replaced_line(&self, line: &str) -> String {
        match object(line) {
            Some(mut line) => {
                self.hide_in(&mut line);
                line.to_string()
            }
            None => self.replaced(line),
        }
    }

    pub fn is_left_in_line(&self, line: &str) -> bool {
        object(line).map_or_else(|| self.is_left_in(line), |line| self.is_left_in_value(&line))
    }
}

/// Whether one of the texts is wanted. It ends with the first one that is.
pub(super) fn any_text(value: &Value, is_wanted: &mut impl FnMut(&str) -> bool) -> bool {
    match value {
        Value::String(text) => !is_a_moment(text) && is_wanted(text),
        Value::Array(values) => values.iter().any(|value| any_text(value, is_wanted)),
        Value::Object(fields) => fields.iter().any(|(name, value)| !is_own(name) && any_text(value, is_wanted)),
        _ => false,
    }
}

fn is_own(field: &str) -> bool {
    OWN_FIELDS.contains(&field)
}

/// A line of the app log or of the actions. The database log is plain text.
pub(super) fn object(line: &str) -> Option<Value> {
    serde_json::from_str(line).ok().filter(Value::is_object)
}

/// Such as "2026-12-28T05:10:00.123Z": its digits are no code.
fn is_a_moment(text: &str) -> bool {
    text.ends_with('Z') && text.parse::<Timestamp>().is_ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::support::hidden::StandIn;

    /// A client whose code is a number, and a log in with a word of the app as its name and user.
    fn hidden() -> Hidden {
        let mut hidden = Hidden::default();
        hidden.code("102345", StandIn::Client(3));
        hidden.name("A\tB", StandIn::Client(4));
        hidden.code("TEST", StandIn::LogIn(1));
        hidden
    }

    #[test]
    fn numbers_and_the_words_of_the_app_stay_so_every_line_can_be_read() {
        let line = json!({
            "ts": "2026-12-28T05:10:00.102345Z", "level": "INFO", "mode": "test", "trace_id": "9a102345",
            "bytes": 102345, "event": "test.done", "message": "102345 by test",
            "said": ["code 102345", { "102345": true }],
        });
        let shown = hidden().replaced_line(&line.to_string());
        let expected = json!({
            "ts": "2026-12-28T05:10:00.102345Z", "level": "INFO", "mode": "test", "trace_id": "9a102345",
            "bytes": 102345, "event": "test.done", "message": "Client 3 by Log in 1",
            "said": ["code Client 3", { "102345": true }],
        });
        assert_eq!(serde_json::from_str::<Value>(&shown).unwrap(), expected);
        assert!(!hidden().is_left_in_line(&shown), "what stays is no code");
        assert!(hidden().is_left_in_line(&line.to_string()));
    }

    #[test]
    fn a_line_that_is_not_json_is_a_text() {
        let line = "DETAIL:  Key (code)=(102345) \"mode\":\"test";
        assert_eq!(hidden().replaced_line(line), "DETAIL:  Key (code)=(Client 3) \"mode\":\"Log in 1");
        assert!(hidden().is_left_in_line(line));
        assert_eq!(hidden().replaced_line("102345"), "Client 3", "a number alone is no line of the app");
    }

    #[test]
    fn a_text_is_hidden_as_it_was_before_json_wrote_it() {
        let line = json!({ "said": "3\t1\t102345\tA\tB" }).to_string();
        assert_eq!(hidden().replaced_line(&line), json!({ "said": "3\t1\tClient 3\tClient 4" }).to_string());
    }
}
