//! Reads the account from the broker: its trades every second while the master may trade, and its positions once a day
//! (rules 6, 13, 15 and 16). The broker is asked without holding anything, so a slow answer holds up neither the page
//! nor another master.

use std::sync::Arc;
use std::time::Duration;

use domain::master_account::{NO_ANSWER_AFTER, next_read};
use domain::trading_days::TradingDays;
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::link::Turned;
use super::state::{Account, Compared, Settings, Today};
use crate::accounts::for_master::{OpenSession, Session};
use crate::accounts::sessions::broker_words;
use crate::actions::{Action, ActionCode, Who};
use crate::brokers::xts::rest::XtsError;
use crate::events::EngineEvent;
use crate::master::reader::record;
use crate::master::state::State;
use crate::master::{APP_TAG, Shared};

/// How often is looked whether something is due: also a log in that has just opened.
const EVERY: Duration = Duration::from_millis(250);

pub(in crate::master) fn spawn(shared: Arc<Shared>, mut stop: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let wait = tokio::select! {
                wait = turn(&shared) => wait,
                _ = stop.changed() => break,
            };
            let next = async {
                match wait {
                    Some(wait) => tokio::time::sleep(wait).await,
                    // A master of files, until an account is set up for it.
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = next => {}
                () = shared.wake_account.notified() => {}
                _ = stop.changed() => break,
            }
        }
    })
}

/// One look at what is due. Gives how long to wait for the next one; None when this master is no account.
async fn turn(shared: &Shared) -> Option<Duration> {
    let now = shared.clock.now();
    let (settings, is_wanted, due) = {
        let state = shared.state.lock().await;
        let account = state.account.as_ref()?;
        let is_wanted = account.is_wanted(&today_of(&state, now, &shared.days));
        (account.settings.clone(), is_wanted, next_read(account.link.asked_at, is_wanted, now))
    };
    let found = shared.accounts.for_master(settings.log_in_id, &settings.account).await;
    let mut open = None;
    if let Some(account) = shared.state.lock().await.account_of(&settings)
        && let Some(found) = found
    {
        account.link.look(&found, is_wanted, now);
        if let Session::Open(session) = found.session
            && due <= now
        {
            account.link.asks(now);
            open = Some(session);
        }
    }
    if let Some(session) = open {
        read(shared, &settings, &session, is_wanted).await;
    }
    tell(shared).await;
    let left = Duration::try_from(due.duration_since(shared.clock.now())).unwrap_or(EVERY);
    Some(left.clamp(Duration::from_millis(1), EVERY))
}

async fn read(shared: &Shared, settings: &Settings, session: &OpenSession, is_wanted: bool) {
    // Many masters can be read through one log in, one after the other. The broker is silent only once it was asked.
    session.turn_of_trades().await;
    match shared.state.lock().await.account_of(settings) {
        Some(account) => account.link.asked(is_wanted, shared.clock.now()),
        None => return,
    }
    let mut asked = std::pin::pin!(session.trades_now());
    let patience = Duration::try_from(NO_ANSWER_AFTER).unwrap_or(EVERY);
    let answer = match tokio::time::timeout(patience, &mut asked).await {
        Ok(answer) => answer,
        Err(_) => {
            // The page is told before the request is given up.
            tell(shared).await;
            asked.await
        }
    };
    let trades = match answer {
        Ok(Some(trades)) => trades,
        Ok(None) => {
            if let Some(account) = shared.state.lock().await.account_of(settings) {
                account.link.answered_without_a_list();
            }
            return;
        }
        Err(e) => return not_answered(shared, settings, session, &e).await,
    };
    let is_to_be_compared = {
        let now = shared.clock.now();
        let mut state = shared.state.lock().await;
        let State { listed, .. } = &*state;
        let listed = Arc::clone(listed);
        let Some(account) = state.account_of(settings) else { return };
        account.link.answered(now);
        let today = Today { now, days: &shared.days, contracts: &listed, app_tag: APP_TAG };
        match account.take_trades(&shared.pool, &trades, &today).await {
            Ok(is_news) => {
                let is_to_be_compared = account.is_to_be_compared(&today);
                drop(state);
                if is_news {
                    shared.new_trades.notify_one();
                    shared.bus.publish(EngineEvent::MasterChanged);
                }
                is_to_be_compared
            }
            Err(e) => {
                drop(state);
                return not_saved(shared, &e);
            }
        }
    };
    if is_to_be_compared {
        compare(shared, settings, session).await;
    }
}

