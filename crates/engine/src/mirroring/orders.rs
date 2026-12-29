//! Orders: written first, sent after (rules 9 to 12). In TEST a pretend desk fills them at once at the prices of the
//! moment and nothing goes to a broker. In LIVE the desk of [`super::live`] takes them from there.

use std::collections::HashMap;
use std::time::Duration;

use domain::ist::ist_day;
use domain::mirroring::{GiveUpWhy, Missed, MissedKind, Moment, Next, Side, limit_price};
use jiff::Timestamp;
use rand::RngExt;
use sqlx::PgConnection;

use super::follow::{Round, WAITS_FOR_ROOM};
use super::live::over::{self, Ending};
use super::state::{CLOSED_BEFORE, HeldBack, Order, Place, Run, State, Waits, WaitsWhy, Why};
use super::store::{self, EndedAs, NewOrder};
use super::{Shared, problems_of};
use crate::platform::config::Mode;

/// Letters that cannot be mistaken for each other or for a digit.
const TAG_SIGNS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// How the tag of every order of this app starts; a trade with it is never one of a master (rule 5).
pub(crate) const TAG_START: &str = "MTMR";
const TAG_LENGTH: usize = 14;
const TOO_LATE: &str = "Given up: too many opening orders in one minute";
const NOT_RUNNING: &str = "Given up: mirroring was paused or stopped";

/// What stands on an order at the broker, so that it is found again. Random, so that two copies of the app and a
/// restored backup never write the same.
fn new_tag() -> String {
    let mut random = rand::rng();
    let signs = (TAG_START.len()..TAG_LENGTH).map(|_| char::from(TAG_SIGNS[random.random_range(0..TAG_SIGNS.len())]));
    TAG_START.chars().chain(signs).collect()
}

/// Writes an order that goes out once the transaction is done.
pub(super) async fn write(
    conn: &mut PgConnection,
    state: &mut State,
    order: &NewOrder,
    (now, running_for): (Timestamp, Duration),
) -> Result<(), sqlx::Error> {
    let tag = new_tag();
    let id = store::save_order(conn, state.run.mode, order, &tag, now).await?;
    state.on_their_way.push(Order::new(order, id, tag, now, running_for));
    Ok(())
}

/// Sends what is written. The pretend desk fills every order whole; the real one is only told that there is work.
pub(super) async fn send(shared: &Shared, state: &mut State) -> Result<bool, sqlx::Error> {
    if state.on_their_way.is_empty() {
        return Ok(false);
    }
    if state.run.mode == Mode::Live {
        shared.wake_desk.notify_one();
        return Ok(false);
    }
    let now = shared.commands.clock.now();
    let listed = shared.market_data.contracts(ist_day(now)).await;
    let mut next = state.clone();
    let mut tx = shared.commands.pool.begin().await?;
    // The database can have been away since they were written.
    let at = over::Moment { shared, now, running_for: shared.commands.clock.running_for() };
    let entry_waits = next.rules.mirror.entry_waits;
    let moment = Moment { now: at.running_for, is_running: true, entry_waits };
    let too_late = Next::GiveUp(GiveUpWhy::TooLate);
    let late = next.on_their_way.iter().filter(|order| order.working.next(&moment) == too_late).map(|order| order.id);
    for id in late.collect::<Vec<i64>>() {
        over::finish(&mut tx, &mut next, id, &Ending::GivenUp(GiveUpWhy::TooLate), &at).await?;
    }
    let orders = std::mem::take(&mut next.on_their_way);
    for order in orders {
        let contract = listed.as_ref().and_then(|list| list.find(&order.place.contract));
        let known = contract.map(|contract| shared.market_data.price(contract)).unwrap_or_default();
        // An old price is still the last one known; an old best buyer or seller says nothing.
        let quote = if known.is_live { known.quote.price_for(Side::of(order.units())) } else { known.quote.last };
        let price = quote.unwrap_or(order.fallback);
        store::save_filled(&mut tx, order.id, order.units(), price, now).await?;
        if let Some(position) = next.positions.get_mut(&order.place) {
            position.ledger = position.ledger.fill(order.units(), price);
            position.filled_at = Some(now);
            position.last = known.quote.last.or(Some(price));
            store::save_position(&mut tx, next.run.mode, &order.place, position, now).await?;
        }
    }
    shared.keep(tx, state, next).await?;
    Ok(true)
}

