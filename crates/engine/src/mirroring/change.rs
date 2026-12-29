//! The way in for what a person, or a loss limit, does to one position (part 7): bring it to a number, close it, or
//! only count it differently. The caller looked at the broker first and says what the client has there.

use domain::corrections::Move;
use domain::ist::ist_day;
use domain::mirroring::{CancelWhy, ClientPosition, Ledger, MirrorRules, Product, limit_price};
use domain::users::UserId;
use jiff::Timestamp;
use rust_decimal::Decimal;

use super::state::{Order, Place, Position, Run, Waits, WaitsWhy, Why};
use super::store::{self, NewOrder};
use super::{Mirroring, orders};
use crate::actions::{self, Action};
use crate::events::EngineEvent;
use crate::platform::config::Mode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    /// The client has `from` and is brought to `to`; it follows the master again. With both the same only the count
    /// changes, also while mirroring is paused or stopped.
    Correct { from: i64, to: i64 },
    /// The client has `from` and is brought to nothing; it joins again when the master is flat.
    Close { from: i64 },
    /// The app does not count this position any more. No order.
    Forget,
}

/// What is to be done, and what it was decided on.
#[derive(Debug, Clone)]
pub(crate) struct Ask {
    pub mode: Mode,
    pub place: Place,
    pub client_name: String,
    /// The product of the client's orders.
    pub traded_as: Product,
    /// What the app counted when this was decided, with what was left open.
    pub counted: i64,
    /// [`super::Door::followed`] at that moment. A client that waits gets nothing from a trade of its master, so its own
    /// count does not show that the master moved.
    pub followed: u64,
    pub change: Change,
    pub why: Why,
    /// None when a limit asks.
    pub asked_by: Option<UserId>,
    /// Saved together with the orders.
    pub action: Action,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum NotSent {
    /// The position moved, or an order is on its way. Look again.
    #[error("the position has changed meanwhile")]
    Changed,
    /// Mirroring is paused or stopped. Only a Close by a person goes out then (decision 0071).
    #[error("mirroring is paused or stopped")]
    NotRunning,
    #[error("the contract is not in today's list")]
    NotListed,
    #[error("there is no price for a limit")]
    NoPrice,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

/// One position as the app counts it, for the pages and checks of part 7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Counted {
    pub place: Place,
    pub traded_as: Product,
    pub held: i64,
    pub target: i64,
    pub waits: Option<Waits>,
    pub ledger: Ledger,
    /// See [`Position::left_open`].
    pub left_open: i64,
    pub filled_at: Option<Timestamp>,
    /// An order of it is written and not finished, or an entry waits.
    pub is_moving: bool,
}

impl Mirroring {
    /// Every position the app counts now, in the mode that runs.
    pub(crate) async fn positions(&self) -> Vec<Counted> {
        let state = self.shared.state.lock().await;
        let is_moving = |place: &Place| {
            state.on_their_way.iter().any(|order| order.place == *place) || state.held_back.contains_key(place)
        };
        let positions = state.positions.iter().map(|(place, position)| Counted {
            place: place.clone(),
            traded_as: position.traded_as,
            held: position.rules.held,
            target: position.rules.target,
            waits: position.waits.clone(),
            ledger: position.ledger,
            left_open: position.left_open,
            filled_at: position.filled_at,
            is_moving: is_moving(place),
        });
        let mut positions: Vec<Counted> = positions.collect();
        positions.sort_by(|a, b| a.place.cmp(&b.place));
        positions
    }

    /// When the last order of a client was filled, in any contract.
    pub(crate) async fn filled_at(&self, client: i64) -> Option<Timestamp> {
        let state = self.shared.state.lock().await;
        let positions = state.positions.iter().filter(|(place, _)| place.client_id == client);
        positions.filter_map(|(_, position)| position.filled_at).max()
    }

