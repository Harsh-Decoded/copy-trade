//! The backups as a person sees them (rules 26 to 38): the daily one, Back up now, the second folder and the restore.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use domain::daily::{self, BACKUPS_KEPT, DAYS_WITHOUT_BACKUP};
use domain::rights::Permission;
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use serde_json::json;
use tokio::sync::{Mutex, MutexGuard, watch};
use uuid::Uuid;

use super::{Daily, Settings, can_be_written, time_words};
use crate::access::SessionId;
use crate::actions::{Action, ActionCode, Who};
use crate::backup::file::Reason;
use crate::backup::restore::LOOK_TIME;
use crate::backup::{Backup, By, Maker, own_file, when};
use crate::command::{same_version, wrong_field};
use crate::events::EngineEvent;
use crate::platform::config::Secret;
use crate::platform::{disk, folders};
use crate::problem::Problem;
use crate::problems::NewProblem;
use crate::status::Light;
use crate::users::Users;

/// How long after a failed backup, or while the second folder is away, the app tries again (rules 26 and 28).
const TRY_AGAIN: Duration = Duration::from_secs(60 * 60);
const OUTSIDE: &str = "Choose a folder outside the data folder of the app, best on another PC or disk.";
const WAIT_FOR_OTHERS: Duration = Duration::from_secs(3);
/// The problem of rule 31.
const LATE: &str = "backup:late";

/// What the app is busy with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    Backup,
    Restore,
}

/// What the second folder said at the last look.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SecondFolder {
    /// Not looked at since the start or since the folder was chosen.
    #[default]
    Unknown,
    Reachable {
        /// Such as "1.8 TB".
        free: Option<String>,
        #[serde(skip)]
        saved: HashSet<String>,
    },
    Away {
        since: Timestamp,
        problem: String,
    },
}

/// The last try of a backup that failed, until one works.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failed {
    pub at: Timestamp,
    pub problem: String,
    /// The daily backup is due, so the app makes the next try by itself.
    pub tries_again: bool,
}

#[derive(Debug)]
pub(super) struct Backups {
    maker: Maker,
    /// One backup or restore at a time.
    working: Mutex<()>,
    doing: watch::Sender<Option<Doing>>,
    second: watch::Sender<SecondFolder>,
    failed: watch::Sender<Option<Failed>>,
    /// When the next try is allowed, on the running clock.
    backup_not_before: Mutex<Duration>,
    second_not_before: Mutex<Duration>,
    /// Whether the list of problems says that there is no good backup; None after a start, when that is not known.
    told_late: Mutex<Option<bool>>,
}

impl Backups {
    pub fn new(maker: Maker) -> Self {
        Self {
            maker,
            working: Mutex::new(()),
            doing: watch::Sender::new(None),
            second: watch::Sender::new(SecondFolder::Unknown),
            failed: watch::Sender::new(None),
            backup_not_before: Mutex::new(Duration::ZERO),
            second_not_before: Mutex::new(Duration::ZERO),
            told_late: Mutex::default(),
        }
    }
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupView {
    pub name: String,
    pub made_at: Timestamp,
    pub reason: Reason,
    pub app_version: String,
    pub bytes: u64,
    pub tables: usize,
    pub rows: i64,
    pub users: i64,
    pub clients: i64,
    pub last_trade_at: Option<Timestamp>,
    /// Whether the second folder has it too. `None` while there is none or it cannot be asked.
    pub in_second_folder: Option<bool>,
}

impl BackupView {
    fn new(backup: Backup, second: &SecondFolder) -> Self {
        let in_second_folder = match second {
            SecondFolder::Reachable { saved, .. } => Some(saved.contains(&backup.name)),
            SecondFolder::Unknown | SecondFolder::Away { .. } => None,
        };
        let Backup { name, bytes, manifest } = backup;
        Self {
            name,
            made_at: manifest.made_at,
            reason: manifest.reason,
            bytes,
            tables: manifest.contents.tables.len(),
            rows: manifest.contents.rows(),
            users: manifest.contents.users,
            clients: manifest.contents.clients,
            last_trade_at: manifest.contents.last_trade_at,
            app_version: manifest.app_version,
            in_second_folder,
        }
    }
}

/// The last time a backup was restored into this database. Mirroring says it as the reason of a stop, and the page
/// Accounts asks for the XTS keys again on a new PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastRestore {
    pub at: Timestamp,
    pub backup_made_at: Timestamp,
    pub on_new_pc: bool,
}

