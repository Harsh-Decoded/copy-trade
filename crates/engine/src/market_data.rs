//! Live prices from XTS and the daily contract list (brief of part 4; the rule numbers in this module are its numbers).
//! [`connection`] keeps the price stream open, [`follower`] asks for the prices of the master's contracts, [`lists`]
//! loads the contracts once a day, and [`view`] says what the pages show.

mod connection;
mod follower;
mod known;
mod lists;
mod state;
mod store;
pub mod view;

use std::sync::Arc;

use domain::ist::ist_day;
use domain::master_file::TradedContract;
use domain::mirroring::Segment;
use domain::rights::Permission;
use domain::trading_days::TradingDays;
use rustls::ClientConfig;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use self::connection::{KEYS_ENTRY, close_session, refusal_words};
pub(crate) use self::known::{FeedFacts, KnownPrice};
use self::state::{Prices, SavedFeed, State, TestedFeed};
use self::view::{InstrumentsQuery, InstrumentsView, MarketDataView, Now};
use crate::access::SessionId;
use crate::accounts::forms::check_keys;
use crate::accounts::key_store_problem;
use crate::accounts::keys::{self, Keys};
use crate::actions::{self, Action, ActionCode};
use crate::brokers::ServerAddress;
use crate::brokers::xts::rest::XtsClient;
use crate::command::{Commands, Fields, same_version, wrong_field};
use crate::events::EngineEvent;
use crate::masters::Masters;
use crate::platform::config::Secret;
use crate::platform::keystore::{KeyStore, KeyStoreError};
use crate::problem::Problem;
use crate::support::hidden::{Hidden, StandIn};

/// What the tasks and the commands share.
#[derive(Debug)]
struct Shared {
    commands: Commands,
    days: TradingDays,
    keys: KeyStore,
    tls: Arc<ClientConfig>,
    masters: Masters,
    state: Mutex<State>,
    prices: std::sync::Mutex<Prices>,
    /// Contracts that clients hold, besides the ones of the masters.
    also_followed: std::sync::Mutex<Vec<TradedContract>>,
    /// Contracts that clients hold at the broker without the app: followed while there is room.
    followed_if_possible: std::sync::Mutex<Vec<TradedContract>>,
    /// Logging in and out take turns, so that a person and the app never do both at once.
    turn: Mutex<()>,
    lists_turn: Mutex<()>,
    wake: Notify,
    wake_follower: Notify,
}

impl Shared {
    fn changed(&self) {
        self.commands.bus.publish(EngineEvent::MarketDataChanged);
    }
}

/// Prices and contracts. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct MarketData {
    shared: Arc<Shared>,
}

/// The form of the Market Data log in. `Debug` would show the key, so it leaves everything out.
#[derive(Clone, Deserialize)]
pub struct FeedDraft {
    pub server: String,
    /// Empty keeps the saved key and secret.
    pub key: String,
    pub secret: String,
    /// The version the person saw; None when nothing was set up.
    pub version: Option<i64>,
}

impl std::fmt::Debug for FeedDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FeedDraft").finish_non_exhaustive()
    }
}

/// What a test found out. The page writes the sentences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum FeedTest {
    /// The id is sent back with Save, or with Cancel to log the test out.
    Works {
        id: Uuid,
        user_id: String,
    },
    Refused {
        words: String,
    },
    NoAnswer {
        words: String,
    },
}

fn not_set_up() -> Problem {
    Problem::new(404, "market_data.not_set_up", "Market Data is not set up.", Uuid::new_v4())
}

fn visible(feed: &SavedFeed) -> serde_json::Value {
    serde_json::json!({ "server": feed.server.to_string(), "user_id": feed.user_id })
}

impl MarketData {
    pub(crate) async fn load(
        commands: Commands,
        keys: KeyStore,
        tls: Arc<ClientConfig>,
        masters: Masters,
    ) -> Result<Self, sqlx::Error> {
        let state = State::new(store::feed(&commands.pool).await?);
        let shared = Shared {
            commands,
            days: crate::calendar::trading_days(),
            keys,
            tls,
            masters,
            state: Mutex::new(state),
            prices: std::sync::Mutex::default(),
            also_followed: std::sync::Mutex::default(),
            followed_if_possible: std::sync::Mutex::default(),
            turn: Mutex::new(()),
            lists_turn: Mutex::new(()),
            wake: Notify::new(),
            wake_follower: Notify::new(),
        };
        Ok(Self { shared: Arc::new(shared) })
    }

    pub(crate) fn spawn(&self, stop: &watch::Sender<bool>) -> [JoinHandle<()>; 3] {
        [
            connection::spawn(Arc::clone(&self.shared), stop.subscribe()),
            follower::spawn(Arc::clone(&self.shared), stop.subscribe()),
            lists::spawn(Arc::clone(&self.shared), stop.subscribe()),
        ]
    }

    fn commands(&self) -> &Commands {
        &self.shared.commands
    }

