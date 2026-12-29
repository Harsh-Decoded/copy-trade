//! Keeps the price connection open (rules 5 to 8, 18 and 19): log in, run the stream, and after an end log in afresh
//! with growing waits. One task does it all, so there is never more than one stream.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use domain::ist::ist_day;
use domain::log_in::{StaysOut, is_started};
use domain::price_feed::wait_before;
use jiff::Timestamp;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use uuid::Uuid;

use super::Shared;
use super::state::{Open, SavedFeed, State, TestedFeed};
use super::store;
use crate::access::Person;
use crate::accounts::keys;
use crate::accounts::sessions::{TEST_STAYS_OPEN, broker_words, other_user};
use crate::accounts::{Out, Trouble};
use crate::actions::{self, Action, ActionCode, Who};
use crate::brokers::xts::rest::{Login, XtsClient, XtsError};
use crate::brokers::xts::socket::{self, StreamCounts, StreamEnd, StreamEvent, StreamLogin};
use crate::platform::config::Secret;
use crate::problem::Problem;

const EVERY: Duration = Duration::from_millis(250);
/// The entry of the key in the key store.
pub(super) const KEYS_ENTRY: &str = "market data key";
/// The name in the record and at the bottom of the window.
pub(super) const NAME: &str = "Market Data";

enum Step {
    Wait,
    LogIn,
    /// A test that nobody saved.
    EndTest(Uuid),
    Stream(StreamLogin, Uuid, oneshot::Receiver<()>),
}

pub(super) fn spawn(shared: Arc<Shared>, mut stop: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            // Dropped at Quit: the stream closes with it.
            tokio::select! {
                () = turn(&shared) => {}
                _ = stop.changed() => break,
            }
        }
        shared.prices().connected_since = None;
    })
}

async fn turn(shared: &Shared) {
    let step = next_step(shared, &mut *shared.state.lock().await);
    match step {
        Step::Wait => {
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                () = shared.wake.notified() => {}
            }
        }
        Step::LogIn => {
            // Refusals and silence are noted in the record and shown on the page.
            let _ = log_in(shared, None).await;
        }
        Step::EndTest(id) => shared.cancel(id).await,
        Step::Stream(login, no, stop) => {
            tokio::select! {
                () = stream(shared, &login, no, stop) => {}
                // Dropping the stream closes it.
                () = day_ends(shared) => shared.prices().connected_since = None,
            }
        }
    }
}

/// A session is for one day, also when the broker leaves the stream open overnight.
async fn day_ends(shared: &Shared) {
    let day = ist_day(shared.commands.clock.now());
    while ist_day(shared.commands.clock.now()) == day {
        tokio::time::sleep(EVERY).await;
    }
}

fn next_step(shared: &Shared, state: &mut State) -> Step {
    let now = shared.commands.clock.now();
    if state.open.as_ref().is_some_and(|open| ist_day(open.since) != ist_day(now)) {
        // The broker ends every session overnight, which is no reason for an alarm.
        state.open = None;
        state.start_over();
        shared.prices().newest_at = None;
        shared.changed();
    }
    let mut tests = state.tests.iter();
    if let Some((id, _)) = tests.find(|(_, tested)| now.duration_since(tested.at) > TEST_STAYS_OPEN) {
        return Step::EndTest(*id);
    }
    let Some(saved) = &state.saved else { return Step::Wait };
    if let Some(open) = state.open.as_mut().filter(|open| open.stop.is_none()) {
        let (stop, stopped) = oneshot::channel();
        open.stop = Some(stop);
        let login = StreamLogin {
            server: saved.server.clone(),
            token: open.login.token.clone(),
            user_id: open.login.user_id.clone(),
        };
        return Step::Stream(login, open.no, stopped);
    }
    let is_due = state.next_try.is_none_or(|at| Instant::now() >= at);
    if state.open.is_none()
        && saved.out.is_none()
        && is_due
        && !state.is_own_key_tested()
        && is_started(now, &shared.days)
    {
        Step::LogIn
    } else {
        Step::Wait
    }
}

/// Runs the stream of a session until it ends, and says what comes next.
async fn stream(shared: &Shared, login: &StreamLogin, no: Uuid, stop: oneshot::Receiver<()>) {
    let mut has_joined = false;
    let on_event = |event| match event {
        StreamEvent::Connected => {}
        StreamEvent::Joined => {
            has_joined = true;
            shared.prices().connected_since = Some(shared.commands.clock.now());
            shared.changed();
            shared.wake_follower.notify_one();
        }
        StreamEvent::Touchline(touchline) => {
            let now = shared.commands.clock.now();
            shared.prices().take(touchline, now, shared.days.is_market_open(now));
        }
        StreamEvent::Warning(words) => {
            tracing::warn!(event = "xts.stream_warning", problem = %words, "XTS warned on the price stream");
        }
    };
    let (end, counts) = socket::run(login, Arc::clone(&shared.tls), on_event, stop).await;
    shared.prices().connected_since = None;
    ended(shared, no, has_joined, &end, counts).await;
}

