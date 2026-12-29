//! The section Backup of the Settings page, and the restore on a new PC, where nobody can log in yet.

use engine::daily::backups::{BackupView, BackupsView};
use engine::platform::config::Secret;
use engine::problem::Problem;
use tauri::{AppHandle, State};

use super::daily::windows_user;
use super::{files, heard};
use crate::state::{self, Shared};

#[tauri::command]
pub async fn backups(app: AppHandle, shared: State<'_, Shared>) -> Result<BackupsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.daily().backups(session).await)
}

#[tauri::command]
pub async fn back_up_now(app: AppHandle, shared: State<'_, Shared>) -> Result<BackupsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.daily().back_up_now(session).await)
}

#[tauri::command]
pub async fn second_folder_save(
    app: AppHandle,
    shared: State<'_, Shared>,
    folder: String,
    version: i64,
) -> Result<BackupsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.daily().save_second_folder(session, &folder, version).await)
}

#[tauri::command]
pub async fn second_folder_try(app: AppHandle, shared: State<'_, Shared>) -> Result<BackupsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.daily().try_second_folder(session).await)
}

/// Loads the backup and starts the engine again, which puts it in place. The window then shows the log in page.
#[tauri::command]
pub async fn backup_restore(
    app: AppHandle,
    shared: State<'_, Shared>,
    name: String,
    password: String,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    let restored = engine.daily().restore(engine.users(), session, &name, &Secret::new(password)).await;
    heard(&app, &shared, session, restored)?;
    state::restart(&app).await;
    Ok(())
}

/// The file window of Windows on a new PC. None when the person closed it.
#[tauri::command]
pub async fn new_pc_choose_backup(app: AppHandle) -> Option<String> {
    files::choose(&app, files::BACKUP).await.map(|file| file.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn new_pc_look(shared: State<'_, Shared>, file: String) -> Result<BackupView, Problem> {
    let engine = shared.engine()?;
    engine.daily().look_on_new_pc(engine.users(), &file).await
}

#[tauri::command]
pub async fn new_pc_restore(
    app: AppHandle,
    shared: State<'_, Shared>,
    file: String,
    old_app_is_closed: bool,
) -> Result<(), Problem> {
    let engine = shared.engine()?;
    engine.daily().restore_on_new_pc(engine.users(), &file, old_app_is_closed, &windows_user()).await?;
    state::restart(&app).await;
    Ok(())
}
