//! The running engine: the handle the desktop shell holds after a successful start.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use domain::ist::ist_day;
use domain::rights::Permission;
use serde::Serialize;
use sqlx::PgPool;
use tokio::sync::{Mutex, Notify, broadcast, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::access::{Access, SessionId};
use crate::accounts::Accounts;
use crate::actions::read::{ActionsPage, ActionsQuery};
use crate::actions::{self, Action, ActionCode, Who};
use crate::clock::Clock;
use crate::command::Commands;
use crate::corrections::Corrections;
use crate::daily::Daily;
use crate::dashboard::{self, DashboardView};
use crate::downloads::Downloads;
use crate::events::{EngineEvent, EventBus};
use crate::guide::Guide;
use crate::health::{DatabaseHealth, Health};
use crate::market_data::MarketData;
use crate::masters::Masters;
use crate::mirroring::Mirroring;
use crate::office::Office;
use crate::platform::db;
use crate::platform::logfile::read::{self as log_read, LogPage, LogQuery};
use crate::platform::one_copy::OneCopy;
use crate::platform::own_database::OwnDatabase;
use crate::problem::Problem;
use crate::problems::Problems;
use crate::problems::watch::{self as problem_watch, Watched};
use crate::risk::Risk;
use crate::support::problem_file::{self, ProblemDraft, Sources};
use crate::support::{self, VersionView};
use crate::users::Users;

/// How often sessions without use are looked for (rule 7: 12 hours, so a minute more or less does not matter).
const IDLE_CHECK: Duration = Duration::from_secs(30);

/// "About this version": what to copy when reporting a problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct About {
    pub version: String,
    pub commit: String,
    pub built_at: String,
    /// Such as "PostgreSQL 18.7 on 127.0.0.1:54440".
    pub database: String,
    pub data_folder: PathBuf,
    pub log_folder: PathBuf,
    pub log_level: &'static str,
}

/// A started engine. Cheap to clone; every clone is the same engine.
#[derive(Debug, Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

/// An engine that does not keep the app running, for the office PCs' door, which is a part of the engine itself.
#[derive(Debug, Clone)]
pub(crate) struct WeakEngine(Weak<Inner>);

impl WeakEngine {
    pub fn upgrade(&self) -> Option<Engine> {
        self.0.upgrade().map(|inner| Engine { inner })
    }
}

#[derive(Debug)]
struct Inner {
    pool: PgPool,
    clock: Arc<dyn Clock>,
    bus: EventBus,
    health: watch::Receiver<DatabaseHealth>,
    wake_health: Arc<Notify>,
    about: About,
    access: Access,
    users: Users,
    masters: Masters,
    accounts: Accounts,
    market_data: MarketData,
    mirroring: Mirroring,
    problems: Problems,
    risk: Risk,
    corrections: Corrections,
    daily: Daily,
    office: Office,
    /// The app's own database (an installed copy), stopped last.
    own_database: Option<OwnDatabase>,
    running: Mutex<Option<Running>>,
}

/// The parts that stop at shutdown.
#[derive(Debug)]
struct Running {
    health_task: JoinHandle<()>,
    idle_task: JoinHandle<()>,
    /// Read the masters' files, keep the XTS log ins open, follow prices, load the contract list, mirror, and watch
    /// the limits and for problems.
    service_tasks: Vec<JoinHandle<()>>,
    stop: watch::Sender<bool>,
    /// Given back when everything has stopped, so another copy can start.
    one_copy: OneCopy,
}

/// Everything a started engine is made of; built by start-up.
#[derive(Debug)]
pub(crate) struct Parts {
    pub pool: PgPool,
    pub clock: Arc<dyn Clock>,
    pub bus: EventBus,
    pub health: watch::Receiver<DatabaseHealth>,
    pub wake_health: Arc<Notify>,
    pub about: About,
    pub access: Access,
    pub users: Users,
    pub masters: Masters,
    pub accounts: Accounts,
    pub market_data: MarketData,
    pub mirroring: Mirroring,
    pub problems: Problems,
    pub risk: Risk,
    pub corrections: Corrections,
    pub daily: Daily,
    pub office: Office,
    pub own_database: Option<OwnDatabase>,
    pub health_task: JoinHandle<()>,
    pub stop: watch::Sender<bool>,
    pub one_copy: OneCopy,
}

