//! The largest loss and the largest profit of each client's day (brief of part 7; the rule numbers in this module are its
//! numbers). [`Risk::look`] is given the results as they are known and stops a client at its limit; the commands here
//! set the limits and let a stopped client trade again. Nothing here sends an order.

mod store;
pub mod view;

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::Arc;

use domain::ist::{ist, ist_day};
use domain::rights::Permission;
use domain::risk::{BadAllowance, ClientDay, DayLimits, ForToday, Happened, LimitSide, Reading, Rupees, result_words};
use jiff::civil::Date;
use serde::Deserialize;
use tokio::sync::Mutex;
use uuid::Uuid;

use self::store::DayKey;
use self::view::RiskView;
use crate::access::{Person, SessionId};
use crate::accounts::forms::typed_number;
use crate::accounts::{Accounts, ClientName, no_such_client};
use crate::actions::{self, Action, ActionCode, Who};
use crate::command::{Commands, Fields, same_version, wrong_field};
use crate::events::EngineEvent;
use crate::platform::config::Mode;
use crate::problem::Problem;

/// What happens at a limit, for all clients (rule 27). Until a person chooses, open positions stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct AtLimit {
    closes: bool,
    version: i64,
}

/// A client's limits as they are saved; version 0 is a client without limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct SavedLimits {
    limits: DayLimits,
    version: i64,
}

/// The days of all clients in one mode, as the database has them.
#[derive(Debug)]
struct Today {
    mode: Mode,
    day: Date,
    clients: BTreeMap<i64, ClientDay>,
}

/// Something that happened while the database did not answer. The client is stopped all the same, and the record follows.
#[derive(Debug)]
struct Waiting {
    key: DayKey,
    client: ClientDay,
    action: Action,
}

#[derive(Debug, Default)]
struct State {
    at_limit: AtLimit,
    limits: BTreeMap<i64, SavedLimits>,
    mode: Mode,
    today: Option<Today>,
    readings: BTreeMap<i64, Reading>,
    waiting: VecDeque<Waiting>,
}

#[derive(Debug)]
struct Shared {
    commands: Commands,
    accounts: Accounts,
    state: Mutex<State>,
}

/// The limits. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct Risk {
    shared: Arc<Shared>,
}

/// Why a client gets no order that opens or adds, for the order and its record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoNewTrades {
    Reached(LimitSide),
    /// The database does not say whether the client was stopped today.
    NotKnown,
}

impl fmt::Display for NoNewTrades {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoNewTrades::Reached(side) => write!(f, "The {side} of today is reached"),
            NoNewTrades::NotKnown => f.write_str("It is not known whether a limit of today is reached"),
        }
    }
}

/// The limits of one client as a person types them: "5,000", or empty for no limit.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LimitsDraft {
    pub client_id: i64,
    pub is_on: bool,
    pub loss: String,
    pub profit: String,
    /// The version the person saw.
    pub version: i64,
}

fn typed_rupees(field: &str, text: &str, fields: &mut Fields) -> Option<Rupees> {
    let text = typed_number(text);
    if text.is_empty() {
        return None;
    }
    fields.check(field, text.parse().map_err(|_| domain::risk::BadRupees).and_then(Rupees::new))
}

fn visible(limits: &DayLimits) -> serde_json::Value {
    serde_json::json!({
        "limits": if limits.is_on { "on" } else { "off" },
        "largest_loss": limits.loss.map(Rupees::get),
        "largest_profit": limits.profit.map(Rupees::get),
    })
}

fn visible_at_limit(at_limit: AtLimit) -> serde_json::Value {
    serde_json::json!({ "at_a_limit": if at_limit.closes { "stop new trades and close" } else { "stop new trades" } })
}

