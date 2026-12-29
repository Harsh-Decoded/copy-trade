//! The files that a person saves on the own PC: their name, and how they are made. The same for the main PC and for
//! office PCs (part 10, rule 30).

use std::path::Path;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Engine;
use crate::access::SessionId;
use crate::downloads::DownloadDraft;
use crate::platform::config::Mode;
use crate::platform::folders;
use crate::problem::Problem;
use crate::support::problem_file::ProblemDraft;

/// A file that the app makes for a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case", deny_unknown_fields)]
pub enum Wanted {
    /// Every client with every setting, or an empty list to fill in.
    ClientList { is_empty: bool },
    /// Orders, master trades, positions and actions as Excel.
    Download { draft: DownloadDraft },
    /// Logs and state for the person who helps.
    ProblemFile { draft: ProblemDraft },
    /// The Excel file of an end-of-day report.
    Report { day: Date, mode: Mode },
}

impl Wanted {
    /// The ending, for the file window.
    pub fn ending(&self) -> &'static str {
        match self {
            Wanted::ClientList { .. } | Wanted::Download { .. } | Wanted::Report { .. } => "xlsx",
            Wanted::ProblemFile { .. } => "zip",
        }
    }
}

impl Engine {
    /// The name that the file window suggests. Wrong fields are marked before that window opens.
    pub async fn file_name(&self, session: SessionId, wanted: &Wanted) -> Result<String, Problem> {
        match wanted {
            Wanted::ClientList { is_empty } => Ok(self.accounts().list_name(*is_empty)),
            Wanted::Download { draft } => self.downloads().name(session, draft).await,
            Wanted::ProblemFile { .. } => Ok(self.problem_file_name()),
            Wanted::Report { day, mode } => {
                let path = self.daily().report_file(session, *day, *mode).await?;
                Ok(path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default())
            }
        }
    }

    /// Makes the file at `path`, together with its record.
    pub async fn make_file(&self, session: SessionId, wanted: &Wanted, path: &Path) -> Result<(), Problem> {
        match wanted {
            Wanted::ClientList { is_empty: true } => self.accounts().save_empty_list(session, path).await,
            Wanted::ClientList { is_empty: false } => self.accounts().save_list(session, path).await,
            Wanted::Download { draft } => self.downloads().save(session, draft, path).await,
            Wanted::ProblemFile { draft } => self.save_problem_file(session, draft, path).await,
            Wanted::Report { day, mode } => {
                let from = self.daily().report_file(session, *day, *mode).await?;
                let to = path.to_owned();
                let copied = folders::work(folders::ANSWER_TIME, move || std::fs::copy(from, to)).await;
                copied.map(|_| ()).map_err(|e| {
                    let trace_id = Uuid::new_v4();
                    tracing::warn!(event = "report.not_copied", trace_id = %trace_id.simple(), error = %e, "The file of a report could not be read");
                    let words = format!("The report could not be read: {}.", folders::problem_words(&e));
                    Problem::new(500, "report.not_copied", words, trace_id)
                })
            }
        }
    }
}
