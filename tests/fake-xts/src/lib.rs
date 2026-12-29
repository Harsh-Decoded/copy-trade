//! A pretend XTS server for development and tests: the Interactive log in with made-up keys, the funds, the trades and
//! positions that a test gives the accounts, the contract list and the price stream, in the shapes of the XTS documents and with the limits and refusals that brokers add. Made-up
//! accounts, contracts and prices only. It takes orders and fills, refuses or loses them as a test says. Any other call is
//! refused and noted, so a test can check that the app made none.
//!
//! Tests start it on a free port and steer it through [`FakeXts`]; `just fake-xts` runs it for development. It listens
//! on this computer only and never connects anywhere.

mod dataset;
mod interactive;
mod market;
mod orders;
mod portfolio;
mod stream;
mod world;

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{Method, Uri};
use axum::response::Response;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

pub use dataset::{BSE_CASH, BSE_FO, Listed, NSE_CASH, NSE_FO, contracts_of, day_before, next};
pub use orders::{Filling, OrderState, PretendOrder};
pub use portfolio::Fill;
pub use world::{API_VERSION, Call, DEALER, Failure, Key, MARKET_DATA, ONE_CLIENT, Stats};

use world::{Shared, StreamCommand, World, lock};

/// A running pretend XTS. Dropping it stops the server and drops its streams.
pub struct FakeXts {
    address: SocketAddr,
    shared: Shared,
    tasks: Vec<JoinHandle<()>>,
}

impl fmt::Debug for FakeXts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeXts").field("address", &self.address).finish_non_exhaustive()
    }
}

impl FakeXts {
    /// Starts on a free port of this computer.
    pub async fn start(contracts: Vec<Listed>) -> io::Result<Self> {
        Self::start_on(0, contracts).await
    }