/// Entries over the brake: they go when there is room again, and are given up after their time or when mirroring no
/// longer runs (rule 12).
pub(super) async fn held_back(shared: &Shared) -> Result<bool, sqlx::Error> {
    if shared.state.lock().await.held_back.is_empty() {
        return Ok(false);
    }
    let mut round = Round::new(shared).await;
    let mut state = shared.state.lock().await;
    round.ask_who_only_closes(&state).await;
    let mut next = state.clone();
    let rules = next.rules.mirror.clone();
    let mut tx = shared.commands.pool.begin().await?;
    let mut has_changed = false;
    let mut waiting: Vec<(Place, HeldBack)> = next.held_back.iter().map(|(place, one)| (place.clone(), *one)).collect();
    waiting.sort_by_key(|(_, one)| (one.since, one.step_id));
    for (place, one) in waiting {
        if let Some(why) = round.only_closing.get(&place.client_id) {
            give_up(&mut tx, &mut next, &place, &round.name_of(place.client_id), why, round.now).await?;
            has_changed = true;
            continue;
        }
        let listed = round.listed.as_ref().and_then(|list| list.find(&place.contract));
        let client = round.clients.iter().find(|client| client.id == place.client_id);
        let is_over = round.running_for.saturating_sub(one.since) >= rules.entry_waits;
        let (Some(listed), Some(client), Run::Running, false) = (listed, client, next.run.run, is_over) else {
            let words = if next.run.run == Run::Running { TOO_LATE } else { NOT_RUNNING };
            give_up(&mut tx, &mut next, &place, &round.name_of(place.client_id), words, round.now).await?;
            has_changed = true;
            continue;
        };
        let room = next.opening.entry(place.client_id).or_default();
        let room = room.room(round.running_for, rules.opening_orders_a_minute);
        let Some(mut position) = next.positions.get(&place).cloned().filter(|_| room > 0) else { continue };
        let mut plan = position.rules.missing_orders(&client.settings, &listed.sizes);
        let left = plan.hold_back_entries(room);
        for size in plan.orders() {
            // Without any price on this PC there is nothing to set a limit by.
            let Some(last) = shared.market_data.price(listed).quote.last else { continue };
            let order = NewOrder {
                place: place.clone(),
                client_name: client.name.clone(),
                step_id: Some(one.step_id),
                why: Why::Mirror,
                asked_by: None,
                traded_as: position.traded_as,
                units: size.units,
                opens: size.opens,
                limit: limit_price(last, size.side(), rules.limit_percent, &listed.sizes),
                fallback: last,
                goes_on: None,
                price_changes: 0,
            };
            write(&mut tx, &mut next, &order, (round.now, round.running_for)).await?;
            position.rules = position.rules.count_order(size.units);
            next.opening.entry(place.client_id).or_default().count(round.running_for, usize::from(size.opens));
            has_changed = true;
        }
        if left == 0 && position.rules.held == position.rules.target {
            next.held_back.remove(&place);
        }
        store::save_position(&mut tx, next.run.mode, &place, &position, round.now).await?;
        next.positions.insert(place, position);
    }
    shared.keep(tx, &mut state, next).await?;
    Ok(has_changed)
}

/// The entry of a client that could not go in time (rule 12): the client waits until the master is flat.
pub(super) async fn give_up(
    conn: &mut PgConnection,
    state: &mut State,
    place: &Place,
    client: &str,
    words: &str,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    let Some(held_back) = state.held_back.remove(place) else { return Ok(()) };
    let mode = state.run.mode;
    let Some(position) = state.positions.get_mut(place) else { return Ok(()) };
    let (rules, missed) = position.rules.give_up_entry();
    let Some(missed) = missed else { return Ok(()) };
    position.rules = rules;
    position.waits = Some(Waits::new(WaitsWhy::Missed, words));
    store::save_position(conn, mode, place, position, now).await?;
    store::missed_after_all(conn, held_back.step_id, place.client_id, missed, words).await?;
    state.problems.push(problems_of::given_up(mode, place, client, Some(held_back.step_id), words));
    Ok(())
}

/// At the start: orders that were written and never sent, and entries that still waited, because the app ended in
/// between.
pub(super) async fn take_back(
    conn: &mut PgConnection,
    state: &mut State,
    (now, running_for): (Timestamp, Duration),
) -> Result<(), sqlx::Error> {
    for (mode, order) in store::unfinished(&mut *conn).await? {
        if mode == Mode::Live {
            // The desk ends them once it is known what came before them.
            state.on_their_way.push(Order::again(order, running_for));
            continue;
        }
        store::save_end(conn, order.id, EndedAs::NotSent, Some(CLOSED_BEFORE), now).await?;
        if mode != state.run.mode {
            continue;
        }
        let Some(position) = state.positions.get_mut(&order.place) else { continue };
        let (rules, left_open) = position.rules.order_did_not_happen(order.units);
        position.rules = rules;
        position.waits = Some(Waits::new(WaitsWhy::Missed, CLOSED_BEFORE));
        if let Some(missed) = left_open {
            position.leave_open(missed);
        }
        store::save_position(conn, mode, &order.place, position, now).await?;
        if let Some(step) = order.step_id {
            let entry = Missed { kind: MissedKind::Entry, side: Side::of(order.units), units: order.units.abs() };
            let missed = left_open.unwrap_or(entry);
            store::missed_after_all(conn, step, order.place.client_id, missed, CLOSED_BEFORE).await?;
        }
        state.problems.push(problems_of::not_sent(mode, &order, left_open));
    }
    let names: HashMap<i64, String> = store::client_names(&mut *conn).await?.into_iter().collect();
    for (place, position) in &mut state.positions {
        let (rules, missed) = position.rules.give_up_entry();
        let Some(missed) = missed else { continue };
        position.rules = rules;
        position.waits = Some(Waits::new(WaitsWhy::Missed, NOT_RUNNING));
        store::save_position(conn, state.run.mode, place, position, now).await?;
        let step = store::waited_since(conn, state.run.mode, place, WAITS_FOR_ROOM).await?;
        if let Some(step) = step {
            store::missed_after_all(conn, step, place.client_id, missed, NOT_RUNNING).await?;
        }
        let name = names.get(&place.client_id).map_or("A client", String::as_str);
        state.problems.push(problems_of::given_up(state.run.mode, place, name, step, NOT_RUNNING));
    }
    Ok(())
}
