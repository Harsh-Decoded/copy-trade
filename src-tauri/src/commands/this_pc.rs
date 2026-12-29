//! What the Settings page shows of this PC: the Windows user, the start with Windows, version and folders.

use engine::dashboard::FreeDisk;
use engine::problem::Problem;
use engine::support::changes::Version;
use engine::support::{DatabaseSize, VersionView};
use serde::Serialize;
use tauri::{AppHandle, State};
use uuid::Uuid;

use super::heard;
use crate::start_with_windows;
use crate::state::{Person, Shared};
use crate::view::{AboutView, about_view};

/// The Windows user this app runs as.
pub fn windows_user() -> String {
    let name = |variable| std::env::var(variable).ok().filter(|name| !name.trim().is_empty());
    name("USERNAME").or_else(|| name("USER")).unwrap_or_else(|| "unknown".to_owned())
}

/// With the PC or domain in front, such as OFFICE\dealer: the start with Windows counts for this one user.
fn windows_user_in_full() -> String {
    let user = windows_user();
    match std::env::var("USERDOMAIN") {
        Ok(domain) if !domain.trim().is_empty() => format!("{domain}\\{user}"),
        _ => user,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ThisPcView {
    windows_user: String,
    /// None in a copy that runs from the source code, which Windows must never start by itself, and on an office PC
    /// (part 10, rule 19).
    starts_with_windows: Option<bool>,
    /// The same facts with the home folder written as ~.
    about: AboutView,
    database: Option<DatabaseSize>,
    free_disk: FreeDisk,
    changes: &'static [Version],
}

#[tauri::command]
pub async fn this_pc(app: AppHandle, shared: State<'_, Shared>) -> Result<ThisPcView, Problem> {
    let (version, starts_with_windows) = match shared.person()? {
        Person::AtMainPc(engine, session) => {
            let version = heard(&app, &shared, session, engine.version(session).await)?;
            (version, if cfg!(debug_assertions) { None } else { Some(is_started_with_windows()?) })
        }
        Person::AtOfficePc(link) => (link.version(), None),
    };
    let VersionView { about, database, free_disk, changes } = version;
    let about = about_view(&about, shared.home.as_deref());
    Ok(ThisPcView { windows_user: windows_user_in_full(), starts_with_windows, about, database, free_disk, changes })
}

fn is_started_with_windows() -> Result<bool, Problem> {
    start_with_windows::is_on().map_err(|e| {
        let trace_id = Uuid::new_v4();
        tracing::warn!(event = "start_with_windows.unreadable", trace_id = %trace_id.simple(), error = %e, "Cannot read whether the app starts with Windows");
        Problem::new(500, "start_with_windows.unreadable", format!("Windows does not say whether the app starts with it ({e})."), trace_id)
    })
}

/// Rule 6. The page only asks; the engine checks the right and records it.
#[tauri::command]
pub async fn start_with_windows(app: AppHandle, shared: State<'_, Shared>, on: bool) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    if cfg!(debug_assertions) {
        let words = "Only an installed copy can start with Windows.";
        return Err(Problem::new(409, "start_with_windows.not_installed", words, Uuid::new_v4()));
    }
    let set = start_with_windows::set;
    heard(&app, &shared, session, engine.daily().start_with_windows(session, on, &windows_user_in_full(), set).await)
}