async fn ended(shared: &Shared, no: Uuid, had_joined: bool, end: &StreamEnd, counts: StreamCounts) {
    let now = shared.commands.clock.now();
    let StreamCounts { touchlines, unreadable, ignored } = counts;
    if *end == StreamEnd::Stopped {
        tracing::info!(event = "xts.stream_stopped", touchlines, unreadable, ignored, "The price stream was stopped");
        shared.changed();
        return;
    }
    tracing::warn!(event = "xts.stream_ended", reason = end.code(), problem = %end, touchlines, unreadable, ignored, "The price stream ended");
    let mut state = shared.state.lock().await;
    // Meanwhile a person logged out or in.
    if !state.is_open(no) {
        return;
    }
    state.open = None;
    if had_joined {
        state.tries = 0;
        if state.ends.note(now) {
            state.start_over();
            let Some(saved) = &mut state.saved else { return };
            saved.out = Some(Out { why: StaysOut::Unsteady, since: now, words: None });
            let saved = saved.clone();
            state.note(now, format!("{NAME} was ended by another program"));
            drop(state);
            shared.changed();
            let details = "The connection ended three times within 10 minutes".to_owned();
            let action = Action::done(now, Who::System, ActionCode::MarketDataStopped, details, Uuid::new_v4());
            save(shared, &saved, &action).await;
            return;
        }
    } else {
        trouble(&mut state, now, format!("The price stream did not open: {end}."));
    }
    wait_longer(&mut state);
    drop(state);
    shared.changed();
}

/// The next try of the app itself comes after a wait that grows (rule 19).
fn wait_longer(state: &mut State) {
    state.next_try = Some(Instant::now() + wait_before(state.tries).unsigned_abs());
    state.tries += 1;
}

/// Notes that the server did not answer; true when that is new.
fn trouble(state: &mut State, now: Timestamp, words: String) -> bool {
    let since = state.trouble.as_ref().map_or(now, |trouble| trouble.since);
    state.trouble.replace(Trouble { since, words }).is_none()
}

/// Saves the state of the log in with its record. Nobody waits for it, so a failure goes to the app log.
async fn save(shared: &Shared, saved: &SavedFeed, action: &Action) {
    if let Err(e) = save_with_record(shared, saved, action).await {
        shared.commands.not_saved(action, &e);
    }
}

async fn save_with_record(shared: &Shared, saved: &SavedFeed, action: &Action) -> Result<(), sqlx::Error> {
    let mut tx = shared.commands.pool.begin().await?;
    store::save_out(&mut tx, saved).await?;
    actions::save(&mut tx, action).await?;
    tx.commit().await?;
    shared.commands.bus.publish(crate::events::EngineEvent::ActionsChanged);
    Ok(())
}

/// Logs in with the saved key. Without a person it is the app itself, which gives way when a person was faster.
pub(super) async fn log_in(shared: &Shared, person: Option<&Person>) -> Result<(), Problem> {
    let _turn = shared.turn.lock().await;
    let saved = {
        let state = shared.state.lock().await;
        let Some(saved) = state.saved.clone() else { return Err(super::not_set_up()) };
        if state.open.is_some() || (person.is_none() && (state.is_own_key_tested() || saved.out.is_some())) {
            return Ok(());
        }
        saved
    };
    let answer = match keys::load_keys(&shared.keys, KEYS_ENTRY, &saved.owner()).await {
        Ok(Some(keys)) => open(shared, &saved, &keys.key, &keys.secret).await,
        Ok(None) => {
            Err((true, "The key is not in the key store of the main PC. Type it again under Change.".to_owned()))
        }
        Err(e) => Err((false, format!("The key cannot be read: {e}."))),
    };
    let who = || person.map_or(Who::System, Into::into);
    let (now, trace_id) = (shared.commands.clock.now(), Uuid::new_v4());
    match answer {
        Ok((client, login)) => {
            let saved = SavedFeed { user_id: login.user_id.clone(), out: None, ..saved };
            let details = format!("User {}", saved.user_id);
            let action = Action::done(now, who(), ActionCode::MarketDataLoggedIn, details, trace_id);
            if let Err(e) = save_with_record(shared, &saved, &action).await {
                // No record, no action.
                close(&client, &login.token).await;
                wait_longer(&mut *shared.state.lock().await);
                return Err(shared.commands.database_problem(&e));
            }
            let mut state = shared.state.lock().await;
            if person.is_some() {
                state.start_over();
            }
            opened(&mut state, saved, login, now);
            drop(state);
            tracing::info!(event = "xts.prices_logged_in", "Logged in to Market Data");
            shared.changed();
            shared.wake.notify_one();
            Ok(())
        }
        Err((is_refused, words)) => {
            tracing::warn!(event = "xts.prices_not_logged_in", refused = is_refused, trace_id = %trace_id.simple(), problem = %words, "Could not log in to Market Data");
            did_not_open(shared, is_refused, &words, now, person.is_some(), |details| {
                Action::done(now, who(), ActionCode::MarketDataLoggedIn, details, trace_id)
            })
            .await;
            let (status, code) = if is_refused { (422, "xts.refused") } else { (503, "xts.no_answer") };
            Err(Problem::new(status, code, words, trace_id))
        }
    }
}

