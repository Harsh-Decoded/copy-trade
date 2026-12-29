//! What the app does by itself every day (brief of part 9; the rule numbers in this module are its numbers): the
//! settings of the end-of-day report and of the backup, the clock that starts both, and deleting the app's own old
//! files. What a backup and a report are made of is in [`crate::backup`] and [`crate::reports`].

pub mod backups;
pub mod old_files;
pub mod reports;
mod store;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use domain::daily::{self, KEEP_FILES_DAYS};
use domain::ist::ist_day;
use domain::rights::Permission;
use domain::trading_days::TradingDays;
use jiff::Timestamp;
use jiff::civil::{Date, Time};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Mutex, Notify, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use self::backups::Backups;
use self::old_files::{OldFiles, Places};
use self::reports::Reports;
use crate::access::{Person, SessionId};
use crate::actions::{self, Action, ActionCode, Who};
use crate::backup::Maker;
use crate::command::{Commands, Fields, same_version};
use crate::events::EngineEvent;
use crate::mirroring::Mirroring;
use crate::platform::folders;
use crate::platform::paths::AppPaths;
use crate::problem::Problem;
use crate::problems::Problems;

/// How often the app looks whether a job is due.
const LOOK: Duration = Duration::from_secs(30);
/// How long after a start the reports wait: the master trades of the time in which the app was off are read first, and
/// the prices come.
const AFTER_START: Duration = Duration::from_secs(2 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Settings {
    pub report_is_on: bool,
    /// Indian time.
    pub report_at: Time,
    /// None is the folder in the app's data folder.
    pub report_folder: Option<PathBuf>,
    pub keep_files_days: i32,
    /// None until an admin chooses one (rule 28).
    pub second_folder: Option<PathBuf>,
    pub version: i64,
}

impl Settings {
    /// What the record of actions shows of the End of day section.
    fn visible(&self) -> Value {
        json!({
            "report": if self.report_is_on { "on" } else { "off" },
            "time": time_words(self.report_at),
            "folder": self.report_folder.as_ref().map_or_else(|| "in the data folder".into(), |f| f.to_string_lossy()),
            "files_kept_days": self.keep_files_days,
        })
    }
}

fn time_words(time: Time) -> String {
    time.strftime("%H:%M").to_string()
}

/// The section End of day of the Settings page as a person fills it in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EndOfDayDraft {
    pub report_is_on: bool,
    pub report_at: String,
    /// Empty is the folder in the app's data folder.
    pub report_folder: String,
    pub keep_files_days: String,
    /// The version the person saw.
    pub version: i64,
}

/// The section End of day of the Settings page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EndOfDayView {
    pub report_is_on: bool,
    pub report_at: String,
    pub report_folder: Option<PathBuf>,
    /// Where the Excel files go when no folder is chosen.
    pub usual_folder: PathBuf,
    pub next_report: Option<Timestamp>,
    pub keep_files_days: i32,
    /// None when a folder does not answer.
    pub files: Option<OldFiles>,
    pub version: i64,
}

#[derive(Debug)]
struct Shared {
    commands: Commands,
    days: TradingDays,
    log_dir: PathBuf,
    usual_reports: PathBuf,
    settings: watch::Sender<Settings>,
    /// One change at a time.
    saving: Mutex<()>,
    wake: Notify,
    /// On the clock that only runs forward.
    started: Duration,
    /// The day whose clean-up is done, so it runs once a day and once after a start.
    cleaned: Mutex<Option<Date>>,
    backups: Backups,
    reports: Reports,
    mirroring: Mirroring,
    problems: Problems,
}

/// The app's daily work. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct Daily {
    shared: Arc<Shared>,
}

impl Daily {
    pub(crate) async fn load(
        commands: Commands,
        paths: &AppPaths,
        maker: Maker,
        mirroring: Mirroring,
        problems: Problems,
    ) -> Result<Self, sqlx::Error> {
        let settings = store::settings(&commands.pool).await?;
        let started = commands.clock.running_for();
        let shared = Shared {
            commands,
            days: crate::calendar::trading_days(),
            log_dir: paths.log_dir.clone(),
            usual_reports: paths.data_dir.join("reports"),
            settings: watch::Sender::new(settings),
            saving: Mutex::new(()),
            wake: Notify::new(),
            cleaned: Mutex::new(None),
            backups: Backups::new(maker),
            started,
            reports: Reports::default(),
            mirroring,
            problems,
        };
        Ok(Self { shared: Arc::new(shared) })
    }

