//! The end-of-day report and the Excel downloads.

use engine::daily::reports::{ReportsQuery, ReportsView};
use engine::downloads::{DownloadDraft, DownloadLook};
use engine::platform::config::Mode;
use engine::problem::Problem;
use jiff::civil::Date;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use super::{files, heard};
use crate::state::Shared;

#[tauri::command]
pub async fn reports(app: AppHandle, shared: State<'_, Shared>, query: ReportsQuery) -> Result<ReportsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.daily().reports(session, query).await)
}

#[tauri::command]
pub async fn report_make(app: AppHandle, shared: State<'_, Shared>) -> Result<ReportsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.daily().make_report(session).await)
}

/// Opens the Excel file of a report with the program that Windows has for it.
#[tauri::command]
pub async fn report_open(app: AppHandle, shared: State<'_, Shared>, day: Date, mode: Mode) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    let path = heard(&app, &shared, session, engine.daily().report_file(session, day, mode).await)?;
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| {
        let trace_id = Uuid::new_v4();
        tracing::warn!(event = "ui.open_failed", trace_id = %trace_id.simple(), path = %path.display(), error = %e, "Could not open a report");
        let words = format!("Windows could not open {}: {e}. Is Excel on this PC?", path.display());
        Problem::new(500, "desktop.open_failed", words, trace_id)
    })
}

#[tauri::command]
pub async fn download_look(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: DownloadDraft,
) -> Result<DownloadLook, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.downloads().look(session, &draft).await)
}

/// Gives the name of the file, or None when the file window was closed.
#[tauri::command]
pub async fn download_save(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: DownloadDraft,
) -> Result<Option<String>, Problem> {
    let (engine, session) = shared.logged_in()?;
    let downloads = engine.downloads();
    // Wrong fields are marked before the file window opens.
    let name = heard(&app, &shared, session, downloads.name(session, &draft).await)?;
    let Some(path) = files::save_as(&app, files::EXCEL, name).await? else { return Ok(None) };
    heard(&app, &shared, session, downloads.save(session, &draft, &path).await)?;
    Ok(Some(files::name_of(&path)))
}