/// The client and the session, or whether the broker refused for good and its words.
async fn open(
    shared: &Shared,
    saved: &SavedFeed,
    key: &Secret,
    secret: &Secret,
) -> Result<(XtsClient, Login), (bool, String)> {
    let not_opened = |e: XtsError| (e.is_for_good(), refusal_words(&e));
    let client = XtsClient::new(saved.server.clone(), Arc::clone(&shared.tls)).map_err(not_opened)?;
    let login = client.login(key, secret).await.map_err(not_opened)?;
    if login.user_id != saved.user_id {
        close(&client, &login.token).await;
        return Err((true, other_user(&login.user_id, &saved.user_id)));
    }
    Ok((client, login))
}

pub(super) fn refusal_words(error: &XtsError) -> String {
    let words = broker_words(error);
    if error.is_for_good() {
        return format!(
            "{words} Check the key and the secret: they must be those of Market Data, not the Interactive ones."
        );
    }
    words
}

fn opened(state: &mut State, saved: SavedFeed, login: Login, now: Timestamp) {
    state.saved = Some(saved);
    state.open = Some(Open::new(login, now));
    state.trouble = None;
    state.note(now, format!("{NAME} logged in"));
}

/// Shows and records why the log in did not open. The app's own tries are recorded once.
async fn did_not_open(
    shared: &Shared,
    is_refused: bool,
    words: &str,
    now: Timestamp,
    is_person: bool,
    action: impl FnOnce(String) -> Action,
) {
    let mut state = shared.state.lock().await;
    let is_new = if is_refused {
        state.start_over();
        if let Some(saved) = &mut state.saved {
            saved.out = Some(Out { why: StaysOut::KeyRefused, since: now, words: Some(words.to_owned()) });
        }
        true
    } else {
        wait_longer(&mut state);
        trouble(&mut state, now, words.to_owned())
    };
    let Some(saved) = state.saved.clone() else { return };
    drop(state);
    shared.changed();
    if is_new || is_person {
        let reason = if is_refused { "refused_by_broker" } else { "no_answer" };
        save(shared, &saved, &action(words.to_owned()).refused(reason)).await;
    }
}

/// A person logs out: the app stays out until a person logs in (rule 8).
pub(super) async fn log_out(shared: &Shared, person: &Person) -> Result<(), Problem> {
    let _turn = shared.turn.lock().await;
    let now = shared.commands.clock.now();
    let Some(saved) = shared.state.lock().await.saved.clone() else { return Err(super::not_set_up()) };
    if saved.out.as_ref().is_some_and(|out| out.why == StaysOut::LoggedOut) {
        return Ok(());
    }
    let saved = SavedFeed { out: Some(Out { why: StaysOut::LoggedOut, since: now, words: None }), ..saved };
    let details = format!("User {}", saved.user_id);
    let action = Action::done(now, person.into(), ActionCode::MarketDataLoggedOut, details, Uuid::new_v4());
    save_with_record(shared, &saved, &action).await.map_err(|e| shared.commands.database_problem(&e))?;
    let mut state = shared.state.lock().await;
    state.start_over();
    state.note(now, format!("{NAME} logged out"));
    let server = saved.server.clone();
    state.saved = Some(saved);
    let open = state.open.take();
    drop(state);
    shared.changed();
    if let Some(open) = open {
        // Dropping `stop` ends the stream.
        close_session(shared, &server, &open.login.token).await;
    }
    Ok(())
}

/// Takes over a session that a test opened with the key that is saved now.
pub(super) fn take_over(state: &mut State, saved: SavedFeed, tested: &TestedFeed) {
    state.start_over();
    opened(state, saved, tested.login.clone(), tested.at);
}

pub(super) async fn close_session(shared: &Shared, server: &crate::brokers::ServerAddress, token: &Secret) {
    match XtsClient::new(server.clone(), Arc::clone(&shared.tls)) {
        Ok(client) => close(&client, token).await,
        Err(e) => {
            tracing::warn!(event = "xts.prices_not_logged_out", error = %e, "Market Data could not be logged out");
        }
    }
}

/// Ends a session at the broker. Some brokers offer no log out; the next log in ends the session there.
async fn close(client: &XtsClient, token: &Secret) {
    if let Err(e) = client.logout(token).await.or_else(|e| if e.is_not_available() { Ok(()) } else { Err(e) }) {
        tracing::warn!(event = "xts.prices_not_logged_out", reason = e.code(), error = %e, "The broker did not confirm the log out");
    }
}

impl Shared {
    /// The newest prices. Held for a moment only: the stream must never wait.
    pub(super) fn prices(&self) -> std::sync::MutexGuard<'_, super::state::Prices> {
        self.prices.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