/// The section Backup of the Settings page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupsView {
    /// Indian time, right after the report.
    pub every_day_at: String,
    pub kept: usize,
    pub folder: PathBuf,
    pub second_folder: Option<PathBuf>,
    pub second: SecondFolder,
    pub doing: Option<Doing>,
    pub failed: Option<Failed>,
    /// Rule 31: no good backup for 2 days.
    pub is_late: bool,
    /// Why no backup can be restored now (rule 34).
    pub not_now: Option<&'static str>,
    /// Newest first. Each one was loaded and counted.
    pub backups: Vec<BackupView>,
    /// When the newest good backup was made. One with a later time than now is from a wrong clock and does not count.
    pub last_good_at: Option<Timestamp>,
    pub last_restore: Option<LastRestore>,
    /// The version of the settings, for a change of the second folder.
    pub version: i64,
}

impl Daily {
    pub async fn backups(&self, session: SessionId) -> Result<BackupsView, Problem> {
        self.shared.commands.access.allow(session, Permission::SeePages)?;
        self.backups_view().await
    }

    async fn backups_view(&self) -> Result<BackupsView, Problem> {
        let backups = &self.shared.backups;
        let settings = self.settings();
        let second = backups.second.borrow().clone();
        let list = backups.maker.list().await;
        let now = self.shared.commands.clock.now();
        let first_user = self.first_user_at().await.map_err(|e| self.shared.commands.database_problem(&e))?;
        let last_good_at = newest_good(&list, now);
        let last_restore = self.last_restore().await.map_err(|e| self.shared.commands.database_problem(&e))?;
        let not_now = self.shared.mirroring.keeps_from_restoring().await;
        let tries_again = self.is_backup_due(now, first_user, &list);
        let failed = backups.failed.borrow().clone().map(|failed| Failed { tries_again, ..failed });
        Ok(BackupsView {
            last_restore,
            every_day_at: time_words(settings.report_at),
            kept: BACKUPS_KEPT,
            folder: backups.maker.folder().to_path_buf(),
            second_folder: settings.second_folder,
            doing: *backups.doing.borrow(),
            failed,
            is_late: is_late(now, last_good_at.or(first_user)),
            last_good_at,
            not_now,
            backups: list.into_iter().map(|backup| BackupView::new(backup, &second)).collect(),
            second,
            version: settings.version,
        })
    }

    pub(crate) async fn last_good_backup(&self) -> Option<Timestamp> {
        newest_good(&self.shared.backups.maker.list().await, self.shared.commands.clock.now())
    }

    pub async fn last_restore(&self) -> Result<Option<LastRestore>, sqlx::Error> {
        let row: Option<(jiff_sqlx::Timestamp, jiff_sqlx::Timestamp, bool)> = sqlx::query_as(
            "SELECT restored_at, backup_made_at, on_new_pc FROM restored_backup ORDER BY restore_id DESC LIMIT 1",
        )
        .fetch_optional(&self.shared.commands.pool)
        .await?;
        Ok(row.map(|(at, made, on_new_pc)| LastRestore { at: at.to_jiff(), backup_made_at: made.to_jiff(), on_new_pc }))
    }

    async fn first_user_at(&self) -> Result<Option<Timestamp>, sqlx::Error> {
        let at: Option<jiff_sqlx::Timestamp> =
            sqlx::query_scalar("SELECT min(created_at) FROM app_user").fetch_one(&self.shared.commands.pool).await?;
        Ok(at.map(jiff_sqlx::Timestamp::to_jiff))
    }

    /// The button Back up now.
    pub async fn back_up_now(&self, session: SessionId) -> Result<BackupsView, Problem> {
        let commands = &self.shared.commands;
        let person = commands.gate(session, Permission::DailyWork, ActionCode::BackupMade).await?;
        let _one = self.nothing_else_runs().await?;
        self.make_backup((&person).into(), Reason::ByHand).await.map_err(|e| not_done("backup.failed", &e))?;
        self.copy_to_second_folder().await;
        self.backups_view().await
    }

