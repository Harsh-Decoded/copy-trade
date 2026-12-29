//! What a person switches in LIVE (brief of part 6): TEST or LIVE, the kill switch, Cancel, and Allow again after a
//! refused order.

use domain::mirroring::{CancelWhy, ClientPosition};
use domain::rights::Permission;
use jiff::Timestamp;
use sqlx::PgConnection;
use uuid::Uuid;

use super::state::{Killed, Place, Position, Run, RunState, State};
use super::{Mirroring, orders, problems_of, store};
use crate::access::{Person, SessionId};
use crate::actions::{self, Action, ActionCode, Who};
use crate::command::wrong_field;
use crate::events::EngineEvent;
use crate::platform::config::Mode;
use crate::problem::Problem;

/// What a person types before real orders can go out.
const TYPED: &str = "LIVE";
const KILLED: &str = "Cancelled by the kill switch";
const CANCELLED: &str = "Cancelled by hand";

fn conflict(code: &'static str, words: impl Into<String>) -> Problem {
    Problem::new(409, code, words, Uuid::new_v4())
}

/// Presses the kill switch (rule 19): mirroring stops, nothing more goes out for anyone, and everything that waits at a
/// broker is cancelled. Without a person the app presses it itself.
pub(super) async fn kill_now(
    conn: &mut PgConnection,
    state: &mut State,
    by: Option<&Person>,
    words: &str,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    if state.run.killed.is_some() {
        return Ok(());
    }
    let by_id = by.map(|person| &person.user_id);
    let name = by.map(|person| person.name.clone());
    if state.run.run != Run::Stopped {
        let words = Some("The kill switch was pressed".to_owned());
        state.run = RunState { run: Run::Stopped, since: now, by: name.clone(), words, ..state.run.clone() };
        store::save_run_state(conn, &state.run, by_id).await?;
    }
    let killed = Killed { since: now, by: name, words: words.to_owned() };
    store::save_killed(conn, Some(&killed), by_id).await?;
    state.run.killed = Some(killed);
    cancel_everything(conn, state, KILLED, now).await?;
    let who = by.map_or(Who::System, Into::into);
    let action = Action::done(now, who, ActionCode::KillSwitchOn, words, Uuid::new_v4());
    actions::save(conn, &action).await?;
    tracing::warn!(event = "kill_switch.on", by_the_app = by.is_none(), "The kill switch is on");
    Ok(())
}

/// Every order and every entry that waits. The desk asks the brokers.
async fn cancel_everything(
    conn: &mut PgConnection,
    state: &mut State,
    words: &str,
    now: Timestamp,
) -> Result<usize, sqlx::Error> {
    let held_back: Vec<Place> = state.held_back.keys().cloned().collect();
    let number = held_back.len() + state.on_their_way.len();
    if !held_back.is_empty() {
        let names: std::collections::HashMap<i64, String> =
            store::client_names(&mut *conn).await?.into_iter().collect();
        for place in held_back {
            let name = names.get(&place.client_id).map_or("A client", String::as_str);
            orders::give_up(conn, state, &place, name, words, now).await?;
        }
    }
    for order in &mut state.on_their_way {
        order.working.take_out(CancelWhy::ByHand);
        order.cancel_words = Some(words.to_owned());
    }
    Ok(number)
}

/// They count as closed at the last price that is known, so that the report of the day still has their result.
async fn clear_pretend_positions(conn: &mut PgConnection, state: &State, now: Timestamp) -> Result<(), sqlx::Error> {
    if state.positions.is_empty() {
        return Ok(());
    }
    for (place, position) in state.positions.iter().filter(|(_, position)| position.is_held()) {
        let price = position.last.unwrap_or(position.ledger.average);
        let ledger = position.ledger.fill(-position.ledger.units, price);
        let nothing = ClientPosition { is_waiting: position.rules.is_waiting, ..ClientPosition::default() };
        let cleared = Position { rules: nothing, ledger, left_open: 0, ..position.clone() };
        store::save_position(conn, Mode::Test, place, &cleared, now).await?;
    }
    store::end_day(conn, Mode::Test, state.run.day, now).await?;
    store::delete_positions(conn, Mode::Test).await
}

