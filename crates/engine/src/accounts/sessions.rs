//! Keeps the log ins open and reads the funds (rules 5 to 8 and 17). One task looks four times a second at what each
//! log in needs next; logging in and reading funds run beside each other, so a slow server holds up only its own log in.

use std::sync::Arc;
use std::time::Duration;

use domain::accounts::Funds;
use domain::log_in::{StaysOut, Step, next_step, why_ended};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::{Mutex, watch};
use tokio::task::{JoinHandle, JoinSet};
use uuid::Uuid;

use super::Shared;
use super::keys::{self, Keys};
use super::state::{LogIn, Open, Out, SavedLogIn, TestedLogIn};
use super::store;
use crate::access::Person;
use crate::actions::{self, Action, ActionCode, Who};
use crate::brokers::ApiVersion;
use crate::brokers::xts::interactive::{ApiAddress, ApiSession, InteractiveClient, InteractiveLogin};
use crate::brokers::xts::rest::XtsError;
use crate::events::EngineEvent;
use crate::problem::Problem;

const EVERY: Duration = Duration::from_millis(250);
/// A test that nobody saved is logged out after this long.
pub(crate) const TEST_STAYS_OPEN: SignedDuration = SignedDuration::from_mins(10);

/// Why a log in did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NotOpened {
    /// The broker refused it: the same try would be refused again (rule 7).
    pub is_refused: bool,
    pub words: String,
}

/// Logs in with the key and secret alone (rule 2). Sends no order.
pub(super) async fn open(
    broker: &InteractiveClient,
    version: Option<&ApiVersion>,
    keys: &Keys,
) -> Result<(InteractiveLogin, ApiAddress), NotOpened> {
    let lookup = broker.host_lookup(version).await.map_err(|e| {
        let mut not_opened = not_opened(&e);
        if not_opened.is_refused {
            not_opened.words.push_str(" Check the server address and the API version.");
        }
        not_opened
    })?;
    let login = broker.open_session(&lookup, &keys.key, &keys.secret).await.map_err(|e| {
        let mut not_opened = not_opened(&e);
        if not_opened.is_refused {
            let hint = " Check the key and the secret: they must be the Interactive ones, not those of Market Data.";
            not_opened.words.push_str(hint);
        }
        not_opened
    })?;
    Ok((login, lookup.api))
}

fn not_opened(error: &XtsError) -> NotOpened {
    NotOpened { is_refused: error.is_for_good(), words: broker_words(error) }
}

/// What went wrong at the broker, as a sentence.
pub(crate) fn broker_words(error: &XtsError) -> String {
    match error {
        XtsError::Refused { description, .. } if error.is_no_answer() => {
            format!("The server is out of order: {description}.")
        }
        XtsError::Refused { description, .. } | XtsError::SessionEnded { description, .. } => {
            format!("The broker says: “{}”.", description.trim_end_matches('.'))
        }
        XtsError::TooManyRequests => "The broker says that there were too many requests.".to_owned(),
        XtsError::Timeout { secs } => format!("The server did not answer within {secs} seconds."),
        XtsError::Unreachable(why) => format!("The server cannot be reached: {why}."),
        XtsError::Broken(why) => format!("The connection to the server broke: {why}."),
        XtsError::BadAnswer(why) => format!("The server answered something unexpected: {why}."),
    }
}

pub(super) fn spawn(shared: Arc<Shared>, mut stop: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        // Dropped with the task: a call that still runs at Quit is given up, the sessions stay for the next start.
        let mut jobs = JoinSet::new();
        loop {
            start_due(&shared, &mut jobs).await;
            while jobs.try_join_next().is_some() {}
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                () = shared.wake.notified() => {}
                _ = stop.changed() => break,
            }
        }
    })
}