    /// Chooses the second folder (rule 28); empty is none. The backups there are copied at once.
    pub async fn save_second_folder(
        &self,
        session: SessionId,
        folder: &str,
        version: i64,
    ) -> Result<BackupsView, Problem> {
        let commands = &self.shared.commands;
        let person = commands.gate(session, Permission::ChangeSettings, ActionCode::SecondFolderChanged).await?;
        let _one = self.shared.saving.lock().await;
        let before = self.settings();
        same_version(Some(before.version), Some(version))?;
        let second_folder = match folder.trim() {
            "" => None,
            typed => Some(folders::typed(typed).map_err(|e| wrong_field("folder", e))?),
        };
        if let Some(folder) = &second_folder {
            let data = self.shared.backups.maker.folder().parent().map(PathBuf::from).unwrap_or_default();
            if folder.starts_with(&data) {
                return Err(wrong_field("folder", OUTSIDE));
            }
            can_be_written(folder.clone(), "folder").await?;
            // Another spelling can lead to the same place, such as other capitals, `..` or a link.
            if is_inside(folder.clone(), data).await {
                return Err(wrong_field("folder", OUTSIDE));
            }
        }
        if second_folder != before.second_folder {
            let words = |settings: &Settings| {
                let folder = settings.second_folder.as_ref();
                json!({ "second_folder": folder.map_or_else(|| "none".into(), |folder| folder.to_string_lossy()) })
            };
            let new = Settings { second_folder, version: before.version + 1, ..before.clone() };
            let values = (words(&before), words(&new));
            self.save(&person, new, ActionCode::SecondFolderChanged, String::new(), values).await?;
            self.shared.backups.second.send_replace(SecondFolder::Unknown);
        }
        self.try_second_folder_soon().await;
        self.backups_view().await
    }

    /// The button Try now of a second folder that is away.
    pub async fn try_second_folder(&self, session: SessionId) -> Result<BackupsView, Problem> {
        self.shared.commands.gate(session, Permission::DailyWork, ActionCode::SecondFolderBack).await?;
        let _one = self.nothing_else_runs().await?;
        self.copy_to_second_folder().await;
        self.backups_view().await
    }

    async fn try_second_folder_soon(&self) {
        *self.shared.backups.second_not_before.lock().await = Duration::ZERO;
        self.shared.wake.notify_one();
    }

    /// Restores one of the listed backups (rule 34). When this is done, the caller starts the app again: the restored
    /// database takes the place of the present one then (rule 35).
    pub async fn restore(
        &self,
        users: &Users,
        session: SessionId,
        name: &str,
        own_password: &Secret,
    ) -> Result<(), Problem> {
        let commands = &self.shared.commands;
        let person = commands.gate(session, Permission::ChangeSettings, ActionCode::BackupRestored).await?;
        users.confirm_own_password(&person, own_password, ActionCode::BackupRestored).await?;
        let _one = self.nothing_else_runs().await?;
        let mirroring = &self.shared.mirroring;
        if let Some(why) = mirroring.keeps_from_restoring().await {
            return Err(Problem::new(409, "backup.not_now", why, Uuid::new_v4()));
        }
        let maker = &self.shared.backups.maker;
        let Some(file) = own_file(maker.folder(), name) else {
            return Err(Problem::new(404, "backup.gone", "This backup is not there any more.", Uuid::new_v4()));
        };
        let _doing = self.busy_with(Doing::Restore);
        let by = By { words: format!("{} ({})", person.name, person.user_id), on_new_pc: false };
        let restored = async {
            let backup = maker.prepare(file, &by).await?;
            // Only now, so that as little as possible happens between this last backup and the new start, which also
            // copies it to the second folder.
            let ready = async {
                self.make_backup((&person).into(), Reason::BeforeRestore).await?;
                // Loading takes a while, and someone may have pressed Start meanwhile.
                match mirroring.keeps_from_restoring().await {
                    Some(why) => Err(why.to_owned()),
                    None => maker.make_ready().await,
                }
            };
            if let Err(e) = ready.await {
                maker.give_up().await;
                return Err(e);
            }
            Ok::<_, String>(backup)
        };
        match restored.await {
            Ok(backup) => {
                let made = when(backup.manifest.made_at);
                tracing::warn!(event = "backup.restored", user = %person.user_id, made = %made, version = %backup.manifest.app_version, "A backup was restored; the app starts again");
                Ok(())
            }
            Err(e) => {
                self.note_failure((&person).into(), ActionCode::BackupRestored, &e).await;
                Err(not_done("backup.not_restored", &e))
            }
        }
    }

