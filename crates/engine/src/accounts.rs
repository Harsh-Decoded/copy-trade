//! The client accounts and the XTS log ins they trade through (brief of part 4; the rule numbers in this module are its
//! numbers). [`sessions`] keeps the log ins open and reads the funds, [`view`] says what the page shows, and the
//! commands here set everything up. Nothing here sends, changes or cancels an order.

pub(crate) mod for_master;
pub mod forms;
pub(crate) mod keys;
pub mod list;
mod list_file;
pub(crate) mod ordering;
pub(crate) mod reading;
pub(crate) mod sessions;
mod state;
pub(crate) mod store;
pub mod view;

use std::collections::BTreeMap;
use std::sync::Arc;

use domain::accounts::{Account, Funds};
use domain::mirroring::ClientSettings;
use domain::rights::Permission;
use domain::trading_days::TradingDays;
use rustls::ClientConfig;
use serde::Serialize;
use sqlx::PgConnection;
use tokio::sync::{Mutex, Notify, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use self::forms::{CheckedLogIn, ClientDraft, LogInDraft};
use self::keys::Keys;
use self::sessions::{NotOpened, broker_words, no_such_log_in};
use self::state::{LogIn, SavedClient, SavedLogIn, State, TestedLogIn};
pub(crate) use self::state::{Out, Trouble};
use self::view::{AccountsView, allowed_words, size_words};
use crate::access::{Person, SessionId};
use crate::actions::{self, Action, ActionCode};
use crate::brokers::xts::interactive::{InteractiveClient, KeyKind};
use crate::brokers::xts::rest::XtsError;
use crate::command::{Commands, Fields, same_version, wrong_field};
use crate::events::EngineEvent;
use crate::platform::config::Secret;
use crate::platform::keystore::{KeyStore, KeyStoreError};
use crate::problem::Problem;
use crate::support::hidden::{Hidden, StandIn};
use crate::{master, mirroring};

/// What the task and the commands share.
#[derive(Debug)]
struct Shared {
    commands: Commands,
    days: TradingDays,
    keys: KeyStore,
    tls: Arc<ClientConfig>,
    state: Mutex<State>,
    wake: Notify,
}

impl Shared {
    fn changed(&self) {
        self.commands.bus.publish(EngineEvent::AccountsChanged);
    }
}

/// The log ins and clients. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct Accounts {
    shared: Arc<Shared>,
}

/// A client as mirroring sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MirrorClient {
    pub id: i64,
    pub name: String,
    pub account: Account,
    pub master_id: Option<i64>,
    pub settings: ClientSettings,
}

/// Which client, for the parts that keep something of their own about each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClientName {
    pub id: i64,
    pub name: String,
    pub account: Account,
}

impl ClientName {
    /// Such as "TC0101", or "PRO of the dealer".
    pub fn account_words(&self) -> String {
        view::account_words(&self.account)
    }
}

/// Such as "Kiran Rao (TC0101)".
impl std::fmt::Display for ClientName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.account)
    }
}

/// What a test of a log in found out. The page writes the sentences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum LogInTest {
    Works {
        /// Sent back with Save, or with Cancel to log the test out.
        id: Uuid,
        user_id: String,
        kind: KeyKind,
        codes: usize,
        /// Such as "NSE F&O, BSE F&O".
        allowed: String,
    },
    Refused {
        words: String,
    },
    NoAnswer {
        words: String,
    },
}

/// What a test of a client found out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientTest {
    pub account: String,
    /// Rupees; None when the broker names the code but its funds cannot be read.
    pub available: Option<String>,
    pub funds_problem: Option<String>,
}

pub(crate) fn key_store_problem(error: &KeyStoreError) -> Problem {
    let trace_id = Uuid::new_v4();
    tracing::error!(event = "key_store.failed", trace_id = %trace_id.simple(), error = %error, "The key store could not be used");
    Problem::new(503, "key_store.failed", format!("Nothing was changed: {error}."), trace_id)
}

pub(crate) fn no_such_client() -> Problem {
    Problem::new(404, "client.unknown", "This client is not there any more.", Uuid::new_v4())
}

fn visible_log_in(saved: &SavedLogIn) -> serde_json::Value {
    serde_json::json!({
        "name": saved.name,
        "server": saved.server.to_string(),
        "api_version": saved.api_version.as_ref().map(ToString::to_string),
        "user_id": saved.user_id,
    })
}

/// The names of the log ins and masters, by their numbers.
struct Names {
    log_ins: BTreeMap<i64, String>,
    masters: BTreeMap<i64, String>,
}