async fn start_due(shared: &Arc<Shared>, jobs: &mut JoinSet<()>) {
    let now = shared.commands.clock.now();
    let mut state = shared.state.lock().await;
    let old: Vec<Uuid> =
        state.tests.iter().filter(|(_, t)| now.duration_since(t.at) > TEST_STAYS_OPEN).map(|(id, _)| *id).collect();
    for tested in old.into_iter().filter_map(|id| state.tests.remove(&id)) {
        let shared = Arc::clone(shared);
        jobs.spawn(async move { close_test(&shared, tested).await });
    }
    let mut is_changed = false;
    let tested: Vec<i64> = state.tests.values().filter_map(|tested| tested.own).collect();
    for (&id, log_in) in &mut state.log_ins {
        if log_in.is_busy || (log_in.open.is_none() && tested.contains(&id)) {
            continue;
        }
        let shared = Arc::clone(shared);
        match next_step(&log_in.known(), now, &shared.days) {
            Step::Wait => {}
            Step::Forget => {
                log_in.open = None;
                is_changed = true;
                jobs.spawn(async move { keys::forget_session(&shared.keys, id).await });
            }
            Step::LogIn => {
                log_in.is_busy = true;
                jobs.spawn(async move {
                    // Refusals and silence are noted in the record and shown on the page.
                    let _ = log_in_once(&shared, id, None).await;
                    not_busy(&shared, id).await;
                });
            }
            Step::Check => {
                log_in.is_busy = true;
                log_in.last_check = Some(now);
                jobs.spawn(async move {
                    read_funds(&shared, id).await;
                    not_busy(&shared, id).await;
                });
            }
        }
    }
    drop(state);
    if is_changed {
        shared.changed();
    }
}

async fn not_busy(shared: &Shared, id: i64) {
    if let Some(log_in) = shared.state.lock().await.log_ins.get_mut(&id) {
        log_in.is_busy = false;
    }
}

/// A test whose session nobody took over is logged out at the broker.
pub(super) async fn close_test(shared: &Shared, tested: TestedLogIn) {
    if tested.is_live {
        return;
    }
    match InteractiveClient::new(tested.server.clone(), &shared.tls) {
        Ok(broker) => close(&broker, &tested.session()).await,
        Err(e) => tracing::warn!(event = "xts.not_logged_out", error = %e, "A test could not be logged out"),
    }
}

/// Ends a session at the broker. The app is done with it, whatever the broker answers.
pub(super) async fn close(broker: &InteractiveClient, session: &ApiSession) {
    if let Err(e) = broker.log_out(session).await {
        tracing::warn!(event = "xts.not_logged_out", reason = e.code(), error = %e, "The broker did not confirm the log out");
    }
}

fn who(person: Option<&Person>) -> Who {
    person.map_or(Who::System, Into::into)
}

pub(super) fn no_such_log_in() -> Problem {
    Problem::new(404, "log_in.unknown", "This log in is not there any more.", Uuid::new_v4())
}

struct LogInNow {
    turn: Arc<Mutex<()>>,
    broker: InteractiveClient,
    saved: SavedLogIn,
    is_open: bool,
    /// A person has a test of its saved key open, whose session a log in would end.
    is_tested: bool,
}

async fn find(shared: &Shared, id: i64) -> Result<LogInNow, Problem> {
    let state = shared.state.lock().await;
    let log_in = state.log_ins.get(&id).ok_or_else(no_such_log_in)?;
    Ok(LogInNow {
        turn: Arc::clone(&log_in.turn),
        broker: log_in.broker.clone(),
        saved: log_in.saved.clone(),
        is_open: log_in.open.is_some(),
        is_tested: state.tests.values().any(|tested| tested.own == Some(id)),
    })
}

/// Logs in with the saved key. A key that opens the log in of somebody else is not used: the clients of this one would
/// be traded there.
async fn open_own(
    broker: &InteractiveClient,
    saved: &SavedLogIn,
    keys: &Keys,
) -> Result<(InteractiveLogin, ApiAddress), NotOpened> {
    let (login, api) = open(broker, saved.api_version.as_ref(), keys).await?;
    if login.user_id == saved.user_id {
        return Ok((login, api));
    }
    close(broker, &ApiSession { api, token: login.token }).await;
    Err(NotOpened { is_refused: true, words: other_user(&login.user_id, &saved.user_id) })
}

/// Why a log in that worked is not used.
pub(crate) fn other_user(opened: &str, saved: &str) -> String {
    format!("The saved key opened {opened}, not {saved}. Type the key again under Change.")
}

