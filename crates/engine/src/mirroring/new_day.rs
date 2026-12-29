//! A new Indian day (rule 14): intraday positions were closed by the broker and expired contracts by the exchange, so
//! they go; results start again. Mirroring keeps running. What the old day left is kept for its report.

use domain::ist::ist_day;
use domain::mirroring::Product;
use jiff::civil::Date;

use super::live::over;
use super::state::Place;
use super::{Shared, is_expired, store};
use crate::platform::config::Mode;

pub(super) async fn master_holds(shared: &Shared, place: &Place, today: Date) -> i64 {
    match shared.masters.get(place.master_id) {
        Ok(master) => master.position(&place.contract, place.product, today).await,
        // Its clients have none any more.
        Err(_) => 0,
    }
}

pub(super) async fn begin_when_due(shared: &Shared) -> Result<bool, sqlx::Error> {
    let now = shared.commands.clock.now();
    let today = ist_day(now);
    let mut state = shared.state.lock().await;
    // A clock that was set back never brings an earlier day again.
    if today <= state.run.day {
        return Ok(false);
    }
    let mode = state.run.mode;
    let mut next = state.clone();
    let mut tx = shared.commands.pool.begin().await?;
    let running_for = shared.commands.clock.running_for();
    over::end_earlier_days(&mut tx, &mut next, &over::Moment { shared, now, running_for }).await?;
    for (contract, price) in next.last_prices() {
        store::save_last_price(&mut tx, mode, contract, price).await?;
    }
    store::end_day(&mut tx, mode, state.run.day, now).await?;
    // The other mode holds nothing, because the app leaves it only then: only its results of the old day are there.
    let other = if mode == Mode::Live { Mode::Test } else { Mode::Live };
    if store::has_positions(&mut tx, other).await? {
        store::end_day(&mut tx, other, state.run.day, now).await?;
        store::delete_positions(&mut tx, other).await?;
    }
    for (place, position) in &next.positions.clone() {
        if position.traded_as == Product::Mis || place.product == Product::Mis || is_expired(&place.contract, today) {
            store::delete_position(&mut tx, mode, place).await?;
            next.positions.remove(place);
            next.held_back.remove(place);
            continue;
        }
        let is_followed = position.is_held() || position.rules.target != 0;
        if !is_followed && master_holds(shared, place, today).await == 0 {
            store::delete_position(&mut tx, mode, place).await?;
            next.positions.remove(place);
            continue;
        }
        let mut position = position.clone();
        position.ledger = position.ledger.new_day(position.last);
        store::save_position(&mut tx, mode, place, &position, now).await?;
        next.positions.insert(place.clone(), position);
    }
    next.run.day = today;
    store::save_day(&mut tx, today).await?;
    shared.keep(tx, &mut state, next).await?;
    tracing::info!(event = "mirroring.new_day", day = %today, "A new day of mirroring");
    Ok(true)
}
