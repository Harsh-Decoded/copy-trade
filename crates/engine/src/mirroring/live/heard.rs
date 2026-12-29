//! What the broker said: answers to calls, and the order book, which alone says what an order did (rules 8, 10 and 21 of
//! part 6).

use std::collections::HashMap;

use domain::mirroring::{LotProof, Stage, lot_proof};
use domain::order_book::{BrokerOrder, OrderBook, Standing};
use rust_decimal::Decimal;
use serde_json::Value;
use sqlx::PgConnection;

use super::over::{self, Ending};
use crate::brokers::xts::interactive::orders::Outcome;
use crate::mirroring::state::{Order, State};
use crate::mirroring::{problems_of, store, switch};

/// An order that the broker took and does not show in this many readings is a case for a person.
const ABSENT: u32 = 10;

#[derive(Debug)]
pub(super) enum Said {
    Placed(Outcome<String>),
    /// The price it had before.
    PriceChanged(Decimal, Outcome<Value>),
    Cancelled(Outcome<Value>),
}

impl Said {
    /// Without the broker's words: they can name an account.
    pub fn for_the_log(&self) -> (&'static str, &'static str) {
        fn of<T>(outcome: &Outcome<T>) -> &'static str {
            match outcome {
                Outcome::Taken(_) => "taken",
                Outcome::Refused(_) => "refused",
                Outcome::NotSent(_) => "not_sent",
                Outcome::SessionEnded(_) => "session_ended",
                Outcome::Unclear(_) => "unclear",
            }
        }
        match self {
            Self::Placed(outcome) => ("place", of(outcome)),
            Self::PriceChanged(_, outcome) => ("change_price", of(outcome)),
            Self::Cancelled(outcome) => ("cancel", of(outcome)),
        }
    }
}

/// An answer to a call about one order.
pub(super) async fn answer(
    conn: &mut PgConnection,
    state: &mut State,
    id: i64,
    said: &Said,
    at: &over::Moment<'_>,
) -> Result<(), sqlx::Error> {
    // It is over already when the order book was faster.
    let Some(order) = state.order(id) else { return Ok(()) };
    order.is_called = false;
    let is_known = order.broker_id.is_some();
    match said {
        Said::Placed(Outcome::Taken(broker_id)) => {
            if !is_known {
                order.broker_id = Some(broker_id.clone());
                order.working.arrived(at.running_for);
                store::save_arrived(conn, id, broker_id).await?;
            }
        }
        // The order book has it, whatever this answer says.
        Said::Placed(_) if is_known => {}
        Said::Placed(Outcome::Refused(reason)) => {
            over::finish(conn, state, id, &Ending::Refused(reason.clone()), at).await?;
        }
        Said::Placed(Outcome::NotSent(_) | Outcome::SessionEnded(_)) => {
            order.working.not_sent(at.running_for);
            store::save_waits_again(conn, id).await?;
        }
        Said::Placed(Outcome::Unclear(words)) => store::save_unclear(conn, id, words).await?,
        Said::PriceChanged(before, outcome) => {
            let is_heard = !matches!(outcome, Outcome::NotSent(_) | Outcome::SessionEnded(_));
            order.working.priced(at.running_for, is_heard);
            if matches!(outcome, Outcome::Taken(_) | Outcome::Unclear(_)) {
                store::save_limit(conn, id, order.limit).await?;
            } else {
                order.limit = *before;
            }
        }
        Said::Cancelled(outcome) => {
            // Whether it is cancelled is seen in the order book. A cancel that nobody heard is asked again in a second.
            order.working.changed_at = at.running_for;
            order.working.is_seen |= matches!(outcome, Outcome::NotSent(_) | Outcome::SessionEnded(_));
        }
    }
    Ok(())
}

