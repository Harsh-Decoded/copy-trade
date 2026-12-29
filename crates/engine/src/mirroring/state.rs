//! What mirroring knows while it runs. The tables hold the same, so a restart goes on from them.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use domain::master_file::TradedContract;
use domain::mirroring::{ClientPosition, Ledger, MirrorRules, Missed, OpeningOrders, Product};
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use serde::Serialize;

use crate::platform::config::Mode;
use crate::problems::{Alerts, NewProblem};

/// Whether master trades are mirrored now (rule 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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
}

/// The rules on the Settings page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SavedRules {
    pub mirror: MirrorRules,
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
    pub place: Place,
    pub units: i64,
    pub limit: Decimal,
    /// What a pretend order without any price on the screen is filled at (rule 9).
    pub fallback: Decimal,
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
    /// Worked out in this step and saved with it.
    pub problems: Vec<NewProblem>,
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
            problems: Vec::new(),
        }
    }

    /// Every contract that a client holds, for the prices.
    pub fn held_contracts(&self) -> Vec<TradedContract> {
        let held = self.positions.iter().filter(|(_, position)| position.is_held());
        let contracts: BTreeSet<&TradedContract> = held.map(|(place, _)| &place.contract).collect();
        contracts.into_iter().cloned().collect()
    }
}
