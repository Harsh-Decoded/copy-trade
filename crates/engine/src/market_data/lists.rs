//! Loads the contract list of the four segments once a day from 08:30 IST (rules 21 and 22). One request for each
//! segment, one after the other; what is missing is asked for again every 2 minutes.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use domain::contract_list::{ContractList, ListedContract};
use domain::ist::ist_day;
use domain::log_in::is_started;
use domain::mirroring::Segment;
use jiff::SignedDuration;
use jiff::civil::Date;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::Shared;
use super::state::Loaded;
use super::store;
use super::view::grouped;
use crate::access::Person;
use crate::accounts::sessions::broker_words;
use crate::actions::{self, Action, ActionCode, Who};
use crate::brokers::ServerAddress;
use crate::brokers::xts::contracts::read_contracts;
use crate::brokers::xts::rest::XtsClient;
use crate::events::EngineEvent;
use crate::platform::config::Secret;
use crate::problem::Problem;

const EVERY: Duration = Duration::from_millis(250);
const AGAIN_AFTER: SignedDuration = SignedDuration::from_mins(2);
/// The broker answered without this segment.
const NOT_IN_ANSWER: &str = "Not in the answer";

pub(super) fn spawn(shared: Arc<Shared>, mut stop: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        tokio::select! {
            () = read_saved(&shared) => {}
            _ = stop.changed() => return,
        }
        loop {
            tokio::select! {
                () = load_when_due(&shared) => {}
                _ = stop.changed() => break,
            }
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                _ = stop.changed() => break,
            }
        }
    })
}

/// Today's list from the database, after a restart.
async fn read_saved(shared: &Shared) {
    let day = ist_day(shared.commands.clock.now());
    let pool = &shared.commands.pool;
    let read =
        async { Ok::<_, sqlx::Error>((store::lists_of(pool, day).await?, store::contracts_of(pool, day).await?)) };
    match read.await {
        Ok((loaded, _)) if loaded.is_empty() => {}
        Ok((loaded, contracts)) => {
            let list = Arc::new(ContractList::new(contracts));
            use_list(shared, day, list, loaded).await;
        }
        Err(e) => {
            tracing::warn!(event = "contracts.not_read", error = %e, "The saved contract list cannot be read; it is loaded again");
        }
    }
}

async fn use_list(shared: &Shared, day: Date, list: Arc<ContractList>, loaded: BTreeMap<Segment, Loaded>) {
    {
        let mut state = shared.state.lock().await;
        state.lists.contracts = Arc::clone(&list);
        state.lists.day = Some(day);
        state.lists.problems.retain(|segment, _| !loaded.contains_key(segment));
        state.lists.loaded.extend(loaded);
    }
    shared.masters.use_contract_list(&list).await;
    shared.changed();
    shared.wake_follower.notify_one();
}

async fn load_when_due(shared: &Shared) {
    let now = shared.commands.clock.now();
    let day = ist_day(now);
    let missing = {
        let mut state = shared.state.lock().await;
        if state.lists.day.is_some_and(|of| of != day) {
            // Rule 22: yesterday's list is not used, also not for the names in the trade files.
            state.lists = super::state::Lists::default();
            drop(state);
            shared.masters.use_contract_list(&Arc::default()).await;
            shared.changed();
            return;
        }
        let is_waiting = state.lists.last_try.is_some_and(|last| now >= last && now.duration_since(last) < AGAIN_AFTER);
        if state.open.is_none() || is_waiting || !is_started(now, &shared.days) {
            return;
        }
        state.lists.missing(day)
    };
    if !missing.is_empty() {
        // What went wrong is recorded and shown on the page.
        let _ = load(shared, &missing, None).await;
    }
}

/// Loads the lists of some segments. A person hears at once when nothing came.
pub(super) async fn load(shared: &Shared, segments: &[Segment], person: Option<&Person>) -> Result<(), Problem> {
    let _turn = shared.lists_turn.lock().await;
    let now = shared.commands.clock.now();
    let (server, token, is_again) = {
        let mut state = shared.state.lock().await;
        let (Some(saved), Some(open)) = (&state.saved, &state.open) else {
            let words = "Market Data is not logged in. Press Connect first.";
            return Err(Problem::new(409, "market_data.logged_out", words, Uuid::new_v4()));
        };
        let login = (saved.server.clone(), open.login.token.clone(), !state.lists.problems.is_empty());
        state.lists.last_try = Some(now);
        state.lists.is_loading = true;
        login
    };
    shared.changed();
    let mut loaded = BTreeMap::new();
    let mut problems = BTreeMap::new();
    for &segment in segments {
        match load_one(shared, &server, &token, segment).await {
            Ok(contracts) => {
                loaded.insert(segment, contracts);
            }
            Err(words) => {
                problems.insert(segment, words);
            }
        }
    }
    let result = take(shared, loaded, &problems, person, is_again).await;
    let mut state = shared.state.lock().await;
    state.lists.is_loading = false;
    state.lists.problems.extend(problems.clone());
    drop(state);
    shared.changed();
    result?;
    match (person, problems.into_iter().next()) {
        (Some(_), Some((segment, words))) => {
            let words = format!("{}: {words}.", segment.words()).replace("..", ".");
            Err(Problem::new(503, "contracts.not_loaded", words, Uuid::new_v4()))
        }
        _ => Ok(()),
    }
}