impl Mirroring {
    /// Works out a change of the state and saves it with its action.
    async fn done(
        &self,
        tx: sqlx::Transaction<'static, sqlx::Postgres>,
        state: &mut State,
        next: State,
    ) -> Result<(), Problem> {
        self.shared.keep(tx, state, next).await.map_err(|e| self.commands().database_problem(&e))
    }

    fn told(&self) {
        self.shared.wake_desk.notify_one();
        self.shared.changed();
        self.commands().bus.publish(EngineEvent::ActionsChanged);
    }

    /// Switches the whole app between TEST and LIVE (rules 1 and 2).
    pub async fn switch_mode(&self, session: SessionId, to: Mode, typed: &str) -> Result<(), Problem> {
        let commands = self.commands();
        let person = commands.gate(session, Permission::ChangeSettings, ActionCode::ModeSwitched).await?;
        if to == Mode::Live && typed.trim() != TYPED {
            return Err(wrong_field("typed", format!("Type {TYPED} in capital letters.")));
        }
        let mut state = self.shared.state.lock().await;
        let from = state.run.mode;
        if from == to {
            return Err(conflict("mirroring.changed_meanwhile", format!("The app is in {} already.", to.words())));
        }
        if state.run.run != Run::Stopped {
            return Err(conflict("mirroring.runs", "Stop mirroring first."));
        }
        if !state.on_their_way.is_empty() || !state.held_back.is_empty() {
            return Err(conflict("mirroring.orders_open", "Orders are still on their way. Wait, or cancel them."));
        }
        let held = state.positions.values().filter(|position| position.is_held()).count();
        if from == Mode::Live && held > 0 {
            let words = format!("Clients still hold {held} positions from LIVE. Close them first.");
            return Err(conflict("mirroring.positions_open", words));
        }
        let now = commands.clock.now();
        let saved = async {
            let pool = &commands.pool;
            let positions = store::positions(pool, to).await?;
            let mut next = state.clone();
            next.positions = positions;
            next.refusal_stops = store::refusal_stops(pool, to).await?;
            next.followed += 1;
            next.run = RunState {
                mode: to,
                run: Run::Stopped,
                since: now,
                by: Some(person.name.clone()),
                words: None,
                ..state.run.clone()
            };
            let mut tx = pool.begin().await?;
            store::save_run_state(&mut tx, &next.run, Some(&person.user_id)).await?;
            let mut details = format!("From {} to {}", from.words(), to.words());
            if from == Mode::Test {
                clear_pretend_positions(&mut tx, &state, now).await?;
                if held > 0 {
                    details.push_str(&format!(". {held} pretend positions were cleared"));
                }
            }
            let action = Action::done(now, (&person).into(), ActionCode::ModeSwitched, details, Uuid::new_v4());
            actions::save(&mut tx, &action).await?;
            Ok((tx, next))
        };
        let (tx, next) = saved.await.map_err(|e| commands.database_problem(&e))?;
        self.done(tx, &mut state, next).await?;
        drop(state);
        tracing::warn!(event = "mode.switched", mode = to.as_str(), "The app was switched between TEST and LIVE");
        self.told();
        Ok(())
    }