/// What the record says about each thing that a look found.
fn told(happened: &Happened, client: &ClientName) -> (ActionCode, String) {
    match happened {
        Happened::Stopped(stop) => {
            let closes = if stop.closes { "; the app closes what it opened" } else { "" };
            let words =
                format!("{client}: {} {} reached with {}{closes}", stop.side, stop.limit, result_words(stop.result));
            (ActionCode::LimitReached, words)
        }
        Happened::Warned { limit, result } => {
            (ActionCode::LimitNear, format!("{client}: {} of the loss limit {limit}", result_words(*result)))
        }
        Happened::NotWatched { since } => {
            let since = since.to_zoned_datetime(ist()).strftime("%H:%M:%S");
            (ActionCode::LimitNotWatched, format!("{client}: the result is not known since {since} IST"))
        }
        Happened::WatchedAgain => (ActionCode::LimitWatchedAgain, client.to_string()),
    }
}

impl Risk {
    pub(crate) async fn load(commands: Commands, accounts: Accounts) -> Result<Self, sqlx::Error> {
        let state = State {
            at_limit: store::at_limit(&commands.pool).await?,
            limits: store::limits(&commands.pool).await?,
            ..State::default()
        };
        let shared = Shared { commands, accounts, state: Mutex::new(state) };
        let risk = Self { shared: Arc::new(shared) };
        risk.read_today(&mut *risk.shared.state.lock().await).await?;
        Ok(risk)
    }

    fn commands(&self) -> &Commands {
        &self.shared.commands
    }

