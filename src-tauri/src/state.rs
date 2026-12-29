//! The desktop shell's state: starting, running (an engine and the person logged in on this PC), failed (the check
//! screen), stopping. The window is told only that something changed (`app-state`) and asks again; engine events are
//! passed on as `engine-event`. The session id stays here: the page never holds it.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use engine::access::{EndReason, SessionId};
use engine::events::EngineEvent;
use engine::mirroring::Door;
use engine::problem::Problem;
use engine::users::{LoggedIn, Me};
use engine::{Engine, EngineOptions, StartupReport, VersionInfo};
use tauri::{AppHandle, Emitter, ExitRequestApi, Manager};
use tokio::sync::broadcast::error::RecvError;
use uuid::Uuid;

use crate::tray;
use crate::view::{AppStateView, PhaseView, ReadyView, report_view};

pub const APP_STATE_EVENT: &str = "app-state";
pub const ENGINE_EVENT: &str = "engine-event";

#[derive(Debug)]
enum Phase {
    Starting,
    /// The engine stops, to start again on a restored backup.
    Restarting {
        /// Somebody pressed Quit meanwhile, so it does not start again.
        quit: bool,
    },
    Running(Running),
    Failed(StartupReport),
    Stopping,
    /// The engine has stopped; the next exit request is let through.
    Stopped,
}

#[derive(Debug)]
struct Running {
    engine: Engine,
    /// No user exists yet. Once false it stays false (rule 1).
    first_admin_needed: bool,
    logged_in: Option<LoggedIn>,
    /// TEST or LIVE, and whether mirroring runs: shown before the log in too.
    door: Door,
    /// Why the person was logged out without asking for it, shown on the log in page.
    ended: Option<EndReason>,
}

#[derive(Debug)]
struct Current {
    phase: Phase,
    /// Opened from the Start menu entry that gives an admin a new password.
    reset_asked: bool,
    revision: u64,
}

/// The folders the shell finds for the engine.
#[derive(Debug)]
pub struct Folders {
    /// The data folder; `None` when the operating system gives no user data folder.
    pub data_dir: Option<PathBuf>,
    pub home: Option<PathBuf>,
    /// The PostgreSQL an installed copy carries; `None` when run from the source code.
    pub postgres: Option<PathBuf>,
}

/// Shared with every command through Tauri's managed state.
#[derive(Debug)]
pub struct Shared {
    current: Mutex<Current>,
    options: Option<EngineOptions>,
    pub home: Option<PathBuf>,
    version: VersionInfo,
}