impl Names {
    fn log_in(&self, id: i64) -> &str {
        self.log_ins.get(&id).map_or("", String::as_str)
    }

    fn master(&self, id: Option<i64>) -> Option<&str> {
        self.masters.get(&id?).map(String::as_str)
    }
}

fn visible_client(client: &SavedClient, names: &Names) -> serde_json::Value {
    let settings = &client.settings;
    serde_json::json!({
        "name": client.name,
        "account": client.account.to_string(),
        "log_in": names.log_in(client.log_in_id),
        "master": names.master(client.master_id),
        "mirror": if settings.is_on { "on" } else { "off" },
        "size": size_words(settings.size),
        "rounding": match settings.rounding {
            domain::mirroring::Rounding::Down => "down",
            domain::mirroring::Rounding::Nearest => "to the nearest lot",
        },
        "at_least_one_lot": settings.at_least_one_lot,
        "largest_position": settings.largest_position,
        "largest_order": settings.largest_order,
        "segments": settings.segments.iter().map(|segment| segment.words()).collect::<Vec<_>>(),
        "products": settings.products.iter().map(|product| product.words()).collect::<Vec<_>>(),
        "trade_as": settings.other_product.map_or("the same product", domain::mirroring::Product::words),
        "low_funds": client.low_funds.to_string(),
    })
}

impl Accounts {
    pub(crate) async fn load(commands: Commands, keys: KeyStore, tls: Arc<ClientConfig>) -> Result<Self, sqlx::Error> {
        let mut state = State::default();
        for saved in store::log_ins(&commands.pool).await? {
            let id = saved.id;
            let kept = keys::load_session(&keys, &saved).await;
            let mut log_in = LogIn::new(saved, &tls).map_err(|e| sqlx::Error::Configuration(e.into()))?;
            match kept {
                // Rule 5: the session is checked with the first read of the funds.
                Ok(Some((session, since))) if log_in.saved.out.is_none() => {
                    log_in.opened(session, since);
                    log_in.last_answer = None;
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(event = "xts.session_unreadable", log_in_id = id, error = %e, "The kept session cannot be read; the app logs in again");
                }
            }
            state.log_ins.insert(id, log_in);
        }
        state.clients = store::clients(&commands.pool).await?.into_iter().map(|c| (c.id, c)).collect();
        let shared = Shared {
            commands,
            days: crate::calendar::trading_days(),
            keys,
            tls,
            state: Mutex::new(state),
            wake: Notify::new(),
        };
        Ok(Self { shared: Arc::new(shared) })
    }

    pub(crate) fn spawn(&self, stop: &watch::Sender<bool>) -> JoinHandle<()> {
        sessions::spawn(Arc::clone(&self.shared), stop.subscribe())
    }

    fn commands(&self) -> &Commands {
        &self.shared.commands
    }

    /// All clients, in the order in which they were added.
    pub(crate) async fn clients(&self) -> Vec<ClientName> {
        let state = self.shared.state.lock().await;
        let named = |client: &SavedClient| ClientName {
            id: client.id,
            name: client.name.clone(),
            account: client.account.clone(),
        };
        state.clients.values().map(named).collect()
    }

    /// The names, codes, servers and keys that must not leave this PC (part 9, rule 41).
    pub(crate) async fn tell_hidden(&self, hidden: &mut Hidden) -> Result<(), KeyStoreError> {
        let log_ins: Vec<SavedLogIn> = {
            let state = self.shared.state.lock().await;
            for client in state.clients.values() {
                hidden.name(&client.name, StandIn::Client(client.id));
                if let Some(code) = client.account.code() {
                    hidden.code(code, StandIn::Client(client.id));
                }
            }
            for open in state.log_ins.values().filter_map(|log_in| log_in.open.as_ref()) {
                hidden.secret(&open.session.token);
                hidden.server(&open.session.api.to_string());
            }
            for test in state.tests.values() {
                hidden.secret(&test.keys.key);
                hidden.secret(&test.keys.secret);
                hidden.secret(&test.login.token);
                hidden.server(&test.server.to_string());
                hidden.server(&test.api.to_string());
            }
            state.log_ins.values().map(|log_in| log_in.saved.clone()).collect()
        };
        for log_in in &log_ins {
            hidden.name(&log_in.name, StandIn::LogIn(log_in.id));
            hidden.code(&log_in.user_id, StandIn::LogIn(log_in.id));
            hidden.server(&log_in.server.to_string());
            keys::hide_log_in(&self.shared.keys, log_in.id, hidden).await?;
        }
        // Last, so that a code of a client here stands for that client.
        for code in log_ins.iter().flat_map(|log_in| &log_in.client_codes) {
            hidden.other_code(code);
        }
        Ok(())
    }

