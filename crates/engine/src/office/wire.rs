//! What the main PC and an office PC say to each other: JSON inside TLS. Both have the same version (rule 29), so there
//! is one shape of each and no older one to keep.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::access::EndReason;
use crate::health::Health;
use crate::mirroring::Run;
use crate::platform::config::Mode;
use crate::problem::{Extra, Problem};
use crate::users::Me;

/// The secret of the office PC (rule 11).
pub(super) const PC: &str = "x-office-pc";
/// The session of the person who is logged in there.
pub(super) const SESSION: &str = "x-session";
/// The version of the app on the office PC.
pub(super) const VERSION: &str = "x-app-version";
/// The name of a file, as hex of UTF-8: a header takes no other letters than ASCII.
pub(super) const FILE_NAME: &str = "x-file-name";

pub(super) const CONNECT: &str = "/connect";
pub(super) const STREAM: &str = "/stream";
pub(super) const HERE: &str = "/here";
pub(super) const USED: &str = "/used";
pub(super) const LOG_IN: &str = "/log-in";
pub(super) const LOG_OUT: &str = "/log-out";
pub(super) const CALL: &str = "/call/";
pub(super) const FILE_NAME_OF: &str = "/file-name";
pub(super) const FILE: &str = "/file";
pub(super) const CHECK_LIST: &str = "/check-list";

/// The largest client list that is sent, a little more than what [`crate::accounts::list`] reads.
pub(super) const LIST_BYTES: usize = 21 * 1024 * 1024;

/// The last part of a file name that came over the network: a name must not lead out of its folder.
pub(super) fn last_part(name: &str) -> Option<&str> {
    name.rsplit(['/', '\\', ':']).next().filter(|name| !name.is_empty() && !name.starts_with('.'))
}

/// The codes of the problems after which an office PC does not simply try again.
pub(super) const OTHER_VERSION: &str = "office.other_version";
pub(super) const NOT_LET_IN: &str = "office.not_let_in";
/// Rule 33.
pub(super) const TOO_MANY_TRIES: &str = "office.too_many_tries";

/// The second part of a connection code.
#[derive(Serialize, Deserialize)]
pub(super) struct Connect {
    pub secret: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Connected {
    pub secret: String,
    /// The name that the admin gave this PC.
    pub pc: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct LogIn {
    pub user_id: String,
    pub password: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Opened {
    pub session: String,
    pub me: Me,
}

/// What the frame of the window shows, whichever page is open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Now {
    /// The person who is logged in at this office PC; None too when the database does not say who it is.
    pub me: Option<Me>,
    pub health: Health,
    pub mode: Mode,
    pub run: Run,
}

/// One line of the stream from the main PC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "line", rename_all = "snake_case")]
pub enum Line {
    /// The first line, and whenever it changed.
    Now {
        now: Box<Now>,
        /// The session that came with the request, if one did, has ended. Only the first line can say so: later ones
        /// can be older than a log in that has just been made.
        has_ended: bool,
    },
    /// An event for the page, as the main PC's own page gets it.
    Event {
        event: Value,
    },
    /// An alert for a message of Windows. Only sent while somebody is logged in: the words may hold names.
    Alert {
        words: String,
        shows_message: bool,
        plays_sound: bool,
    },
    LoggedOut {
        reason: EndReason,
    },
}

/// A [`Problem`] on its way.
#[derive(Deserialize)]
pub(super) struct ProblemText {
    status: u16,
    code: String,
    detail: String,
    #[serde(with = "uuid::serde::simple")]
    trace_id: Uuid,
    #[serde(default)]
    fields: BTreeMap<String, String>,
    #[serde(default)]
    locked_until: Option<Timestamp>,
}

impl From<ProblemText> for Problem {
    fn from(text: ProblemText) -> Self {
        let mut problem = Problem::new(text.status, text.code, text.detail, text.trace_id);
        if !text.fields.is_empty() || text.locked_until.is_some() {
            problem.extra = Some(Box::new(Extra { fields: text.fields, locked_until: text.locked_until }));
        }
        problem
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_does_not_lead_out_of_its_folder() {
        for (sent, name) in [
            ("clients.xlsx", Some("clients.xlsx")),
            (r"..\..\Startup\clients.xlsx", Some("clients.xlsx")),
            ("/etc/clients.xlsx", Some("clients.xlsx")),
            ("C:clients.xlsx", Some("clients.xlsx")),
            ("..", None),
            (r"reports\", None),
            ("", None),
        ] {
            assert_eq!(last_part(sent), name, "{sent}");
        }
    }

    #[test]
    fn a_problem_arrives_as_it_was_sent() {
        let trace_id = Uuid::new_v4();
        let plain = Problem::new(409, "users.last_admin", "Give another user the right first.", trace_id);
        let form =
            Problem::new(422, "form.invalid", "Correct the marked fields.", trace_id).with_field("name", "Type it.");
        let mut locked = Problem::new(423, "login.locked", "Wait 5 minutes.", trace_id);
        let until = Some("2026-12-28T05:15:00Z".parse().unwrap());
        locked.extra = Some(Box::new(Extra { locked_until: until, ..Extra::default() }));
        for problem in [plain, form, locked] {
            let sent = serde_json::to_string(&problem).unwrap();
            let arrived: Problem = serde_json::from_str::<ProblemText>(&sent).unwrap().into();
            assert_eq!(arrived, problem);
        }
    }
}
