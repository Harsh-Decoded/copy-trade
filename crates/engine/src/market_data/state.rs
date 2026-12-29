//! What the app knows about the price connection and the contract list while it runs.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use domain::contract_list::ContractList;
use domain::mirroring::Segment;
use domain::price_feed::{Ends, INSTRUMENTS_A_REQUEST, USUAL_LIMIT};
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use tokio::sync::oneshot;
use tokio::time::Instant;
use uuid::Uuid;

use crate::accounts::keys::{Keys, Owner};
use crate::accounts::{Out, Trouble};
use crate::brokers::ServerAddress;
use crate::brokers::xts::InstrumentRef;
use crate::brokers::xts::quotes::Touchline;
use crate::brokers::xts::rest::Login;
use crate::status::Latest;

/// The log in as it is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SavedFeed {
    pub server: ServerAddress,
    pub user_id: String,
    pub out: Option<Out>,
    pub version: i64,
}

impl SavedFeed {
    /// Whose key the key store must hold.
    pub fn owner(&self) -> Owner {
        Owner::new(&self.server, &self.user_id)
    }
}

/// An open session.
#[derive(Debug)]
pub(super) struct Open {
    /// Tells this session from the ones before and after it.
    pub no: Uuid,
    pub login: Login,
    pub since: Timestamp,
    /// Ends the price stream; None until the stream runs.
    pub stop: Option<oneshot::Sender<()>>,
    /// The instruments whose prices were asked for in this session.
    pub followed: BTreeSet<InstrumentRef>,
    pub next_request: Option<Instant>,
    /// Requests refused in a row.
    pub refusals: u32,
    /// How many instruments the next request may hold: fewer after a refusal, as some keys may follow less than usual.
    pub most: usize,
}

impl Open {
    pub fn new(login: Login, since: Timestamp) -> Self {
        Self {
            no: Uuid::new_v4(),
            login,
            since,
            stop: None,
            followed: BTreeSet::new(),
            next_request: None,
            refusals: 0,
            most: INSTRUMENTS_A_REQUEST,
        }
    }
}

/// A test that worked and was not saved yet. Its session is open at the broker.
#[derive(Debug, Clone)]
pub(super) struct TestedFeed {
    pub server: ServerAddress,
    pub keys: Keys,
    pub login: Login,
    pub at: Timestamp,
    /// The saved key was tested again: until Save or Cancel the app does not log in, which would end the test's session.
    pub is_own_key: bool,
}

/// What was loaded for a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Loaded {
    pub day: Date,
    pub at: Timestamp,
    pub contracts: usize,
    pub unread: usize,
}

/// The daily contract list.
#[derive(Debug, Default)]
pub(super) struct Lists {
    pub loaded: BTreeMap<Segment, Loaded>,
    /// Why a segment could not be loaded at the last try.
    pub problems: BTreeMap<Segment, String>,
    /// All loaded segments of `day` together.
    pub contracts: Arc<ContractList>,
    pub day: Option<Date>,
    pub last_try: Option<Timestamp>,
    pub is_loading: bool,
}

impl Lists {
    /// Rule 22: a list of another day is as good as none.
    pub fn of(&self, day: Date) -> Option<&Arc<ContractList>> {
        (self.day == Some(day) && !self.contracts.is_empty()).then_some(&self.contracts)
    }

    pub fn missing(&self, day: Date) -> Vec<Segment> {
        let is_loaded = |segment: &Segment| self.loaded.get(segment).is_some_and(|loaded| loaded.day == day);
        Segment::ALL.into_iter().filter(|segment| !is_loaded(segment)).collect()
    }
}

#[derive(Debug)]
pub(super) struct State {
    pub saved: Option<SavedFeed>,
    pub open: Option<Open>,
    pub trouble: Option<Trouble>,
    pub ends: Ends,
    /// Tries in a row that did not open the connection.
    pub tries: usize,
    /// When the app may log in by itself again.
    pub next_try: Option<Instant>,
    /// How many instruments the key may follow.
    pub limit: usize,
    pub lists: Lists,
    pub tests: HashMap<Uuid, TestedFeed>,
    pub latest: Option<Latest>,
}