    /// Looks into a backup file on a new PC (rule 33): only while the app has no user yet.
    pub async fn look_on_new_pc(&self, users: &Users, file: &str) -> Result<BackupView, Problem> {
        only_without_users(users).await?;
        let backup = self.shared.backups.maker.look(chosen(file)?, LOOK_TIME).await;
        let backup = backup.map_err(|e| wrong_field("file", e))?;
        Ok(BackupView::new(backup, &SecondFolder::Unknown))
    }

    /// Restores a backup file on a new PC (rules 33 and 38). The caller starts the app again, as after [`Self::restore`].
    pub async fn restore_on_new_pc(
        &self,
        users: &Users,
        file: &str,
        old_app_is_closed: bool,
        windows_user: &str,
    ) -> Result<(), Problem> {
        only_without_users(users).await?;
        if !old_app_is_closed {
            let words =
                "Close the app on the old PC for good, then tick this. Two copies would send every order twice.";
            return Err(wrong_field("old_app_is_closed", words));
        }
        let file = chosen(file)?;
        let _one = self.nothing_else_runs().await?;
        let _doing = self.busy_with(Doing::Restore);
        let by = By { words: format!("the Windows user {windows_user}, on a new PC"), on_new_pc: true };
        let maker = &self.shared.backups.maker;
        let restored = async {
            let backup = maker.prepare(file, &by).await?;
            maker.make_ready().await?;
            Ok::<_, String>(backup)
        };
        let backup = restored.await.map_err(|e| not_done("backup.not_restored", &e))?;
        tracing::warn!(event = "backup.restored", made = %when(backup.manifest.made_at), version = %backup.manifest.app_version, "A backup was restored on a new PC; the app starts again");
        Ok(())
    }

    /// The daily backup (rule 26) and what the second folder still misses (rule 28).
    pub(super) async fn back_up_when_due(&self) {
        let _one = self.shared.backups.working.lock().await;
        let clock = &self.shared.commands.clock;
        let running_for = clock.running_for();
        // Without the database there is nothing to back up; the health monitor tells about it.
        let first_user = self.first_user_at().await.unwrap_or_default();
        let list = self.shared.backups.maker.list().await;
        // The report of the day belongs into the backup, and it waits a little after a start.
        let waits_for_report = self.settings().report_is_on && self.has_just_started();
        if self.is_backup_due(clock.now(), first_user, &list)
            && !waits_for_report
            && *self.shared.backups.backup_not_before.lock().await <= running_for
        {
            let made = self.make_backup(Who::System, Reason::Daily).await;
            let not_before = if made.is_ok() { Duration::ZERO } else { running_for + TRY_AGAIN };
            *self.shared.backups.backup_not_before.lock().await = not_before;
            if made.is_ok() {
                self.copy_to_second_folder().await;
            }
        }
        if *self.shared.backups.second_not_before.lock().await <= running_for {
            self.copy_to_second_folder().await;
        }
        // On a Monday the last one is of Friday, and the one that is due now comes first.
        if !waits_for_report {
            self.tell_when_late(first_user).await;
        }
    }