    // --- What the pages show -------------------------------------------------------------------------------------

    /// The user, server and keys that must not leave this PC (part 9, rule 41).
    pub(crate) async fn tell_hidden(&self, hidden: &mut Hidden) -> Result<(), KeyStoreError> {
        {
            let state = self.shared.state.lock().await;
            if let Some(feed) = &state.saved {
                hidden.code(&feed.user_id, StandIn::MarketDataUser);
                hidden.server(&feed.server.to_string());
            }
            if let Some(open) = &state.open {
                hidden.secret(&open.login.token);
            }
            for test in state.tests.values() {
                hidden.secret(&test.keys.key);
                hidden.secret(&test.keys.secret);
                hidden.secret(&test.login.token);
                hidden.server(&test.server.to_string());
            }
        }
        keys::hide_keys(&self.shared.keys, KEYS_ENTRY, hidden).await
    }

    pub async fn overview(&self, session: SessionId) -> Result<MarketDataView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        Ok(self.view().await)
    }

    pub(crate) async fn view(&self) -> MarketDataView {
        let holdings = self.shared.masters.holdings().await;
        let state = self.shared.state.lock().await;
        let now = Now { at: self.commands().clock.now(), days: &self.shared.days };
        view::market_data(&state, &self.shared.prices(), &holdings, &now)
    }

    pub async fn instruments(&self, session: SessionId, query: InstrumentsQuery) -> Result<InstrumentsView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        let holdings = self.shared.masters.holdings().await;
        let day = ist_day(self.commands().clock.now());
        let (list, loaded_at) = {
            let state = self.shared.state.lock().await;
            let loaded = state.lists.loaded.values().filter(|loaded| loaded.day == day);
            (state.lists.of(day).cloned(), loaded.map(|loaded| loaded.at).max())
        };
        let total = list.as_ref().map_or(0, |list| list.len());
        // The search goes through more than a hundred thousand contracts, so it has a thread of its own.
        let search = tokio::task::spawn_blocking(move || view::instruments(list.as_deref(), &holdings, &query));
        let (found, rows, not_listed) = search.await.map_err(|e| {
            let trace_id = Uuid::new_v4();
            tracing::error!(event = "contracts.search_failed", trace_id = %trace_id.simple(), error = %e, "A search ended early");
            Problem::new(500, "contracts.search_failed", "The contracts could not be searched.", trace_id)
        })?;
        Ok(InstrumentsView { day, loaded_at, total, found, rows, not_listed })
    }

    // --- Daily work ----------------------------------------------------------------------------------------------

    pub async fn log_in(&self, session: SessionId) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, ActionCode::MarketDataLoggedIn).await?;
        connection::log_in(&self.shared, Some(&person)).await
    }

    pub async fn log_out(&self, session: SessionId) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, ActionCode::MarketDataLoggedOut).await?;
        connection::log_out(&self.shared, &person).await
    }

    /// Loads what is missing now instead of at the next try.
    pub async fn load_lists(&self, session: SessionId) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, ActionCode::ContractsLoaded).await?;
        let day = ist_day(self.commands().clock.now());
        let missing = self.shared.state.lock().await.lists.missing(day);
        let segments = if missing.is_empty() { Segment::ALL.to_vec() } else { missing };
        lists::load(&self.shared, &segments, Some(&person)).await
    }

    // --- Settings ------------------------------------------------------------------------------------------------

    /// Logs in for real with the typed key (rule 3).
    pub async fn test(&self, session: SessionId, draft: &FeedDraft) -> Result<FeedTest, Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::MarketDataTested).await?;
        let (server, keys) = self.check(draft).await?;
        let is_own_key = self.saved_keys().await?.as_ref() == Some(&keys);
        let _turn = self.shared.turn.lock().await;
        if is_own_key {
            // The test ends the session of the saved key, so the stream stops first and is not counted as an end.
            self.shared.state.lock().await.open = None;
        }
        let client = XtsClient::new(server.clone(), Arc::clone(&self.shared.tls));
        let answer = match client {
            Ok(client) => client.login(&keys.key, &keys.secret).await,
            Err(e) => Err(e),
        };
        let (now, trace_id) = (self.commands().clock.now(), Uuid::new_v4());
        let tested = |details, user_id: Option<&str>| {
            let typed = serde_json::json!({ "server": server.to_string(), "user_id": user_id });
            let action = Action::done(now, (&person).into(), ActionCode::MarketDataTested, details, trace_id);
            action.values(None, Some(typed))
        };
        let login = match answer {
            Ok(login) => login,
            Err(e) => {
                let words = refusal_words(&e);
                let reason = if e.is_for_good() { "refused_by_broker" } else { "no_answer" };
                self.commands().save_alone(&tested(words.clone(), None).refused(reason)).await?;
                return Ok(if e.is_for_good() { FeedTest::Refused { words } } else { FeedTest::NoAnswer { words } });
            }
        };
        let action = tested(format!("User {}", login.user_id), Some(login.user_id.as_str()));
        if let Err(problem) = self.commands().save_alone(&action).await {
            close_session(&self.shared, &server, &login.token).await;
            return Err(problem);
        }
        let (id, user_id) = (Uuid::new_v4(), login.user_id.clone());
        let mut state = self.shared.state.lock().await;
        // An earlier test with the same key has just been ended by this one.
        state.tests.retain(|_, earlier| earlier.keys != keys);
        state.tests.insert(id, TestedFeed { server, keys, login, at: now, is_own_key });
        drop(state);
        self.shared.changed();
        Ok(FeedTest::Works { id, user_id })
    }

    /// The form was closed without Save: the test's session ends, and the app logs in again with the saved key.
    pub async fn cancel_test(&self, session: SessionId, id: Uuid) -> Result<(), Problem> {
        self.commands().access.allow(session, Permission::ChangeSettings)?;
        self.shared.cancel(id).await;
        Ok(())
    }

    /// Saves the log in after a test that worked and goes on with its session.
    pub async fn save(&self, session: SessionId, draft: &FeedDraft, test: Uuid) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::MarketDataChanged).await?;
        let (server, keys) = self.check(draft).await?;
        let _turn = self.shared.turn.lock().await;
        let mut state = self.shared.state.lock().await;
        let before = state.saved.clone();
        same_version(before.as_ref().map(|before| before.version), draft.version)?;
        let tested = state.tests.get(&test).filter(|tested| tested.server == server && tested.keys == keys).cloned();
        let Some(tested) = tested else {
            let words = "Press Test first: the log in is saved only after a test that worked.";
            return Err(Problem::new(422, "market_data.not_tested", words, Uuid::new_v4()));
        };
        let version = before.as_ref().map_or(1, |before| before.version + 1);
        let saved = SavedFeed { server, user_id: tested.login.user_id.clone(), out: None, version };
        let is_new_key = !draft.key.trim().is_empty();
        let mut after = visible(&saved);
        if is_new_key {
            after["key"] = "a new one, in the key store".into();
        }
        let (now, details) = (self.commands().clock.now(), format!("User {}", saved.user_id));
        let action = Action::done(now, (&person).into(), ActionCode::MarketDataChanged, details, Uuid::new_v4())
            .values(before.as_ref().map(visible), Some(after));
        let database = |e: sqlx::Error| self.commands().database_problem(&e);
        let mut tx = self.commands().pool.begin().await.map_err(database)?;
        store::save_feed(&mut tx, &saved, &person.user_id, now).await.map_err(database)?;
        actions::save(&mut tx, &action).await.map_err(database)?;
        // Also when only the server changed: the key store says for which server the key is.
        keys::save_with_commit(&self.shared.keys, KEYS_ENTRY, Some((&keys, saved.owner())), tx)
            .await
            .map_err(|e| e.into_problem(self.commands()))?;
        state.tests.remove(&test);
        let replaced = state.open.take();
        connection::take_over(&mut state, saved, &tested);
        drop(state);
        self.shared.prices().newest_at = None;
        self.shared.changed();
        self.commands().bus.publish(EngineEvent::ActionsChanged);
        self.shared.wake.notify_one();
        if let (Some(open), Some(before)) = (replaced, before) {
            // The session of the key that was used before.
            close_session(&self.shared, &before.server, &open.login.token).await;
        }
        Ok(())
    }

    async fn saved_keys(&self) -> Result<Option<Keys>, Problem> {
        let Some(owner) = self.shared.state.lock().await.saved.as_ref().map(SavedFeed::owner) else { return Ok(None) };
        keys::load_keys(&self.shared.keys, KEYS_ENTRY, &owner).await.map_err(|e| key_store_problem(&e))
    }

    /// The typed server and key, or the saved key when none was typed.
    async fn check(&self, draft: &FeedDraft) -> Result<(ServerAddress, Keys), Problem> {
        let mut fields = Fields::default();
        let server = fields.check("server", ServerAddress::parse(&draft.server));
        check_keys(&draft.key, &draft.secret, draft.version.is_none(), &mut fields);
        let Some(server) = server.filter(|_| fields.is_right()) else { return Err(fields.problem()) };
        if draft.key.trim().is_empty() {
            let words = "The saved key is not in the key store of the main PC. Type it again.";
            let keys = self.saved_keys().await?.ok_or_else(|| wrong_field("key", words))?;
            return Ok((server, keys));
        }
        Ok((server, Keys { key: Secret::new(draft.key.trim()), secret: Secret::new(draft.secret.trim()) }))
    }
}

impl Shared {
    async fn cancel(&self, id: Uuid) {
        let tested = self.state.lock().await.tests.remove(&id);
        if let Some(tested) = tested {
            close_session(self, &tested.server, &tested.login.token).await;
            self.wake.notify_one();
        }
    }
}