/// The contracts of one segment and how many lines could not be read, or why there are none.
async fn load_one(
    shared: &Shared,
    server: &ServerAddress,
    token: &Secret,
    segment: Segment,
) -> Result<(Vec<ListedContract>, usize), String> {
    let client = XtsClient::new(server.clone(), Arc::clone(&shared.tls)).map_err(|e| broker_words(&e))?;
    let text = client.master(token, &[segment]).await.map_err(|e| broker_words(&e))?;
    // A list has up to a hundred thousand lines, too many for the threads that answer the window.
    let read = tokio::task::spawn_blocking(move || read_contracts(&text)).await.map_err(|e| e.to_string())?;
    let contracts: Vec<_> = read.contracts.into_iter().filter(|c| c.contract.segment == segment).collect();
    if contracts.is_empty() { Err(NOT_IN_ANSWER.to_owned()) } else { Ok((contracts, read.unread)) }
}

/// Saves and uses what came, with one record.
async fn take(
    shared: &Shared,
    new: BTreeMap<Segment, (Vec<ListedContract>, usize)>,
    problems: &BTreeMap<Segment, String>,
    person: Option<&Person>,
    is_again: bool,
) -> Result<(), Problem> {
    let (now, trace_id) = (shared.commands.clock.now(), Uuid::new_v4());
    let day = ist_day(now);
    let who = person.map_or(Who::System, Into::into);
    let missing =
        problems.iter().map(|(segment, words)| format!("{}: {}", segment.words(), words.trim_end_matches('.')));
    let missing = missing.collect::<Vec<_>>().join(", ");
    if new.is_empty() {
        tracing::warn!(event = "contracts.not_loaded", problem = %missing, trace_id = %trace_id.simple(), "The contract list was not loaded");
        let action = Action::done(now, who, ActionCode::ContractsLoaded, missing, trace_id).refused("no_answer");
        if person.is_some() || !is_again {
            // The app's own tries every 2 minutes are recorded once.
            shared.commands.note(&action).await;
        }
        return Ok(());
    }
    let mut parts: Vec<String> = new
        .iter()
        .map(|(segment, (contracts, _))| format!("{} {}", segment.words(), grouped(contracts.len())))
        .collect();
    if !missing.is_empty() {
        parts.push(missing);
    }
    let action = Action::done(now, who, ActionCode::ContractsLoaded, parts.join(", "), trace_id);
    let mut loaded = BTreeMap::new();
    let saved = async {
        let mut tx = shared.commands.pool.begin().await?;
        for (&segment, (contracts, unread)) in &new {
            let one = Loaded { day, at: now, contracts: contracts.len(), unread: *unread };
            store::save_list(&mut tx, segment, &one, contracts).await?;
            loaded.insert(segment, one);
        }
        actions::save(&mut tx, &action).await?;
        tx.commit().await
    };
    saved.await.map_err(|e| shared.commands.database_problem(&e))?;
    shared.commands.bus.publish(EngineEvent::ActionsChanged);
    let unread: usize = new.values().map(|(_, unread)| unread).sum();
    let contracts: usize = new.values().map(|(contracts, _)| contracts.len()).sum();
    tracing::info!(event = "contracts.loaded", contracts, unread, trace_id = %trace_id.simple(), "Loaded the contract list");
    let earlier = shared.state.lock().await.lists.of(day).cloned();
    let list = tokio::task::spawn_blocking(move || {
        let kept = earlier.iter().flat_map(|list| list.iter()).filter(|c| !new.contains_key(&c.contract.segment));
        let kept: Vec<ListedContract> = kept.cloned().collect();
        Arc::new(ContractList::new(kept.into_iter().chain(new.into_values().flat_map(|(contracts, _)| contracts))))
    });
    let list = list.await.map_err(|e| {
        tracing::error!(event = "contracts.not_built", error = %e, "The contract list could not be put together");
        Problem::new(500, "contracts.not_loaded", "The contract list could not be read.", trace_id)
    })?;
    shared.state.lock().await.note(now, "Contract list loaded");
    use_list(shared, day, list, loaded).await;
    Ok(())
}
