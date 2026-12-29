//! What the pretend XTS knows: its keys, sessions, contracts, prices and streams, and what a test told it to do.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::dataset::Listed;
use crate::orders::Exchange;
use crate::portfolio::Portfolio;

/// A made-up key. It opens nothing but this pretend server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub key: &'static str,
    pub secret: &'static str,
    pub user_id: &'static str,
    pub is_dealer: bool,
    pub clients: &'static [&'static str],
}

/// A dealer's key with twelve clients and the dealer's own account.
pub const DEALER: Key = Key {
    key: "pretend-dealer-key",
    secret: "pretend-dealer-secret",
    user_id: "DEALTEST",
    is_dealer: true,
    clients: &[
        "TC0101", "TC0102", "TC0103", "TC0104", "TC0105", "TC0106", "TC0107", "TC0108", "TC0109", "TC0110", "TC0111",
        "TC0112",
    ],
};
/// The key of one client.
pub const ONE_CLIENT: Key = Key {
    key: "pretend-client-key",
    secret: "pretend-client-secret",
    user_id: "TC0201",
    is_dealer: false,
    clients: &["TC0201"],
};
/// The Market Data key.
pub const MARKET_DATA: Key = Key {
    key: "pretend-prices-key",
    secret: "pretend-prices-secret",
    user_id: "PRICETEST",
    is_dealer: false,
    clients: &[],
};
pub(crate) const INTERACTIVE_KEYS: [Key; 2] = [DEALER, ONE_CLIENT];

/// The version the host lookup takes; another one is refused, as brokers do.
pub const API_VERSION: &str = "interactive_1.0.1";

/// The calls, for making one go wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Call {
    HostLookup,
    LogIn,
    LogOut,
    Funds,
    Trades,
    Positions,
    OrderBook,
    Place,
    Change,
    Cancel,
    PricesLogIn,
    PricesLogOut,
    ContractList,
    Subscribe,
}

/// How the next answer to a call goes wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// This HTTP status with an error body.
    Status(u16),
    /// Wait this long, then answer as usual.
    Delay(Duration),
    /// The session is no longer valid.
    SessionEnded,
    /// HTTP 400 with these words.
    Refused(&'static str),
    /// The request came too soon after the one before it, in the words of a broker's gateway.
    TooSoon,
}

/// What the pretend server has seen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub log_ins: u32,
    pub refused_log_ins: u32,
    pub log_outs: u32,
    /// The client each funds read named.
    pub funds_reads: Vec<Option<String>>,
    /// The client each read of a trade book named.
    pub trades_reads: Vec<Option<String>>,
    /// The client each read of the positions named.
    pub positions_reads: Vec<Option<String>>,
    /// The client each read of an order book named.
    pub order_book_reads: Vec<Option<String>>,
    /// Order calls that the server took in, as "place", "change" or "cancel".
    pub order_calls: Vec<&'static str>,
    /// Order calls that came too fast.
    pub too_fast: u32,
    pub prices_log_ins: u32,
    pub prices_log_outs: u32,
    /// The segments each contract list request named.
    pub lists: Vec<Vec<String>>,
    /// How many instruments each subscription request held that was taken.
    pub subscriptions: Vec<usize>,
    pub followed: BTreeSet<(u16, u64)>,
    pub streams: usize,
    /// Every call that is not one of the above. The app must make none.
    pub other_calls: Vec<String>,
}

#[derive(Debug)]
pub(crate) enum StreamCommand {
    Send(String),
    /// Send XTS's error event with the reason, then close.
    End(String),
    /// Drop the connection without a closing handshake.
    Drop,
}

pub(crate) struct World {
    /// The server's own address, for the host lookup's answer.
    pub base: String,
    /// The open session of each key.
    pub sessions: HashMap<&'static str, String>,
    pub unique_keys: BTreeSet<String>,
    issued: u64,
    /// Keys that the broker no longer takes.
    pub refused_keys: BTreeSet<&'static str>,
    pub is_list_of_clients_hidden: bool,
    /// Available funds by client, in rupees; others have the usual amount.
    pub funds: HashMap<String, String>,
    pub portfolio: Portfolio,
    pub exchange: Exchange,
    /// Lists of accounts are given to a dealer's key only on the dealers' path.
    pub has_dealers_paths: bool,
    pub contracts: Vec<Listed>,
    pub prices: HashMap<(u16, u64), i64>,
    /// Segments whose lines are left out of the contract list.
    pub missing_segments: BTreeSet<String>,
    pub limit: usize,
    pub offers_log_out: bool,
    pub last_subscription: Option<Timestamp>,
    pub failures: HashMap<Call, VecDeque<Failure>>,
    pub is_away: bool,
    pub is_muted: bool,
    pub streams: BTreeMap<u64, mpsc::UnboundedSender<StreamCommand>>,
    streams_opened: u64,
    pub heartbeat: (u64, u64),
    pub stats: Stats,
    pub time: Arc<dyn Fn() -> Timestamp + Send + Sync>,
    pub sequence: u64,
}

