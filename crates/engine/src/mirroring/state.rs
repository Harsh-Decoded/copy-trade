//! What mirroring knows while it runs. The tables hold the same, so a restart goes on from them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use domain::ist::ist_day;
use domain::master_file::TradedContract;
use domain::mirroring::{
    CancelWhy, ClientPosition, Ledger, MirrorRules, Missed, OpeningOrders, Product, Stage, Working,
};
use domain::refusal::AfterRefusal;
use domain::users::UserId;
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::store::{NewOrder, Unfinished};
use crate::platform::config::Mode;
use crate::problems::{Alerts, NewProblem};

/// Why an order was not sent that the end of the app cut off.
pub(super) const CLOSED_BEFORE: &str = "Not sent: the app was closed before";

/// Whether master trades are mirrored now (rule 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Run {
    Stopped,
    Running,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunState {
    pub mode: Mode,
    pub run: Run,
    pub since: Timestamp,
    /// The name of the person; None when the app stopped it by itself.
    pub by: Option<String>,
    pub words: Option<String>,
    /// The Indian day whose results are counted (rule 14).
    pub day: Date,
    /// Set while the kill switch is on.
    pub killed: Option<Killed>,
}

/// The kill switch is on (rule 19 of part 6). Mirroring is stopped as long as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Killed {
    pub since: Timestamp,
    /// The name of the person; None when the app pressed it itself.
    pub by: Option<String>,
    pub words: String,
}

/// After a refused order a client, or everyone, gets no new positions until a person allows it again (rule 14 of part 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RefusalStop {
    /// None for everyone.
    pub client_id: Option<i64>,
    pub since: Timestamp,
    pub words: String,
}

/// The rules on the Settings page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SavedRules {
    pub mirror: MirrorRules,
    pub after_refusal: AfterRefusal,
    pub alerts: Alerts,
    /// None until a person saves them the first time.
    pub version: Option<i64>,
}

/// Whose position, under which master, in what. The product is the master's.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Place {
    pub client_id: i64,
    pub master_id: i64,
    pub contract: TradedContract,
    pub product: Product,
}

/// Why a client waits until the master is flat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitsWhy {
    /// The master already held it when the client joined.
    JoinedLater,
    Missed,
    /// The master's file was counted again (rule 16).
    Recounted,
    /// A person closed it by hand.
    Closed,
    /// A loss limit closed it.
    Limit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Waits {
    pub why: WaitsWhy,
    pub words: String,
}

impl Waits {
    pub fn new(why: WaitsWhy, words: impl Into<String>) -> Self {
        Self { why, words: words.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Position {
    pub rules: ClientPosition,
    /// The product of the client's own orders. It stays while something is held, so that an exit closes what was opened.
    pub traded_as: Product,
    pub waits: Option<Waits>,
    pub ledger: Ledger,
    /// What the app opened and did not close when the master did, with a sign. It is not in `rules` any more, so no
    /// master trade touches it: a person corrects it or closes it (part 7). `ledger` has it until then.
    pub left_open: i64,
    /// The newest fill, by the clock of this PC.
    pub filled_at: Option<Timestamp>,
    /// The last price that was known.
    pub last: Option<Decimal>,
}

impl Position {
    pub fn new(rules: ClientPosition, traded_as: Product) -> Self {
        Self { rules, traded_as, waits: None, ledger: Ledger::default(), left_open: 0, filled_at: None, last: None }
    }

    pub fn is_held(&self) -> bool {
        self.rules.held != 0 || self.left_open != 0 || self.ledger.units != 0
    }

    /// Hands a part over to a person that was not closed with the master.
    pub fn leave_open(&mut self, missed: Missed) {
        self.left_open -= missed.side.signed(missed.units);
    }
}

/// An entry that is over the brake on opening orders (rule 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HeldBack {
    /// On the clock that only runs forward.
    pub since: Duration,
    pub step_id: i64,
}

/// Why an order is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Mirror,
    /// A person brings a client to what it should hold.
    Correct,
    /// A person closes a position.
    Close,
    /// A loss limit closes it.
    Risk,
}

/// An order that was written and is not finished.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Order {
    pub id: i64,
    /// Orders at one place go in this order. What is sent again for the rest of an order keeps the turn of the first one.
    pub turn: i64,
    pub place: Place,
    pub client_name: String,
    pub step_id: Option<i64>,
    pub why: Why,
    pub asked_by: Option<UserId>,
    pub traded_as: Product,
    pub limit: Decimal,
    /// What a pretend order without any price on the screen is filled at (rule 9).
    pub fallback: Decimal,
    /// What stands on it at the broker.
    pub tag: String,
    pub written_at: Timestamp,
    /// The Indian day of that: at the broker the order is over with it.
    pub day: Date,
    pub working: Working,
    pub broker_id: Option<String>,
    /// Units times price of everything that is filled, without a sign.
    pub paid: Decimal,
    /// How many calls to the broker were about it, and whether one is on its way now.
    pub calls: u32,
    pub is_called: bool,
    /// How often the order book did not show it although the broker took it.
    pub absent: u32,
    /// Whether the list of problems has it, because it takes too long.
    pub is_told: bool,
    /// Why it was cancelled, for the person.
    pub cancel_words: Option<String>,
}