    pub async fn overview(&self, session: SessionId) -> Result<RiskView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        let clients = self.shared.accounts.clients().await;
        let mut state = self.shared.state.lock().await;
        self.read_today(&mut state).await.map_err(|e| self.commands().database_problem(&e))?;
        Ok(view::risk(&state, &clients))
    }

    /// Asked just before each order that opens or adds. Exits always go on (rule 26).
    pub async fn may_open(&self, mode: Mode, client_id: i64) -> Result<(), NoNewTrades> {
        let mut state = self.shared.state.lock().await;
        state.mode = mode;
        if let Err(e) = self.read_today(&mut state).await {
            tracing::error!(event = "risk.day_unreadable", client_id, error = %e, "Nothing opens: the day of the client cannot be read");
            return Err(NoNewTrades::NotKnown);
        }
        match state.day_of(client_id).stop {
            Some(stop) => Err(NoNewTrades::Reached(stop.side)),
            None => Ok(()),
        }
    }

    /// Today of every client that something happened to, in `mode`.
    pub(crate) async fn days(&self, mode: Mode) -> Result<BTreeMap<i64, ClientDay>, sqlx::Error> {
        let mut state = self.shared.state.lock().await;
        state.mode = mode;
        self.read_today(&mut state).await?;
        Ok(state.today.as_ref().map(|today| today.clients.clone()).unwrap_or_default())
    }

    /// Looks at the results of all clients once (rules 25 to 33) and says what is new for each. The caller cancels and
    /// closes; a client that is not in `readings` keeps its state.
    pub async fn look(&self, mode: Mode, readings: BTreeMap<i64, Reading>) -> Vec<(i64, Happened)> {
        let clients = self.shared.accounts.clients().await;
        let now = self.commands().clock.now();
        let mut state = self.shared.state.lock().await;
        state.mode = mode;
        if let Err(e) = self.read_today(&mut state).await {
            // Without its day a client opens nothing ([`Risk::may_open`]), so nothing is missed.
            tracing::error!(event = "risk.day_unreadable", error = %e, "The limits are not watched: today cannot be read");
            return Vec::new();
        }
        let closes = state.at_limit.closes;
        let mut news = Vec::new();
        for client in &clients {
            let Some(reading) = readings.get(&client.id) else { continue };
            let limits = state.limits_of(client.id).limits;
            let mut day = state.day_of(client.id);
            let happened = day.look(&limits, *reading, closes, now);
            let Some(key) = state.keep_day(client.id, day) else { continue };
            for one in happened {
                let (code, words) = told(&one, client);
                let action = Action::done(now, Who::System, code, words, Uuid::new_v4());
                state.waiting.push_back(Waiting { key, client: day, action });
                news.push((client.id, one));
            }
        }
        let is_changed = state.readings != readings || !news.is_empty();
        state.readings = readings;
        if let Err(e) = self.save_waiting(&mut state).await {
            tracing::error!(event = "risk.not_saved", waiting = state.waiting.len(), error = %e, "What the limits did is saved later");
        }
        drop(state);
        if is_changed {
            self.commands().bus.publish(EngineEvent::RiskChanged);
        }
        news
    }

    /// The setting for all clients (rule 27).
    pub async fn save_at_limit(&self, session: SessionId, closes: bool, version: i64) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::AtLimitChanged).await?;
        let mut state = self.shared.state.lock().await;
        let before = state.at_limit;
        same_version(Some(before.version), Some(version))?;
        if before.closes == closes {
            return Ok(());
        }
        let after = AtLimit { closes, version: before.version + 1 };
        let words = if closes { "Stop new trades and close" } else { "Stop new trades" };
        let action = self
            .action(&person, ActionCode::AtLimitChanged, words)
            .values(Some(visible_at_limit(before)), Some(visible_at_limit(after)));
        let written = async {
            let mut tx = self.commands().pool.begin().await?;
            store::save_at_limit(&mut tx, after, &person.user_id, action.at).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        written.await.map_err(|e| self.commands().database_problem(&e))?;
        state.at_limit = after;
        drop(state);
        self.changed();
        Ok(())
    }

    /// Sets the limits of one client. They count at once (rule 24).
    pub async fn save_limits(&self, session: SessionId, draft: &LimitsDraft) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::LimitsChanged).await?;
        let client = self.client(draft.client_id).await?;
        let mut state = self.shared.state.lock().await;
        let before = state.limits_of(client.id);
        same_version(Some(before.version), Some(draft.version))?;
        let mut fields = Fields::default();
        let limits = DayLimits {
            is_on: draft.is_on,
            loss: typed_rupees("loss", &draft.loss, &mut fields),
            profit: typed_rupees("profit", &draft.profit, &mut fields),
        };
        if !fields.is_right() {
            return Err(fields.problem());
        }
        if before.limits == limits {
            return Ok(());
        }
        self.read_today(&mut state).await.map_err(|e| self.commands().database_problem(&e))?;
        let after = SavedLimits { limits, version: before.version + 1 };
        let mut day = state.day_of(client.id);
        day.limits_changed(&before.limits, &limits);
        let action = self
            .action(&person, ActionCode::LimitsChanged, client.to_string())
            .values(Some(visible(&before.limits)), Some(visible(&limits)));
        let key = state.key(client.id);
        let written = async {
            let mut tx = self.commands().pool.begin().await?;
            store::save_limits(&mut tx, client.id, after, &person.user_id, action.at).await?;
            if let Some(key) = key.filter(|_| day != state.day_of(client.id)) {
                store::save_day(&mut tx, key, &day, action.at).await?;
            }
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        written.await.map_err(|e| self.commands().database_problem(&e))?;
        state.limits.insert(client.id, after);
        state.keep_day(client.id, day);
        drop(state);
        self.changed();
        Ok(())
    }

    /// Lets a stopped client trade again today, with the limit that was reached set to `limit`, or without it when that
    /// is None (rule 31). What was missed is not sent.
    pub async fn allow_again(&self, session: SessionId, client_id: i64, limit: Option<&str>) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, ActionCode::ClientAllowed).await?;
        let client = self.client(client_id).await?;
        let today = match limit {
            None => ForToday::NoLimit,
            Some(text) => {
                let mut fields = Fields::default();
                let typed = typed_rupees("limit", text, &mut fields);
                if typed.is_none() {
                    fields.wrong("limit", "Write whole rupees above zero.");
                }
                ForToday::Limit(typed.ok_or_else(|| fields.problem())?)
            }
        };
        let mut state = self.shared.state.lock().await;
        self.read_today(&mut state).await.map_err(|e| self.commands().database_problem(&e))?;
        let result = state.readings.get(&client_id).and_then(|reading| reading.result);
        let mut day = state.day_of(client_id);
        let stop = day.allow_again(today, result).map_err(|e| match e {
            BadAllowance::AlreadyPassed(_) => wrong_field("limit", e.to_string()),
            BadAllowance::NotStopped => {
                Problem::new(409, "client.not_stopped", "This client is not stopped any more.", Uuid::new_v4())
            }
        })?;
        let for_today = match today {
            ForToday::Limit(rupees) => format!("{} {rupees} for today", stop.side),
            ForToday::NoLimit => format!("no {} for the rest of today", stop.side),
        };
        let action = self
            .action(&person, ActionCode::ClientAllowed, format!("{client}: {for_today}"))
            .values(Some(serde_json::json!({ stop.side.to_string(): stop.limit.get() })), None);
        let key = state.key(client_id).ok_or_else(no_such_client)?;
        let written = async {
            let mut tx = self.commands().pool.begin().await?;
            store::save_day(&mut tx, key, &day, action.at).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        written.await.map_err(|e| self.commands().database_problem(&e))?;
        state.keep_day(client_id, day);
        drop(state);
        self.changed();
        Ok(())
    }

    async fn client(&self, id: i64) -> Result<ClientName, Problem> {
        self.shared.accounts.clients().await.into_iter().find(|client| client.id == id).ok_or_else(no_such_client)
    }

    fn action(&self, person: &Person, code: ActionCode, details: impl Into<String>) -> Action {
        Action::done(self.commands().clock.now(), person.into(), code, details, Uuid::new_v4())
    }

    fn changed(&self) {
        self.commands().bus.publish(EngineEvent::RiskChanged);
        self.commands().bus.publish(EngineEvent::ActionsChanged);
    }

    /// Makes `state.today` the present day in the present mode. What waits is saved first, so that it is not read back
    /// without it.
    async fn read_today(&self, state: &mut State) -> Result<(), sqlx::Error> {
        let day = ist_day(self.commands().clock.now());
        if state.today.as_ref().is_some_and(|today| (today.mode, today.day) == (state.mode, day)) {
            return Ok(());
        }
        state.today = None;
        // They are of the day or the mode before.
        state.readings.clear();
        self.save_waiting(state).await?;
        let clients = store::days(&self.commands().pool, state.mode, day).await?;
        state.today = Some(Today { mode: state.mode, day, clients });
        Ok(())
    }

    /// Saves what the limits did, in its order. What cannot be saved now stays for the next look.
    async fn save_waiting(&self, state: &mut State) -> Result<(), sqlx::Error> {
        let mut is_saved = false;
        while let Some(first) = state.waiting.front() {
            let mut tx = self.commands().pool.begin().await?;
            store::save_day(&mut tx, first.key, &first.client, first.action.at).await?;
            actions::save(&mut tx, &first.action).await?;
            tx.commit().await?;
            state.waiting.pop_front();
            is_saved = true;
        }
        if is_saved {
            self.commands().bus.publish(EngineEvent::ActionsChanged);
        }
        Ok(())
    }
}

impl State {
    fn limits_of(&self, client_id: i64) -> SavedLimits {
        self.limits.get(&client_id).copied().unwrap_or_default()
    }

    fn day_of(&self, client_id: i64) -> ClientDay {
        self.today.as_ref().and_then(|today| today.clients.get(&client_id)).copied().unwrap_or_default()
    }

    fn key(&self, client_id: i64) -> Option<DayKey> {
        self.today.as_ref().map(|today| DayKey { client_id, mode: today.mode, day: today.day })
    }

    fn keep_day(&mut self, client_id: i64, client: ClientDay) -> Option<DayKey> {
        let today = self.today.as_mut()?;
        today.clients.insert(client_id, client);
        self.key(client_id)
    }
}