impl Shared {
    pub fn new(folders: Folders, version: VersionInfo, reset_asked: bool) -> Self {
        let Folders { data_dir, home, postgres } = folders;
        let options = data_dir.map(|data_dir| EngineOptions {
            data_dir,
            version: version.clone(),
            clock: None,
            postgres,
            keys: None,
            free_bytes: None,
        });
        Self {
            current: Mutex::new(Current { phase: Phase::Starting, reset_asked, revision: 0 }),
            options,
            home,
            version,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Current> {
        // A panic while the lock was held leaves a phase that is still whole: keep going with it.
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, phase: Phase) {
        let mut current = self.lock();
        current.phase = phase;
        current.revision += 1;
    }

    pub fn view(&self) -> AppStateView {
        let current = self.lock();
        let phase = match &current.phase {
            Phase::Starting | Phase::Restarting { quit: false } => PhaseView::Starting,
            Phase::Running(running) => PhaseView::Ready(Box::new(ReadyView {
                first_admin_needed: running.first_admin_needed,
                reset_asked: current.reset_asked && !running.first_admin_needed,
                me: running.logged_in.as_ref().map(|logged_in| logged_in.me.clone()),
                ended: running.ended,
                health: running.engine.health(),
                mode: running.door.mode,
                run: running.door.run,
            })),
            Phase::Failed(report) => PhaseView::Failed { report: report_view(report, self.home.as_deref()) },
            Phase::Restarting { quit: true } | Phase::Stopping | Phase::Stopped => PhaseView::Stopping,
        };
        AppStateView { revision: current.revision, version: self.version.clone(), phase }
    }

    pub fn engine(&self) -> Result<Engine, Problem> {
        match &self.lock().phase {
            Phase::Running(running) => Ok(running.engine.clone()),
            _ => Err(problem(503, "desktop.not_running", "The app is not running yet. Wait a moment.")),
        }
    }

    /// The engine and the session of the person logged in on this PC: what every command of a page starts with.
    pub fn logged_in(&self) -> Result<(Engine, SessionId), Problem> {
        let engine = self.engine()?;
        match &self.lock().phase {
            Phase::Running(Running { logged_in: Some(logged_in), .. }) => Ok((engine, logged_in.session)),
            _ => Err(problem(401, "session.ended", "You are logged out. Log in again.")),
        }
    }

    /// The engine, when this start of the app was asked to give an admin a new password.
    pub fn resetting(&self) -> Result<Engine, Problem> {
        if self.lock().reset_asked {
            return self.engine();
        }
        Err(problem(403, "desktop.no_reset", "Open the reset from the Windows Start menu of the main PC."))
    }

    fn running(&self, change: impl FnOnce(&mut Running)) {
        let mut current = self.lock();
        if let Phase::Running(running) = &mut current.phase {
            change(running);
            current.revision += 1;
        }
    }

    /// Whoever was logged in before is logged out by the caller.
    pub fn opened(&self, logged_in: LoggedIn) {
        self.running(|running| {
            running.first_admin_needed = false;
            running.ended = None;
            running.logged_in = Some(logged_in);
        });
    }

    pub fn changed(&self, me: Me) {
        self.running(|running| {
            if let Some(logged_in) = running.logged_in.as_mut().filter(|open| open.me.user_id == me.user_id) {
                logged_in.me = me;
            }
        });
    }

    /// Forgets the session after Log out (`reason` none) or because it ended. False when it is not this PC's.
    pub fn closed(&self, session: SessionId, reason: Option<EndReason>) -> bool {
        let mut own = false;
        self.running(|running| {
            if running.logged_in.as_ref().is_some_and(|open| open.session == session) {
                running.logged_in = None;
                running.ended = reason;
                own = true;
            }
        });
        own
    }

    /// Whether the window has something new to show.
    fn door_is(&self, door: Door) -> bool {
        let mut is_new = false;
        self.running(|running| {
            let before = std::mem::replace(&mut running.door, door);
            is_new = (before.mode, before.run) != (door.mode, door.run);
        });
        is_new
    }

    pub fn ask_reset(&self, asked: bool) {
        let mut current = self.lock();
        current.reset_asked = asked;
        current.revision += 1;
    }

    /// The log folder: known once start-up has run (or failed).
    pub fn log_folder(&self) -> Option<PathBuf> {
        let current = self.lock();
        match &current.phase {
            Phase::Running(running) => Some(running.engine.log_folder()),
            Phase::Failed(report) => Some(report.log_folder.clone()).filter(|folder| !folder.as_os_str().is_empty()),
            _ => None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.lock().phase, Phase::Running(_))
    }

    /// Takes the running engine out, to stop it; None when nothing runs.
    fn leave_running(&self, next: Phase) -> Option<Engine> {
        let mut current = self.lock();
        match std::mem::replace(&mut current.phase, next) {
            Phase::Running(running) => {
                current.revision += 1;
                Some(running.engine)
            }
            other => {
                current.phase = other;
                None
            }
        }
    }

    fn on_quit(&self) -> OnQuit {
        if let Some(engine) = self.leave_running(Phase::Stopping) {
            return OnQuit::Stop(engine);
        }
        let mut current = self.lock();
        match &mut current.phase {
            Phase::Restarting { quit } => {
                *quit = true;
                current.revision += 1;
                OnQuit::Wait
            }
            Phase::Stopping => OnQuit::Wait,
            _ => OnQuit::LetThrough,
        }
    }

    /// The engine has stopped to start again. True when the app quits instead.
    fn quits_after_stop(&self) -> bool {
        let quits = matches!(self.lock().phase, Phase::Restarting { quit: true });
        if quits {
            self.set(Phase::Stopped);
        }
        quits
    }
}

#[derive(Debug)]
enum OnQuit {
    Stop(Engine),
    /// The engine is stopping already.
    Wait,
    /// Nothing runs: starting, failed or stopped.
    LetThrough,
}

pub fn problem(status: u16, code: &str, detail: &str) -> Problem {
    Problem::new(status, code, detail, Uuid::new_v4())
}

fn shared(app: &AppHandle) -> tauri::State<'_, Shared> {
    app.state::<Shared>()
}

/// Tells the window to ask for the state again.
pub fn announce(app: &AppHandle) {
    if let Err(e) = app.emit(APP_STATE_EVENT, ()) {
        tracing::warn!(event = "ui.emit_failed", error = %e, "Could not tell the window that the state changed");
    }
}

/// Starts the engine in the background.
pub fn start(app: &AppHandle) {
    shared(app).set(Phase::Starting);
    announce(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let phase = match shared(&app).options.clone() {
            Some(options) => started(&app, engine::start(&options).await).await,
            None => Phase::Failed(StartupReport::no_data_folder()),
        };
        shared(&app).set(phase);
        announce(&app);
    });
}

