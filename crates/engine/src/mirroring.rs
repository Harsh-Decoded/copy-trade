//! TEST mirroring (brief of part 5; the rule numbers in this module are its numbers): what the masters trade goes to
//! their clients as pretend orders. [`follow`] turns new trades into steps, [`orders`] writes and fills the orders,
//! [`start_check`] says whether mirroring can start, [`new_day`] clears what ended with a day, [`change`] is the way
//! in for a Correct or Close, and [`view`] is what the pages show. The rules themselves are in [`domain::mirroring`].
//!
//! Locks are taken in this order: the state here first, then the accounts, the masters and Market Data.

pub(crate) mod change;
mod follow;
mod live;
mod new_day;
mod on_their_way;
mod orders;
mod problems_of;
mod read;
pub(crate) mod records;
mod rules;
mod start_check;
mod state;
pub(crate) mod store;
mod switch;
pub mod view;

use std::sync::Arc;
use std::time::Duration;

use domain::ist::ist_day;
use domain::mirroring::MirrorRules;
use domain::rights::Permission;
use domain::trading_days::TradingDays;
use jiff::civil::Date;
use sqlx::{Postgres, Transaction};
use tokio::sync::{Mutex, Notify, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

pub use self::on_their_way::OnItsWay;
pub(crate) use self::orders::TAG_START;
pub use self::rules::{RulesDraft, RulesView};
pub use self::start_check::{Check, StartCheck};
pub(crate) use self::state::Place;
pub use self::state::{Run, Waits, WaitsWhy, Why};
use self::state::{RunState, State};
use crate::access::{Person, SessionId};
use crate::accounts::Accounts;
use crate::actions::{self, Action, ActionCode, Who};
use crate::command::Commands;
use crate::events::EngineEvent;
use crate::market_data::MarketData;
use crate::masters::Masters;
use crate::platform::config::Mode;
use crate::platform::logging;
use crate::problem::Problem;
use crate::problems::Problems;
use crate::risk::Risk;

/// Besides the ring of a new trade: for entries that wait, a new day and prices of new contracts.
const EVERY: Duration = Duration::from_secs(1);
/// Why clients wait after a file was counted again (rule 16).
pub(crate) const RECOUNTED: &str = "The master's position was counted again";
const CLOSED: &str = "The app was closed";
const ENDED: &str = "The app or the PC ended without warning";

#[derive(Debug)]
struct Shared {
    commands: Commands,
    days: TradingDays,
    masters: Masters,
    accounts: Accounts,
    market_data: MarketData,
    problems: Problems,
    risk: Risk,
    state: Mutex<State>,
    /// Rings when there is something for the desk that sends LIVE orders.
    wake_desk: Notify,
}

impl Shared {
    /// Saves what was worked out, then goes on from it. When saving fails nothing has changed.
    async fn keep(
        &self,
        mut tx: Transaction<'static, Postgres>,
        state: &mut State,
        mut next: State,
    ) -> Result<(), sqlx::Error> {
        let (problems, solved) = (std::mem::take(&mut next.problems), std::mem::take(&mut next.solved));
        let now = self.commands.clock.now();
        let is_solved = !solved.is_empty() && crate::problems::store::solve(&mut *tx, &solved, now).await?;
        let raised = crate::problems::store::raise_all(&mut tx, &problems, now).await?;
        tx.commit().await?;
        *state = next;
        logging::set_mode(state.run.mode);
        self.problems.tell(&raised);
        if is_solved {
            self.commands.bus.publish(EngineEvent::ProblemsChanged);
        }
        Ok(())
    }

    fn changed(&self) {
        self.commands.bus.publish(EngineEvent::MirroringChanged);
    }
}

/// Mirroring. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct Mirroring {
    shared: Arc<Shared>,
}

/// Whether anything goes out now, for the other parts of the engine and the icon near the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Door {
    pub mode: Mode,
    pub run: Run,
    pub is_killed: bool,
    /// The Indian day whose results are counted. Behind the calendar until mirroring has begun the new one.
    pub day: jiff::civil::Date,
    /// See [`State::followed`].
    pub followed: u64,
}

