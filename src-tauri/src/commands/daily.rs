//! The Settings page: end of day, this PC and version.

use engine::daily::{EndOfDayDraft, EndOfDayView};
use engine::dashboard::FreeDisk;
use engine::problem::Problem;
use engine::support::changes::Version;
use engine::support::problem_file::ProblemDraft;
use engine::support::{DatabaseSize, VersionView};
use serde::Serialize;
use tauri::{AppHandle, State};
use uuid::Uuid;

use super::{files, heard};
use crate::start_with_windows;
use crate::state::Shared;
use crate::view::{AboutView, about_view};

#[tauri::command]
pub async fn end_of_day(app: AppHandle, shared: State<'_, Shared>) -> Result<EndOfDayView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.daily().end_of_day(session).await)
}

#[tauri::command]
pub async fn end_of_day_save(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: EndOfDayDraft,
) -> Result<EndOfDayView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.daily().save_end_of_day(session, &draft).await)
}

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
    /// None in a copy that runs from the source code: Windows must never start that one by itself.
    starts_with_windows: Option<bool>,
    /// The same facts with the home folder written as ~.
    about: AboutView,
    database: Option<DatabaseSize>,
    free_disk: FreeDisk,
    changes: &'static [Version],
}

#[tauri::command]
pub async fn this_pc(app: AppHandle, shared: State<'_, Shared>) -> Result<ThisPcView, Problem> {
    let (engine, session) = shared.logged_in()?;
    let version = heard(&app, &shared, session, engine.version(session).await)?;
    let starts_with_windows = if cfg!(debug_assertions) { None } else { Some(is_started_with_windows()?) };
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

/// Saves the problem file where the person says. Gives the name of the file, or None when the window was closed.
#[tauri::command]
pub async fn problem_file_save(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: ProblemDraft,
) -> Result<Option<String>, Problem> {
    let (engine, session) = shared.logged_in()?;
    let Some(path) = files::save_as(&app, files::ZIP, engine.problem_file_name()).await? else { return Ok(None) };
    heard(&app, &shared, session, engine.save_problem_file(session, &draft, &path).await)?;
    Ok(Some(files::name_of(&path)))
}