    /// Rule 31: on the list of problems, with an alert, until there is a good backup again.
    async fn tell_when_late(&self, first_user: Option<Timestamp>) {
        let last_good = self.last_good_backup().await;
        let is_late = is_late(self.shared.commands.clock.now(), last_good.or(first_user));
        let mut told = self.shared.backups.told_late.lock().await;
        if *told == Some(is_late) {
            return;
        }
        let problems = &self.shared.problems;
        let saved = if is_late {
            let title = format!("No good backup for {DAYS_WITHOUT_BACKUP} days");
            let details = self.shared.backups.failed.borrow().as_ref().map(|failed| failed.problem.clone());
            problems
                .raise(&[NewProblem {
                    mode: None,
                    kind: "No backup",
                    key: LATE.to_owned(),
                    light: Light::Bad,
                    title,
                    details,
                    to_do: "Open Settings, Backup, and press Back up now.".to_owned(),
                    client_id: None,
                    step_id: None,
                }])
                .await
        } else {
            problems.solved(&[LATE.to_owned()]).await
        };
        match saved {
            Ok(()) => *told = Some(is_late),
            Err(e) => {
                self.shared.commands.database_problem(&e);
            }
        }
    }

    /// Whether the last moment of the daily backup has passed without one. The first comes at the first such moment
    /// after the app got its first user. A time later than now is from a clock that was wrong for a while: it says
    /// nothing, or no backup would be made until that day.
    fn is_backup_due(&self, now: Timestamp, first_user: Option<Timestamp>, list: &[Backup]) -> bool {
        let at = self.settings().report_at;
        let due = daily::moment(daily::last_due_day(now, at), at);
        let has_users = first_user.is_some_and(|first| first <= due || first > now);
        let made = list.iter().filter(|backup| backup.manifest.reason == Reason::Daily);
        has_users && !made.into_iter().any(|backup| (due..=now).contains(&backup.manifest.made_at))
    }

    /// Makes a backup and writes it into the records, done or failed.
    async fn make_backup(&self, who: Who, reason: Reason) -> Result<(), String> {
        let backups = &self.shared.backups;
        let commands = &self.shared.commands;
        let _doing = (reason != Reason::BeforeRestore).then(|| self.busy_with(Doing::Backup));
        match backups.maker.make(reason).await {
            Ok(backup) => {
                backups.failed.send_replace(None);
                backups.maker.delete_old().await;
                let (rows, tables) = (backup.manifest.contents.rows(), backup.manifest.contents.tables.len());
                let why = match reason {
                    Reason::Daily => "Daily",
                    Reason::ByHand => "By hand",
                    Reason::BeforeUpdate => "Before an update",
                    Reason::BeforeRestore => "Before a restore",
                };
                let details = format!("{why}, loaded and counted: {rows} rows in {tables} tables");
                let action = Action::done(commands.clock.now(), who, ActionCode::BackupMade, details, Uuid::new_v4());
                commands.note(&action).await;
                commands.bus.publish(EngineEvent::DailyChanged);
                Ok(())
            }
            Err(problem) => {
                tracing::error!(event = "backup.failed", ?reason, problem = %problem, "The backup was not made");
                let failed = Failed { at: commands.clock.now(), problem: problem.clone(), tries_again: false };
                backups.failed.send_replace(Some(failed));
                self.note_failure(who, ActionCode::BackupMade, &problem).await;
                Err(problem)
            }
        }
    }

    async fn note_failure(&self, who: Who, code: ActionCode, problem: &str) {
        let commands = &self.shared.commands;
        let action = Action::done(commands.clock.now(), who, code, problem, Uuid::new_v4()).refused("failed");
        commands.note(&action).await;
        commands.bus.publish(EngineEvent::DailyChanged);
    }