impl Mirroring {
    pub(crate) async fn load(
        commands: Commands,
        masters: Masters,
        accounts: Accounts,
        market_data: MarketData,
        problems: Problems,
        risk: Risk,
    ) -> Result<Self, sqlx::Error> {
        let now = commands.clock.now();
        let saved = store::run_state(&commands.pool).await?;
        let was_running = saved.as_ref().is_some_and(|saved| saved.run != Run::Stopped);
        let mut run = saved.unwrap_or_else(|| RunState {
            mode: Mode::Test,
            run: Run::Stopped,
            since: now,
            by: None,
            words: None,
            day: ist_day(now),
            killed: None,
        });
        if was_running {
            // Rule 5: a person starts it again.
            run = RunState { run: Run::Stopped, since: now, by: None, words: Some(ENDED.to_owned()), ..run };
        }
        let rules = store::rules(&commands.pool).await?;
        problems.use_alerts(rules.alerts);
        let positions = store::positions(&commands.pool, run.mode).await?;
        let mut state = State::new(run, rules, positions);
        state.refusal_stops = store::refusal_stops(&commands.pool, state.run.mode).await?;
        let mut tx = commands.pool.begin().await?;
        orders::take_back(&mut tx, &mut state, (now, commands.clock.running_for())).await?;
        store::save_run_state(&mut tx, &state.run, None).await?;
        if was_running {
            let action = Action::done(now, Who::System, ActionCode::MirroringStopped, ENDED, Uuid::new_v4());
            actions::save(&mut tx, &action).await?;
        }
        let shared = Shared {
            commands,
            days: crate::calendar::trading_days(),
            masters,
            accounts,
            market_data,
            problems,
            risk,
            state: Mutex::new(state.clone()),
            wake_desk: Notify::new(),
        };
        shared.keep(tx, &mut *shared.state.lock().await, state).await?;
        Ok(Self { shared: Arc::new(shared) })
    }

    /// Follows the masters, and the desk that sends LIVE orders.
    pub(crate) fn spawn(&self, stop: &watch::Sender<bool>) -> [JoinHandle<()>; 2] {
        [self.follow_masters(stop), live::spawn(self.clone(), stop)]
    }

    fn follow_masters(&self, stop: &watch::Sender<bool>) -> JoinHandle<()> {
        let mut stop = stop.subscribe();
        let mirroring = self.clone();
        let new_trades = self.shared.masters.new_trades();
        tokio::spawn(async move {
            let mut has_failed = false;
            loop {
                match mirroring.round().await {
                    Ok(()) => has_failed = false,
                    // Told once: nothing was changed, and the same trades come again with the next round.
                    Err(e) if !has_failed => {
                        has_failed = true;
                        mirroring.shared.commands.database_problem(&e);
                    }
                    Err(_) => {}
                }
                tokio::select! {
                    () = tokio::time::sleep(EVERY) => {}
                    () = new_trades.notified() => {}
                    _ = stop.changed() => break,
                }
            }
            mirroring.closed().await;
        })
    }

    /// One look at everything: the day, the trades of every master, and the entries that wait.
    async fn round(&self) -> Result<(), sqlx::Error> {
        let shared = &*self.shared;
        self.note_prices().await;
        let mut has_changed = new_day::begin_when_due(shared).await?;
        // What an earlier round wrote and could not send goes first.
        has_changed |= orders::send(shared, &mut *shared.state.lock().await).await?;
        for master in shared.masters.all() {
            has_changed |= follow::one_master(shared, &master).await?;
            // Before the next master, so that a long reading of one does not hold up the orders of another.
            has_changed |= orders::send(shared, &mut *shared.state.lock().await).await?;
        }
        if orders::held_back(shared).await? {
            has_changed = true;
            orders::send(shared, &mut *shared.state.lock().await).await?;
        }
        if has_changed {
            shared.market_data.also_follow(shared.state.lock().await.held_contracts());
            shared.changed();
        }
        Ok(())
    }

