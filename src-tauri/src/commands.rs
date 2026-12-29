//! The commands of the window (ui/src/lib/engine/api.ts). Each one goes to the engine with the session of the person
//! logged in on this PC, and the engine checks the right. A failure answers with the engine's Problem (RFC 9457).

use engine::access::SessionId;
use engine::actions::read::{ActionsPage, ActionsQuery};
use engine::dashboard::DashboardView;
use engine::platform::logfile::read::{LogPage, LogQuery};
use engine::problem::Problem;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::state::{self, Shared, problem};
use crate::view::{AboutView, AppStateView, about_view};

pub mod accounts;
pub mod backup;
pub mod daily;
pub mod files;
pub mod guide;
pub mod market_data;
pub mod master;
pub mod master_account;
pub mod mirroring;
pub mod positions;
pub mod reports;
pub mod risk;
pub mod users;

/// Remembers and tells the window that the session ended when the engine says so.
fn heard<T>(app: &AppHandle, shared: &Shared, session: SessionId, answer: Result<T, Problem>) -> Result<T, Problem> {
    if let Err(problem) = &answer
        && problem.status == 401
        && shared.closed(session, None)
    {
        state::announce(app);
    }
    answer
}

#[tauri::command]
pub fn app_state(shared: State<'_, Shared>) -> AppStateView {
    shared.view()
}

#[tauri::command]
pub fn retry_startup(app: AppHandle) {
    state::retry(&app);
}

/// The person moved the mouse or pressed a key: the 12 hours of rule 7 start again. The window calls it at most once
/// a minute.
#[tauri::command]
pub fn used(shared: State<'_, Shared>) {
    if let Ok((engine, session)) = shared.logged_in() {
        engine.used(session);
    }
}

#[tauri::command]
pub fn about(app: AppHandle, shared: State<'_, Shared>) -> Result<AboutView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.about(session)).map(|about| about_view(&about, shared.home.as_deref()))
}

#[tauri::command]
pub async fn dashboard(app: AppHandle, shared: State<'_, Shared>) -> Result<DashboardView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.dashboard(session).await)
}

#[tauri::command]
pub async fn actions(app: AppHandle, shared: State<'_, Shared>, query: ActionsQuery) -> Result<ActionsPage, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.actions(session, &query).await)
}

#[tauri::command]
pub async fn app_log(app: AppHandle, shared: State<'_, Shared>, query: LogQuery) -> Result<LogPage, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.app_log(session, query).await)
}

#[tauri::command]
pub fn open_log_folder(app: AppHandle) -> Result<(), Problem> {
    open_logs(&app)
}

/// Also from the tray and the check screen, where nobody is logged in: whoever sits at this PC can open the folder in
/// Windows anyway.
pub fn open_logs(app: &AppHandle) -> Result<(), Problem> {
    use tauri::Manager;
    let folder = app
        .state::<Shared>()
        .log_folder()
        .ok_or_else(|| problem(409, "desktop.no_log_folder", "The log folder is not known yet. Wait a moment."))?;
    app.opener().open_path(folder.to_string_lossy(), None::<&str>).map_err(|e| {
        let trace_id = Uuid::new_v4();
        tracing::warn!(event = "ui.open_failed", trace_id = %trace_id.simple(), folder = %folder.display(), error = %e, "Could not open the log folder");
        Problem::new(500, "desktop.open_failed", format!("Could not open {}: {e}.", folder.display()), trace_id)
    })
}

/// Quit: the exit request stops the engine in order first ([`state::on_exit_requested`]).
#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}
