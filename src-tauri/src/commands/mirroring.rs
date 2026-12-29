//! The commands of mirroring: the state in the header, the Dashboard, Orders, the rules on Settings, TEST or LIVE, the
//! kill switch, and the list of problems.

use engine::mirroring::view::{DashboardView, OrdersQuery, OrdersView, PathView, RunView};
use engine::mirroring::{OnItsWay, RulesDraft, RulesView, StartCheck};
use engine::platform::config::Mode;
use engine::problem::Problem;
use engine::problems::view::{ProblemsQuery, ProblemsView};
use tauri::{AppHandle, State};

use super::heard;
use crate::state::Shared;

#[tauri::command]
pub async fn mirroring_now(app: AppHandle, shared: State<'_, Shared>) -> Result<RunView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().now(session).await)
}

#[tauri::command]
pub async fn mirroring_dashboard(app: AppHandle, shared: State<'_, Shared>) -> Result<DashboardView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().dashboard(session).await)
}

#[tauri::command]
pub async fn mirroring_orders(
    app: AppHandle,
    shared: State<'_, Shared>,
    query: OrdersQuery,
) -> Result<OrdersView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().orders(session, &query).await)
}

#[tauri::command]
pub async fn mirroring_path(app: AppHandle, shared: State<'_, Shared>, id: i64) -> Result<PathView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().path(session, id).await)
}

#[tauri::command]
pub async fn mirroring_start_check(app: AppHandle, shared: State<'_, Shared>) -> Result<StartCheck, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().start_check(session).await)
}

#[tauri::command]
pub async fn mirroring_start(app: AppHandle, shared: State<'_, Shared>, seen: Mode) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().start(session, seen).await)
}

#[tauri::command]
pub async fn mirroring_pause(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().pause(session).await)
}

#[tauri::command]
pub async fn mirroring_resume(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().resume(session).await)
}

#[tauri::command]
pub async fn mirroring_stop(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().stop(session).await)
}

#[tauri::command]
pub async fn mirroring_switch_mode(
    app: AppHandle,
    shared: State<'_, Shared>,
    to: Mode,
    typed: String,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().switch_mode(session, to, &typed).await)
}

#[tauri::command]
pub async fn mirroring_kill(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().kill(session).await)
}

#[tauri::command]
pub async fn mirroring_release(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().release(session).await)
}

#[tauri::command]
pub async fn mirroring_on_their_way(app: AppHandle, shared: State<'_, Shared>) -> Result<Vec<OnItsWay>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().on_their_way(session).await)
}

#[tauri::command]
pub async fn mirroring_cancel(app: AppHandle, shared: State<'_, Shared>, id: i64) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().cancel(session, id).await)
}

#[tauri::command]
pub async fn mirroring_cancel_all(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().cancel_all(session).await)
}

#[tauri::command]
pub async fn mirroring_allow_again(
    app: AppHandle,
    shared: State<'_, Shared>,
    client_id: Option<i64>,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().allow_again(session, client_id).await)
}

#[tauri::command]
pub async fn mirroring_rules(app: AppHandle, shared: State<'_, Shared>) -> Result<RulesView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().rules(session).await)
}

#[tauri::command]
pub async fn mirroring_save_rules(app: AppHandle, shared: State<'_, Shared>, draft: RulesDraft) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().save_rules(session, &draft).await)
}

#[tauri::command]
pub async fn mirroring_try_alert(
    app: AppHandle,
    shared: State<'_, Shared>,
    shows_message: bool,
    plays_sound: bool,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.mirroring().try_alert(session, shows_message, plays_sound))
}

#[tauri::command]
pub async fn problems_list(
    app: AppHandle,
    shared: State<'_, Shared>,
    query: ProblemsQuery,
) -> Result<ProblemsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.problems().list(session, query).await)
}

#[tauri::command]
pub async fn problems_mark_done(app: AppHandle, shared: State<'_, Shared>, id: i64) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.problems().mark_done(session, id).await)
}
