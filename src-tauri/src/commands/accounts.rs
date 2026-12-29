//! The Accounts page: XTS log ins and clients. Keys only pass through, they are never sent back to the window.

use engine::accounts::forms::{ClientDraft, LogInDraft};
use engine::accounts::list::{ListCheck, ListSaved};
use engine::accounts::view::AccountsView;
use engine::accounts::{ClientTest, LogInTest};
use engine::problem::Problem;
use tauri::{AppHandle, State};
use uuid::Uuid;

use super::{files, heard};
use crate::state::Shared;

#[tauri::command]
pub async fn accounts_overview(app: AppHandle, shared: State<'_, Shared>) -> Result<AccountsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().overview(session).await)
}

#[tauri::command]
pub async fn accounts_log_in(app: AppHandle, shared: State<'_, Shared>, id: i64) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().log_in(session, id).await)
}

#[tauri::command]
pub async fn accounts_log_out(app: AppHandle, shared: State<'_, Shared>, id: i64) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().log_out(session, id).await)
}

#[tauri::command]
pub async fn accounts_log_in_all(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().log_in_all(session).await)
}

#[tauri::command]
pub async fn accounts_log_out_all(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().log_out_all(session).await)
}

#[tauri::command]
pub async fn accounts_test_log_in(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: LogInDraft,
) -> Result<LogInTest, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().test_log_in(session, &draft).await)
}

#[tauri::command]
pub async fn accounts_cancel_test(app: AppHandle, shared: State<'_, Shared>, test: Uuid) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().cancel_test(session, test).await)
}

#[tauri::command]
pub async fn accounts_save_log_in(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: LogInDraft,
    test: Option<Uuid>,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().save_log_in(session, &draft, test).await)
}

#[tauri::command]
pub async fn accounts_delete_log_in(
    app: AppHandle,
    shared: State<'_, Shared>,
    id: i64,
    version: i64,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().delete_log_in(session, id, version).await)
}

#[tauri::command]
pub async fn accounts_test_client(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: ClientDraft,
) -> Result<ClientTest, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().test_client(session, &draft).await)
}

#[tauri::command]
pub async fn accounts_save_client(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: ClientDraft,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().save_client(session, &draft).await)
}

#[tauri::command]
pub async fn accounts_switch_client(
    app: AppHandle,
    shared: State<'_, Shared>,
    id: i64,
    on: bool,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().switch_client(session, id, on).await)
}

#[tauri::command]
pub async fn accounts_delete_client(
    app: AppHandle,
    shared: State<'_, Shared>,
    id: i64,
    version: i64,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().delete_client(session, id, version).await)
}

/// Saves the client list, or an empty one to fill in. Gives the name of the file, or None when the window was closed.
#[tauri::command]
pub async fn accounts_save_list(
    app: AppHandle,
    shared: State<'_, Shared>,
    is_empty: bool,
) -> Result<Option<String>, Problem> {
    let (engine, session) = shared.logged_in()?;
    let name = engine.accounts().list_name(is_empty);
    let Some(path) = files::save_as(&app, files::EXCEL, name).await? else { return Ok(None) };
    let accounts = engine.accounts();
    let saved = if is_empty {
        accounts.save_empty_list(session, &path).await
    } else {
        accounts.save_list(session, &path).await
    };
    heard(&app, &shared, session, saved)?;
    Ok(Some(files::name_of(&path)))
}

/// What a chosen file would do. None when the window was closed.
#[tauri::command]
pub async fn accounts_check_list(app: AppHandle, shared: State<'_, Shared>) -> Result<Option<ListCheck>, Problem> {
    let (engine, session) = shared.logged_in()?;
    let Some(path) = files::choose(&app, files::EXCEL).await else { return Ok(None) };
    heard(&app, &shared, session, engine.accounts().check_list(session, &path).await).map(Some)
}

#[tauri::command]
pub async fn accounts_cancel_list(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().cancel_list(session).await)
}

#[tauri::command]
pub async fn accounts_load_list(app: AppHandle, shared: State<'_, Shared>, id: Uuid) -> Result<ListSaved, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().load_list(session, id).await)
}