    pub async fn overview(&self, session: SessionId) -> Result<AccountsView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        Ok(self.view().await)
    }

    // --- Daily work ----------------------------------------------------------------------------------------------

    pub async fn log_in(&self, session: SessionId, id: i64) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, ActionCode::XtsLoggedIn).await?;
        sessions::log_in_once(&self.shared, id, Some(&person)).await
    }

    pub async fn log_out(&self, session: SessionId, id: i64) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, ActionCode::XtsLoggedOut).await?;
        sessions::log_out(&self.shared, id, &person).await
    }

    /// Logs in every log in that is out, at the same time. The first problem is told after all have tried.
    pub async fn log_in_all(&self, session: SessionId) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, ActionCode::XtsLoggedIn).await?;
        let ids = self.ids().await;
        let tries = ids.iter().map(|id| sessions::log_in_once(&self.shared, *id, Some(&person)));
        futures_util::future::join_all(tries).await.into_iter().collect()
    }

    pub async fn log_out_all(&self, session: SessionId) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, ActionCode::XtsLoggedOut).await?;
        let ids = self.ids().await;
        let tries = ids.iter().map(|id| sessions::log_out(&self.shared, *id, &person));
        futures_util::future::join_all(tries).await.into_iter().collect()
    }

    async fn ids(&self) -> Vec<i64> {
        self.shared.state.lock().await.log_ins.keys().copied().collect()
    }

    // --- Log ins -------------------------------------------------------------------------------------------------

    /// Logs in for real with the typed key and sends no order (rule 3).
    pub async fn test_log_in(&self, session: SessionId, draft: &LogInDraft) -> Result<LogInTest, Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::XtsLogInTested).await?;
        let checked = self.check_log_in(draft).await?;
        let keys = self.keys_of(draft).await?;
        self.used_once(draft.id, &keys).await?;
        let broker = self.broker(&checked)?;
        // The test ends the session that a saved log in has with the same key, so it waits its turn.
        let own = match draft.id {
            Some(id) if self.saved_keys(id).await?.as_ref() == Some(&keys) => Some(id),
            _ => None,
        };
        let turn = match own {
            Some(id) => self.shared.state.lock().await.log_ins.get(&id).map(|log_in| Arc::clone(&log_in.turn)),
            None => None,
        };
        let _turn = match &turn {
            Some(turn) => Some(turn.lock().await),
            None => None,
        };
        let opened = sessions::open(&broker, checked.api_version.as_ref(), &keys).await;
        let (now, trace_id) = (self.commands().clock.now(), Uuid::new_v4());
        // The record names what was typed also when it is never saved: a problem file must hide that too.
        let typed = |user_id: Option<&str>| serde_json::json!({ "name": checked.name, "server": checked.server.to_string(), "user_id": user_id });
        let tested = |details, user_id| {
            let action = Action::done(now, (&person).into(), ActionCode::XtsLogInTested, details, trace_id);
            action.values(None, Some(typed(user_id)))
        };
        let (login, api) = match opened {
            Ok(opened) => opened,
            Err(NotOpened { is_refused, words }) => {
                let reason = if is_refused { "refused_by_broker" } else { "no_answer" };
                self.commands().save_alone(&tested(format!("{}: {words}", checked.name), None).refused(reason)).await?;
                return Ok(if is_refused { LogInTest::Refused { words } } else { LogInTest::NoAnswer { words } });
            }
        };
        let kind = match login.kind {
            KeyKind::Dealer => format!("dealer log in {}", login.user_id),
            KeyKind::Investor => format!("log in {} of one client", login.user_id),
        };
        let action = tested(format!("{}: {kind}", checked.name), Some(login.user_id.as_str()));
        let recorded = self.commands().save_alone(&action).await;
        let test = TestedLogIn {
            server: checked.server,
            api_version: checked.api_version,
            keys,
            login: login.clone(),
            api,
            at: now,
            own,
            is_live: false,
        };
        if let Err(problem) = recorded {
            sessions::close(&broker, &test.session()).await;
            return Err(problem);
        }
        let id = Uuid::new_v4();
        let mut test = test;
        if let Some(own) = own {
            test.is_live = self.take_over(own, &test).await;
        }
        let mut state = self.shared.state.lock().await;
        // An earlier test with the same key has just been ended by this one.
        state.tests.retain(|_, earlier| earlier.keys != test.keys);
        state.tests.insert(id, test);
        Ok(LogInTest::Works {
            id,
            user_id: login.user_id,
            kind: login.kind,
            codes: login.client_codes.len(),
            allowed: allowed_words(&login.segments),
        })
    }

    /// A tested session of a saved key becomes the session of that log in, as the test ended the one before. False when
    /// it was tested on another server: then it waits for Save.
    async fn take_over(&self, id: i64, test: &TestedLogIn) -> bool {
        let (session, at) = (test.session(), test.at);
        let mut state = self.shared.state.lock().await;
        let Some(log_in) = state.log_ins.get_mut(&id) else { return false };
        let is_same_server = log_in.saved.server == test.server;
        let saved = log_in.saved.clone();
        if is_same_server {
            log_in.opened(session.clone(), at);
        } else {
            log_in.open = None;
        }
        drop(state);
        if is_same_server {
            let saved = sessions::with_answer(saved, &test.login);
            keys::keep_session(&self.shared.keys, &saved, &session, at).await;
            let written = async { store::save_answer(&mut *self.commands().pool.acquire().await?, &saved).await };
            if let Err(e) = written.await {
                tracing::warn!(event = "xts.answer_not_saved", log_in_id = id, error = %e, "The answer of a test could not be saved");
            }
        } else {
            keys::forget_session(&self.shared.keys, id).await;
        }
        self.shared.changed();
        is_same_server
    }

    /// The form was closed without Save: the test's session ends.
    pub async fn cancel_test(&self, session: SessionId, id: Uuid) -> Result<(), Problem> {
        self.commands().access.allow(session, Permission::ChangeSettings)?;
        let tested = self.shared.state.lock().await.tests.remove(&id);
        if let Some(tested) = tested {
            sessions::close_test(&self.shared, tested).await;
        }
        Ok(())
    }

    /// Saves a log in (rule 3: only after a test that worked, unless only the name changed).
    pub async fn save_log_in(&self, session: SessionId, draft: &LogInDraft, test: Option<Uuid>) -> Result<(), Problem> {
        let code = if draft.id.is_some() { ActionCode::XtsLogInChanged } else { ActionCode::XtsLogInAdded };
        let person = self.commands().gate(session, Permission::ChangeSettings, code).await?;
        let checked = self.check_log_in(draft).await?;
        let keys = self.keys_of(draft).await?;
        let mut state = self.shared.state.lock().await;
        let before = match draft.id {
            Some(id) => Some(state.log_ins.get(&id).ok_or_else(no_such_log_in)?.saved.clone()),
            None => None,
        };
        same_version(before.as_ref().map(|before| before.version), draft.version)?;
        let is_same = draft.key.trim().is_empty()
            && before.as_ref().is_some_and(|b| b.server == checked.server && b.api_version == checked.api_version);
        let tested = test.and_then(|id| state.tests.get(&id)).filter(|tested| {
            tested.server == checked.server && tested.api_version == checked.api_version && tested.keys == keys
        });
        let tested = tested.cloned();
        if tested.is_none() && !is_same {
            let words = "Press Test first: a log in is saved only after a test that worked.";
            return Err(Problem::new(422, "log_in.not_tested", words, Uuid::new_v4()));
        }
        let mut saved = SavedLogIn {
            id: 0,
            name: checked.name,
            server: checked.server,
            api_version: checked.api_version,
            user_id: String::new(),
            kind: KeyKind::Dealer,
            client_codes: Vec::new(),
            segments: Vec::new(),
            out: None,
            counts_lots_since: None,
            version: 1,
        };
        if let Some(before) = &before {
            let is_same_server = before.server == saved.server;
            saved = SavedLogIn {
                name: saved.name,
                server: saved.server,
                api_version: saved.api_version,
                version: before.version + 1,
                counts_lots_since: before.counts_lots_since.filter(|_| is_same_server),
                ..before.clone()
            };
        }
        if let Some(tested) = &tested {
            saved = sessions::with_answer(saved, &tested.login);
            belong_to(&state, &saved)?;
            self.still_has_masters(&saved).await?;
        }
        let (now, trace_id) = (self.commands().clock.now(), Uuid::new_v4());
        let is_new_key = !draft.key.trim().is_empty();
        let mut after = visible_log_in(&saved);
        if is_new_key {
            after["key"] = "a new one, in the key store".into();
        }
        let action = Action::done(now, (&person).into(), code, saved.words(), trace_id)
            .values(before.as_ref().map(visible_log_in), Some(after));
        // Also when only the server changed: the key store says for which server a key is.
        saved.id = self.write_log_in(&saved, tested.is_some().then_some(&keys), &person, &action).await?;
        let id = saved.id;
        let mut log_in = match state.log_ins.remove(&id) {
            Some(log_in) if log_in.saved.server == saved.server => LogIn { saved, ..log_in },
            _ => LogIn::new(saved, &self.shared.tls).map_err(|e| broker_problem(&e))?,
        };
        let mut replaced = None;
        // The session of a live test is already in use.
        if let Some(tested) = tested.as_ref().filter(|tested| !tested.is_live) {
            replaced = log_in.open.take();
            log_in.opened(tested.session(), tested.at);
        }
        let broker = log_in.broker.clone();
        let (saved, open) = (log_in.saved.clone(), log_in.open.clone());
        state.log_ins.insert(id, log_in);
        if let Some(test) = test {
            state.tests.remove(&test);
        }
        if tested.is_some() {
            // Another key, or another server: what was asked before says nothing about it.
            state.tested_accounts.retain(|(log_in, _), _| *log_in != id);
        }
        drop(state);
        if tested.is_some()
            && let Some(open) = open
        {
            keys::keep_session(&self.shared.keys, &saved, &open.session, open.since).await;
        }
        self.saved();
        if let Some(replaced) = replaced
            && before.is_some_and(|before| before.server == *broker.server())
        {
            // The session of the key that was used before.
            sessions::close(&broker, &replaced.session).await;
        }
        Ok(())
    }

    /// The database, the record and the key store together: the change stands only when all three have it.
    async fn write_log_in(
        &self,
        saved: &SavedLogIn,
        keys: Option<&Keys>,
        person: &Person,
        action: &Action,
    ) -> Result<i64, Problem> {
        let database = |e: sqlx::Error| self.commands().database_problem(&e);
        let mut tx = self.commands().pool.begin().await.map_err(database)?;
        let id = if saved.id == 0 {
            store::add_log_in(&mut tx, saved, &person.user_id, action.at).await.map_err(database)?
        } else {
            store::change_log_in(&mut tx, saved, &person.user_id, action.at).await.map_err(database)?;
            saved.id
        };
        actions::save(&mut tx, action).await.map_err(database)?;
        let new = keys.map(|keys| (keys, saved.owner()));
        keys::save_with_commit(&self.shared.keys, &keys::keys_entry(id), new, tx)
            .await
            .map_err(|e| e.into_problem(self.commands()))?;
        Ok(id)
    }

    /// Rule 16: only when no client uses it. The earlier records stay.
    pub async fn delete_log_in(&self, session: SessionId, id: i64, version: i64) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::XtsLogInDeleted).await?;
        let mut state = self.shared.state.lock().await;
        let log_in = state.log_ins.get(&id).ok_or_else(no_such_log_in)?;
        same_version(Some(log_in.saved.version), Some(version))?;
        let clients = state.clients_of(id).count();
        if clients > 0 {
            let who = if clients == 1 { "1 client uses".to_owned() } else { format!("{clients} clients use") };
            let words = format!("{who} this log in. Give them another log in or delete them first.");
            return Err(Problem::new(409, "log_in.in_use", words, Uuid::new_v4()));
        }
        self.reads_no_master(id).await?;
        let code = ActionCode::XtsLogInDeleted;
        let action =
            Action::done(self.commands().clock.now(), (&person).into(), code, log_in.saved.words(), Uuid::new_v4())
                .values(Some(visible_log_in(&log_in.saved)), None);
        let written = async {
            let mut tx = self.commands().pool.begin().await?;
            store::delete_log_in(&mut tx, id).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        written.await.map_err(|e| self.commands().database_problem(&e))?;
        let removed = state.log_ins.remove(&id);
        drop(state);
        keys::forget_log_in(&self.shared.keys, id).await;
        self.saved();
        if let Some(LogIn { broker, open: Some(open), .. }) = removed {
            sessions::close(&broker, &open.session).await;
        }
        Ok(())
    }

    async fn check_log_in(&self, draft: &LogInDraft) -> Result<CheckedLogIn, Problem> {
        let mut fields = Fields::default();
        let state = self.shared.state.lock().await;
        let typed = draft.name.trim().to_lowercase();
        let others = state.log_ins.values().filter(|log_in| Some(log_in.saved.id) != draft.id);
        if others.into_iter().any(|log_in| log_in.saved.name.to_lowercase() == typed) {
            fields.wrong("name", "Another log in has this name.");
        }
        draft.check(fields)
    }

    async fn saved_keys(&self, id: i64) -> Result<Option<Keys>, Problem> {
        let Some(owner) = self.shared.state.lock().await.log_ins.get(&id).map(|log_in| log_in.saved.owner()) else {
            return Ok(None);
        };
        keys::load_keys(&self.shared.keys, &keys::keys_entry(id), &owner).await.map_err(|e| key_store_problem(&e))
    }

    /// The typed key, or the saved one when none was typed.
    async fn keys_of(&self, draft: &LogInDraft) -> Result<Keys, Problem> {
        if let Some(id) = draft.id.filter(|_| draft.key.trim().is_empty()) {
            let words = "The saved key is not in the key store of the main PC. Type it again.";
            return self.saved_keys(id).await?.ok_or_else(|| wrong_field("key", words));
        }
        Ok(Keys { key: Secret::new(draft.key.trim()), secret: Secret::new(draft.secret.trim()) })
    }

    /// Two log ins with one key would log each other out.
    async fn used_once(&self, id: Option<i64>, keys: &Keys) -> Result<(), Problem> {
        let others: Vec<(i64, String)> = {
            let state = self.shared.state.lock().await;
            let others = state.log_ins.values().filter(|log_in| Some(log_in.saved.id) != id);
            others.map(|log_in| (log_in.saved.id, log_in.saved.name.clone())).collect()
        };
        for (other, name) in others {
            if self.saved_keys(other).await?.is_some_and(|saved| saved.key.expose() == keys.key.expose()) {
                return Err(wrong_field("key", format!("“{name}” already uses this key.")));
            }
        }
        Ok(())
    }

    fn broker(&self, checked: &CheckedLogIn) -> Result<InteractiveClient, Problem> {
        InteractiveClient::new(checked.server.clone(), &self.shared.tls).map_err(|e| broker_problem(&e))
    }

    fn saved(&self) {
        self.shared.changed();
        self.commands().bus.publish(EngineEvent::ActionsChanged);
        self.shared.wake.notify_one();
    }

    // --- Clients -------------------------------------------------------------------------------------------------

    /// Asks the broker whether the account belongs to the log in (rule 12). Sends no order.
    pub async fn test_client(&self, session: SessionId, draft: &ClientDraft) -> Result<ClientTest, Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::ClientTested).await?;
        self.ask_broker(&person, &draft.check(false)?).await
    }

    /// The test itself, for the form of one client and for each new row of a client list.
    async fn ask_broker(&self, person: &Person, client: &SavedClient) -> Result<ClientTest, Problem> {
        let (broker, open, saved) = {
            let state = self.shared.state.lock().await;
            may_be_client(&state, client)?;
            let log_in = state.log_ins.get(&client.log_in_id).ok_or_else(no_such_log_in)?;
            let Some(open) = log_in.open.clone() else {
                let words = format!("“{}” is not logged in. Log it in first.", log_in.saved.name);
                return Err(wrong_field("log_in_id", words));
            };
            (log_in.broker.clone(), open, log_in.saved.clone())
        };
        self.not_the_master(&mut *self.acquire().await?, &client.account).await?;
        let belongs = belongs(&saved, &client.account)?;
        let answer = broker.balance(&open.session, saved.named(&client.account)).await;
        let (now, trace_id) = (self.commands().clock.now(), Uuid::new_v4());
        let tested = |details| {
            let typed = serde_json::json!({ "name": client.name, "account": client.account.to_string() });
            Action::done(now, person.into(), ActionCode::ClientTested, details, trace_id).values(None, Some(typed))
        };
        let result = match &answer {
            Ok(available) => Ok(Some(Funds { available: *available, at: now })),
            // The code is in the broker's list, so the account belongs to the log in even without its funds.
            Err(e @ (XtsError::Refused { .. } | XtsError::BadAnswer(_))) if belongs && !e.is_no_answer() => Ok(None),
            Err(e) => Err(broker_words(e)),
        };
        let funds = match result {
            Ok(funds) => funds,
            Err(words) => {
                let details = format!("{} on {}: {words}", client.words(), saved.words());
                self.commands().save_alone(&tested(details).refused("refused_by_broker")).await?;
                let field = if matches!(&answer, Err(e @ XtsError::Refused { .. }) if !e.is_no_answer()) {
                    "code"
                } else {
                    "log_in_id"
                };
                return Err(wrong_field(field, words));
            }
        };
        self.commands().save_alone(&tested(format!("{} belongs to {}", client.words(), saved.words()))).await?;
        let mut state = self.shared.state.lock().await;
        // Another key may have taken the place of the one that was asked.
        if state.log_ins.get(&client.log_in_id).is_some_and(|log_in| log_in.is_open(open.no)) {
            state.tested_accounts.insert((client.log_in_id, client.account.to_string()), funds);
        }
        Ok(ClientTest {
            account: client.account.to_string(),
            available: funds.map(|funds| format!("{:.2}", funds.available)),
            funds_problem: answer.err().map(|e| broker_words(&e)),
        })
    }

    /// Saves a client (rules 10 to 15). A new one starts switched off.
    pub async fn save_client(&self, session: SessionId, draft: &ClientDraft) -> Result<(), Problem> {
        let code = if draft.id.is_some() { ActionCode::ClientChanged } else { ActionCode::ClientAdded };
        let person = self.commands().gate(session, Permission::ChangeSettings, code).await?;
        let mut state = self.shared.state.lock().await;
        let before = match draft.id {
            Some(id) => Some(state.clients.get(&id).ok_or_else(no_such_client)?.clone()),
            None => None,
        };
        same_version(before.as_ref().map(|before| before.version), draft.version)?;
        let client = draft.check(before.as_ref().is_some_and(|before| before.settings.is_on))?;
        may_be_client(&state, &client)?;
        let tested = tested(&state, &client);
        let is_same_account =
            before.as_ref().is_some_and(|b| b.account == client.account && b.log_in_id == client.log_in_id);
        if let Some(before) = &before
            && (!is_same_account || before.master_id != client.master_id)
        {
            self.holds_nothing(before).await?;
        }
        if !is_same_account && tested.is_none() {
            let words = "Press Test first: a client is saved only after a test that worked.";
            return Err(Problem::new(422, "client.not_tested", words, Uuid::new_v4()));
        }
        let details = client.words();
        let client = self.write_client(&state, before, client, &person, code, details).await?;
        if !is_same_account {
            state.funds_refused.remove(&client.id);
            match tested.flatten() {
                Some(funds) => state.funds.insert(client.id, funds),
                None => state.funds.remove(&client.id),
            };
        }
        state.clients.insert(client.id, client);
        drop(state);
        self.saved();
        Ok(())
    }

    /// Switches the mirroring for a client on or off (rule 13).
    pub async fn switch_client(&self, session: SessionId, id: i64, on: bool) -> Result<(), Problem> {
        let code = if on { ActionCode::ClientOn } else { ActionCode::ClientOff };
        let person = self.commands().gate(session, Permission::ChangeSettings, code).await?;
        let mut state = self.shared.state.lock().await;
        let before = state.clients.get(&id).ok_or_else(no_such_client)?.clone();
        if before.settings.is_on == on {
            return Ok(());
        }
        let mut client = SavedClient { version: before.version + 1, ..before.clone() };
        client.settings.is_on = on;
        let details = client.words();
        let client = self.write_client(&state, Some(before), client, &person, code, details).await?;
        state.clients.insert(id, client);
        drop(state);
        self.saved();
        Ok(())
    }

    /// Rule 16. The earlier records stay, and nothing changes at the broker.
    pub async fn delete_client(&self, session: SessionId, id: i64, version: i64) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::ClientDeleted).await?;
        let mut state = self.shared.state.lock().await;
        let client = state.clients.get(&id).ok_or_else(no_such_client)?;
        same_version(Some(client.version), Some(version))?;
        self.holds_nothing(client).await?;
        let (now, code) = (self.commands().clock.now(), ActionCode::ClientDeleted);
        let names = self.names(&mut *self.acquire().await?, &state).await?;
        let action = Action::done(now, (&person).into(), code, client.words(), Uuid::new_v4())
            .values(Some(visible_client(client, &names)), None);
        let written = async {
            let mut tx = self.commands().pool.begin().await?;
            store::delete_client(&mut tx, id).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        written.await.map_err(|e| self.commands().database_problem(&e))?;
        state.clients.remove(&id);
        state.funds.remove(&id);
        state.funds_refused.remove(&id);
        drop(state);
        self.saved();
        Ok(())
    }

    async fn write_client(
        &self,
        state: &State,
        before: Option<SavedClient>,
        mut client: SavedClient,
        person: &Person,
        code: ActionCode,
        details: String,
    ) -> Result<SavedClient, Problem> {
        let now = self.commands().clock.now();
        let database = |e: sqlx::Error| self.commands().database_problem(&e);
        let mut tx = self.commands().pool.begin().await.map_err(database)?;
        store::lock_codes(&mut tx).await.map_err(database)?;
        self.not_the_master(&mut tx, &client.account).await?;
        let names = self.names(&mut tx, state).await?;
        if client.master_id.is_some() && names.master(client.master_id).is_none() {
            return Err(wrong_field("master_id", "This master is not there any more. Choose another one."));
        }
        let visible = |client: &SavedClient| visible_client(client, &names);
        let action = Action::done(now, person.into(), code, details, Uuid::new_v4())
            .values(before.as_ref().map(visible), Some(visible(&client)));
        client.id = store::save_client(&mut tx, &client, &person.user_id, now).await.map_err(database)?;
        actions::save(&mut tx, &action).await.map_err(database)?;
        tx.commit().await.map_err(database)?;
        Ok(client)
    }

    pub(crate) async fn view(&self) -> AccountsView {
        view::accounts(&*self.shared.state.lock().await, self.commands().clock.now(), &self.shared.days)
    }

    /// Every client, in the order they were added.
    pub(crate) async fn mirrored(&self) -> Vec<MirrorClient> {
        let state = self.shared.state.lock().await;
        let clients = state.clients.values().map(|client| MirrorClient {
            id: client.id,
            name: client.name.clone(),
            account: client.account.clone(),
            master_id: client.master_id,
            settings: client.settings.clone(),
        });
        clients.collect()
    }

    /// Rule 16: only while the client holds nothing from this app.
    async fn holds_nothing(&self, client: &SavedClient) -> Result<(), Problem> {
        let held = mirroring::store::is_held(&self.commands().pool, client.id).await;
        if held.map_err(|e| self.commands().database_problem(&e))? {
            let words = format!("{} still holds positions of this app. Close them first.", client.name);
            return Err(Problem::new(409, "client.holds_positions", words, Uuid::new_v4()));
        }
        Ok(())
    }

    async fn names(&self, conn: &mut PgConnection, state: &State) -> Result<Names, Problem> {
        let masters = master::store::masters(conn).await.map_err(|e| self.commands().database_problem(&e))?;
        Ok(Names {
            log_ins: state.log_ins.iter().map(|(id, log_in)| (*id, log_in.saved.name.clone())).collect(),
            masters: masters.into_iter().map(|master| (master.id, master.name)).collect(),
        })
    }

    async fn acquire(&self) -> Result<sqlx::pool::PoolConnection<sqlx::Postgres>, Problem> {
        self.commands().pool.acquire().await.map_err(|e| self.commands().database_problem(&e))
    }

    /// Rule 11: the trade files hold this app's own trades too, so a master that is a client would follow itself.
    async fn not_the_master(&self, conn: &mut PgConnection, account: &Account) -> Result<(), Problem> {
        if store::is_master(conn, account).await.map_err(|e| self.commands().database_problem(&e))? {
            return Err(wrong_field("code", "This is a master. It cannot be a client."));
        }
        Ok(())
    }
}