impl Order {
    pub fn new(new: &NewOrder, id: i64, tag: String, at: Timestamp, running_for: Duration) -> Self {
        let is_by_hand = new.why == Why::Close && new.asked_by.is_some();
        let mut working = Working::new(new.units, new.opens, is_by_hand, running_for);
        working.is_on_a_look = new.why != Why::Mirror;
        working.price_changes = new.price_changes;
        Self {
            id,
            turn: new.goes_on.unwrap_or(id),
            place: new.place.clone(),
            client_name: new.client_name.clone(),
            step_id: new.step_id,
            why: new.why,
            asked_by: new.asked_by.clone(),
            traded_as: new.traded_as,
            limit: new.limit,
            fallback: new.fallback,
            tag,
            written_at: at,
            day: ist_day(at),
            working,
            broker_id: None,
            paid: Decimal::ZERO,
            calls: 0,
            is_called: false,
            absent: 0,
            is_told: false,
            cancel_words: None,
        }
    }

    /// An order of LIVE that was not over when the app ended. What was only written is not sent any more, and what may be
    /// at the broker is looked for (rule 20 of part 6).
    pub fn again(saved: Unfinished, running_for: Duration) -> Self {
        let is_by_hand = saved.why == Why::Close && saved.asked_by.is_some();
        let mut working = Working::new(saved.units, saved.opens, is_by_hand, running_for);
        working.is_on_a_look = saved.why != Why::Mirror;
        working.filled = saved.filled;
        let mut cancel_words = None;
        if !saved.was_sent {
            working.take_out(CancelWhy::NotRunning);
            cancel_words = Some(CLOSED_BEFORE.to_owned());
        } else if saved.broker_id.is_some() {
            working.arrived(running_for);
        } else {
            working.sent(running_for);
        }
        Self {
            id: saved.id,
            turn: saved.goes_on.unwrap_or(saved.id),
            place: saved.place,
            client_name: saved.client_name,
            step_id: saved.step_id,
            why: saved.why,
            asked_by: saved.asked_by,
            traded_as: saved.traded_as,
            limit: saved.limit,
            fallback: saved.limit,
            tag: saved.tag,
            written_at: saved.written_at,
            day: ist_day(saved.written_at),
            working,
            broker_id: saved.broker_id,
            paid: saved.paid,
            calls: 0,
            is_called: false,
            absent: 0,
            is_told: false,
            cancel_words,
        }
    }

    pub const fn units(&self) -> i64 {
        self.working.units
    }

    /// Neither the broker had it, nor did a person cancel it.
    pub const fn never_went_out(&self) -> bool {
        matches!(self.working.stage, Stage::Waiting { .. }) && !matches!(self.working.cancel, Some(CancelWhy::ByHand))
    }
}

#[derive(Debug, Clone)]
pub(super) struct State {
    pub run: RunState,
    pub rules: SavedRules,
    pub positions: HashMap<Place, Position>,
    /// The brake on opening orders for each client.
    pub opening: HashMap<i64, OpeningOrders>,
    pub held_back: HashMap<Place, HeldBack>,
    /// Written, and not answered yet.
    pub on_their_way: Vec<Order>,
    /// How often a master was followed. What a person corrects was worked out from the master's position before.
    pub followed: u64,
    pub refusal_stops: Vec<RefusalStop>,
    /// Worked out in this step and saved with it.
    pub problems: Vec<NewProblem>,
    /// Problems that are over with this step.
    pub solved: Vec<String>,
}

impl State {
    pub fn new(run: RunState, rules: SavedRules, positions: HashMap<Place, Position>) -> Self {
        Self {
            run,
            rules,
            positions,
            opening: HashMap::new(),
            held_back: HashMap::new(),
            on_their_way: Vec::new(),
            followed: 0,
            refusal_stops: Vec::new(),
            problems: Vec::new(),
            solved: Vec::new(),
        }
    }

    /// Why a client gets no new positions since an order was refused.
    pub fn refusal_stop(&self, client_id: i64) -> Option<&RefusalStop> {
        self.refusal_stops.iter().find(|stop| stop.client_id.is_none_or(|one| one == client_id))
    }

    pub fn is_running(&self) -> bool {
        self.run.run == Run::Running
    }

    pub fn order(&mut self, id: i64) -> Option<&mut Order> {
        self.on_their_way.iter_mut().find(|order| order.id == id)
    }

    /// Every contract that a client holds, for the prices.
    pub fn held_contracts(&self) -> Vec<TradedContract> {
        let held = self.positions.iter().filter(|(_, position)| position.is_held());
        let contracts: BTreeSet<&TradedContract> = held.map(|(place, _)| &place.contract).collect();
        contracts.into_iter().cloned().collect()
    }

    /// The last price known of every contract that a client holds.
    pub fn last_prices(&self) -> BTreeMap<&TradedContract, Decimal> {
        let held = self.positions.iter().filter(|(_, position)| position.is_held());
        held.filter_map(|(place, position)| Some((&place.contract, position.last?))).collect()
    }
}