    /// The kill switch (rule 19). Also in TEST.
    pub async fn kill(&self, session: SessionId) -> Result<(), Problem> {
        let commands = self.commands();
        let person = commands.gate(session, Permission::DailyWork, ActionCode::KillSwitchOn).await?;
        let mut state = self.shared.state.lock().await;
        let mut next = state.clone();
        let words = format!("Pressed by {}", person.name);
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            kill_now(&mut tx, &mut next, Some(&person), &words, commands.clock.now()).await?;
            Ok(tx)
        };
        let tx = saved.await.map_err(|e| commands.database_problem(&e))?;
        self.done(tx, &mut state, next).await?;
        drop(state);
        self.told();
        Ok(())
    }

    /// Mirroring stays stopped; a person starts it.
    pub async fn release(&self, session: SessionId) -> Result<(), Problem> {
        let commands = self.commands();
        let person = commands.gate(session, Permission::ChangeSettings, ActionCode::KillSwitchOff).await?;
        let mut state = self.shared.state.lock().await;
        let Some(killed) = state.run.killed.clone() else { return Ok(()) };
        let now = commands.clock.now();
        let action = Action::done(now, (&person).into(), ActionCode::KillSwitchOff, killed.words, Uuid::new_v4());
        let mut next = state.clone();
        next.run.killed = None;
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            store::save_killed(&mut tx, None, None).await?;
            actions::save(&mut tx, &action).await?;
            Ok(tx)
        };
        let tx = saved.await.map_err(|e| commands.database_problem(&e))?;
        self.done(tx, &mut state, next).await?;
        drop(state);
        self.told();
        Ok(())
    }

    /// Cancels one order (rule 18). It is over when the broker's order book says so.
    pub async fn cancel(&self, session: SessionId, order_id: i64) -> Result<(), Problem> {
        let commands = self.commands();
        let person = commands.gate(session, Permission::DailyWork, ActionCode::OrderCancelled).await?;
        let mut state = self.shared.state.lock().await;
        let mut next = state.clone();
        let Some(order) = next.order(order_id) else {
            return Err(conflict("order.over", "This order is over already."));
        };
        order.working.take_out(CancelWhy::ByHand);
        order.cancel_words = Some(CANCELLED.to_owned());
        let side = if order.units() > 0 { "buy" } else { "sell" };
        let details = format!("{}: {side} {} {}", order.client_name, order.units().abs(), order.place.contract);
        let now = commands.clock.now();
        let action = Action::done(now, (&person).into(), ActionCode::OrderCancelled, details, Uuid::new_v4());
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            actions::save(&mut tx, &action).await?;
            Ok(tx)
        };
        let tx = saved.await.map_err(|e| commands.database_problem(&e))?;
        self.done(tx, &mut state, next).await?;
        drop(state);
        self.told();
        Ok(())
    }

    /// Cancels every order on its way and every entry that waits for room. Mirroring goes on.
    pub async fn cancel_all(&self, session: SessionId) -> Result<(), Problem> {
        let commands = self.commands();
        let person = commands.gate(session, Permission::DailyWork, ActionCode::OrdersCancelled).await?;
        let mut state = self.shared.state.lock().await;
        let mut next = state.clone();
        let now = commands.clock.now();
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            let number = cancel_everything(&mut tx, &mut next, CANCELLED, now).await?;
            let details = if number == 1 { "1 order".to_owned() } else { format!("{number} orders") };
            let action = Action::done(now, (&person).into(), ActionCode::OrdersCancelled, details, Uuid::new_v4());
            actions::save(&mut tx, &action).await?;
            Ok(tx)
        };
        let tx = saved.await.map_err(|e| commands.database_problem(&e))?;
        self.done(tx, &mut state, next).await?;
        drop(state);
        self.told();
        Ok(())
    }

    /// New positions again after a refused order (rule 14), for one client or, with None, for everyone.
    pub async fn allow_again(&self, session: SessionId, client_id: Option<i64>) -> Result<(), Problem> {
        let commands = self.commands();
        let person = commands.gate(session, Permission::DailyWork, ActionCode::ClientAllowed).await?;
        let mut state = self.shared.state.lock().await;
        let mut next = state.clone();
        let Some(place) = next.refusal_stops.iter().position(|stop| stop.client_id == client_id) else {
            return Ok(());
        };
        let stop = next.refusal_stops.remove(place);
        let mode = next.run.mode;
        next.solved.push(problems_of::stopped_key(mode, client_id));
        let now = commands.clock.now();
        let action = Action::done(now, (&person).into(), ActionCode::ClientAllowed, stop.words, Uuid::new_v4());
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            store::end_refusal_stop(&mut tx, mode, client_id, &person.user_id, now).await?;
            actions::save(&mut tx, &action).await?;
            Ok(tx)
        };
        let tx = saved.await.map_err(|e| commands.database_problem(&e))?;
        self.done(tx, &mut state, next).await?;
        drop(state);
        self.told();
        Ok(())
    }
}
