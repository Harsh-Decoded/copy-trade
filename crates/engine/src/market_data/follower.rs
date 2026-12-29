//! Asks for the prices of the contracts that the master holds or traded today (rule 18): once a second it looks for
//! contracts that are not followed yet, held ones first, within what the broker allows.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use domain::ist::ist_day;
use domain::mirroring::Segment;
use domain::price_feed::{BETWEEN_REQUESTS, next_request, to_give_up, wait_after_refusals};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use uuid::Uuid;

use super::Shared;
use crate::brokers::ServerAddress;
use crate::brokers::xts::InstrumentRef;
use crate::brokers::xts::rest::{XtsClient, XtsError};
use crate::events::EngineEvent;
use crate::platform::config::Secret;

const EVERY: Duration = Duration::from_secs(1);

pub(super) fn spawn(shared: Arc<Shared>, mut stop: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = round(&shared) => {}
                _ = stop.changed() => break,
            }
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                () = shared.wake_follower.notified() => {}
                _ = stop.changed() => break,
            }
        }
    })
}

/// What one request asks the broker for.
struct Ask {
    session: Uuid,
    server: ServerAddress,
    token: Secret,
    give_up: Vec<InstrumentRef>,
    follow: Vec<InstrumentRef>,
}

async fn round(shared: &Shared) {
    if std::mem::take(&mut shared.prices().is_new) {
        shared.commands.bus.publish(EngineEvent::PricesChanged);
    }
    if shared.prices().connected_since.is_none() {
        return;
    }
    let Some(ask) = plan(shared).await else { return };
    let client = match XtsClient::new(ask.server.clone(), Arc::clone(&shared.tls)) {
        Ok(client) => client,
        Err(e) => {
            tracing::warn!(event = "xts.not_followed", error = %e, "Could not ask for prices");
            return;
        }
    };
    if !ask.give_up.is_empty() {
        match client.unsubscribe(&ask.token, &ask.give_up).await {
            Ok(_) => {
                answered(shared, ask.session, |open| {
                    ask.give_up.iter().for_each(|one| {
                        open.followed.remove(one);
                    });
                })
                .await
            }
            Err(e) => refused(shared, ask.session, &e).await,
        }
        return;
    }
    match client.subscribe(&ask.token, &ask.follow).await {
        Ok(subscribed) => {
            let now = shared.commands.clock.now();
            for touchline in subscribed.quotes {
                shared.prices().take(touchline, now, false);
            }
            let mut state = shared.state.lock().await;
            if !state.is_open(ask.session) {
                return;
            }
            if let Some(open) = &mut state.open {
                open.followed.extend(ask.follow);
                open.refusals = 0;
                let followed = open.followed.len();
                if let Some(remaining) = subscribed.remaining {
                    state.limit = followed + remaining as usize;
                }
            }
            drop(state);
            shared.changed();
        }
        Err(e) => {
            if e.is_for_good() {
                half_as_many(shared, ask.session, ask.follow.len()).await;
            }
            refused(shared, ask.session, &e).await;
        }
    }
}

/// The key may follow fewer than were asked for, and XTS does not say how many.
async fn half_as_many(shared: &Shared, session: Uuid, asked: usize) {
    if let Some(open) = shared.state.lock().await.open.as_mut().filter(|open| open.no == session) {
        open.most = (asked / 2).max(1);
    }
}

/// The next request, when there is one and the broker's pause has passed.
async fn plan(shared: &Shared) -> Option<Ask> {
    let today = ist_day(shared.commands.clock.now());
    let listed = {
        let state = shared.state.lock().await;
        let open = state.open.as_ref()?;
        if open.next_request.is_some_and(|at| Instant::now() < at) {
            return None;
        }
        Arc::clone(state.lists.of(today)?)
    };
    let holdings = shared.masters.holdings().await;
    let instrument = |segment: Segment, number| InstrumentRef { segment, instrument_id: number };
    let (mut held, mut traded) = (Vec::new(), Vec::new());
    for holding in holdings {
        let Some(contract) = listed.find(&holding.contract) else { continue };
        let list = if holding.is_held { &mut held } else { &mut traded };
        list.push(instrument(contract.contract.segment, contract.number));
    }
    for contract in shared.also_followed.lock().unwrap_or_else(PoisonError::into_inner).iter() {
        let Some(contract) = listed.find(contract) else { continue };
        let one = instrument(contract.contract.segment, contract.number);
        if !held.contains(&one) {
            held.push(one);
        }
    }
    for contract in shared.followed_if_possible.lock().unwrap_or_else(PoisonError::into_inner).iter() {
        let Some(contract) = listed.find(contract) else { continue };
        let one = instrument(contract.contract.segment, contract.number);
        if !held.contains(&one) && !traded.contains(&one) {
            traded.push(one);
        }
    }
    let mut state = shared.state.lock().await;
    let (limit, server) = (state.limit, state.saved.as_ref()?.server.clone());
    let open = state.open.as_mut()?;
    let give_up = to_give_up(&held, &open.followed, limit);
    let mut follow = next_request(&held, &traded, &open.followed, limit);
    follow.truncate(open.most);
    if give_up.is_empty() && follow.is_empty() {
        return None;
    }
    // Set before asking, so that the broker's pause holds whatever comes back.
    open.next_request = Some(Instant::now() + BETWEEN_REQUESTS.unsigned_abs());
    Some(Ask { session: open.no, server, token: open.login.token.clone(), give_up, follow })
}

async fn answered(shared: &Shared, session: Uuid, change: impl FnOnce(&mut super::state::Open)) {
    let mut state = shared.state.lock().await;
    if let Some(open) = state.open.as_mut().filter(|open| open.no == session) {
        change(open);
        open.refusals = 0;
    }
    drop(state);
    shared.changed();
}

/// The request goes again after a wait. An ended session shows in the stream, which ends with it.
async fn refused(shared: &Shared, session: Uuid, error: &XtsError) {
    let mut state = shared.state.lock().await;
    let Some(open) = state.open.as_mut().filter(|open| open.no == session) else { return };
    open.refusals += 1;
    let wait = wait_after_refusals(open.refusals);
    open.next_request = Some(Instant::now() + wait.unsigned_abs());
    tracing::warn!(event = "xts.not_followed", reason = error.code(), again_in_secs = wait.as_secs(), error = %error, "The broker refused a request for prices");
}
