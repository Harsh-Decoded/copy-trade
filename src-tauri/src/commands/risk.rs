//! The Risk page.

use engine::problem::Problem;
use engine::risk::LimitsDraft;
use engine::risk::view::RiskView;
use tauri::{AppHandle, State};

use super::heard;
use crate::state::Shared;

#[tauri::command]
pub async fn risk_overview(app: AppHandle, shared: State<'_, Shared>) -> Result<RiskView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.risk().overview(session).await)
}

#[tauri::command]
pub async fn risk_save_limits(app: AppHandle, shared: State<'_, Shared>, draft: LimitsDraft) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.risk().save_limits(session, &draft).await)
}

#[tauri::command]
pub async fn risk_save_at_limit(
    app: AppHandle,
    shared: State<'_, Shared>,
    closes: bool,
    version: i64,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.risk().save_at_limit(session, closes, version).await)
}

/// `limit` is the limit for today; null is none for the rest of the day.
#[tauri::command]
pub async fn risk_allow_again(
    app: AppHandle,
    shared: State<'_, Shared>,
    id: i64,
    limit: Option<String>,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.risk().allow_again(session, id, limit.as_deref()).await)
}