/// Rule 13: the positions are read right after the trades, so that both show the same moment.
async fn compare(shared: &Shared, settings: &Settings, session: &OpenSession) {
    let positions = match session.positions().await {
        Ok(positions) => positions,
        Err(e) => return not_answered(shared, settings, session, &e).await,
    };
    let now = shared.clock.now();
    let mut state = shared.state.lock().await;
    let State { listed, book, account, .. } = &mut *state;
    let Some(account) = account.as_mut().filter(|account| account.settings.is_same_as(settings)) else { return };
    let today = Today { now, days: &shared.days, contracts: listed, app_tag: APP_TAG };
    let compared = account.compare(&shared.pool, &book.adjustments, &positions, &today).await;
    let questions = account.questions.len();
    drop(state);
    match compared {
        Ok(Compared::LookAgain) => {}
        Ok(Compared::NotReadable) => shared.bus.publish(EngineEvent::MasterChanged),
        Ok(Compared::Done) => {
            tracing::info!(
                event = "master.account_compared",
                master_id = settings.master_id,
                questions,
                "The earlier positions of the master were compared with the broker's list"
            );
            // The trades of the day waited for this.
            shared.new_trades.notify_one();
            shared.bus.publish(EngineEvent::MasterChanged);
            shared.bus.publish(EngineEvent::ActionsChanged);
        }
        Err(e) => not_saved(shared, &e),
    }
}

async fn not_answered(shared: &Shared, settings: &Settings, session: &OpenSession, error: &XtsError) {
    let is_wanted = {
        let state = shared.state.lock().await;
        let today = today_of(&state, shared.clock.now(), &shared.days);
        state.account.as_ref().is_some_and(|account| account.is_wanted(&today))
    };
    // Brokers end their sessions in the evening. Only during the day does it mean that the key was used elsewhere.
    if let XtsError::SessionEnded { .. } = error
        && is_wanted
    {
        shared.accounts.session_ended(settings.log_in_id, session).await;
        return;
    }
    tracing::warn!(event = "master.account_not_read", master_id = settings.master_id, reason = error.code(), error = %error, "The broker did not give the list of the master");
    if let Some(account) = shared.state.lock().await.account_of(settings) {
        account.link.not_answered(broker_words(error));
    }
}

/// The database's own light tells the person; the broker's list holds the whole day, so the next look brings it again.
fn not_saved(shared: &Shared, error: &sqlx::Error) {
    tracing::warn!(event = "master.not_saved", error = %error, "Could not save what the broker answered");
    shared.wake_health.notify_one();
}

/// Tells the page when the way to the broker changed, and the record when the broker stops answering and when it is
/// back (rule 15).
async fn tell(shared: &Shared) {
    let now = shared.clock.now();
    let (is_news, turned, settings) = {
        let mut state = shared.state.lock().await;
        let is_wanted = {
            let Some(account) = &state.account else { return };
            account.is_wanted(&today_of(&state, now, &shared.days))
        };
        let Some(account) = &mut state.account else { return };
        let (is_news, turned) = account.link.turned(is_wanted, now);
        (is_news, turned, account.settings.clone())
    };
    if is_news {
        shared.bus.publish(EngineEvent::MasterChanged);
    }
    let (action, details) = match turned {
        None => return,
        Some(Turned::Lost { since, problem }) => {
            let since = domain::ist::hour_and_minute(since);
            tracing::warn!(event = "master.account_lost", problem = %problem, "The broker does not answer for a master");
            (ActionCode::MasterAccountLost, format!("since {since} IST: {problem}"))
        }
        Some(Turned::Back { since }) => {
            let since = domain::ist::hour_and_minute(since);
            tracing::info!(event = "master.account_back", "The broker answers again for a master");
            (ActionCode::MasterAccountBack, format!("lost since {since} IST; the whole day is read"))
        }
    };
    record(shared, Action::done(now, Who::System, action, settings.says(&details), Uuid::new_v4())).await;
}

fn today_of<'t>(state: &'t State, now: Timestamp, days: &'t TradingDays) -> Today<'t> {
    Today { now, days, contracts: &state.listed, app_tag: APP_TAG }
}

impl State {
    /// The account, unless a person changed its settings while the broker was asked.
    fn account_of(&mut self, settings: &Settings) -> Option<&mut Account> {
        self.account.as_mut().filter(|account| account.settings.is_same_as(settings))
    }
}