async fn started(app: &AppHandle, result: Result<Engine, StartupReport>) -> Phase {
    match result {
        Ok(engine) => {
            forward_events(app, &engine);
            // Start-up has just read the users; if the database stops right here, the log in page says so.
            let first_admin_needed = engine.users().first_admin_needed().await.unwrap_or(false);
            let door = engine.mirroring().door().await;
            tray::show_mirroring(app, door);
            Phase::Running(Running { engine, first_admin_needed, logged_in: None, door, ended: None })
        }
        Err(report) => Phase::Failed(report),
    }
}

/// Stops the engine and starts it again, for a restored backup: the start puts it in place. Everybody is logged out.
pub async fn restart(app: &AppHandle) {
    let state = shared(app);
    let Some(engine) = state.leave_running(Phase::Restarting { quit: false }) else { return };
    announce(app);
    engine.shutdown().await;
    if state.quits_after_stop() {
        app.exit(0);
    } else {
        start(app);
    }
}

/// Retry after a failed start-up; anything else is left as it is.
pub fn retry(app: &AppHandle) {
    if matches!(shared(app).lock().phase, Phase::Failed(_)) {
        start(app);
    }
}

/// Shows TEST or LIVE and whether mirroring runs, in the window and near the clock.
async fn show_door(app: &AppHandle, engine: &Engine) {
    let door = engine.mirroring().door().await;
    tray::show_mirroring(app, door);
    if shared(app).door_is(door) {
        announce(app);
    }
}

fn forward_events(app: &AppHandle, engine: &Engine) {
    let mut events = engine.subscribe();
    let engine = engine.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            match events.recv().await {
                Ok(EngineEvent::SessionEnded { session, reason }) => {
                    if shared(&app).closed(session, Some(reason)) {
                        announce(&app);
                    }
                }
                Ok(event) => {
                    match &event {
                        EngineEvent::UsersChanged => read_me_again(&app, &engine).await,
                        EngineEvent::MirroringChanged => show_door(&app, &engine).await,
                        EngineEvent::Alert { words, shows_message: true, plays_sound } => {
                            tray::alert(&app, words, *plays_sound);
                        }
                        _ => {}
                    }
                    if let Err(e) = app.emit(ENGINE_EVENT, &event) {
                        tracing::warn!(event = "ui.emit_failed", error = %e, "Could not pass an event to the window");
                    }
                }
                // The window reads everything again; a session that ended meanwhile is refused at its next command.
                Err(RecvError::Lagged(missed)) => {
                    tracing::warn!(
                        event = "ui.events_lagged",
                        missed,
                        "The window fell behind and reads everything again"
                    );
                    read_me_again(&app, &engine).await;
                    show_door(&app, &engine).await;
                    for event in EngineEvent::EVERY_CHANGE {
                        let _ = app.emit(ENGINE_EVENT, &event);
                    }
                }
                Err(RecvError::Closed) => break,
            }
        }
    });
}