/// The order book of one client. `asked` holds its orders as they were when the reading began: how many calls there had
/// been about each. Answers whether an order showed that the broker counts lots.
pub(super) async fn order_book(
    conn: &mut PgConnection,
    state: &mut State,
    asked: &HashMap<i64, u32>,
    book: &OrderBook,
    lot_of: impl Fn(&Order) -> i64,
    at: &over::Moment<'_>,
) -> Result<bool, sqlx::Error> {
    let mut counts_lots = false;
    for (id, calls) in asked {
        let Some(order) = state.order(*id) else { continue };
        let is_newer = order.calls == *calls && !order.is_called;
        let is_it = |row: &&BrokerOrder| row.tag == order.tag || order.broker_id.as_ref() == Some(&row.order_id);
        // Should a broker list every stage of an order, the last one counts.
        let Some(row) = book.orders.iter().filter(is_it).max_by_key(|row| row.filled) else {
            if is_newer && book.unread == 0 {
                order.working.looked_at(false);
                if order.working.stage == Stage::InMarket {
                    order.absent += 1;
                    if order.absent == ABSENT && !order.is_told {
                        order.is_told = true;
                        let order = order.clone();
                        state.problems.push(problems_of::not_in_the_book(state.run.mode, &order));
                    }
                }
            }
            continue;
        };
        order.absent = 0;
        if order.broker_id.is_none() {
            order.broker_id = Some(row.order_id.clone());
            store::save_arrived(conn, *id, &row.order_id).await?;
        }
        if order.working.stage != Stage::InMarket {
            order.working.arrived(at.running_for);
        }
        if is_newer {
            order.working.looked_at(true);
        }
        let ordered = order.units().abs();
        let lot = lot_of(order);
        let counts = if row.filled > ordered { LotProof::Otherwise } else { lot_proof(ordered / lot, lot, row.units) };
        counts_lots |= lot > 1 && counts == LotProof::Lots;
        filled(conn, state, *id, row, at).await?;
        if counts == LotProof::Otherwise {
            let words = format!(
                "The app ordered {ordered}, and the broker's order book shows {} ordered and {} filled",
                row.units, row.filled
            );
            if let Some(order) = state.order(*id).map(|order| order.clone()) {
                state.problems.push(problems_of::counts_otherwise(state.run.mode, &order, &words));
            }
            switch::kill_now(conn, state, None, &words, at.now).await?;
        }
        let is_whole = state.order(*id).is_some_and(|order| order.working.missing() == 0);
        let ending = match row.standing {
            _ if is_whole => Ending::Filled,
            Standing::Filled if row.filled >= row.units => Ending::Filled,
            Standing::Cancelled => Ending::Cancelled(row.reason.clone()),
            Standing::Refused => Ending::Refused(row.reason.clone()),
            Standing::Open | Standing::Filled => continue,
        };
        over::finish(conn, state, *id, &ending, at).await?;
    }
    Ok(counts_lots)
}

/// Counts what was filled since the last look, at the price that follows from the averages.
async fn filled(
    conn: &mut PgConnection,
    state: &mut State,
    id: i64,
    row: &BrokerOrder,
    at: &over::Moment<'_>,
) -> Result<(), sqlx::Error> {
    let mode = state.run.mode;
    let Some(order) = state.order(id) else { return Ok(()) };
    let before = order.working.filled.abs();
    let more = row.filled - before;
    if more <= 0 {
        return Ok(());
    }
    let average = row.average_price.unwrap_or(order.limit);
    let paid = average * Decimal::from(row.filled);
    let price = ((paid - order.paid) / Decimal::from(more)).round_dp(4);
    // Averages are rounded by the broker, so a small part can seem to cost nothing.
    let price = if price > Decimal::ZERO { price } else { average };
    let sign = order.units().signum();
    order.paid = paid;
    let ordered = order.units().abs();
    order.working.filled = sign * row.filled.min(ordered);
    // More than was ordered is nobody's plan: a person has to look at it.
    let too_much = sign * (row.filled - ordered.max(before)).max(0);
    let (place, units) = (order.place.clone(), sign * more);
    store::save_fill(conn, id, units, price, at.now).await?;
    if let Some(position) = state.positions.get_mut(&place) {
        position.ledger = position.ledger.fill(units, price);
        position.left_open += too_much;
        position.filled_at = Some(at.now);
        position.last = position.last.or(Some(price));
        store::save_position(conn, mode, &place, position, at.now).await?;
    }
    Ok(())
}
