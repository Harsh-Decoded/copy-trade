//! The problems that mirroring puts on the list, in the words a person reads (rules 4, 12, 18 and 20).

use domain::ist::ist;
use domain::master_file::TradedContract;
use domain::mirroring::{Missed, MissedKind};
use domain::refusal::Refusal;
use jiff::Timestamp;

use super::state::{Order, Place, RefusalStop, Why};
use super::store::{NewStep, Unfinished};
use crate::platform::config::Mode;
use crate::problems::NewProblem;
use crate::status::Light;

/// The kind of a problem with a position that a client still holds and the master closed.
pub(super) const LEFT_OPEN: &str = "Left open";

/// The clients that missed something, with what each of them missed.
type MissedBy = (i64, String, Missed);

fn clock(at: Timestamp) -> String {
    at.to_zoned_datetime(ist()).strftime("%H:%M:%S IST").to_string()
}

fn clients(number: usize, one: &str, several: &str) -> String {
    if number == 1 { format!("1 client {one}") } else { format!("{number} clients {several}") }
}

fn close_by_hand(mode: Mode) -> String {
    match mode {
        Mode::Test => "Press Correct on the Positions page.",
        Mode::Live => "Press Correct on the Positions page, or close it in the trading software.",
    }
    .to_owned()
}

/// A contract that cannot be sized. A list that is missing as a whole is told by itself, so it is not told here.
pub(super) fn not_listed(step: &NewStep, has_list: bool) -> Option<NewProblem> {
    has_list.then(|| NewProblem {
        mode: Some(step.mode),
        kind: "Not in the list",
        key: format!("not_listed:{}:{}:{}", step.day, step.contract.segment.words(), step.contract),
        light: Light::Bad,
        title: format!("{} is not in today's contract list, so it is not mirrored", step.contract),
        details: Some("Its lot size is not known. Exits in it are not sent either.".to_owned()),
        to_do: "Load the contract list again on the Market Data page.".to_owned(),
        client_id: None,
        step_id: None,
    })
}

pub(super) fn missed(step: &NewStep, step_id: i64, missed: &[MissedBy], why: &str) -> Vec<NewProblem> {
    let of = |kind| missed.iter().filter(move |(_, _, missed)| missed.kind == kind).collect::<Vec<_>>();
    let mut problems = Vec::new();
    let left_open = of(MissedKind::LeftOpen);
    if !left_open.is_empty() {
        let did = if step.after < step.before { "sold" } else { "bought back" };
        let who = clients(left_open.len(), "still holds", "still hold");
        let units: Vec<String> = left_open.iter().map(|(_, name, missed)| format!("{name} {}", missed.units)).collect();
        problems.push(NewProblem {
            mode: Some(step.mode),
            kind: LEFT_OPEN,
            key: format!("left_open:{step_id}"),
            light: Light::Bad,
            title: format!("{who} {} that the master has {did}", step.contract),
            details: Some(format!("{why} at {}. {}", clock(step.traded_at), units.join(", "))),
            to_do: close_by_hand(step.mode),
            client_id: only_one(&left_open),
            step_id: Some(step_id),
        });
    }
    let entries = of(MissedKind::Entry);
    if !entries.is_empty() {
        let did = if step.after < step.before { "sold" } else { "bought" };
        let names: Vec<&str> = entries.iter().map(|(_, name, _)| name.as_str()).collect();
        problems.push(NewProblem {
            mode: Some(step.mode),
            kind: "Missed entry",
            // Once for a contract and day: a long pause would fill the list otherwise.
            key: missed_key(step.mode, &step.contract, step.day),
            light: Light::Warn,
            title: format!("{} did not get {} that the master {did}", who(entries.len()), step.contract),
            details: Some(format!("{why}. {}", names.join(", "))),
            to_do: JOINS_AGAIN.to_owned(),
            client_id: only_one(&entries),
            step_id: Some(step_id),
        });
    }
    problems
}

const JOINS_AGAIN: &str = "Nothing to do. A client joins again when the master holds nothing in it any more.";

fn who(number: usize) -> String {
    if number == 1 { "1 client".to_owned() } else { format!("{number} clients") }
}

fn missed_key(mode: Mode, contract: &TradedContract, day: jiff::civil::Date) -> String {
    format!("missed:{}:{day}:{}:{contract}", mode.as_str(), contract.segment.words())
}