impl Engine {
    pub(crate) fn assemble(parts: Parts) -> Self {
        let mut service_tasks = vec![parts.masters.spawn(&parts.stop), parts.accounts.spawn(&parts.stop)];
        service_tasks.extend(parts.market_data.spawn(&parts.stop));
        service_tasks.extend(parts.mirroring.spawn(&parts.stop));
        service_tasks.extend(parts.corrections.spawn(&parts.stop));
        let watched = Watched {
            problems: parts.problems.clone(),
            masters: parts.masters.clone(),
            accounts: parts.accounts.clone(),
            market_data: parts.market_data.clone(),
        };
        service_tasks.push(problem_watch::spawn(watched, &parts.stop));
        service_tasks.push(parts.daily.spawn(&parts.stop));
        let inner = Arc::new_cyclic(|weak| {
            service_tasks.push(parts.office.spawn(WeakEngine(weak.clone()), &parts.stop));
            let running = Running {
                health_task: parts.health_task,
                idle_task: end_idle_sessions(parts.access.clone(), parts.stop.subscribe()),
                service_tasks,
                stop: parts.stop,
                one_copy: parts.one_copy,
            };
            Inner {
                pool: parts.pool,
                clock: parts.clock,
                bus: parts.bus,
                health: parts.health,
                wake_health: parts.wake_health,
                about: parts.about,
                access: parts.access,
                users: parts.users,
                masters: parts.masters,
                accounts: parts.accounts,
                market_data: parts.market_data,
                mirroring: parts.mirroring,
                problems: parts.problems,
                risk: parts.risk,
                corrections: parts.corrections,
                daily: parts.daily,
                office: parts.office,
                own_database: parts.own_database,
                running: Mutex::new(Some(running)),
            }
        });
        Self { inner }
    }