/// Logs in with the saved key. Without a person it is the app itself, which gives way when a person was faster.
pub(super) async fn log_in_once(shared: &Shared, id: i64, person: Option<&Person>) -> Result<(), Problem> {
    let turn = find(shared, id).await?.turn;
    let _turn = turn.lock().await;
    let LogInNow { broker, saved, is_open, is_tested, .. } = find(shared, id).await?;
    if is_open || (person.is_none() && (is_tested || saved.out.is_some())) {
        return Ok(());
    }
    if let Some(log_in) = shared.state.lock().await.log_ins.get_mut(&id) {
        log_in.last_try = Some(shared.commands.clock.now());
    }
    let opened = match keys::load_keys(&shared.keys, &keys::keys_entry(id), &saved.owner()).await {
        Ok(Some(keys)) => open_own(&broker, &saved, &keys).await,
        Ok(None) => {
            let words = "The key is not in the key store of the main PC. Type it again under Change.".to_owned();
            Err(NotOpened { is_refused: true, words })
        }
        Err(e) => Err(NotOpened { is_refused: false, words: format!("The key cannot be read: {e}.") }),
    };
    let now = shared.commands.clock.now();
    match opened {
        Ok((login, api)) => {
            let session = ApiSession { api, token: login.token.clone() };
            let answer = with_answer(saved, &login);
            let words = answer.words();
            let action = Action::done(now, who(person), ActionCode::XtsLoggedIn, words, Uuid::new_v4());
            if let Err(e) = save_answer(shared, &answer, &action).await {
                // No record, no action.
                close(&broker, &session).await;
                return Err(shared.commands.database_problem(&e));
            }
            let mut state = shared.state.lock().await;
            state.note(now, format!("{} logged in", answer.name));
            let kept = answer.clone();
            if let Some(log_in) = state.log_ins.get_mut(&id) {
                log_in.saved = answer;
                log_in.opened(session.clone(), now);
            }
            drop(state);
            keys::keep_session(&shared.keys, &kept, &session, now).await;
            tracing::info!(event = "xts.logged_in", log_in_id = id, "Logged in to XTS");
            shared.changed();
            shared.wake.notify_one();
            Ok(())
        }
        Err(not_opened) => {
            let trace_id = Uuid::new_v4();
            did_not_open(shared, id, person, &not_opened, now, trace_id).await;
            let (status, code) = if not_opened.is_refused { (422, "xts.refused") } else { (503, "xts.no_answer") };
            Err(Problem::new(status, code, not_opened.words, trace_id))
        }
    }
}

/// What the broker's answer says about the key now.
pub(super) fn with_answer(saved: SavedLogIn, login: &InteractiveLogin) -> SavedLogIn {
    SavedLogIn {
        user_id: login.user_id.clone(),
        kind: login.kind,
        client_codes: login.client_codes.clone(),
        segments: login.segments.clone(),
        out: None,
        ..saved
    }
}

async fn save_answer(shared: &Shared, saved: &SavedLogIn, action: &Action) -> Result<(), sqlx::Error> {
    let mut tx = shared.commands.pool.begin().await?;
    store::save_answer(&mut tx, saved).await?;
    actions::save(&mut tx, action).await?;
    tx.commit().await
}

/// Shows and records why a log in did not open. The app's own tries every 30 seconds are recorded once.
async fn did_not_open(
    shared: &Shared,
    id: i64,
    person: Option<&Person>,
    why: &NotOpened,
    now: Timestamp,
    trace_id: Uuid,
) {
    let mut state = shared.state.lock().await;
    let Some(log_in) = state.log_ins.get_mut(&id) else { return };
    tracing::warn!(event = "xts.not_logged_in", log_in_id = id, refused = why.is_refused, trace_id = %trace_id.simple(), problem = %why.words, "Could not log in to XTS");
    let is_new = if why.is_refused {
        log_in.trouble = None;
        log_in.saved.out = Some(Out { why: StaysOut::KeyRefused, since: now, words: Some(why.words.clone()) });
        true
    } else {
        log_in.no_answer(now, why.words.clone())
    };
    let saved = log_in.saved.clone();
    drop(state);
    shared.changed();
    if !is_new && person.is_none() {
        return;
    }
    let reason = if why.is_refused { "refused_by_broker" } else { "no_answer" };
    let details = format!("{}: {}", saved.words(), why.words);
    let action = Action::done(now, who(person), ActionCode::XtsLoggedIn, details, trace_id).refused(reason);
    if let Err(e) = save_answer(shared, &saved, &action).await {
        shared.commands.not_saved(&action, &e);
    }
}

