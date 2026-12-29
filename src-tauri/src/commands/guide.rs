//! The set-up guide.

use engine::guide::GuideView;
use engine::problem::Problem;
use tauri::{AppHandle, State};

use super::heard;
use crate::state::Shared;

#[tauri::command]
pub async fn guide(app: AppHandle, shared: State<'_, Shared>) -> Result<GuideView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.guide().view(session).await)
}

#[tauri::command]
pub async fn guide_rules_seen(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.guide().rules_were_seen(session).await)
}