impl State {
    pub fn new(saved: Option<SavedFeed>) -> Self {
        Self {
            saved,
            open: None,
            trouble: None,
            ends: Ends::default(),
            tries: 0,
            next_try: None,
            limit: USUAL_LIMIT,
            lists: Lists::default(),
            tests: HashMap::new(),
            latest: None,
        }
    }

    pub fn is_open(&self, no: Uuid) -> bool {
        self.open.as_ref().is_some_and(|open| open.no == no)
    }

    /// A person has a test of the saved key open. A log in of the app would end the session of that test.
    pub fn is_own_key_tested(&self) -> bool {
        self.tests.values().any(|tested| tested.is_own_key)
    }

    /// A person logs in or out: what went wrong before counts no more.
    pub fn start_over(&mut self) {
        self.trouble = None;
        self.ends.clear();
        self.tries = 0;
        self.next_try = None;
    }

    pub fn note(&mut self, at: Timestamp, words: impl Into<String>) {
        self.latest = Some(Latest { at, words: words.into() });
    }
}

/// The newest price of an instrument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Price {
    pub touchline: Touchline,
    pub received_at: Timestamp,
}

/// The clock of this PC is compared with the messages of so much time.
const CLOCK_LOOKS_BACK: SignedDuration = SignedDuration::from_mins(2);
/// Below so many messages the comparison says nothing.
const CLOCK_NEEDS: usize = 5;

/// What the price stream brings. It has a lock of its own that is held for a moment only, because the stream must never
/// wait.
#[derive(Debug, Default)]
pub(super) struct Prices {
    /// Set while the stream is open and the broker confirmed it.
    pub connected_since: Option<Timestamp>,
    pub by_instrument: HashMap<InstrumentRef, Price>,
    pub newest_at: Option<Timestamp>,
    pub is_new: bool,
    /// Exchange time minus the time of this PC in milliseconds, for the newest messages.
    clock: VecDeque<(Timestamp, i64)>,
}

impl Prices {
    pub fn take(&mut self, touchline: Touchline, now: Timestamp, is_market_open: bool) {
        if let Some(updated_at) = touchline.updated_at.filter(|_| is_market_open) {
            self.clock.push_back((now, updated_at.duration_since(now).as_millis().try_into().unwrap_or(i64::MIN)));
            while self.clock.front().is_some_and(|(at, _)| now.duration_since(*at) > CLOCK_LOOKS_BACK) {
                self.clock.pop_front();
            }
        }
        self.newest_at = Some(now);
        self.is_new = true;
        self.by_instrument.insert(touchline.instrument, Price { touchline, received_at: now });
    }

    /// How far the clock of this PC is behind the exchange, in milliseconds; below zero it is ahead. The message that
    /// came fastest tells best, as every message needs some time on its way.
    pub fn clock_behind(&self) -> Option<i64> {
        let newest = self.clock.iter().map(|(_, behind)| *behind).max()?;
        (self.clock.len() >= CLOCK_NEEDS).then_some(newest)
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_millisecond(1_798_430_000_000 + ms).unwrap()
    }

    fn touchline(updated_at: Timestamp) -> Touchline {
        Touchline {
            instrument: InstrumentRef { segment: Segment::NseFo, instrument_id: 40123 },
            last_price: Decimal::ONE,
            last_traded_at: None,
            updated_at: Some(updated_at),
            close: None,
            bid: None,
            ask: None,
        }
    }

    #[test]
    fn the_fastest_message_tells_how_far_the_clock_of_this_pc_is_behind() {
        let mut prices = Prices::default();
        for (n, on_its_way) in [900, 300, 400, 700].into_iter().enumerate() {
            let sent = at(1000 * i64::try_from(n).unwrap());
            // This PC is 2 seconds behind, so a message seems to come from the future.
            prices.take(touchline(sent), sent - SignedDuration::from_millis(2000 - on_its_way), true);
        }
        assert_eq!(prices.clock_behind(), None, "four messages say too little");
        prices.take(touchline(at(5000)), at(9000), true);
        assert_eq!(prices.clock_behind(), Some(1700));
        prices.take(touchline(at(5000)), at(9100), false);
        assert_eq!(prices.clock.len(), 5, "outside market hours the time of a price is no clock");
    }
}