    /// Brings the second folder up to date and remembers how it answered. A folder that goes away or comes back is in
    /// the records once. When a person chose another folder meanwhile, what the one from before said is worth nothing:
    /// the change woke the clock, which copies to the new one.
    async fn copy_to_second_folder(&self) {
        let Some(folder) = self.settings().second_folder else { return };
        let commands = &self.shared.commands;
        let backups = &self.shared.backups;
        let copied = backups.maker.copy_to(&folder).await;
        let free = match &copied {
            Ok(_) => {
                let (free_bytes, folder) = (backups.maker.free_bytes(), folder.clone());
                folders::work(folders::ANSWER_TIME, move || free_bytes(&folder)).await.ok().map(disk::in_words)
            }
            Err(_) => None,
        };
        let mut not_before = backups.second_not_before.lock().await;
        if self.settings().second_folder.as_ref() != Some(&folder) {
            return;
        }
        *not_before = commands.clock.running_for() + TRY_AGAIN;
        let now = commands.clock.now();
        let before = backups.second.borrow().clone();
        let was_away = matches!(before, SecondFolder::Away { .. });
        let (code, after) = match copied {
            Ok(saved) => (was_away.then_some(ActionCode::SecondFolderBack), SecondFolder::Reachable { free, saved }),
            Err(e) => {
                let problem = folders::problem_words(&e);
                tracing::warn!(event = "backup.second_folder_away", folder = %folder.display(), error = %e, "The second folder of the backups cannot be used");
                let since = if let SecondFolder::Away { since, .. } = before { since } else { now };
                let lost = (!was_away).then_some(ActionCode::SecondFolderLost);
                (lost, SecondFolder::Away { since, problem })
            }
        };
        let is_changed = after != before;
        backups.second.send_replace(after.clone());
        drop(not_before);
        if let Some(code) = code {
            let details = match &after {
                SecondFolder::Away { problem, .. } => format!("The app tries again every hour: {problem}"),
                _ => "Every backup is there again".to_owned(),
            };
            commands.note(&Action::done(now, Who::System, code, details, Uuid::new_v4())).await;
        }
        if is_changed {
            commands.bus.publish(EngineEvent::DailyChanged);
        }
    }

    /// The regular look at what is due holds the lock for a moment too, and that is no reason to refuse a person.
    async fn nothing_else_runs(&self) -> Result<MutexGuard<'_, ()>, Problem> {
        tokio::time::timeout(WAIT_FOR_OTHERS, self.shared.backups.working.lock()).await.map_err(|_| {
            let words = "A backup is being made or copied at this moment. Try again in a minute.";
            Problem::new(409, "backup.busy", words, Uuid::new_v4())
        })
    }

    /// Shown on the page until what is given back goes.
    fn busy_with(&self, doing: Doing) -> impl Drop + use<> {
        struct Busy(Daily);
        impl Drop for Busy {
            fn drop(&mut self) {
                self.0.shared.backups.doing.send_replace(None);
                self.0.shared.commands.bus.publish(EngineEvent::DailyChanged);
            }
        }
        self.shared.backups.doing.send_replace(Some(doing));
        self.shared.commands.bus.publish(EngineEvent::DailyChanged);
        Busy(self.clone())
    }
}

/// The newest first. One with a later time than now is from a wrong clock and does not count.
fn newest_good(list: &[Backup], now: Timestamp) -> Option<Timestamp> {
    list.iter().map(|backup| backup.manifest.made_at).find(|made| *made <= now)
}

/// Rule 31.
fn is_late(now: Timestamp, last_good: Option<Timestamp>) -> bool {
    let days = SignedDuration::from_hours(i64::from(DAYS_WITHOUT_BACKUP) * 24);
    last_good.is_some_and(|last| now.duration_since(last) >= days)
}

/// Whether the folder leads into the data folder. Some network drives cannot say where a folder really is; the app has
/// just written there, so that alone is no reason to refuse them.
async fn is_inside(folder: PathBuf, data: PathBuf) -> bool {
    let look = move || Ok(folder.canonicalize()?.starts_with(data.canonicalize()?));
    folders::work(folders::ANSWER_TIME, look).await.unwrap_or(false)
}

/// The way in without a password exists only while there is no user, so nobody can bring in other users later.
async fn only_without_users(users: &Users) -> Result<(), Problem> {
    if users.first_admin_needed().await? {
        return Ok(());
    }
    let words = "The app has users already. Log in and restore from Settings, Backup.";
    Err(Problem::new(403, "backup.has_users", words, Uuid::new_v4()))
}

fn chosen(file: &str) -> Result<PathBuf, Problem> {
    let file = PathBuf::from(file.trim());
    if file.is_absolute() { Ok(file) } else { Err(wrong_field("file", "Choose the backup file.")) }
}

fn not_done(code: &'static str, problem: &str) -> Problem {
    let problem = problem.trim_end_matches('.');
    Problem::new(500, code, format!("Nothing was changed: {problem}."), Uuid::new_v4())
}