    /// Events as they happen, for the window.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.inner.bus.subscribe()
    }

    pub fn health(&self) -> Health {
        Health { database: self.inner.health.borrow().clone() }
    }

    /// Checks the database now instead of at the next 5-second look.
    pub fn check_database_now(&self) {
        self.inner.wake_health.notify_one();
    }

    /// Users, log in and log out.
    pub fn users(&self) -> &Users {
        &self.inner.users
    }

    /// The masters and their trade files.
    pub fn masters(&self) -> &Masters {
        &self.inner.masters
    }

    /// The client accounts and the XTS log ins.
    pub fn accounts(&self) -> &Accounts {
        &self.inner.accounts
    }

    /// Prices and the daily contract list.
    pub fn market_data(&self) -> &MarketData {
        &self.inner.market_data
    }

    /// What goes from the masters to their clients.
    pub fn mirroring(&self) -> &Mirroring {
        &self.inner.mirroring
    }

    /// What went wrong and what to do.
    pub fn problems(&self) -> &Problems {
        &self.inner.problems
    }

    /// The largest loss and profit of each client's day.
    pub fn risk(&self) -> &Risk {
        &self.inner.risk
    }

    /// The master and its clients side by side, and the orders that put a difference right.
    pub fn corrections(&self) -> &Corrections {
        &self.inner.corrections
    }

    /// The end of the day, the backups and what else the app does by itself.
    pub fn daily(&self) -> &Daily {
        &self.inner.daily
    }

    /// The office PCs that work with this app over the network.
    pub fn office(&self) -> &Office {
        &self.inner.office
    }

    /// What a new office still needs before it can start in TEST.
    pub fn guide(&self) -> Guide {
        let inner = &self.inner;
        Guide {
            commands: self.commands(),
            masters: inner.masters.clone(),
            accounts: inner.accounts.clone(),
            market_data: inner.market_data.clone(),
            mirroring: inner.mirroring.clone(),
            daily: inner.daily.clone(),
        }
    }

    /// Orders, master trades, positions and actions as an Excel file.
    pub fn downloads(&self) -> Downloads {
        let mirroring = self.inner.mirroring.clone();
        Downloads { commands: self.commands(), mirroring, days: crate::calendar::trading_days() }
    }

    fn commands(&self) -> Commands {
        let inner = &self.inner;
        Commands {
            pool: inner.pool.clone(),
            clock: Arc::clone(&inner.clock),
            bus: inner.bus.clone(),
            access: inner.access.clone(),
            wake_health: Arc::clone(&inner.wake_health),
        }
    }

    /// The person used the window, so the 12 hours of rule 7 start again.
    pub fn used(&self, session: SessionId) {
        self.inner.access.used(session);
    }

    pub fn about(&self, session: SessionId) -> Result<About, Problem> {
        self.inner.access.allow(session, Permission::OwnAccount)?;
        Ok(self.inner.about.clone())
    }

    /// The section Version of the Settings page. It works without the database too.
    pub async fn version(&self, session: SessionId) -> Result<VersionView, Problem> {
        let about = self.about(session)?;
        let database = support::database_size(&self.inner.pool)
            .await
            .inspect_err(
                |e| tracing::warn!(event = "version.no_size", error = %e, "Could not read the size of the database"),
            )
            .ok();
        let free_disk = dashboard::free_disk(&about.data_folder);
        Ok(VersionView { about, database, free_disk, changes: support::changes::versions() })
    }

    /// The name that the file window suggests for the problem file.
    pub fn problem_file_name(&self) -> String {
        problem_file::name(self.inner.clock.now())
    }

    /// One file with the logs and the state of the app, for the person who helps. It needs the database: without it the
    /// app does not know every name that must be hidden.
    pub async fn save_problem_file(
        &self,
        session: SessionId,
        draft: &ProblemDraft,
        path: &Path,
    ) -> Result<(), Problem> {
        let inner = &self.inner;
        let sources = Sources {
            commands: self.commands(),
            about: &inner.about,
            health: self.health(),
            masters: &inner.masters,
            accounts: &inner.accounts,
            market_data: &inner.market_data,
            daily: &inner.daily,
            office: &inner.office,
            mirroring: &inner.mirroring,
            problems: &inner.problems,
            own_database: inner.own_database.as_ref(),
        };
        problem_file::save(sources, session, draft, path).await
    }

    /// Where the app log is; the shell opens it in Windows.
    pub fn log_folder(&self) -> PathBuf {
        self.inner.about.log_folder.clone()
    }

    pub async fn dashboard(&self, session: SessionId) -> Result<DashboardView, Problem> {
        self.inner.access.allow(session, Permission::SeePages)?;
        let today = ist_day(self.inner.clock.now());
        dashboard::view(&self.inner.pool, today, &self.inner.about.data_folder)
            .await
            .map_err(|e| self.unreadable("dashboard.unavailable", "the Dashboard", &e))
    }

    /// The Actions tab.
    pub async fn actions(&self, session: SessionId, query: &ActionsQuery) -> Result<ActionsPage, Problem> {
        self.inner.access.allow(session, Permission::SeePages)?;
        actions::read::page(&self.inner.pool, query)
            .await
            .map_err(|e| self.unreadable("actions.unavailable", "the actions", &e))
    }

    /// The App log tab. It works without the database, to see why that stopped.
    pub async fn app_log(&self, session: SessionId, query: LogQuery) -> Result<LogPage, Problem> {
        self.inner.access.allow(session, Permission::SeePages)?;
        let folder = self.inner.about.log_folder.clone();
        let read = tokio::task::spawn_blocking(move || log_read::page(&folder, &query)).await;
        read.map_err(std::io::Error::other).and_then(|page| page).map_err(|e| {
            let trace_id = Uuid::new_v4();
            tracing::warn!(event = "app_log.unavailable", trace_id = %trace_id.simple(), error = %e, "Could not read the app log");
            Problem::new(500, "app_log.unavailable", format!("Could not read the app log: {e}."), trace_id)
        })
    }

    fn unreadable(&self, code: &'static str, what: &str, e: &sqlx::Error) -> Problem {
        let trace_id = Uuid::new_v4();
        tracing::warn!(event = code, trace_id = %trace_id.simple(), error = %e, "Could not read {what}");
        if db::is_connection_error(e) {
            self.check_database_now();
        }
        Problem::new(503, code, format!("Could not read {what}: {}.", db::describe(e)), trace_id)
    }

    /// Stops in order: `Stopped` saved, connections closed, the app's own database stopped, the lock given back
    /// (standard 9.8). Calling it again does nothing.
    pub async fn shutdown(&self) {
        let Some(running) = self.inner.running.lock().await.take() else {
            return;
        };
        // First, so the database is not started again while it stops.
        let _ = running.stop.send(true);
        let _ = running.health_task.await;
        let _ = running.idle_task.await;
        for task in running.service_tasks {
            let _ = task.await;
        }
        let trace_id = Uuid::new_v4();
        let details = format!("Version {}", self.inner.about.version);
        let action = Action::done(self.inner.clock.now(), Who::System, ActionCode::Stopped, details, trace_id);
        let saved = async {
            let mut conn = self.inner.pool.acquire().await?;
            actions::save(&mut conn, &action).await
        };
        if let Err(e) = saved.await {
            tracing::error!(event = "actions.not_saved", trace_id = %trace_id.simple(), error = %e, "Could not save the stop");
        }
        self.inner.pool.close().await;
        if let Some(own_database) = &self.inner.own_database {
            own_database.stop().await;
        }
        tracing::info!(event = "app.stop", trace_id = %trace_id.simple(), "Stopped");
        drop(running.one_copy);
    }
}

fn end_idle_sessions(access: Access, mut stop: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = tokio::time::sleep(IDLE_CHECK) => { access.end_idle(); }
                _ = stop.changed() => break,
            }
        }
    })
}