/// The funds that a test of this account found (None: they could not be read), as long as the log in still has it.
fn tested(state: &State, client: &SavedClient) -> Option<Option<Funds>> {
    belongs(&state.log_ins.get(&client.log_in_id)?.saved, &client.account).ok()?;
    state.tested_accounts.get(&(client.log_in_id, client.account.to_string())).copied()
}

fn broker_problem(error: &XtsError) -> Problem {
    Problem::new(422, "xts.not_usable", broker_words(error), Uuid::new_v4())
}

/// Rule 10: a client code once in the app, a dealer's own account once for each log in.
fn may_be_client(state: &State, client: &SavedClient) -> Result<(), Problem> {
    let same = state.clients.values().find(|other| {
        other.id != client.id
            && other.account == client.account
            && (client.account != Account::Pro || other.log_in_id == client.log_in_id)
    });
    match same {
        Some(other) => Err(wrong_field("code", format!("{} is already the client {}.", other.account, other.name))),
        None => Ok(()),
    }
}

/// Whether the broker named the account with the log in (rule 12). False means that only the funds can tell.
fn belongs(log_in: &SavedLogIn, account: &Account) -> Result<bool, Problem> {
    if *account == Account::Pro && log_in.kind == KeyKind::Investor {
        let words = format!("“{}” is the log in of one client. Only a dealer has a PRO account.", log_in.name);
        return Err(wrong_field("code", words));
    }
    match account.belongs_to(&log_in.client_codes) {
        Some(false) => {
            let words = format!("The broker does not name {account} with the log in “{}”.", log_in.name);
            Err(wrong_field("code", words))
        }
        Some(true) => Ok(true),
        None => Ok(false),
    }
}

/// Another key must still have every client that uses the log in.
fn belong_to(state: &State, log_in: &SavedLogIn) -> Result<(), Problem> {
    let lost: BTreeMap<_, _> = state
        .clients_of(log_in.id)
        .filter(|client| belongs(log_in, &client.account).is_err())
        .map(|client| (client.id, client.words()))
        .collect();
    let Some(first) = lost.values().next() else { return Ok(()) };
    let more = if lost.len() > 1 { format!(" and {} more", lost.len() - 1) } else { String::new() };
    Err(wrong_field("key", format!("{first}{more} does not belong to this key.")))
}
