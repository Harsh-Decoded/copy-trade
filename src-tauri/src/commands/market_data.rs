//! The Market Data and Instruments pages.

use engine::market_data::view::{InstrumentsQuery, InstrumentsView, MarketDataView};
use engine::market_data::{FeedDraft, FeedTest};
use engine::problem::Problem;
use tauri::{AppHandle, State};
use uuid::Uuid;

use super::heard;
use crate::state::Shared;

#[tauri::command]
pub async fn market_data_overview(app: AppHandle, shared: State<'_, Shared>) -> Result<MarketDataView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.market_data().overview(session).await)
}

#[tauri::command]
pub async fn market_data_instruments(
    app: AppHandle,
    shared: State<'_, Shared>,
    query: InstrumentsQuery,
) -> Result<InstrumentsView, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.market_data().instruments(session, query).await)
}

#[tauri::command]
pub async fn market_data_log_in(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.market_data().log_in(session).await)
}

#[tauri::command]
pub async fn market_data_log_out(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.market_data().log_out(session).await)
}

#[tauri::command]
pub async fn market_data_load_lists(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.market_data().load_lists(session).await)
}

#[tauri::command]
pub async fn market_data_test(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: FeedDraft,
) -> Result<FeedTest, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.market_data().test(session, &draft).await)
}

#[tauri::command]
pub async fn market_data_cancel_test(app: AppHandle, shared: State<'_, Shared>, test: Uuid) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.market_data().cancel_test(session, test).await)
}

#[tauri::command]
pub async fn market_data_save(
    app: AppHandle,
    shared: State<'_, Shared>,
    draft: FeedDraft,
    test: Uuid,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.market_data().save(session, &draft, test).await)
}
