//! Start-up (brief of part 1). Runs each check in turn (only one copy, settings, log folder, database, users) and
//! returns either the running engine or a report for the check screen (standard 9.9). An installed copy writes its
//! first settings and creates and starts its own database here. Safe to call again after a failure (Retry).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde::Serialize;
use sqlx::PgPool;
use tokio::sync::{Notify, mpsc, watch};
use tracing::Instrument;
use uuid::Uuid;

use super::config::{self, DatabaseServer, LogLevel, Secret, Settings};
use super::db::{self, HealthMonitor};
use super::disk::{self, FreeBytes};
use super::keystore::{self, KeyStore};
use super::logging::{self, LogIdentity};
use super::one_copy::OneCopy;
use super::own_database::{self, OwnDatabase, OwnDatabaseError};
use super::paths::AppPaths;
use super::tls;
use crate::access::Access;
use crate::accounts::Accounts;
use crate::actions::{self, Action, ActionCode, Who};
use crate::backup::{self, Backup, Maker, Postgres};
use crate::clock::{Clock, SystemClock};
use crate::command::Commands;
use crate::corrections::{Around, Corrections};
use crate::daily::Daily;
use crate::engine::{About, Engine, Parts};
use crate::events::EventBus;
use crate::health::DatabaseHealth;
use crate::market_data::MarketData;
use crate::masters::Masters;
use crate::mirroring::Mirroring;
use crate::office::Office;
use crate::office::link::{self, Link, LinkEvent};
use crate::problem::Problem;
use crate::problems::Problems;
use crate::risk::Risk;
use crate::users::Users;

/// Version details shown in "About this version" and written on every log line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionInfo {
    pub version: String,
    /// Short commit hash, or "unknown".
    pub commit: String,
    /// Build time, RFC 3339.
    pub built_at: String,
    /// "dev" or "prod".
    pub environment: &'static str,
}

/// What the desktop shell gives the engine.
#[derive(Debug, Clone)]
pub struct EngineOptions {
    /// The data folder: settings.toml, logs/ and the app's own database live here.
    pub data_dir: PathBuf,
    pub version: VersionInfo,
    /// `None` (the desktop app) is the computer's clock; tests give a clock they move.
    pub clock: Option<Arc<dyn Clock>>,
    /// The PostgreSQL an installed copy carries: the folder holding its bin/, lib/ and share/. With it, a missing
    /// settings file is written from the defaults with the app's own database. `None` when run from the source code:
    /// the settings file must exist and the database is "just db-up"'s.
    pub postgres: Option<PathBuf>,
    /// `None` (the desktop app) is the key store of the settings; tests give one that outlives a restart.
    pub keys: Option<KeyStore>,
    /// `None` (the desktop app) asks the disk for its free space; tests give an answer of their own.
    pub free_bytes: Option<FreeBytes>,
}

