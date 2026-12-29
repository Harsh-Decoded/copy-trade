//! What the window is told about the shell's state: the JSON shapes of ui/src/lib/engine/types.ts. Paths under the
//! home folder are shown from `~`, which is shorter and keeps the Windows user name out of copied details.

use std::path::{MAIN_SEPARATOR, Path};

use engine::access::EndReason;
use engine::health::Health;
use engine::mirroring::Run;
use engine::platform::config::Mode;
use engine::platform::startup::Check;
use engine::users::Me;
use engine::{About, StartupReport, VersionInfo};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct AppStateView {
    /// Grows with every change, so the window never takes an older answer over a newer one.
    pub revision: u64,
    pub version: VersionInfo,
    #[serde(flatten)]
    pub phase: PhaseView,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PhaseView {
    Starting,
    Ready(Box<ReadyView>),
    Failed {
        report: ReportView,
    },
    /// Quitting: the engine stops in order, then the app exits.
    Stopping,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReadyView {
    pub first_admin_needed: bool,
    pub reset_asked: bool,
    pub me: Option<Me>,
    pub ended: Option<EndReason>,
    pub health: Health,
    pub mode: Mode,
    pub run: Run,
}

#[derive(Debug, Clone, Serialize)]
pub struct AboutView {
    pub version: String,
    pub commit: String,
    pub built_at: String,
    pub database: String,
    pub data_folder: String,
    pub log_folder: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReportView {
    pub support_number: String,
    pub checks: Vec<Check>,
    /// Whether "Open log folder" has a folder to open.
    pub has_log_folder: bool,
}

/// A path as shown: `~\…` under the home folder, else in full.
fn shown_path(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~{MAIN_SEPARATOR}{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Free text with the home folder written as `~` wherever a path inside it appears.
fn shown_text(text: &str, home: Option<&Path>) -> String {
    match home {
        Some(home) => text.replace(&format!("{}{MAIN_SEPARATOR}", home.display()), &format!("~{MAIN_SEPARATOR}")),
        None => text.to_owned(),
    }
}

pub fn about_view(about: &About, home: Option<&Path>) -> AboutView {
    AboutView {
        version: about.version.clone(),
        commit: about.commit.clone(),
        built_at: about.built_at.clone(),
        database: about.database.clone(),
        data_folder: shown_path(&about.data_folder, home),
        log_folder: shown_path(&about.log_folder, home),
    }
}

pub fn report_view(report: &StartupReport, home: Option<&Path>) -> ReportView {
    ReportView {
        support_number: report.support_number.clone(),
        checks: report.checks.iter().map(|c| Check { detail: shown_text(&c.detail, home), ..c.clone() }).collect(),
        has_log_folder: !report.log_folder.as_os_str().is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn home() -> PathBuf {
        PathBuf::from(format!("{MAIN_SEPARATOR}home{MAIN_SEPARATOR}someone"))
    }

    #[test]
    fn shows_paths_under_home_from_the_tilde() {
        let file = home().join("data").join("settings.toml");
        assert_eq!(shown_path(&file, Some(&home())), format!("~{MAIN_SEPARATOR}data{MAIN_SEPARATOR}settings.toml"));
        assert_eq!(shown_path(&home(), Some(&home())), "~");
        let other = PathBuf::from(format!("{MAIN_SEPARATOR}opt{MAIN_SEPARATOR}data"));
        assert_eq!(shown_path(&other, Some(&home())), other.display().to_string());
    }

    #[test]
    fn shortens_paths_inside_sentences_but_not_lookalike_folders() {
        let text = format!("Cannot read {}{MAIN_SEPARATOR}settings.toml: missing.", home().display());
        assert_eq!(shown_text(&text, Some(&home())), format!("Cannot read ~{MAIN_SEPARATOR}settings.toml: missing."));
        let lookalike = format!("{}x{MAIN_SEPARATOR}logs", home().display());
        assert_eq!(shown_text(&lookalike, Some(&home())), lookalike);
    }
}