    /// Starts the clock of the daily jobs.
    pub(crate) fn spawn(&self, stop: &watch::Sender<bool>) -> JoinHandle<()> {
        let (daily, mut stopped) = (self.clone(), stop.subscribe());
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = daily.do_what_is_due() => {}
                    _ = stopped.changed() => break,
                }
                tokio::select! {
                    () = tokio::time::sleep(LOOK) => {}
                    () = daily.shared.wake.notified() => {}
                    _ = stopped.changed() => break,
                }
            }
        })
    }

    /// Does every job whose time has come. The clock calls it; a test that moved its clock calls it too.
    pub async fn do_what_is_due(&self) {
        self.delete_old_files().await;
        // Before the backup, so that the backup has it too.
        self.report_when_due().await;
        self.back_up_when_due().await;
    }

    fn has_just_started(&self) -> bool {
        self.shared.commands.clock.running_for().saturating_sub(self.shared.started) < AFTER_START
    }

    pub async fn end_of_day(&self, session: SessionId) -> Result<EndOfDayView, Problem> {
        self.shared.commands.access.allow(session, Permission::SeePages)?;
        Ok(self.view().await)
    }

    /// Saves the section End of day (rules 19, 21 and 24).
    pub async fn save_end_of_day(&self, session: SessionId, draft: &EndOfDayDraft) -> Result<EndOfDayView, Problem> {
        let commands = &self.shared.commands;
        let person = commands.gate(session, Permission::ChangeSettings, ActionCode::EndOfDayChanged).await?;
        let _one = self.shared.saving.lock().await;
        let before = self.settings();
        same_version(Some(before.version), Some(draft.version))?;
        let mut new = checked(draft, &before)?;
        if new.report_folder != before.report_folder
            && let Some(folder) = new.report_folder.clone()
        {
            can_be_written(folder, "report_folder").await?;
        }
        if new == before {
            return Ok(self.view().await);
        }
        new.version += 1;
        let (was, is) = (before.visible(), new.visible());
        self.save(&person, new, ActionCode::EndOfDayChanged, String::new(), (was, is)).await?;
        // Another time, or fewer days: the next look must not wait for tomorrow.
        *self.shared.cleaned.lock().await = None;
        self.shared.wake.notify_one();
        Ok(self.view().await)
    }

    /// Switches the start with Windows on or off (rule 6). `set` changes it in Windows; the record is saved only when
    /// that worked.
    pub async fn start_with_windows(
        &self,
        session: SessionId,
        on: bool,
        windows_user: &str,
        set: impl Fn(bool) -> Result<(), String> + Send,
    ) -> Result<(), Problem> {
        let commands = &self.shared.commands;
        let code = if on { ActionCode::StartWithWindowsOn } else { ActionCode::StartWithWindowsOff };
        let person = commands.gate(session, Permission::ChangeSettings, code).await?;
        let trace_id = Uuid::new_v4();
        let details = format!("For the Windows user {windows_user}");
        let action = Action::done(commands.clock.now(), (&person).into(), code, details, trace_id);
        let mut tx = commands.pool.begin().await.map_err(|e| commands.database_problem(&e))?;
        actions::save(&mut tx, &action).await.map_err(|e| commands.database_problem(&e))?;
        if let Err(e) = set(on) {
            tracing::warn!(event = "start_with_windows.refused", trace_id = %trace_id.simple(), on, error = %e, "Windows did not change the start with Windows");
            let words = format!("Nothing was changed: Windows did not accept it ({e}).");
            return Err(Problem::new(500, "start_with_windows.refused", words, trace_id));
        }
        if let Err(e) = tx.commit().await {
            let _ = set(!on);
            return Err(commands.database_problem(&e));
        }
        commands.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }

    pub(crate) fn settings(&self) -> Settings {
        self.shared.settings.borrow().clone()
    }

    async fn save(
        &self,
        person: &Person,
        new: Settings,
        code: ActionCode,
        details: String,
        (before, after): (Value, Value),
    ) -> Result<(), Problem> {
        let commands = &self.shared.commands;
        let now = commands.clock.now();
        let action = Action::done(now, person.into(), code, details, Uuid::new_v4()).values(Some(before), Some(after));
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            store::save(&mut tx, &new, &person.user_id, now).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        saved.await.map_err(|e| commands.database_problem(&e))?;
        self.shared.settings.send_replace(new);
        commands.bus.publish(EngineEvent::DailyChanged);
        commands.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }

    async fn view(&self) -> EndOfDayView {
        let settings = self.settings();
        let places = self.places(&settings);
        let files = folders::work(folders::ANSWER_TIME, move || Ok(old_files::count(&places))).await;
        EndOfDayView {
            report_is_on: settings.report_is_on,
            report_at: time_words(settings.report_at),
            next_report: self.next_report(&settings),
            usual_folder: self.shared.usual_reports.clone(),
            report_folder: settings.report_folder,
            keep_files_days: settings.keep_files_days,
            files: files.ok(),
            version: settings.version,
        }
    }

    /// None when the report is off.
    fn next_report(&self, settings: &Settings) -> Option<Timestamp> {
        let now = self.shared.commands.clock.now();
        let mut day = daily::last_due_day(now, settings.report_at).tomorrow().ok()?;
        while !self.shared.days.is_trading_day(day) {
            day = day.tomorrow().ok()?;
        }
        settings.report_is_on.then(|| daily::moment(day, settings.report_at))
    }

    fn places(&self, settings: &Settings) -> Places {
        let usual = &self.shared.usual_reports;
        let chosen = settings.report_folder.as_ref().filter(|chosen| *chosen != usual);
        Places {
            logs: self.shared.log_dir.clone(),
            reports: [Some(usual), chosen].into_iter().flatten().cloned().collect(),
        }
    }

    /// Rule 24: once a day and after every start.
    async fn delete_old_files(&self) {
        let commands = &self.shared.commands;
        let now = commands.clock.now();
        let today = ist_day(now);
        let mut cleaned = self.shared.cleaned.lock().await;
        if *cleaned == Some(today) {
            return;
        }
        *cleaned = Some(today);
        let settings = self.settings();
        let (places, keep) = (self.places(&settings), settings.keep_files_days);
        let deleted = folders::work(folders::ANSWER_TIME, move || Ok(old_files::delete(&places, today, keep))).await;
        let deleted = match deleted {
            Ok(deleted) => deleted,
            Err(e) => {
                tracing::warn!(event = "old_files.failed", error = %e, "Could not delete old files; the app tries again tomorrow");
                return;
            }
        };
        for (path, e) in &deleted.stayed {
            tracing::warn!(event = "old_files.stayed", path = %path.display(), error = %e, "Could not delete an old file");
        }
        if deleted.files > 0 {
            let files = if deleted.files == 1 { "file" } else { "files" };
            let details = format!("{} {files} older than {keep} days", deleted.files);
            commands.note(&Action::done(now, Who::System, ActionCode::OldFilesDeleted, details, Uuid::new_v4())).await;
            commands.bus.publish(EngineEvent::DailyChanged);
        }
    }
}