pub(crate) type Shared = Arc<Mutex<World>>;

pub(crate) fn lock(shared: &Shared) -> MutexGuard<'_, World> {
    shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl World {
    pub fn new(contracts: Vec<Listed>) -> Self {
        let mut world = Self {
            base: String::new(),
            sessions: HashMap::new(),
            unique_keys: BTreeSet::new(),
            issued: 0,
            refused_keys: BTreeSet::new(),
            is_list_of_clients_hidden: false,
            funds: HashMap::new(),
            portfolio: Portfolio::default(),
            exchange: Exchange::default(),
            has_dealers_paths: false,
            contracts: Vec::new(),
            prices: HashMap::new(),
            missing_segments: BTreeSet::new(),
            limit: 500,
            offers_log_out: false,
            last_subscription: None,
            failures: HashMap::new(),
            is_away: false,
            is_muted: false,
            streams: BTreeMap::new(),
            streams_opened: 0,
            heartbeat: (25_000, 60_000),
            stats: Stats::default(),
            time: Arc::new(Timestamp::now),
            sequence: 0,
        };
        world.set_contracts(contracts);
        world
    }

    pub fn set_contracts(&mut self, contracts: Vec<Listed>) {
        let same = |old: &Listed| contracts.iter().any(|new| new.number == old.number && new.line == old.line);
        let expired: Vec<u64> = self.contracts.iter().filter(|old| !same(old)).map(|old| old.number).collect();
        self.portfolio.forget(&expired);
        self.prices = contracts.iter().map(|one| ((one.segment, one.number), one.price_paise)).collect();
        self.contracts = contracts;
    }

    /// A new made-up token or unique key.
    pub fn issue(&mut self, what: &str) -> String {
        self.issued += 1;
        format!("pretend-{what}-{}", self.issued)
    }

    /// Opens a session for `key`. A key has one session, so the one before ends.
    pub fn open_session(&mut self, key: &Key) -> String {
        self.end_session(key);
        let token = self.issue("token");
        self.sessions.insert(key.key, token.clone());
        token
    }

    pub fn end_session(&mut self, key: &Key) {
        self.sessions.remove(key.key);
        if key.key == MARKET_DATA.key {
            self.stats.followed.clear();
            for (_, stream) in std::mem::take(&mut self.streams) {
                let _ = stream.send(StreamCommand::End("Session ended: logged in elsewhere".to_owned()));
            }
        }
    }

    /// The Interactive key whose session has this token.
    pub fn key_of(&self, token: Option<&str>) -> Option<Key> {
        let token = token?;
        INTERACTIVE_KEYS.into_iter().find(|key| self.sessions.get(key.key).map(String::as_str) == Some(token))
    }

    pub fn is_prices_token(&self, token: Option<&str>) -> bool {
        token.is_some() && self.sessions.get(MARKET_DATA.key).map(String::as_str) == token
    }

    pub fn next_stream_id(&mut self) -> u64 {
        self.streams_opened += 1;
        self.streams_opened
    }
}

/// What goes wrong with this call, if a test asked for it. Call it first in every answer.
pub(crate) async fn before(shared: &Shared, call: Call) -> Option<Response> {
    let failure = {
        let mut world = lock(shared);
        if world.is_away {
            return Some(StatusCode::SERVICE_UNAVAILABLE.into_response());
        }
        world.failures.get_mut(&call).and_then(VecDeque::pop_front)?
    };
    match failure {
        Failure::Delay(wait) => {
            tokio::time::sleep(wait).await;
            None
        }
        Failure::Status(status) => Some(error(status, "e-pretend-0001", "Pretend failure")),
        Failure::SessionEnded => Some(session_error()),
        Failure::Refused(words) => Some(error(400, "e-pretend-0400", words)),
        Failure::TooSoon => Some(too_soon()),
    }
}

pub(crate) fn token(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION).and_then(|value| value.to_str().ok())
}

fn answer(status: u16, body: &Value) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, [(header::CONTENT_TYPE, "application/json")], body.to_string()).into_response()
}

pub(crate) fn success(description: &str, result: Value) -> Response {
    answer(200, &json!({ "type": "success", "code": "s-pretend-0001", "description": description, "result": result }))
}

pub(crate) fn error(status: u16, code: &str, description: &str) -> Response {
    answer(status, &json!({ "type": "error", "code": code, "description": description }))
}

pub(crate) fn session_error() -> Response {
    error(400, "e-session-0002", "Invalid Token")
}

/// A refusal as a broker's gateway sends it, with the user in front of the words.
pub(crate) fn gateway_refusal(status: u16, code: &str, words: &str) -> Response {
    let refusal = json!({ "type": "error", "code": code, "description": format!("{} {words}", MARKET_DATA.user_id) });
    answer(status, &json!({ "err": true, "data": refusal }))
}

pub(crate) fn too_soon() -> Response {
    gateway_refusal(404, "e-apirl-0004", "have reached max limit for POST /instruments/subscription to call this api.")
}
