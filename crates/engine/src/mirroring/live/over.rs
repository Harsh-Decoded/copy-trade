//! The end of a LIVE order, and what it means for the client (rules 9, 10 and 12 to 16 of part 6): what did not happen
//! is taken out of what the client holds, an exit that did not happen is left open for a person, and after a refusal
//! the client, or everyone, gets no new positions when the rules say so.

use std::time::Duration;

use domain::ist::ist_day;
use domain::mirroring::{CancelWhy, End, GiveUpWhy, Missed, MissedKind, Product, Side, Stage, shrink_waiting_exits};
use domain::refusal::{self, AfterRefusal, Refusal};
use jiff::Timestamp;
use sqlx::PgConnection;
use uuid::Uuid;

use super::super::new_day::master_holds;
use super::super::state::{Order, RefusalStop, State, Waits, WaitsWhy};
use super::super::store::{self, EndedAs, NewOrder};
use super::super::{Shared, orders, problems_of};
use crate::actions::{self, Action, ActionCode, Who};

/// How an order comes to its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mirroring) enum Ending {
    /// Filled as far as the broker fills it.
    Filled,
    /// The broker's own words, when it says why.
    Cancelled(String),
    /// In the broker's words.
    Refused(String),
    GivenUp(GiveUpWhy),
    /// Its client gets no new positions now, for this reason.
    NoNewPositions(String),
    /// It is not in the order book, so it never arrived (rule 10).
    NeverArrived,
    /// The master closed it before it was sent (rule 13).
    MadeWay,
    /// Its size is not a whole number of lots today.
    NotWholeLots,
    /// The day is over, and with it every order of that day.
    DayOver,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::mirroring) struct Moment<'s> {
    pub shared: &'s Shared,
    pub now: Timestamp,
    pub running_for: Duration,
}

impl Ending {
    fn ended_as(&self, order: &Order) -> EndedAs {
        match self {
            _ if order.working.missing() == 0 => EndedAs::Filled,
            Self::Refused(_) => EndedAs::Refused,
            Self::Filled | Self::Cancelled(_) | Self::GivenUp(GiveUpWhy::ByHand) | Self::MadeWay | Self::DayOver => {
                EndedAs::Cancelled
            }
            Self::GivenUp(_) | Self::NoNewPositions(_) | Self::NeverArrived | Self::NotWholeLots => EndedAs::NotSent,
        }
    }

    /// For the person who looks at the order.
    fn words(&self, order: &Order) -> String {
        const NOT_RUNNING: &str = "mirroring was paused or stopped";
        if let Some(words) = &order.cancel_words
            && !matches!(self, Self::Refused(_) | Self::Filled)
        {
            return words.clone();
        }
        match self {
            Self::Filled => "The broker filled less than was ordered".to_owned(),
            Self::Refused(reason) => {
                let read = refusal::read(reason);
                if reason.is_empty() { read.words.to_owned() } else { format!("{}. “{reason}”", read.words) }
            }
            Self::Cancelled(reason) => match order.working.cancel {
                Some(CancelWhy::NotFilled) => "Cancelled: not filled at any of its prices".to_owned(),
                Some(CancelWhy::NewPrice) => "The rest goes out at a new price".to_owned(),
                Some(CancelWhy::MakeWay) => "Cancelled: the master went the other way".to_owned(),
                Some(CancelWhy::NotRunning) => format!("Cancelled: {NOT_RUNNING}"),
                Some(CancelWhy::ByHand) => "Cancelled by hand".to_owned(),
                None if reason.is_empty() => "Cancelled at the broker".to_owned(),
                None => format!("Cancelled at the broker. “{reason}”"),
            },
            Self::GivenUp(GiveUpWhy::TooLate) => "Not sent in time".to_owned(),
            Self::GivenUp(GiveUpWhy::NotRunning) => format!("Not sent: {NOT_RUNNING}"),
            Self::GivenUp(GiveUpWhy::ByHand) => "Not sent: cancelled by hand".to_owned(),
            Self::NoNewPositions(why) => why.clone(),
            Self::NeverArrived => "It never arrived at the broker".to_owned(),
            Self::MadeWay => "Not needed: the master closed it before it was sent".to_owned(),
            Self::NotWholeLots => "Not sent: not a whole number of lots".to_owned(),
            Self::DayOver => "The day ended before the app saw the end of it".to_owned(),
        }
    }
}