fn only_one(missed: &[&MissedBy]) -> Option<i64> {
    match missed {
        [(client, _, _)] => Some(*client),
        _ => None,
    }
}

/// An entry over the brake on opening orders, or one that waited when mirroring stopped.
pub(super) fn given_up(mode: Mode, place: &Place, client: &str, step_id: Option<i64>, words: &str) -> NewProblem {
    NewProblem {
        mode: Some(mode),
        kind: "Missed entry",
        key: format!("given_up:{}:{}:{}", step_id.unwrap_or(0), place.client_id, place.contract),
        light: Light::Warn,
        title: format!("{client} did not get all of {}", place.contract),
        details: Some(words.to_owned()),
        to_do: JOINS_AGAIN.to_owned(),
        client_id: Some(place.client_id),
        step_id,
    }
}

/// An order that was written and never sent, because the app ended in between.
pub(super) fn not_sent(mode: Mode, order: &Unfinished, missed: Option<Missed>) -> NewProblem {
    let is_exit = missed.is_some_and(|missed| missed.kind == MissedKind::LeftOpen);
    let verb = verb(order.units);
    NewProblem {
        mode: Some(mode),
        kind: if is_exit { LEFT_OPEN } else { "Missed entry" },
        key: format!("not_sent:{}", order.id),
        light: if is_exit { Light::Bad } else { Light::Warn },
        title: format!("{} did not {verb} {} {}", order.client_name, order.units.abs(), order.place.contract),
        details: Some("The app was closed before the order was sent.".to_owned()),
        to_do: match (is_exit, order.step_id) {
            (true, Some(_)) => close_by_hand(mode),
            // A person or a limit asked for it, and which of the two buttons it was does not matter now.
            (true, None) => "Look at it on the Positions page and press Correct or Close there.".to_owned(),
            (false, _) => JOINS_AGAIN.to_owned(),
        },
        client_id: Some(order.place.client_id),
        step_id: order.step_id,
    }
}

const fn verb(units: i64) -> &'static str {
    if units > 0 { "buy" } else { "sell" }
}

// --- LIVE (part 6) -----------------------------------------------------------------------------------------------------

/// "Not enough funds or margin. The broker says: “RMS:Margin Exceeds”"
fn why_refused(read: Refusal, reason: &str) -> String {
    if reason.is_empty() {
        format!("{}.", read.words)
    } else {
        format!("{}. The broker says: “{reason}”", read.words)
    }
}

/// An exit that did not happen: the client still holds what the master has closed.
pub(super) fn exit_not_done(
    mode: Mode,
    order: &Order,
    missed: Missed,
    words: &str,
    refused: Option<(Refusal, &str)>,
) -> NewProblem {
    let by_hand = match order.step_id {
        Some(_) => close_by_hand(mode),
        // Decision 0074: a person closes what the broker had, and the app tries again what never went out.
        None if order.why == Why::Risk && order.never_went_out() => {
            "The app tries again. To close it now, press Close on the Positions page.".to_owned()
        }
        None if order.why == Why::Risk => {
            "The app does not send it again. Press Close on the Positions page.".to_owned()
        }
        // Which of the two buttons it was does not matter now.
        None => "Look at it on the Positions page and press Correct or Close there.".to_owned(),
    };
    NewProblem {
        mode: Some(mode),
        kind: LEFT_OPEN,
        key: format!("not_sent:{}", order.id),
        light: Light::Bad,
        title: format!(
            "{} did not {} {} {}",
            order.client_name,
            verb(order.units()),
            missed.units,
            order.place.contract
        ),
        details: Some(refused.map_or_else(|| format!("{words}."), |(read, reason)| why_refused(read, reason))),
        to_do: refused.map_or_else(|| by_hand.clone(), |(read, _)| format!("{} {by_hand}", read.to_do)),
        client_id: Some(order.place.client_id),
        step_id: order.step_id,
    }
}