    /// Keeps the last price of everything that is held: the next day counts from it, and the results use it while there
    /// is no newer one. The answer says whether everything that is held has a live price.
    async fn note_prices(&self) -> bool {
        let shared = &*self.shared;
        let listed = shared.market_data.contracts(ist_day(shared.commands.clock.now())).await;
        let mut state = shared.state.lock().await;
        let mut has_all = true;
        for (place, position) in state.positions.iter_mut().filter(|(_, position)| position.is_held()) {
            let one = listed.as_ref().and_then(|listed| listed.find(&place.contract));
            let known = one.map(|one| shared.market_data.price(one)).unwrap_or_default();
            position.last = known.quote.last.or(position.last);
            // The price of a connection that has ended is still the last one known, but it is not one of now.
            has_all &= known.is_live;
        }
        has_all
    }

    /// Writes the last prices beside the positions, so that a report or a download counts with those of now. The answer
    /// is false when something that is held has no live price; then the last one that was known stays.
    pub(crate) async fn save_prices(&self) -> Result<bool, sqlx::Error> {
        let has_all = self.note_prices().await;
        let state = self.shared.state.lock().await;
        let mode = state.run.mode;
        let prices: Vec<_> =
            state.last_prices().into_iter().map(|(contract, price)| (contract.clone(), price)).collect();
        // New trades do not wait for these rows.
        drop(state);
        let mut tx = self.commands().pool.begin().await?;
        for (contract, price) in &prices {
            store::save_last_price(&mut tx, mode, contract, *price).await?;
        }
        tx.commit().await?;
        Ok(has_all)
    }

    /// The Indian day whose results are counted now.
    pub(crate) async fn day(&self) -> Date {
        self.shared.state.lock().await.run.day
    }

