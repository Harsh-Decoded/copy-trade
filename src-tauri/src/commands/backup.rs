//! Restoring a backup, which starts the engine again, also on a new PC, where nobody can log in yet. Main PC only.

use engine::daily::backups::BackupView;
use engine::platform::config::Secret;
use engine::problem::Problem;
use tauri::{AppHandle, State};

use super::this_pc::windows_user;
use super::{files, heard};
use crate::state::{self, Shared};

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