/// An admin may have changed the name of the person who is logged in here.
async fn read_me_again(app: &AppHandle, engine: &Engine) {
    let state = shared(app);
    let Ok((_, session)) = state.logged_in() else { return };
    match engine.users().me(session).await {
        Ok(me) => state.changed(me),
        Err(problem) if problem.status == 401 => {
            state.closed(session, None);
        }
        // The database is away: what is shown stays.
        Err(_) => return,
    }
    announce(app);
}

/// Quit: a running engine stops in order first, then the app exits.
pub fn on_exit_requested(app: &AppHandle, api: &ExitRequestApi) {
    let asked = shared(app).on_quit();
    if matches!(asked, OnQuit::LetThrough) {
        return;
    }
    api.prevent_exit();
    announce(app);
    let OnQuit::Stop(engine) = asked else { return };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        engine.shutdown().await;
        shared(&app).set(Phase::Stopped);
        app.exit(0);
    });
}

/// The PostgreSQL an installed copy carries, among the app's resources. A debug build runs from the source code and
/// uses the development database ("just db-up").
pub fn bundled_postgres(app: &AppHandle) -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        return None;
    }
    app.path().resource_dir().ok().map(|dir| dir.join("postgresql"))
}

/// The data folder's fixed neutral name (decision 0009): it holds the database, so it never follows the name of the
/// app. src-tauri/windows/hooks.nsh stops the database in the same folder. The start with Windows is kept under it too.
pub const DATA_FOLDER: &str = "TradeMirroring";

/// APP_DATA_DIR when set (development: .dev), else the folder in the user's own app data.
pub fn data_dir(app: &AppHandle) -> Option<PathBuf> {
    match std::env::var_os("APP_DATA_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => std::path::absolute(Path::new(&dir)).ok(),
        None => app.path().data_dir().ok().map(|dir| dir.join(DATA_FOLDER)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(phase: Phase) -> Shared {
        let version = VersionInfo {
            version: "0.1.0".into(),
            commit: "test".into(),
            built_at: "2026-12-28T00:00:00Z".into(),
            environment: "test",
        };
        let shared = Shared::new(Folders { data_dir: None, home: None, postgres: None }, version, false);
        shared.set(phase);
        shared
    }

    /// Letting the exit through would end the app while its own database still runs.
    #[test]
    fn quit_during_a_restore_waits_for_the_stop_and_does_not_start_again() {
        let shared = state(Phase::Restarting { quit: false });
        assert!(matches!(shared.view().phase, PhaseView::Starting));
        assert!(matches!(shared.on_quit(), OnQuit::Wait));
        assert!(matches!(shared.view().phase, PhaseView::Stopping));
        assert!(shared.quits_after_stop());
        assert!(matches!(shared.on_quit(), OnQuit::LetThrough));
    }

    #[test]
    fn a_restore_starts_the_app_again() {
        assert!(!state(Phase::Restarting { quit: false }).quits_after_stop());
    }

    /// The setup stops the app's own database by this folder and offers the reset by this argument.
    #[test]
    fn the_setup_uses_the_same_neutral_names() {
        let hooks = include_str!("../windows/hooks.nsh");
        assert!(hooks.contains(&format!("!define APP_DATA_FOLDER \"{DATA_FOLDER}\"")));
        assert!(hooks.contains(crate::RESET_ARGUMENT));
        // Removing the app also removes its start with Windows.
        assert!(hooks.contains("CurrentVersion\\Run\" \"${APP_DATA_FOLDER}\""));
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], "local.trading.mirroring");
        assert_eq!(config["mainBinaryName"], "trade-mirroring");
        assert_eq!(config.get("productName"), None, "the name comes from brand/brand.json");
    }
}
