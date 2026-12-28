//! The Master source page: what it shows, the daily work on it, and its settings.

use std::path::Path;

use domain::master_file::FileKind;
use engine::master::view::{LineView, PositionView, TradeView};
use engine::master::{Decision, MasterChange, SegmentLook, SourceDraft, TestRead};
use engine::masters::{MasterName, MastersView};
use engine::problem::Problem;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use super::heard;
use crate::state::Shared;

#[tauri::command]
pub async fn master_overview(app: AppHandle, shared: State<'_, Shared>) -> Result<MastersView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().overview(session).await)
}

#[tauri::command]
pub async fn master_positions(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
) -> Result<Vec<PositionView>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.positions(session).await)
}

#[tauri::command]
pub async fn master_trades(app: AppHandle, shared: State<'_, Shared>, master: i64) -> Result<Vec<TradeView>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.trades(session).await)
}

#[tauri::command]
pub async fn master_lines(app: AppHandle, shared: State<'_, Shared>, master: i64) -> Result<Vec<LineView>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.lines(session).await)
}

#[tauri::command]
pub fn master_try_now(app: AppHandle, shared: State<'_, Shared>, master: i64, kind: FileKind) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.try_now(session, kind))
}

#[tauri::command]
pub async fn master_mark_seen(app: AppHandle, shared: State<'_, Shared>, master: i64, id: i64) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.mark_seen(session, id).await)
}

#[tauri::command]
pub async fn master_decide(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    decision: Decision,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.decide(session, decision).await)
}

/// The folder window of Windows. None when the person closed it. It only names a folder; reading it asks the engine.
#[tauri::command]
pub async fn master_choose_folder(
    app: AppHandle,
    shared: State<'_, Shared>,
    now: String,
) -> Result<Option<String>, Problem> {
    shared.logged_in()?;
    let mut window = app.dialog().file();
    // An address on another PC is not looked at first: a PC that is off would hold the window up.
    if !now.starts_with(r"\\") && Path::new(&now).is_dir() {
        window = window.set_directory(&now);
    }
    let (chosen, answer) = tokio::sync::oneshot::channel();
    window.pick_folder(move |folder| {
        // Nobody waits any more when the page was closed.
        let _ = chosen.send(folder);
    });
    Ok(answer.await.ok().flatten().map(|folder| folder.to_string()))
}

#[tauri::command]
pub async fn master_look_at(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    kind: FileKind,
    folder: String,
) -> Result<Vec<SegmentLook>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.look_at(session, kind, &folder).await)
}

#[tauri::command]
pub async fn master_test_read(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    draft: SourceDraft,
) -> Result<TestRead, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.test_read(session, &draft).await)
}

#[tauri::command]
pub async fn master_test_read_saved(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
) -> Result<Vec<TestRead>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.test_read_saved(session).await)
}

#[tauri::command]
pub async fn master_test_read_change(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    change: MasterChange,
) -> Result<Vec<TestRead>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.test_read_change(session, &change).await)
}

#[tauri::command]
pub async fn master_save(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    draft: SourceDraft,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.save(session, &draft).await)
}

#[tauri::command]
pub async fn master_switch(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    kind: FileKind,
    on: bool,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.switch(session, kind, on).await)
}

#[tauri::command]
pub async fn master_change(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    change: MasterChange,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.change_master(session, &change).await)
}

/// Adds a master, or gives it another name; gives back its number.
#[tauri::command]
pub async fn master_save_name(app: AppHandle, shared: State<'_, Shared>, draft: MasterName) -> Result<i64, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().save(session, &draft).await)
}

#[tauri::command]
pub async fn master_delete(app: AppHandle, shared: State<'_, Shared>, id: i64, version: i64) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().delete(session, id, version).await)
}