/// A person logs a log in out: it stays out until a person logs it in (rule 8).
pub(super) async fn log_out(shared: &Shared, id: i64, person: &Person) -> Result<(), Problem> {
    let turn = find(shared, id).await?.turn;
    let _turn = turn.lock().await;
    let LogInNow { broker, saved, .. } = find(shared, id).await?;
    if saved.out.as_ref().is_some_and(|out| out.why == StaysOut::LoggedOut) {
        return Ok(());
    }
    let now = shared.commands.clock.now();
    let saved = SavedLogIn { out: Some(Out { why: StaysOut::LoggedOut, since: now, words: None }), ..saved };
    let action = Action::done(now, person.into(), ActionCode::XtsLoggedOut, saved.words(), Uuid::new_v4());
    save_answer(shared, &saved, &action).await.map_err(|e| shared.commands.database_problem(&e))?;
    let mut state = shared.state.lock().await;
    state.note(now, format!("{} logged out", saved.name));
    let open = state.log_ins.get_mut(&id).and_then(|log_in| {
        log_in.saved = saved;
        log_in.trouble = None;
        log_in.open.take()
    });
    drop(state);
    keys::forget_session(&shared.keys, id).await;
    shared.changed();
    if let Some(open) = open {
        close(&broker, &open.session).await;
    }
    Ok(())
}

/// Reads the funds of each client of a log in, one a second. The first answer also shows whether the session lives.
async fn read_funds(shared: &Shared, id: i64) {
    let (broker, open, asked, name) = {
        let state = shared.state.lock().await;
        let Some(log_in) = state.log_ins.get(&id) else { return };
        let Some(open) = log_in.open.clone() else { return };
        let saved = &log_in.saved;
        let mut asked: Vec<(Option<i64>, Option<String>)> = state
            .clients_of(id)
            .map(|client| (Some(client.id), saved.named(&client.account).map(str::to_owned)))
            .collect();
        if asked.is_empty() {
            // Without a client the funds of the key's first account show that the session lives.
            asked.push((None, first_account(saved)));
        }
        (log_in.broker.clone(), open, asked, saved.name.clone())
    };
    for (client, named) in asked {
        let answer = broker.balance(&open.session, named.as_deref()).await;
        let now = shared.commands.clock.now();
        let mut state = shared.state.lock().await;
        // Meanwhile a person logged out or in.
        let Some(log_in) = state.log_ins.get_mut(&id).filter(|log_in| log_in.is_open(open.no)) else { return };
        match answer {
            Ok(available) => {
                log_in.last_answer = Some(now);
                log_in.trouble = None;
                if let Some(client) = client {
                    state.funds.insert(client, Funds { available, at: now });
                    state.funds_refused.remove(&client);
                    state.note(now, format!("{name}: funds read"));
                }
            }
            Err(XtsError::SessionEnded { .. }) => {
                drop(state);
                ended(shared, id, &open).await;
                return;
            }
            Err(e) if e.is_no_answer() => {
                tracing::warn!(event = "xts.funds_no_answer", log_in_id = id, reason = e.code(), error = %e, "The funds could not be read");
                log_in.no_answer(now, broker_words(&e));
                drop(state);
                shared.changed();
                return;
            }
            Err(e) => {
                tracing::warn!(event = "xts.funds_refused", log_in_id = id, client_id = client, reason = e.code(), error = %e, "The funds of a client could not be read");
                log_in.last_answer = Some(now);
                if let Some(client) = client {
                    state.funds_refused.insert(client, broker_words(&e));
                }
            }
        }
        drop(state);
        shared.changed();
    }
}

fn first_account(saved: &SavedLogIn) -> Option<String> {
    use crate::brokers::xts::interactive::KeyKind;
    let own_account = || domain::accounts::Account::Pro.at_broker().to_owned();
    (saved.kind == KeyKind::Dealer).then(|| saved.client_codes.first().cloned().unwrap_or_else(own_account))
}

/// The broker no longer knows the session (rule 6).
pub(super) async fn ended(shared: &Shared, id: i64, open: &Open) {
    let now = shared.commands.clock.now();
    let mut state = shared.state.lock().await;
    let Some(log_in) = state.log_ins.get_mut(&id).filter(|log_in: &&mut LogIn| log_in.is_open(open.no)) else {
        return;
    };
    log_in.open = None;
    let why = why_ended(open.since, now);
    log_in.saved.out = why.map(|why| Out { why, since: now, words: None });
    let saved = log_in.saved.clone();
    if why.is_some() {
        state.note(now, format!("{} was logged out by another program", saved.name));
    }
    drop(state);
    keys::forget_session(&shared.keys, id).await;
    shared.changed();
    if why.is_some() {
        tracing::warn!(event = "xts.key_taken", log_in_id = id, "Another program logged in with the key");
        let action = Action::done(now, Who::System, ActionCode::XtsKeyTaken, saved.words(), Uuid::new_v4());
        match save_answer(shared, &saved, &action).await {
            Ok(()) => shared.commands.bus.publish(EngineEvent::ActionsChanged),
            Err(e) => shared.commands.not_saved(&action, &e),
        }
    }
}