/// Ends an order. Everything that follows from it is worked out in `state` and saved with it.
pub(in crate::mirroring) async fn finish(
    conn: &mut PgConnection,
    state: &mut State,
    id: i64,
    ending: &Ending,
    at: &Moment<'_>,
) -> Result<(), sqlx::Error> {
    let Some(place) = state.on_their_way.iter().position(|order| order.id == id) else { return Ok(()) };
    let order = state.on_their_way.remove(place);
    let words = ending.words(&order);
    let missing = order.working.missing();
    store::save_end(conn, id, ending.ended_as(&order), (missing != 0).then_some(&*words), at.now).await?;
    let ended_as = ending.ended_as(&order);
    tracing::info!(
        event = "order.over",
        order_id = id,
        client_id = order.place.client_id,
        tag = order.tag,
        units = order.units(),
        filled = order.working.filled,
        ended_as = ?ended_as,
        "An order is over"
    );
    if missing == 0 {
        state.solved.push(problems_of::slow_key(order.turn));
        return Ok(());
    }
    let left = if order.working.opens { trim_exits(conn, state, &order, missing, at.now).await? } else { missing };
    let is_cancelled = matches!(ending, Ending::Cancelled(_));
    let goes_again = match order.working.end(is_cancelled, state.is_running()) {
        End::SendAgain(_) => true,
        _ => *ending == Ending::MadeWay,
    };
    if goes_again {
        if left != 0 {
            send_again(conn, state, &order, left, at).await?;
        }
        return Ok(());
    }
    state.solved.push(problems_of::slow_key(order.turn));
    let refused = match ending {
        Ending::Refused(reason) => Some((refusal::read(reason), reason.as_str())),
        _ => None,
    };
    if left != 0 {
        not_done(conn, state, &order, left, &words, refused, at).await?;
    } else if let Some((read, reason)) = refused {
        state.problems.push(problems_of::entry_refused(state.run.mode, &order, read, reason));
    }
    if let Some((read, _)) = refused {
        after_refusal(conn, state, &order, read, at.now).await?;
    }
    Ok(())
}

/// Exits that wait behind an entry would close what the client never got (rule 13). Answers what is still missing.
async fn trim_exits(
    conn: &mut PgConnection,
    state: &mut State,
    entry: &Order,
    missing: i64,
    now: Timestamp,
) -> Result<i64, sqlx::Error> {
    let is_behind = |order: &Order| {
        order.place == entry.place
            && order.turn > entry.turn
            && !order.working.opens
            && !order.is_called
            && matches!(order.working.stage, Stage::Waiting { .. })
    };
    let mut exits: Vec<(i64, i64)> =
        state.on_their_way.iter().filter(|order| is_behind(order)).map(|order| (order.id, order.units())).collect();
    exits.sort_unstable();
    let mut units: Vec<i64> = exits.iter().map(|(_, units)| *units).collect();
    let left = shrink_waiting_exits(missing, &mut units);
    for ((id, before), after) in exits.into_iter().zip(units) {
        if before == after {
            continue;
        }
        if after == 0 {
            state.on_their_way.retain(|order| order.id != id);
            let words = "Not needed: the client never got what it closes";
            store::save_end(conn, id, EndedAs::Cancelled, Some(words), now).await?;
        } else {
            if let Some(exit) = state.order(id) {
                exit.working.units = after;
            }
            store::save_units(conn, id, after).await?;
        }
    }
    Ok(left)
}

/// What is missing goes out as a new order in the turn of the first one (rule 12).
async fn send_again(
    conn: &mut PgConnection,
    state: &mut State,
    order: &Order,
    units: i64,
    at: &Moment<'_>,
) -> Result<(), sqlx::Error> {
    let tries = order.working.price_changes + u32::from(matches!(order.working.stage, Stage::InMarket));
    let rest = NewOrder { units, price_changes: tries, ..part_of(order) };
    orders::write(conn, state, &rest, (at.now, at.running_for)).await?;
    if let Some(rest) = state.on_their_way.last_mut() {
        rest.is_told = order.is_told;
    }
    Ok(())
}

/// The same order once more, to go in its turn.
pub(super) fn part_of(order: &Order) -> NewOrder {
    NewOrder {
        place: order.place.clone(),
        client_name: order.client_name.clone(),
        step_id: order.step_id,
        why: order.why,
        asked_by: order.asked_by.clone(),
        traded_as: order.traded_as,
        units: order.units(),
        opens: order.working.opens,
        limit: order.limit,
        fallback: order.fallback,
        goes_on: Some(order.turn),
        price_changes: order.working.price_changes,
    }
}

type RefusedWith<'r> = Option<(Refusal, &'r str)>;