/// The fields of the form (rules 19 and 24).
fn checked(draft: &EndOfDayDraft, before: &Settings) -> Result<Settings, Problem> {
    let mut fields = Fields::default();
    let report_at = fields.check("report_at", daily::report_time(&draft.report_at));
    let typed = draft.report_folder.trim();
    let report_folder =
        if typed.is_empty() { Some(None) } else { fields.check("report_folder", folders::typed(typed)).map(Some) };
    let days = draft.keep_files_days.trim().parse().ok().filter(|days| KEEP_FILES_DAYS.contains(days));
    let days = fields.check("keep_files_days", days.ok_or("Type a number from 30 to 3650."));
    let (Some(report_at), Some(report_folder), Some(keep_files_days)) = (report_at, report_folder, days) else {
        return Err(fields.problem());
    };
    Ok(Settings {
        report_is_on: draft.report_is_on,
        report_at,
        report_folder,
        keep_files_days,
        second_folder: before.second_folder.clone(),
        version: before.version,
    })
}

/// A folder is saved only once the app has written into it.
async fn can_be_written(folder: PathBuf, field: &'static str) -> Result<(), Problem> {
    let tried = folders::work(folders::ANSWER_TIME, move || folders::try_writing(&folder)).await;
    tried.map_err(|e| {
        crate::command::wrong_field(field, format!("The app cannot write there: {}.", folders::problem_words(&e)))
    })
}
