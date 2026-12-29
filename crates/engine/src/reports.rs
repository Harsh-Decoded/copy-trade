//! The end-of-day report (brief of part 9, rules 19 to 25): what it holds ([`content`]), how it is kept ([`store`]) and
//! its Excel file ([`file`]). When one is made, and by whom, is in [`crate::daily`].

pub mod content;
pub(crate) mod file;
pub(crate) mod store;

use std::path::PathBuf;

use domain::daily::{REPORT_FROM, moment};
use jiff::Timestamp;
use jiff::civil::Date;

use self::content::Content;
use crate::platform::config::Mode;

/// A report as it is kept.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Report {
    pub day: Date,
    pub mode: Mode,
    pub made_at: Timestamp,
    /// The name of the person; None when the app made it by itself.
    pub made_by: Option<String>,
    pub is_late: bool,
    pub content: Content,
    pub file: Option<PathBuf>,
    pub file_problem: Option<String>,
}

/// False for a report that was made while the exchanges were still open (rule 22).
pub(crate) fn is_of_whole_day(day: Date, made_at: Timestamp) -> bool {
    made_at >= moment(day, REPORT_FROM)
}