    /// Whether a refused order stopped new positions for a client (rule 14 of part 6).
    pub(crate) async fn is_stopped_after_refusal(&self, client: i64) -> bool {
        self.shared.state.lock().await.refusal_stop(client).is_some()
    }

    /// Whether the app leaves a position to a person after a limit was reached (decision 0074).
    pub(crate) async fn is_left_to_a_person(
        &self,
        mode: Mode,
        place: &Place,
        traded_as: Product,
        reached_at: Timestamp,
    ) -> Result<bool, sqlx::Error> {
        store::is_left_to_a_person(&self.commands().pool, mode, (place, traded_as), reached_at).await
    }

    /// Gives up the entries of a client that wait, and takes those at the broker out of the market.
    pub(crate) async fn cancel_entries(&self, client: i64, client_name: &str, words: &str) -> Result<(), sqlx::Error> {
        let mut state = self.shared.state.lock().await;
        let places: Vec<Place> = state.held_back.keys().filter(|place| place.client_id == client).cloned().collect();
        let is_open = |order: &Order| order.place.client_id == client && order.working.opens;
        if places.is_empty() && !state.on_their_way.iter().any(is_open) {
            return Ok(());
        }
        let now = self.commands().clock.now();
        let mut next = state.clone();
        for order in next.on_their_way.iter_mut().filter(|order| is_open(order) && order.working.cancel.is_none()) {
            order.working.take_out(CancelWhy::NotRunning);
            order.cancel_words = Some(words.to_owned());
        }
        let mut tx = self.commands().pool.begin().await?;
        for place in places {
            orders::give_up(&mut tx, &mut next, &place, client_name, words, now).await?;
        }
        self.shared.keep(tx, &mut state, next).await?;
        self.shared.wake_desk.notify_one();
        self.shared.changed();
        Ok(())
    }