    /// The app ends: a person starts mirroring again (rule 5).
    async fn closed(&self) {
        let commands = self.commands();
        let mut state = self.shared.state.lock().await;
        let now = commands.clock.now();
        let action = Action::done(now, Who::System, ActionCode::MirroringStopped, CLOSED, Uuid::new_v4());
        let words = Some(CLOSED.to_owned());
        let stopped = RunState { run: Run::Stopped, since: now, by: None, words, ..state.run.clone() };
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            for (place, position) in state.positions.iter().filter(|(_, position)| position.is_held()) {
                store::save_position(&mut tx, state.run.mode, place, position, now).await?;
            }
            if state.run.run != Run::Stopped {
                store::save_run_state(&mut tx, &stopped, None).await?;
                actions::save(&mut tx, &action).await?;
            }
            tx.commit().await
        };
        if let Err(e) = saved.await {
            commands.not_saved(&action, &e);
        }
        if state.run.run != Run::Stopped {
            state.run = stopped;
        }
    }

    fn commands(&self) -> &Commands {
        &self.shared.commands
    }

    /// Whether anything goes out now. The shell asks without a session, because its icon shows it to everyone.
    pub async fn door(&self) -> Door {
        let state = self.shared.state.lock().await;
        let RunState { mode, run, day, ref killed, .. } = state.run;
        Door { mode, run, is_killed: killed.is_some(), day, followed: state.followed }
    }

    /// Why a backup cannot be restored now, in words for the person: the restore takes away everything the app counts,
    /// so nothing may be on its way to a client.
    pub(crate) async fn keeps_from_restoring(&self) -> Option<&'static str> {
        let state = self.shared.state.lock().await;
        if state.run.run != Run::Stopped {
            return Some(
                "Stop mirroring on the Dashboard first. A backup is restored only while mirroring is stopped.",
            );
        }
        (!state.on_their_way.is_empty()).then_some("An order is still on its way. Try again when it is done.")
    }

    /// The saved rules, the same for every client.
    pub(crate) async fn rules_now(&self) -> MirrorRules {
        self.shared.state.lock().await.rules.mirror.clone()
    }

    // --- Daily work ----------------------------------------------------------------------------------------------

    /// What a start would find now (rule 2).
    pub async fn start_check(&self, session: SessionId) -> Result<StartCheck, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        Ok(self.check_before_start().await)
    }

    pub(crate) async fn check_before_start(&self) -> StartCheck {
        let mode = self.door().await.mode;
        start_check::look(&self.shared, mode).await
    }

    /// Starts after the same check. Nothing older than this moment is mirrored (rule 3).
    /// `seen` is the mode that the person saw: nobody starts LIVE from a page that still says TEST.
    pub async fn start(&self, session: SessionId, seen: Mode) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, ActionCode::MirroringStarted).await?;
        let mode = self.door().await.mode;
        if mode != seen {
            let words = format!("The app is in {} now. Look again, then start.", mode.words());
            return Err(Problem::new(409, "mirroring.other_mode", words, Uuid::new_v4()));
        }
        let check = start_check::look(&self.shared, mode).await;
        if !check.can_start {
            let red: Vec<&str> = check.red().map(|one| one.title).collect();
            let words = format!("Mirroring cannot start yet. Look at: {}.", red.join(", "));
            let problem = Problem::new(409, "mirroring.not_ready", words, Uuid::new_v4());
            let now = self.commands().clock.now();
            let details = format!("Not ready: {}", red.join(", "));
            let action = Action::done(now, (&person).into(), ActionCode::MirroringStarted, details, problem.trace_id);
            self.commands().save_alone(&action.refused("not_ready")).await?;
            return Err(problem);
        }
        let yellow: Vec<&str> = check.checks.iter().filter(|one| one.is_yellow()).map(|one| one.title).collect();
        let details = if yellow.is_empty() {
            mode.words().to_owned()
        } else {
            format!("{}, with a warning about: {}", mode.words(), yellow.join(", "))
        };
        self.switch(&person, &[Run::Stopped], Run::Running, ActionCode::MirroringStarted, details).await
    }

    /// Nothing more goes out, exits included, until someone resumes (rule 4).
    pub async fn pause(&self, session: SessionId) -> Result<(), Problem> {
        self.press(session, &[Run::Running], Run::Paused, ActionCode::MirroringPaused).await
    }

    pub async fn resume(&self, session: SessionId) -> Result<(), Problem> {
        self.press(session, &[Run::Paused], Run::Running, ActionCode::MirroringResumed).await
    }

    pub async fn stop(&self, session: SessionId) -> Result<(), Problem> {
        self.press(session, &[Run::Running, Run::Paused], Run::Stopped, ActionCode::MirroringStopped).await
    }

    async fn press(&self, session: SessionId, from: &[Run], to: Run, code: ActionCode) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, code).await?;
        let mode = self.door().await.mode.words().to_owned();
        self.switch(&person, from, to, code, mode).await
    }

    async fn switch(
        &self,
        person: &Person,
        from: &[Run],
        to: Run,
        code: ActionCode,
        details: String,
    ) -> Result<(), Problem> {
        let commands = self.commands();
        let mut state = self.shared.state.lock().await;
        if !from.contains(&state.run.run) {
            let words = match state.run.run {
                Run::Stopped => "Mirroring is stopped. Press Start.",
                Run::Running => "Mirroring is running already.",
                Run::Paused => "Mirroring is paused. Press Resume.",
            };
            return Err(Problem::new(409, "mirroring.changed_meanwhile", words, Uuid::new_v4()));
        }
        if let Some(killed) = state.run.killed.as_ref().filter(|_| to == Run::Running) {
            let words = format!("The kill switch is on: {}. Release it first.", killed.words);
            return Err(Problem::new(409, "mirroring.killed", words, Uuid::new_v4()));
        }
        let now = commands.clock.now();
        let run = RunState { run: to, since: now, by: Some(person.name.clone()), words: None, ..state.run.clone() };
        let action = Action::done(now, person.into(), code, details, Uuid::new_v4());
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            store::save_run_state(&mut tx, &run, Some(&person.user_id)).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        saved.await.map_err(|e| commands.database_problem(&e))?;
        state.run = run;
        drop(state);
        self.shared.wake_desk.notify_one();
        tracing::info!(event = action.code.as_str(), trace_id = %action.trace_id.simple(), "Mirroring was switched");
        self.shared.changed();
        commands.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }
}

fn is_expired(contract: &domain::master_file::TradedContract, today: jiff::civil::Date) -> bool {
    contract.expiry().is_some_and(|expiry| expiry < today)
}