pub(super) fn entry_refused(mode: Mode, order: &Order, read: Refusal, reason: &str) -> NewProblem {
    let (client, contract) = (&order.client_name, &order.place.contract);
    NewProblem {
        mode: Some(mode),
        kind: "Order refused",
        // Once for a client and contract: every further trade of the master would tell the same.
        key: format!("refused:{}:{}:{contract}", mode.as_str(), order.place.client_id),
        light: Light::Bad,
        title: format!("{client} could not {} {} {contract}", verb(order.units()), order.units().abs()),
        details: Some(why_refused(read, reason)),
        to_do: read.to_do.to_owned(),
        client_id: Some(order.place.client_id),
        step_id: order.step_id,
    }
}

/// Of the first order, so that its rests do not tell it again.
pub(super) fn slow_key(turn: i64) -> String {
    format!("slow:{turn}")
}

/// An exit that is still not filled after its fifth price, or that cannot go out (rules 11 and 22).
pub(super) fn slow_exit(mode: Mode, order: &Order, was_sent: bool, why: &str) -> NewProblem {
    let missing = order.working.missing().abs();
    let still = if was_sent { "is still not filled" } else { "still waits to go out" };
    NewProblem {
        mode: Some(mode),
        kind: "Slow exit",
        key: slow_key(order.turn),
        light: Light::Bad,
        title: format!("{}: {} {missing} {} {still}", order.client_name, verb(order.units()), order.place.contract),
        details: Some(why.to_owned()),
        to_do:
            "The app goes on trying. Look at the price, or close it in the trading software after cancelling it here."
                .to_owned(),
        client_id: Some(order.place.client_id),
        step_id: order.step_id,
    }
}

pub(super) fn stopped_key(mode: Mode, client: Option<i64>) -> String {
    client.map_or_else(
        || format!("refusal_stop:{}:all", mode.as_str()),
        |client| format!("refusal_stop:{}:{client}", mode.as_str()),
    )
}

pub(super) fn new_positions_stopped(mode: Mode, stop: &RefusalStop, order: &Order) -> NewProblem {
    let who = if stop.client_id.is_some() { order.client_name.as_str() } else { "any client" };
    NewProblem {
        mode: Some(mode),
        kind: "Stopped after a refusal",
        key: stopped_key(mode, stop.client_id),
        light: Light::Bad,
        title: format!("No new positions for {who}"),
        details: Some(format!("{}. Exits go on.", stop.words)),
        to_do: "Press Allow again on the Dashboard when the reason is gone.".to_owned(),
        client_id: stop.client_id,
        step_id: None,
    }
}

/// Rule 8: the broker counts in another way than the app, so the app pressed the kill switch.
pub(super) fn counts_otherwise(mode: Mode, order: &Order, words: &str) -> NewProblem {
    NewProblem {
        mode: Some(mode),
        kind: "Kill switch",
        key: format!("counts_otherwise:{}", order.id),
        light: Light::Bad,
        title: "The app pressed the kill switch: the broker counts an order in another way".to_owned(),
        details: Some(words.to_owned()),
        to_do: "Compare the client's position with the broker, and ask the broker whether orders count lots or units."
            .to_owned(),
        client_id: Some(order.place.client_id),
        step_id: order.step_id,
    }
}

pub(super) fn not_in_the_book(mode: Mode, order: &Order) -> NewProblem {
    NewProblem {
        mode: Some(mode),
        kind: "Order not found",
        key: slow_key(order.turn),
        light: Light::Bad,
        title: format!("An order of {} is not in the broker's order book any more", order.client_name),
        details: Some(format!(
            "The broker took it: {} {} {}, order {}",
            verb(order.units()),
            order.units().abs(),
            order.place.contract,
            order.broker_id.as_deref().unwrap_or("without a number"),
        )),
        to_do: "Look for it in the trading software. The app goes on looking.".to_owned(),
        client_id: Some(order.place.client_id),
        step_id: order.step_id,
    }
}

pub(super) fn book_key(log_in: i64) -> String {
    format!("order_book:{log_in}")
}

pub(super) fn book_not_read(mode: Mode, log_in: (i64, &str), why: &str) -> NewProblem {
    NewProblem {
        mode: Some(mode),
        kind: "Order book",
        key: book_key(log_in.0),
        light: Light::Bad,
        title: format!("The order book of the log in “{}” cannot be read", log_in.1),
        details: Some(why.to_owned()),
        to_do: "Orders wait until it can be read again. Look at them in the trading software meanwhile.".to_owned(),
        client_id: None,
        step_id: None,
    }
}