    /// Writes and sends the orders of the change and counts them.
    pub(crate) async fn change_position(&self, ask: Ask) -> Result<(), NotSent> {
        let (shared, commands) = (&*self.shared, self.commands());
        let now = commands.clock.now();
        let mut state = shared.state.lock().await;
        let is_by_hand = ask.why == Why::Close && ask.asked_by.is_some();
        let sends = match ask.change {
            Change::Correct { from, to } => from != to,
            Change::Close { .. } => true,
            Change::Forget => false,
        };
        if sends && state.run.run != Run::Running && !is_by_hand {
            return Err(NotSent::NotRunning);
        }
        let place = &ask.place;
        let known = state.positions.get(place).cloned();
        let is_moving =
            state.on_their_way.iter().any(|order| order.place == *place) || state.held_back.contains_key(place);
        let counted = known.as_ref().map_or(0, |known| known.rules.held + known.left_open);
        let has_master_moved = matches!(ask.change, Change::Correct { .. }) && state.followed != ask.followed;
        if state.run.mode != ask.mode || is_moving || counted != ask.counted || has_master_moved {
            return Err(NotSent::Changed);
        }
        let mut position = known.unwrap_or_else(|| Position::new(ClientPosition::default(), ask.traded_as));
        let (from, to) = match ask.change {
            Change::Correct { from, to } => (from, to),
            Change::Close { from } => (from, 0),
            Change::Forget => (0, 0),
        };
        // A limit can have stopped the client since the look.
        let is_stopped = state.refusal_stop(place.client_id).is_some()
            || shared.risk.may_open(ask.mode, place.client_id).await.is_err();
        if (Move { from, to }).opens() && is_stopped {
            return Err(NotSent::Changed);
        }
        let listed = shared.market_data.contracts(ist_day(now)).await;
        let listed = listed.as_ref().and_then(|list| list.find(&place.contract));
        let last = listed.and_then(|listed| shared.market_data.price(listed).quote.last);
        position.traded_as = ask.traded_as;
        position.ledger = recounted(position.ledger, from, last);
        position.rules = ClientPosition { held: from, target: to, is_waiting: false };
        let mut next = state.clone();
        let mut is_problem_solved = false;
        let mut tx = commands.pool.begin().await?;
        if from != to {
            let listed = listed.ok_or(NotSent::NotListed)?;
            let last = last.ok_or(NotSent::NoPrice)?;
            let MirrorRules { limit_percent, .. } = next.rules.mirror;
            let clients = shared.accounts.mirrored().await;
            let settings =
                clients.into_iter().find(|client| client.id == place.client_id).map(|client| client.settings);
            let plan = position.rules.missing_orders(&settings.ok_or(NotSent::Changed)?, &listed.sizes);
            for size in plan.orders() {
                let order = NewOrder {
                    place: place.clone(),
                    client_name: ask.client_name.clone(),
                    step_id: None,
                    why: ask.why,
                    asked_by: ask.asked_by.clone(),
                    traded_as: ask.traded_as,
                    units: size.units,
                    opens: size.opens,
                    limit: limit_price(last, size.side(), limit_percent, &listed.sizes),
                    fallback: last,
                    goes_on: None,
                    price_changes: 0,
                };
                orders::write(&mut tx, &mut next, &order, (now, commands.clock.running_for())).await?;
                position.rules = position.rules.count_order(size.units);
            }
        }
        position.waits = match (ask.change, ask.why) {
            (Change::Correct { .. }, _) => None,
            (_, Why::Risk) => Some(Waits::new(WaitsWhy::Limit, "Closed at its loss limit")),
            (Change::Forget, _) => Some(Waits::new(WaitsWhy::Closed, "Closed by hand at the broker")),
            _ => Some(Waits::new(WaitsWhy::Closed, "Closed by hand")),
        };
        position.rules.is_waiting = position.waits.is_some();
        // Whatever was left open is in `from`, or a person dealt with it.
        let had_left_open = std::mem::take(&mut position.left_open) != 0;
        store::save_position(&mut tx, next.run.mode, place, &position, now).await?;
        next.positions.insert(place.clone(), position);
        if had_left_open && store::left_open_is_over(&mut tx, next.run.mode, place, now).await? {
            is_problem_solved = true;
        }
        actions::save(&mut tx, &ask.action).await?;
        shared.keep(tx, &mut state, next).await?;
        // In TEST the pretend desk answers at once; what cannot be sent now goes with the next round.
        if let Err(e) = orders::send(shared, &mut state).await {
            commands.database_problem(&e);
        }
        drop(state);
        shared.changed();
        commands.bus.publish(EngineEvent::ActionsChanged);
        if is_problem_solved {
            commands.bus.publish(EngineEvent::ProblemsChanged);
        }
        Ok(())
    }
}

/// The money of a position whose number a person corrected: what is counted more came in at the last price known.
fn recounted(ledger: Ledger, units: i64, last: Option<Decimal>) -> Ledger {
    if ledger.units == units {
        return ledger;
    }
    let is_smaller = ledger.units.signum() * units.signum() >= 0 && units.abs() < ledger.units.abs();
    if is_smaller {
        return ledger.forget(units - ledger.units);
    }
    let is_turned = ledger.units.signum() * units.signum() < 0;
    let kept = if is_turned { ledger.forget(-ledger.units) } else { ledger };
    let price = last.unwrap_or(kept.average);
    // Nothing is closed here, so today's result stays as it is.
    kept.fill(units - kept.units, price)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corrected_number_does_not_make_money() {
        let held = Ledger::default().fill(100, Decimal::from(10));
        let last = Some(Decimal::from(20));
        assert_eq!(recounted(held, 40, last), Ledger { units: 40, average: Decimal::from(10), ..held });
        assert_eq!(recounted(held, 200, last), Ledger { units: 200, average: Decimal::from(15), ..held });
        assert_eq!(recounted(held, -50, last), Ledger { units: -50, average: Decimal::from(20), ..held });
        assert_eq!(recounted(held, 0, last), Ledger { units: 0, average: Decimal::ZERO, ..held });
        assert_eq!(recounted(held, 100, last), held);
    }
}
