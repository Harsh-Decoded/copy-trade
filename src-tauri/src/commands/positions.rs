//! The Positions page.

use engine::corrections::table::{Ask, Confirmed, What};
use engine::corrections::view::{MasterDifferenceView, PositionsView, PreviewView, SentView};
use engine::platform::config::Mode;
use engine::problem::Problem;
use tauri::{AppHandle, State};

use super::heard;
use crate::state::Shared;

/// The clients of one master; null shows the first one.
#[tauri::command]
pub async fn positions_overview(
    app: AppHandle,
    shared: State<'_, Shared>,
    master_id: Option<i64>,
) -> Result<PositionsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.corrections().overview(session, master_id).await)
}

/// How many positions of all clients are not what they should be.
#[tauri::command]
pub async fn positions_differences(app: AppHandle, shared: State<'_, Shared>) -> Result<usize, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.corrections().differences(session).await)
}

#[tauri::command]
pub async fn positions_read_again(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.corrections().read_again(session))
}

#[tauri::command]
pub async fn positions_preview(app: AppHandle, shared: State<'_, Shared>, ask: Ask) -> Result<PreviewView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.corrections().preview(session, &ask).await)
}

/// `mode` is the one that the person saw.
#[tauri::command]
pub async fn positions_send(
    app: AppHandle,
    shared: State<'_, Shared>,
    what: What,
    mode: Mode,
    lines: Vec<Confirmed>,
) -> Result<Vec<SentView>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.corrections().send(session, what, mode, lines).await)
}

/// "I closed this myself". `counted` is what the person saw.
#[tauri::command]
pub async fn positions_forget(
    app: AppHandle,
    shared: State<'_, Shared>,
    client_id: i64,
    key: String,
    counted: i64,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.corrections().forget(session, client_id, &key, counted).await)
}

/// `rows` are the differences that the person saw.
#[tauri::command]
pub async fn positions_take_over(
    app: AppHandle,
    shared: State<'_, Shared>,
    master_id: i64,
    rows: Vec<MasterDifferenceView>,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.corrections().take_over(session, master_id, &rows).await)
}