impl EngineOptions {
    fn free_bytes(&self) -> FreeBytes {
        self.free_bytes.unwrap_or(disk::free_bytes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckName {
    OneCopy,
    Settings,
    LogFolder,
    Database,
    Users,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Passed,
    Failed,
    NotChecked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: CheckName,
    pub state: CheckState,
    /// What was checked, or what is wrong and what to do, in plain words.
    pub detail: String,
}

/// Why start-up stopped, for the check screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartupReport {
    /// Such as "4f1c-9a27": the start of the trace id on the log lines of this start.
    pub support_number: String,
    /// In screen order.
    pub checks: Vec<Check>,
    pub log_folder: PathBuf,
}

impl StartupReport {
    fn new(trace_id: Uuid, paths: &AppPaths) -> Self {
        use CheckName::{Database, LogFolder, OneCopy, Settings, Users};
        let not_checked = |name| Check { name, state: CheckState::NotChecked, detail: "Not checked".to_owned() };
        Self {
            support_number: support_number(trace_id),
            checks: [OneCopy, Settings, LogFolder, Database, Users].map(not_checked).into(),
            log_folder: paths.log_dir.clone(),
        }
    }

    /// The report when the operating system gives no user data folder.
    pub fn no_data_folder() -> Self {
        let mut report = Self::new(Uuid::new_v4(), &AppPaths::new(&PathBuf::new()));
        report.log_folder = PathBuf::new();
        report.failed(CheckName::Settings, "Windows gives no folder for the app's data. Log in to Windows again.");
        report
    }

    fn set(&mut self, name: CheckName, state: CheckState, detail: impl Into<String>) {
        if let Some(check) = self.checks.iter_mut().find(|c| c.name == name) {
            check.state = state;
            check.detail = detail.into();
        }
    }

    fn passed(&mut self, name: CheckName, detail: impl Into<String>) {
        self.set(name, CheckState::Passed, detail);
    }

    fn failed(&mut self, name: CheckName, detail: impl std::fmt::Display) {
        self.set(name, CheckState::Failed, detail.to_string());
    }

    /// The checks that failed, for the log line.
    fn failures(&self) -> String {
        let failed = self.checks.iter().filter(|c| c.state == CheckState::Failed);
        failed.map(|c| c.detail.as_str()).collect::<Vec<_>>().join(" ")
    }
}

fn support_number(trace_id: Uuid) -> String {
    let digits = trace_id.simple().to_string();
    format!("{}-{}", &digits[..4], &digits[4..8])
}

/// Starts the engine, or explains why it cannot.
#[allow(clippy::result_large_err)] // the report comes back once per start
pub async fn start(options: &EngineOptions) -> Result<Engine, StartupReport> {
    let started = Instant::now();
    let trace_id = Uuid::new_v4();
    let paths = AppPaths::new(&options.data_dir);
    let mut report = StartupReport::new(trace_id, &paths);
    // The lock comes before everything else, so a second copy touches nothing (rule 11).
    let one_copy = OneCopy::take(&paths.lock_file);
    let log = logging::init(&paths.log_dir, LogLevel::Info, identity(options));
    let span = tracing::info_span!("startup", trace_id = %trace_id.simple());
    let result = async {
        let one_copy = match one_copy {
            Ok(one_copy) => one_copy,
            Err(e) => {
                report.failed(CheckName::OneCopy, e);
                return Err(());
            }
        };
        report.passed(CheckName::OneCopy, "No other copy is running on this PC");
        run_checks(options, &paths, log, one_copy, trace_id, &mut report).await
    }
    .instrument(span.clone())
    .await;
    span.in_scope(|| match &result {
        Ok(_) => {
            let took_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            tracing::info!(event = "app.start", took_ms, "Started");
        }
        Err(()) => {
            tracing::error!(event = "app.start_failed", support_number = %report.support_number, problems = %report.failures(), "Start-up stopped: a check failed");
        }
    });
    result.map_err(|()| report)
}

/// Starts the app as an office PC (part 10): the same first checks, then the connection to the main PC instead of a
/// database. The receiver gives what the window must hear.
#[allow(clippy::result_large_err)] // the report comes back once per start
pub async fn start_office_pc(options: &EngineOptions) -> Result<(Link, mpsc::Receiver<LinkEvent>), StartupReport> {
    let paths = AppPaths::new(&options.data_dir);
    let mut report = StartupReport::new(Uuid::new_v4(), &paths);
    report.checks.retain(|check| !matches!(check.name, CheckName::Database | CheckName::Users));
    let one_copy = OneCopy::take(&paths.lock_file);
    let log = logging::init(&paths.log_dir, LogLevel::Info, identity(options));
    let started = async {
        let one_copy = one_copy.map_err(|e| (CheckName::OneCopy, e.to_string()))?;
        report.passed(CheckName::OneCopy, "No other copy is running on this PC");
        log.map_err(|e| (CheckName::LogFolder, e.to_string()))?;
        report.passed(CheckName::LogFolder, paths.log_dir.display().to_string());
        let settings = read_settings(options, &paths).map_err(|words| (CheckName::Settings, words))?;
        logging::set_level(settings.log_level);
        let link = link::start(options, &settings, one_copy).await.map_err(|words| (CheckName::Settings, words))?;
        report.passed(CheckName::Settings, "Read");
        Ok::<_, (CheckName, String)>(link)
    };
    match started.await {
        Ok(link) => {
            tracing::info!(event = "app.start", commit = %options.version.commit, "Started as an office PC");
            Ok(link)
        }
        Err((check, words)) => {
            tracing::error!(event = "app.start_failed", support_number = %report.support_number, problems = %words, "Start-up stopped: a check failed");
            report.failed(check, words);
            Err(report)
        }
    }
}

/// The settings alone, for what an office PC does before or after the app runs as one.
pub fn settings(options: &EngineOptions) -> Result<Settings, Problem> {
    read_settings(options, &AppPaths::new(&options.data_dir))
        .map_err(|words| Problem::new(500, "settings.unreadable", words, Uuid::new_v4()))
}

fn identity(options: &EngineOptions) -> LogIdentity {
    LogIdentity {
        service: "app",
        version: format!("{}+{}", options.version.version, options.version.commit),
        environment: options.version.environment,
    }
}

async fn run_checks(
    options: &EngineOptions,
    paths: &AppPaths,
    log: Result<PathBuf, logging::LogError>,
    one_copy: OneCopy,
    trace_id: Uuid,
    report: &mut StartupReport,
) -> Result<Engine, ()> {
    tracing::info!(event = "app.starting", commit = %options.version.commit, data_dir = %paths.data_dir.display(), "Starting");
    let settings = match read_settings(options, paths) {
        Ok(settings) => {
            logging::set_level(settings.log_level);
            report.passed(CheckName::Settings, "Read");
            Some(settings)
        }
        Err(problem) => {
            report.failed(CheckName::Settings, problem);
            None
        }
    };
    let log_works = match log {
        Ok(_) => {
            report.passed(CheckName::LogFolder, paths.log_dir.display().to_string());
            true
        }
        Err(e) => {
            report.failed(CheckName::LogFolder, e);
            false
        }
    };
    let (Some(settings), true) = (settings, log_works) else { return Err(()) };

    // First, because they can be what fills the disk.
    backup::tidy_files(&paths.data_dir);
    if let Err(words) = enough_disk(options, paths) {
        report.failed(CheckName::Database, words);
        return Err(());
    }
    let (password, own_database) =
        database_login(options, paths, &settings).await.map_err(|e| report.failed(CheckName::Database, e))?;
    let postgres = Postgres::new(settings.database.clone(), password.clone(), own_database.clone());
    // A restored backup waits beside the database and takes its place before anything uses it.
    let started = match postgres.put_in_place().await {
        Ok(was_restored) => {
            let opened = Opened {
                settings,
                password,
                own_database: own_database.clone(),
                postgres: postgres.clone(),
                one_copy,
                trace_id,
            };
            let started = open(options, paths, opened, report).await;
            if was_restored {
                after_restore(&postgres, started.is_ok(), report).await;
            }
            started
        }
        Err(e) => {
            let words = format!("The app could not look for a restored backup or put it in place: {e}. Press Retry.");
            report.failed(CheckName::Database, words);
            Err(())
        }
    };
    // Nothing of the app runs while it is closed, so a start-up that failed later on stops the database it started;
    // Retry starts it again.
    if started.is_err()
        && let Some(own_database) = own_database
    {
        own_database.stop().await;
    }
    started
}

/// A restored database that does not start gives its place back, so a restore never leaves the app unusable.
async fn after_restore(postgres: &Postgres, has_started: bool, report: &mut StartupReport) {
    if has_started {
        tracing::info!(event = "backup.in_place", "The app runs on the restored backup");
        return;
    }
    match postgres.put_back().await {
        Ok(()) => {
            let words = "The restored backup could not be used, so everything is as it was before. Press Retry.";
            tracing::error!(event = "backup.put_back", "{words}");
            report.failed(CheckName::Database, words);
        }
        Err(e) => {
            tracing::error!(event = "backup.not_put_back", problem = %e, "The database from before the restore could not be put back");
            let words = "The restored backup could not be used, and the data from before could not be put back yet. It is still there. Press Retry.";
            report.failed(CheckName::Database, words);
        }
    }
}

fn read_settings(options: &EngineOptions, paths: &AppPaths) -> Result<Settings, String> {
    if options.postgres.is_some()
        && let Some(port) = config::write_first_settings(&paths.settings_file, &own_database::port_is_free)?
    {
        tracing::info!(event = "settings.first_written", port, "First settings written");
    }
    config::load(&paths.settings_file, &|name| std::env::var(name).ok()).map_err(|e| e.to_string())
}

fn enough_disk(options: &EngineOptions, paths: &AppPaths) -> Result<(), String> {
    match options.free_bytes()(&paths.data_dir) {
        Ok(free) if free < disk::NEEDED_BYTES => Err(format!(
            "The disk has {} free and needs at least 1 GB. Free some space, then press Retry.",
            disk::in_words(free)
        )),
        Ok(_) => Ok(()),
        Err(e) => {
            // Not a reason to refuse: the database itself says so when it cannot write.
            tracing::warn!(event = "disk.unreadable", error = %e, "Cannot read the free disk space");
            Ok(())
        }
    }
}

/// The database password, and the app's own database when the settings choose it: created the first time and started
/// before the engine connects.
async fn database_login(
    options: &EngineOptions,
    paths: &AppPaths,
    settings: &Settings,
) -> Result<(Secret, Option<OwnDatabase>), OwnDatabaseError> {
    match &settings.database.server {
        DatabaseServer::External { password } => Ok((password.clone(), None)),
        DatabaseServer::Own => {
            let Some(postgres) = &options.postgres else {
                return Err(OwnDatabaseError::NotInstalled(paths.settings_file.clone()));
            };
            let keys = KeyStore::new(settings.key_store, keystore::SERVICE);
            let own_database = OwnDatabase::new(postgres, paths, settings.database.port, keys);
            let password = own_database.open(&settings.database).await?;
            Ok((password, Some(own_database)))
        }
    }
}

/// Brings the tables up to date. What they hold is backed up first (rule 26 of part 9), because an update cannot be
/// undone in any other way: without the backup the app does not start with the new version.
async fn bring_up_to_date(maker: &Maker, pool: &PgPool) -> Result<(i64, Option<Backup>), String> {
    let backup = backup::before_update(maker, pool).await.map_err(|e| {
        let e = e.trim_end_matches('.');
        format!("This version changes the database, and the backup before that could not be made: {e}. The data was not changed. Press Retry.")
    })?;
    let steps = db::migrate(pool).await.map_err(|e| e.to_string())?;
    Ok((steps, backup))
}

/// What the first checks opened.
struct Opened {
    settings: Settings,
    password: Secret,
    own_database: Option<OwnDatabase>,
    postgres: Postgres,
    one_copy: OneCopy,
    trace_id: Uuid,
}

async fn open(
    options: &EngineOptions,
    paths: &AppPaths,
    opened: Opened,
    report: &mut StartupReport,
) -> Result<Engine, ()> {
    let Opened { settings, password, own_database, postgres, one_copy, trace_id } = opened;
    let (pool, server) =
        db::connect(&settings.database, &password).await.map_err(|e| report.failed(CheckName::Database, e))?;
    let clock: Arc<dyn Clock> = options.clock.clone().unwrap_or_else(|| Arc::new(SystemClock::default()));
    let app = (options.version.version.as_str(), options.version.commit.as_str());
    let maker = Maker::new(postgres, &paths.data_dir, app, Arc::clone(&clock), options.free_bytes());
    let (steps, backup) = match bring_up_to_date(&maker, &pool).await {
        Ok(done) => done,
        Err(problem) => {
            pool.close().await;
            report.failed(CheckName::Database, problem);
            return Err(());
        }
    };
    tracing::info!(event = "database.migrated", steps, "Database tables are up to date");
    report.passed(CheckName::Database, server.describe());

    let bus = EventBus::new();
    let access = Access::new(Arc::clone(&clock), bus.clone());
    let wake_health = Arc::new(Notify::new());
    let commands = Commands {
        pool: pool.clone(),
        clock: Arc::clone(&clock),
        bus: bus.clone(),
        access: access.clone(),
        wake_health: Arc::clone(&wake_health),
    };
    let key_store = |service| options.keys.clone().unwrap_or_else(|| KeyStore::new(settings.key_store, service));
    let (keys, office_keys) = (key_store(keystore::XTS_SERVICE), key_store(keystore::OFFICE_SERVICE));
    let users = Users::new(pool.clone(), Arc::clone(&clock), bus.clone(), access.clone(), Arc::clone(&wake_health));

    let now = clock.now();
    let usable = async {
        users.first_admin_needed().await.map_err(|problem| problem.detail)?;
        let tls = tls::client_config().map_err(|e| format!("Windows gives no certificates: {e}"))?;
        let services = async {
            let version = link::version_text(options);
            let office = Office::load(commands.clone(), users.clone(), office_keys, version, &paths.data_dir).await?;
            let accounts = Accounts::load(commands.clone(), keys.clone(), Arc::clone(&tls)).await?;
            let masters = Masters::load(commands.clone(), accounts.clone()).await?;
            let market_data = MarketData::load(commands.clone(), keys, tls, masters.clone()).await?;
            let problems = Problems::new(commands.clone());
            let risk = Risk::load(commands.clone(), accounts.clone()).await?;
            let mirroring = Mirroring::load(
                commands.clone(),
                masters.clone(),
                accounts.clone(),
                market_data.clone(),
                problems.clone(),
                risk.clone(),
            )
            .await?;
            let daily =
                Daily::load(commands.clone(), paths, maker.clone(), mirroring.clone(), problems.clone()).await?;
            Ok::<_, sqlx::Error>((masters, accounts, market_data, mirroring, problems, risk, daily, office))
        };
        let services = services.await.map_err(|e| db::describe(&e))?;
        let mode = services.3.door().await.mode;
        let details = format!("Version {}, mode {}", options.version.version, mode.words());
        let first_action = Action::done(now, Who::System, ActionCode::Started, details, trace_id);
        let mut conn = pool.acquire().await.map_err(|e| db::describe(&e))?;
        if let Some(backup) = &backup {
            let details = format!("Before the update to {}: {}", maker.app_version(), backup.name);
            let action = Action::done(now, Who::System, ActionCode::BackupMade, details, trace_id);
            actions::save(&mut conn, &action).await.map_err(|e| db::describe(&e))?;
        }
        actions::save(&mut conn, &first_action).await.map_err(|e| db::describe(&e))?;
        Ok::<_, String>(services)
    };
    let (masters, accounts, market_data, mirroring, problems, risk, daily, office) = match usable.await {
        Ok(services) => services,
        Err(problem) => {
            pool.close().await;
            report.failed(CheckName::Users, format!("The users and records cannot be used: {problem}"));
            return Err(());
        }
    };
    report.passed(CheckName::Users, "Read");
    // What a restore or a cut-off backup left behind, before the first new backup can start.
    maker.tidy().await;

    let around = Around {
        masters: masters.clone(),
        accounts: accounts.clone(),
        market_data: market_data.clone(),
        mirroring: mirroring.clone(),
        problems: problems.clone(),
        risk: risk.clone(),
    };
    let corrections = Corrections::new(commands, around);
    let up = DatabaseHealth::Up { since: now, server: server.describe() };
    let (health_sender, health) = watch::channel(up);
    let (stop, stopped) = watch::channel(false);
    let health_task = HealthMonitor {
        pool: pool.clone(),
        options: db::connect_options(&settings.database, &password),
        server: server.clone(),
        health: health_sender,
        bus: bus.clone(),
        clock: Arc::clone(&clock),
        wake: Arc::clone(&wake_health),
        stop: stopped,
        own_database: own_database.clone(),
    }
    .spawn();
    let about = About {
        version: options.version.version.clone(),
        commit: options.version.commit.clone(),
        built_at: options.version.built_at.clone(),
        database: server.describe(),
        data_folder: paths.data_dir.clone(),
        // Tests in one process share the first log folder.
        log_folder: logging::folder().unwrap_or_else(|| paths.log_dir.clone()),
        log_level: settings.log_level.as_str(),
    };
    Ok(Engine::assemble(Parts {
        pool,
        clock,
        bus,
        health,
        wake_health,
        about,
        access,
        users,
        masters,
        accounts,
        market_data,
        mirroring,
        problems,
        risk,
        corrections,
        daily,
        office,
        own_database,
        health_task,
        stop,
        one_copy,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_support_number_is_the_start_of_the_trace_id() {
        let trace_id: Uuid = "4f1c9a27b1d34c0e9a5e6b7c8d9e0f10".parse().unwrap();
        assert_eq!(support_number(trace_id), "4f1c-9a27");
    }
}
