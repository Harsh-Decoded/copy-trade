//! The Master source page for a master that is one XTS account.

use engine::master::account::{AccountDraft, AccountRead, FilesCompared, PositionDecision};
use engine::problem::Problem;
use tauri::{AppHandle, State};

use super::heard;
use crate::state::Shared;

/// The accounts of a log in that can become a master.
#[tauri::command]
pub async fn master_account_codes(
    app: AppHandle,
    shared: State<'_, Shared>,
    log_in: i64,
) -> Result<Vec<String>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.accounts().codes_for_master(session, log_in).await)
}

#[tauri::command]
pub async fn master_account_test_read(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    draft: AccountDraft,
) -> Result<AccountRead, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.test_read_account(session, &draft).await)
}

#[tauri::command]
pub async fn master_account_test_read_saved(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
) -> Result<AccountRead, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.test_read_account_saved(session).await)
}

#[tauri::command]
pub async fn master_account_save(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    draft: AccountDraft,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.save_account(session, &draft).await)
}

#[tauri::command]
pub async fn master_account_compare_files(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    folder: String,
) -> Result<FilesCompared, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.compare_with_files(session, &folder).await)
}

#[tauri::command]
pub async fn master_account_decide(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
    decisions: Vec<PositionDecision>,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.decide_positions(session, &decisions).await)
}

#[tauri::command]
pub async fn master_account_go_on(app: AppHandle, shared: State<'_, Shared>, master: i64) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.go_on(session).await)
}

#[tauri::command]
pub async fn master_account_compare_again(
    app: AppHandle,
    shared: State<'_, Shared>,
    master: i64,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.masters().get(master)?.compare_positions_again(session).await)
}
