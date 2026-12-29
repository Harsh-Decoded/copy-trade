//! What the desk does next (rules 6, 8, 9, 11, 13 and 14 of part 6). It only decides; [`super`] writes and calls.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use domain::contract_list::{ContractList, ListedContract};
use domain::mirroring::{CancelWhy, Moment, Next, Side, Stage, limit_price, order_lots};
use jiff::civil::Date;
use rust_decimal::Decimal;
use tokio::time::Instant;

use super::over::Ending;
use super::pace::Pace;
use crate::accounts::ordering::OrderDoor;
use crate::market_data::MarketData;
use crate::mirroring::state::{Order, State};

/// What everything in one turn of the desk looks at.
pub(super) struct Look<'l> {
    pub moment: Moment,
    pub today: Date,
    pub listed: Option<Arc<ContractList>>,
    pub market_data: &'l MarketData,
    /// Where the orders of each client go.
    pub doors: HashMap<i64, OrderDoor>,
}

/// A call to the broker, or what stands for one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Due {
    Send {
        lots: u64,
        limit: Decimal,
    },
    /// The first lot alone, to see how the broker counts (rule 8). The rest waits.
    SendOneLot {
        lot: i64,
        limit: Decimal,
    },
    ChangePrice {
        lots: u64,
        limit: Decimal,
    },
    /// The price is still the same, so there is nothing to call. It counts as a try (rule 11).
    SamePrice,
    Cancel(CancelWhy),
}

impl Look<'_> {
    pub fn contract(&self, order: &Order) -> Option<&ListedContract> {
        self.listed.as_ref()?.find(&order.place.contract)
    }

    fn limit(&self, order: &Order, listed: &ListedContract, percent: Decimal) -> Decimal {
        let last = self.market_data.price(listed).quote.last.unwrap_or(order.fallback);
        limit_price(last, Side::of(order.units()), percent, &listed.sizes)
    }

    fn is_todays(&self, order: &Order) -> bool {
        order.day == self.today
    }
}

const fn is_waiting(order: &Order) -> bool {
    matches!(order.working.stage, Stage::Waiting { .. })
}

/// The orders that must be over before this one goes: an exit waits for the entries before it, an entry for the exits.
fn before<'s>(state: &'s State, order: &'s Order) -> impl Iterator<Item = &'s Order> {
    state.on_their_way.iter().filter(move |other| {
        let is_other_way =
            other.working.opens != order.working.opens || other.units().signum() != order.units().signum();
        other.turn < order.turn && other.place == order.place && is_other_way
    })
}

fn in_turn(state: &State) -> Vec<&Order> {
    let mut orders: Vec<&Order> = state.on_their_way.iter().collect();
    orders.sort_unstable_by_key(|order| (order.turn, order.id));
    orders
}

/// The entries that an exit waits for because the master went the other way (rule 13).
fn in_the_way<'s>(state: &'s State, exit: &'s Order, moment: &Moment) -> impl Iterator<Item = &'s Order> {
    let goes = moment.is_running || exit.working.is_by_hand;
    let is_exit = !exit.working.opens && is_waiting(exit) && exit.working.cancel.is_none() && goes;
    before(state, exit)
        .filter(move |entry| is_exit && entry.working.opens && entry.units().signum() != exit.units().signum())
}

/// Marks the entries that shall leave the market: in the way of an exit, or of a client that gets no new positions.
pub(super) fn mark(state: &mut State, moment: &Moment) {
    let mut makes_way = HashSet::new();
    let mut is_stopped = HashMap::new();
    for order in &state.on_their_way {
        makes_way.extend(in_the_way(state, order, moment).map(|entry| entry.id));
        if order.working.opens
            && !is_waiting(order)
            && let Some(stop) = state.refusal_stop(order.place.client_id)
        {
            is_stopped.insert(order.id, stop.words.clone());
        }
    }
    for order in state.on_their_way.iter_mut().filter(|order| !is_waiting(order)) {
        if let Some(words) = is_stopped.remove(&order.id) {
            if order.working.cancel.is_none() {
                order.cancel_words = Some(words);
            }
            order.working.take_out(CancelWhy::NotRunning);
        } else if makes_way.contains(&order.id) && matches!(order.working.cancel, None | Some(CancelWhy::NewPrice)) {
            order.working.take_out(CancelWhy::MakeWay);
        }
    }
}