/// `units` of an order did not happen and will not.
async fn not_done(
    conn: &mut PgConnection,
    state: &mut State,
    order: &Order,
    units: i64,
    words: &str,
    refused: RefusedWith<'_>,
    at: &Moment<'_>,
) -> Result<(), sqlx::Error> {
    if !order.working.opens {
        // Entries behind it wait for it and were never sent. Without them it is clear what the client is left with.
        let is_behind = |other: &Order| {
            other.place == order.place
                && other.turn > order.turn
                && other.working.opens
                && !other.is_called
                && matches!(other.working.stage, Stage::Waiting { .. })
        };
        while let Some(at_place) = state.on_their_way.iter().position(is_behind) {
            let entry = state.on_their_way.remove(at_place);
            let words = "Not sent: the exit before it did not happen";
            store::save_end(conn, entry.id, EndedAs::NotSent, Some(words), at.now).await?;
            let left = trim_exits(conn, state, &entry, entry.working.missing(), at.now).await?;
            if left != 0 {
                take_out(conn, state, &entry, left, words, None, at).await?;
            }
        }
    }
    take_out(conn, state, order, units, words, refused, at).await
}

/// Takes units that did not happen out of what the client holds, and tells what follows from it.
async fn take_out(
    conn: &mut PgConnection,
    state: &mut State,
    order: &Order,
    units: i64,
    words: &str,
    refused: RefusedWith<'_>,
    at: &Moment<'_>,
) -> Result<(), sqlx::Error> {
    let place = &order.place;
    if state.held_back.contains_key(place) {
        orders::give_up(conn, state, place, &order.client_name, words, at.now).await?;
    }
    let mode = state.run.mode;
    let Some(position) = state.positions.get_mut(place) else { return Ok(()) };
    let (rules, left_open) = position.rules.order_did_not_happen(units);
    position.rules = rules;
    if let Some(left_open) = left_open {
        position.leave_open(left_open);
    }
    let is_master_flat = master_holds(at.shared, place, ist_day(at.now)).await == 0;
    if is_master_flat {
        position.rules.is_waiting = false;
        position.waits = None;
    } else if position.waits.is_none() {
        position.waits = Some(Waits::new(WaitsWhy::Missed, words));
    }
    let missed = left_open.unwrap_or(Missed { kind: MissedKind::Entry, side: Side::of(units), units: units.abs() });
    if let Some(step) = order.step_id {
        store::missed_after_all(conn, step, place.client_id, missed, words).await?;
    }
    let is_nothing = !position.is_held() && position.ledger.closed_today.is_zero() && is_master_flat;
    let is_moving = state.on_their_way.iter().any(|other| other.place == *place);
    if is_nothing && !is_moving {
        state.positions.remove(place);
        store::delete_position(conn, mode, place).await?;
    } else {
        store::save_position(conn, mode, place, position, at.now).await?;
    }
    state.problems.extend(match (missed.kind, refused) {
        (MissedKind::LeftOpen, _) => Some(problems_of::exit_not_done(mode, order, missed, words, refused)),
        (MissedKind::Entry, Some((read, reason))) => Some(problems_of::entry_refused(mode, order, read, reason)),
        // A person who cancels an entry knows that the client does not get it.
        (MissedKind::Entry, None) if order.working.cancel == Some(CancelWhy::ByHand) => None,
        (MissedKind::Entry, None) => Some(problems_of::given_up(mode, place, &order.client_name, order.step_id, words)),
    });
    Ok(())
}

/// Rule 14.
async fn after_refusal(
    conn: &mut PgConnection,
    state: &mut State,
    order: &Order,
    refusal: Refusal,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    let client_id = match state.rules.after_refusal {
        AfterRefusal::GoOn => return Ok(()),
        AfterRefusal::StopClient => Some(order.place.client_id),
        AfterRefusal::StopAll => None,
    };
    if state.refusal_stops.iter().any(|stop| stop.client_id == client_id) {
        return Ok(());
    }
    let words = format!("No new positions since an order of {} was refused: {}", order.client_name, refusal.words);
    let stop = RefusalStop { client_id, since: now, words };
    store::save_refusal_stop(conn, state.run.mode, &stop).await?;
    let action = Action::done(now, Who::System, ActionCode::NewPositionsStopped, stop.words.clone(), Uuid::new_v4());
    actions::save(conn, &action).await?;
    state.problems.push(problems_of::new_positions_stopped(state.run.mode, &stop, order));
    state.refusal_stops.push(stop);
    Ok(())
}

/// Orders of an earlier day are over at the broker, whatever the app saw of them. Before that day is tidied up.
pub(in crate::mirroring) async fn end_earlier_days(
    conn: &mut PgConnection,
    state: &mut State,
    at: &Moment<'_>,
) -> Result<(), sqlx::Error> {
    let today = ist_day(at.now);
    loop {
        let old = state.on_their_way.iter().filter(|order| order.day < today);
        let Some((id, is_intraday)) =
            old.min_by_key(|order| (order.turn, order.id)).map(|order| (order.id, order.traded_as == Product::Mis))
        else {
            return Ok(());
        };
        let told = state.problems.len();
        finish(conn, state, id, &Ending::DayOver, at).await?;
        if is_intraday {
            // The broker closed what was left of it.
            state.problems.truncate(told);
        }
    }
}