    pub async fn start_on(port: u16, contracts: Vec<Listed>) -> io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
        let address = listener.local_addr()?;
        let mut world = World::new(contracts);
        world.base = format!("http://{address}");
        let shared: Shared = Arc::new(Mutex::new(world));
        let app = interactive::routes().merge(market::routes()).fallback(other_call).with_state(Arc::clone(&shared));
        let server = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, app).await {
                tracing::warn!(%error, "The pretend XTS stopped");
            }
        });
        Ok(Self { address, shared, tasks: vec![server] })
    }

    /// The address to type into the app, such as `http://127.0.0.1:18080`.
    pub fn address(&self) -> String {
        format!("http://{}", self.address)
    }

    /// Moves the followed prices every `interval`.
    pub fn move_prices_every(&mut self, interval: Duration) {
        let shared = Arc::clone(&self.shared);
        self.tasks.push(tokio::spawn(async move {
            let mut ticks = tokio::time::interval(interval);
            loop {
                ticks.tick().await;
                lock(&shared).move_prices();
            }
        }));
    }

    /// Moves the followed prices once and sends them.
    pub fn move_prices(&self) {
        lock(&self.shared).move_prices();
    }

    /// Trades a contract at this price and sends it when it is followed.
    pub fn set_price(&self, segment: u16, number: u64, paise: i64) {
        lock(&self.shared).set_price((segment, number), paise);
    }

    pub fn stats(&self) -> Stats {
        lock(&self.shared).stats.clone()
    }

    /// Where the exchange times of the prices come from (the computer's clock unless set).
    pub fn set_time_source(&self, now: impl Fn() -> jiff::Timestamp + Send + Sync + 'static) {
        lock(&self.shared).time = Arc::new(now);
    }

    /// Another list, such as the next day's.
    pub fn set_contracts(&self, contracts: Vec<Listed>) {
        lock(&self.shared).set_contracts(contracts);
    }

    /// Leaves the lines of a segment such as "BSEFO" out of the list, or puts them back.
    pub fn set_segment_missing(&self, name: &str, is_missing: bool) {
        let mut world = lock(&self.shared);
        if is_missing {
            world.missing_segments.insert(name.to_owned());
        } else {
            world.missing_segments.remove(name);
        }
    }

    /// How many instruments the Market Data key may follow.
    pub fn set_limit(&self, limit: usize) {
        lock(&self.shared).limit = limit;
    }

    /// The available funds of an account, in rupees such as "8250.00".
    pub fn set_funds(&self, account: &str, rupees: &str) {
        lock(&self.shared).funds.insert(account.to_owned(), rupees.to_owned());
    }

    /// Another program trades in an account now: the execution stands in its trade book and its positions. Units above zero
    /// are bought. Gives the trade's number.
    pub fn fill(&self, account: &str, number: u64, product: &str, units: i64, price_paise: i64) -> String {
        let (account, product, tag) = (account.to_owned(), product.to_owned(), String::new());
        self.execute(Fill { account, number, product, units, price_paise, tag })
    }

    /// The same for an execution with a tag, such as one of this app's own orders.
    pub fn execute(&self, fill: Fill) -> String {
        lock(&self.shared).execute(None, fill)
    }

    /// The broker no longer lists a trade.
    pub fn take_back(&self, trade_id: &str) {
        lock(&self.shared).take_back(trade_id);
    }

    /// What an account holds now, whatever it traded before; later executions change it.
    pub fn set_position(&self, account: &str, number: u64, product: &str, units: i64, price_paise: i64) {
        lock(&self.shared).give((account, number, product), units, price_paise);
    }

    /// The orders it took, the oldest first.
    pub fn orders(&self) -> Vec<PretendOrder> {
        lock(&self.shared).exchange.orders.clone()
    }

    /// What happens to the orders that it takes from now on, and to those whose price is changed.
    pub fn set_filling(&self, filling: Filling) {
        lock(&self.shared).exchange.filling = filling;
    }

    /// The same for the orders of one account only.
    pub fn set_filling_of(&self, account: &str, filling: Filling) {
        lock(&self.shared).exchange.filling_of.insert(account.to_owned(), filling);
    }

    /// So many more units of an open order fill now.
    pub fn fill_order(&self, order_id: &str, units: i64) {
        lock(&self.shared).fill_order(order_id, units);
    }

    /// The broker takes the next order and refuses it a moment later with these words, as its order book shows.
    pub fn refuse_next_order(&self, words: &str) {
        lock(&self.shared).exchange.refusals.push_back(words.to_owned());
    }

    /// The next order is taken, but the answer never comes.
    pub fn lose_next_answer(&self) {
        lock(&self.shared).exchange.lost_answers += 1;
    }

    /// Says yes to a cancel and does nothing.
    pub fn ignore_cancels(&self, is_ignored: bool) {
        lock(&self.shared).exchange.ignores_cancels = is_ignored;
    }

    /// Counts the quantity of an order in units instead of lots.
    pub fn count_units(&self) {
        lock(&self.shared).exchange.counts_units = true;
    }

    /// Gives a dealer's key the lists of its accounts only on the dealers' paths, as some brokers do.
    pub fn use_dealers_paths(&self) {
        lock(&self.shared).has_dealers_paths = true;
    }

    /// The log in's answer names no client codes, as some dealers' keys do.
    pub fn hide_client_codes(&self) {
        lock(&self.shared).is_list_of_clients_hidden = true;
    }

    /// The broker no longer takes this key, or takes it again.
    pub fn set_refused(&self, key: &Key, is_refused: bool) {
        let mut world = lock(&self.shared);
        if is_refused {
            world.refused_keys.insert(key.key);
        } else {
            world.refused_keys.remove(key.key);
        }
    }

    /// Another program logs in with the key, which ends the app's session.
    pub fn take_key(&self, key: &Key) {
        lock(&self.shared).open_session(key);
    }

    /// Whether `key` has a session now.
    pub fn has_session(&self, key: &Key) -> bool {
        lock(&self.shared).sessions.contains_key(key.key)
    }

    /// Every call is answered with HTTP 503 and the streams are dropped, as when the server goes away.
    pub fn set_away(&self, is_away: bool) {
        lock(&self.shared).is_away = is_away;
        if is_away {
            self.drop_streams();
        }
    }

    /// The next `times` answers to `call` go wrong as `failure` says.
    pub fn fail_next(&self, call: Call, failure: Failure, times: usize) {
        lock(&self.shared).failures.entry(call).or_default().extend(std::iter::repeat_n(failure, times));
    }

    /// Drops every stream without a closing handshake, as when the network goes.
    pub fn drop_streams(&self) {
        let mut world = lock(&self.shared);
        for (_, stream) in std::mem::take(&mut world.streams) {
            let _ = stream.send(StreamCommand::Drop);
        }
        world.stats.streams = 0;
    }

    /// Stops sending prices and answering heartbeats, or starts again.
    pub fn set_muted(&self, is_muted: bool) {
        lock(&self.shared).is_muted = is_muted;
    }
}

impl Drop for FakeXts {
    fn drop(&mut self) {
        self.drop_streams();
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Everything the app must not call.
async fn other_call(State(shared): State<Shared>, method: Method, uri: Uri) -> Response {
    lock(&shared).stats.other_calls.push(format!("{method} {}", uri.path()));
    world::error(404, "e-pretend-0404", "The pretend XTS does not have this call")
}