/// The next order that comes to its end without the broker.
pub(super) fn next_end(state: &State, look: &Look<'_>) -> Option<(i64, Ending)> {
    let free = |order: &&Order| !order.is_called && look.is_todays(order);
    in_turn(state).into_iter().filter(free).find_map(|order| {
        let working = &order.working;
        if is_waiting(order)
            && working.opens
            && working.cancel.is_none()
            && let Some(stop) = state.refusal_stop(order.place.client_id)
        {
            return Some((order.id, Ending::NoNewPositions(stop.words.clone())));
        }
        if let Some(entry) = in_the_way(state, order, &look.moment).find(|entry| is_waiting(entry) && !entry.is_called)
        {
            return Some((entry.id, Ending::MadeWay));
        }
        let ending = match working.next(&look.moment) {
            // What an exit has to close is known only once the entries before it are over.
            Next::GiveUp(why) if working.opens || before(state, order).next().is_none() => Ending::GivenUp(why),
            Next::NeverArrived => Ending::NeverArrived,
            Next::Send if look.contract(order).is_some_and(|one| order_lots(order.units(), &one.sizes).is_err()) => {
                Ending::NotWholeLots
            }
            _ => return None,
        };
        Some((order.id, ending))
    })
}

/// What goes to the broker now: cancels first, then exits, then entries.
pub(super) fn due(state: &State, look: &Look<'_>, paces: &mut HashMap<i64, Pace>, now: Instant) -> Vec<(i64, Due)> {
    let percent = state.rules.mirror.limit_percent;
    let lot_of = |order: &Order| look.contract(order).map_or(1, |listed| listed.sizes.lot());
    // Log ins with an order in the market that will show how the broker counts.
    let mut proving: HashSet<i64> = state
        .on_their_way
        .iter()
        .filter(|order| !is_waiting(order) && lot_of(order) > 1)
        .filter_map(|order| look.doors.get(&order.place.client_id))
        .map(|door| door.log_in_id)
        .collect();
    let mut wanted: Vec<(u8, i64, Next, &Order)> = state
        .on_their_way
        .iter()
        .filter(|order| !order.is_called && look.is_todays(order))
        .filter_map(|order| {
            let next = order.working.next(&look.moment);
            let rank = match next {
                Next::Cancel(_) => 0,
                Next::Send | Next::ChangePrice => 1 + u8::from(order.working.opens),
                _ => return None,
            };
            Some((rank, order.id, next, order))
        })
        .collect();
    wanted.sort_unstable_by_key(|(rank, id, ..)| (*rank, *id));
    let mut due = Vec::new();
    for (_, id, next, order) in wanted {
        let Some(door) = look.doors.get(&order.place.client_id).filter(|door| door.session.is_ok()) else { continue };
        let what = match next {
            Next::Cancel(why) => Due::Cancel(why),
            _ => {
                let Some(listed) = look.contract(order) else { continue };
                let Ok(lots) = order_lots(order.units(), &listed.sizes) else { continue };
                let limit = look.limit(order, listed, percent);
                if next == Next::ChangePrice {
                    if limit == order.limit { Due::SamePrice } else { Due::ChangePrice { lots, limit } }
                } else if before(state, order).next().is_some() {
                    continue;
                } else if door.counts_lots || listed.sizes.lot() == 1 {
                    Due::Send { lots, limit }
                } else if proving.contains(&door.log_in_id) {
                    continue;
                } else if lots == 1 {
                    Due::Send { lots, limit }
                } else {
                    Due::SendOneLot { lot: listed.sizes.lot(), limit }
                }
            }
        };
        if what != Due::SamePrice && !paces.entry(door.log_in_id).or_default().takes(now) {
            continue;
        }
        if matches!(what, Due::Send { .. } | Due::SendOneLot { .. }) && lot_of(order) > 1 {
            proving.insert(door.log_in_id);
        }
        due.push((id, what));
    }
    due
}
