//! The problems that mirroring puts on the list, in the words a person reads (rules 4, 12, 18 and 20).

use domain::ist::ist;
use domain::master_file::TradedContract;
use domain::mirroring::{Missed, MissedKind, Side};
use jiff::Timestamp;

use super::state::Place;
use super::store::{NewStep, Unsent};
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
pub(super) fn not_sent(mode: Mode, order: &Unsent, missed: Option<Missed>) -> NewProblem {
    let is_exit = missed.is_some_and(|missed| missed.kind == MissedKind::LeftOpen);
    let verb = match Side::of(order.units) {
        Side::Buy => "buy",
        Side::Sell => "sell",
    };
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
