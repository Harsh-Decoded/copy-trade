//! When a report is made, and what the page Reports shows (rules 19 to 23).

use std::path::PathBuf;

use domain::daily::{self, REPORT_FROM};
use domain::ist::ist_day;
use domain::rights::Permission;
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use uuid::Uuid;

use super::{Daily, Settings, time_words};
use crate::access::{Person, SessionId};
use crate::actions::{self, Action, ActionCode, Who};
use crate::events::EngineEvent;
use crate::excel;
use crate::mirroring::records;
use crate::platform::config::Mode;
use crate::platform::folders;
use crate::problem::Problem;
use crate::reports::content::{self, Content};
use crate::reports::{Report, file, is_of_whole_day, store};

/// A report that comes later than this was not made at its time (rule 23).
const LATE_AFTER: SignedDuration = SignedDuration::from_mins(10);
/// A report waits until nothing more came for this long, when trades came at an unusual time.
const QUIET: SignedDuration = SignedDuration::from_mins(10);

#[derive(Debug, Default)]
pub(super) struct Reports {
    /// One report at a time.
    working: Mutex<()>,
}

/// Which report the page asks for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ReportsQuery {
    /// None for the newest that matters: today's, or on a day without trading the last one.
    pub day: Option<Date>,
    /// None for the mode that runs now.
    pub mode: Option<Mode>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportsView {
    pub today: Date,
    pub day: Date,
    pub mode: Mode,
    /// The modes with a report, and the one that runs now.
    pub modes: Vec<Mode>,
    /// The days with a report, newest first.
    pub days: Vec<Date>,
    pub report: Option<ReportView>,
    /// Such as "16:00"; None when it is switched off.
    pub report_at: Option<String>,
    /// Whether the app makes one by itself today.
    pub is_trading_day: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportView {
    pub made_at: Timestamp,
    /// None when the app made it by itself.
    pub made_by: Option<String>,
    pub is_late: bool,
    /// False when it was made while the exchanges were still open (rule 22).
    pub is_of_whole_day: bool,
    pub content: Content,
    pub file: Option<PathBuf>,
    pub file_problem: Option<String>,
}

impl From<Report> for ReportView {
    fn from(report: Report) -> Self {
        Self {
            made_at: report.made_at,
            is_of_whole_day: is_of_whole_day(report.day, report.made_at),
            made_by: report.made_by,
            is_late: report.is_late,
            content: report.content,
            file: report.file,
            file_problem: report.file_problem,
        }
    }
}

impl Daily {
    /// Rules 19 and 23: today's report once its time has come, and the one of the last day on which the app was
    /// closed before that time.
    pub(super) async fn report_when_due(&self) {
        let settings = self.settings();
        if !settings.report_is_on {
            return;
        }
        if let Err(e) = self.make_due_reports(&settings).await {
            tracing::error!(event = "report.not_made", error = %e, "The end-of-day report could not be made; the app tries again");
        }
    }

    async fn make_due_reports(&self, settings: &Settings) -> Result<(), sqlx::Error> {
        let shared = &*self.shared;
        let pool = &shared.commands.pool;
        let now = shared.commands.clock.now();
        let today = ist_day(now);
        // On another day the positions still belong to the day before.
        if self.has_just_started() || shared.mirroring.day().await != today {
            return Ok(());
        }
        if let Some(day) = records::last_ended_day(pool, today).await? {
            for mode in self.modes_due(day, daily::moment(day, REPORT_FROM)).await? {
                self.make(mode, day, None, false, true).await?;
            }
        }
        let due = daily::moment(today, settings.report_at);
        if now < due {
            return Ok(());
        }
        let modes = self.modes_due(today, due).await?;
        if modes.is_empty() {
            return Ok(());
        }
        let has_live_prices = shared.mirroring.save_prices().await?;
        for mode in modes {
            self.make(mode, today, None, has_live_prices, now.duration_since(due) > LATE_AFTER).await?;
        }
        Ok(())
    }

    /// The modes of which the app makes a report of the day now: there is none from after `due`, or something of that
    /// day came in after it was made, such as the trades of a folder that was away.
    async fn modes_due(&self, day: Date, due: Timestamp) -> Result<Vec<Mode>, sqlx::Error> {
        let pool = &self.shared.commands.pool;
        let now = self.shared.commands.clock.now();
        let mut modes = Vec::new();
        if !self.has_report(day).await? {
            return Ok(modes);
        }
        for mode in records::modes_of(pool, day).await? {
            let made_at = store::made_at(pool, mode, day).await?.filter(|at| *at >= due);
            let last = records::last_change(pool, mode, day).await?;
            let is_quiet = last.is_none_or(|last| now.duration_since(last) >= QUIET);
            let is_due = match made_at {
                Some(made_at) => is_quiet && last > Some(made_at),
                // A session on a holiday is in the evening, long after the time of the report.
                None => is_quiet || self.shared.days.is_trading_day(day),
            };
            if is_due {
                modes.push(mode);
            }
        }
        Ok(modes)
    }

    /// None on a holiday, unless something was traded all the same (rule 19).
    async fn has_report(&self, day: Date) -> Result<bool, sqlx::Error> {
        Ok(self.shared.days.is_trading_day(day) || records::has_records(&self.shared.commands.pool, day).await?)
    }

    /// Makes the report of a day, keeps it with its record, then writes its Excel file.
    async fn make(
        &self,
        mode: Mode,
        day: Date,
        person: Option<&Person>,
        has_live_prices: bool,
        is_late: bool,
    ) -> Result<(), sqlx::Error> {
        let shared = &*self.shared;
        let commands = &shared.commands;
        let _one = shared.reports.working.lock().await;
        let now = commands.clock.now();
        let is_whole_day = is_of_whole_day(day, now);
        let content = content::build(&commands.pool, mode, day, has_live_prices, is_whole_day).await?;
        if person.is_none() && content.clients.is_empty() {
            // An office that is not set up yet has nothing to report.
            return Ok(());
        }
        let made_by = person.map(|person| person.name.clone());
        let report = Report { day, mode, made_at: now, made_by, is_late, content, file: None, file_problem: None };
        let details = format!(
            "{}, {}{}",
            mode.words(),
            day.strftime("%-d %b %Y"),
            if is_late { ", later than its time" } else { "" }
        );
        let who = person.map_or(Who::System, Who::from);
        let action = Action::done(now, who, ActionCode::ReportMade, details, Uuid::new_v4());
        let mut tx = commands.pool.begin().await?;
        store::save(&mut tx, &report, person.map(|person| &person.user_id)).await?;
        actions::save(&mut tx, &action).await?;
        tx.commit().await?;
        tracing::info!(event = "report.made", trace_id = %action.trace_id.simple(), day = %day, mode = mode.as_str(), is_late, "The end-of-day report was made");
        // It counts as made from here on, whatever happens to its file.
        let _ = self.write_file(&report).await?;
        commands.bus.publish(EngineEvent::DailyChanged);
        commands.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }

    /// Writes the Excel file into the folder of the settings, or into the usual one when that cannot be used (rule 21).
    /// None when neither worked.
    async fn write_file(&self, report: &Report) -> Result<Option<PathBuf>, sqlx::Error> {
        let pool = &self.shared.commands.pool;
        let mut orders = records::orders(pool, report.mode, report.day).await?;
        // A file that is written again later holds the same as its report.
        orders.retain(|order| order.at <= report.made_at);
        let made = file::book(report, orders).and_then(|mut book| book.save_to_buffer());
        let settings = self.settings();
        let usual = self.shared.usual_reports.clone();
        let chosen = settings.report_folder.unwrap_or_else(|| usual.clone());
        let mut written = None;
        let mut problem = None;
        match made {
            Err(e) => {
                tracing::error!(event = "report.no_file", error = %e, "The Excel file of a report could not be made");
                problem = Some("The Excel file could not be made. The app log says why.".to_owned());
            }
            Ok(bytes) => {
                let folders = if chosen == usual { vec![usual] } else { vec![chosen, usual] };
                for folder in folders {
                    let path = file::path(&folder, report);
                    match excel::put(bytes.clone(), path.clone()).await {
                        Ok(()) => {
                            written = Some(path);
                            break;
                        }
                        Err(e) => {
                            tracing::warn!(event = "report.file_refused", folder = %folder.display(), error = %e, "The Excel file of a report could not be written");
                            let why = folders::problem_words(&e);
                            problem.get_or_insert(format!("It could not be written to {}: {why}.", path.display()));
                        }
                    }
                }
            }
        }
        store::save_file(pool, (report.mode, report.day), written.as_deref(), problem.as_deref()).await?;
        Ok(written)
    }

    /// The page Reports.
    pub async fn reports(&self, session: SessionId, query: ReportsQuery) -> Result<ReportsView, Problem> {
        self.shared.commands.access.allow(session, Permission::SeePages)?;
        self.read_reports(query).await.map_err(|e| self.shared.commands.database_problem(&e))
    }

    async fn read_reports(&self, query: ReportsQuery) -> Result<ReportsView, sqlx::Error> {
        let shared = &*self.shared;
        let pool = &shared.commands.pool;
        let today = ist_day(shared.commands.clock.now());
        let settings = self.settings();
        let runs = shared.mirroring.door().await.mode;
        let mode = query.mode.unwrap_or(runs);
        let of_reports = store::modes(pool).await?;
        let modes = [Mode::Test, Mode::Live].into_iter().filter(|one| *one == runs || of_reports.contains(one));
        let days = store::days(pool, mode).await?;
        let is_trading_day = shared.days.is_trading_day(today);
        let newest = days.first().copied().filter(|_| !is_trading_day).unwrap_or(today);
        let day = query.day.unwrap_or(newest);
        Ok(ReportsView {
            today,
            day,
            mode,
            modes: modes.collect(),
            report: store::one(pool, mode, day).await?.map(ReportView::from),
            days,
            report_at: settings.report_is_on.then(|| time_words(settings.report_at)),
            is_trading_day,
        })
    }

    /// Make now, or once more (rule 22): the report of today until this moment. The one that comes by itself replaces
    /// it when its time has not come yet.
    pub async fn make_report(&self, session: SessionId) -> Result<ReportsView, Problem> {
        let shared = &*self.shared;
        let commands = &shared.commands;
        let person = commands.gate(session, Permission::DailyWork, ActionCode::ReportMade).await?;
        let made = async {
            let is_live = shared.mirroring.save_prices().await?;
            let (mode, day) = (shared.mirroring.door().await.mode, shared.mirroring.day().await);
            self.make(mode, day, Some(&person), is_live, false).await?;
            self.read_reports(ReportsQuery { day: Some(day), mode: Some(mode) }).await
        };
        made.await.map_err(|e| commands.database_problem(&e))
    }

    /// The Excel file of a report, written again when it is gone. The shell opens it.
    pub async fn report_file(&self, session: SessionId, day: Date, mode: Mode) -> Result<PathBuf, Problem> {
        let commands = &self.shared.commands;
        commands.access.allow(session, Permission::SeePages)?;
        let _one = self.shared.reports.working.lock().await;
        let report = store::one(&commands.pool, mode, day).await.map_err(|e| commands.database_problem(&e))?;
        let Some(report) = report else {
            let words = "There is no report of this day.";
            return Err(Problem::new(404, "report.not_there", words, Uuid::new_v4()));
        };
        if let Some(path) = report.file.clone() {
            let there = path.clone();
            if folders::work(folders::ANSWER_TIME, move || Ok(there.is_file())).await.unwrap_or(false) {
                return Ok(path);
            }
        }
        let written = self.write_file(&report).await.map_err(|e| commands.database_problem(&e))?;
        commands.bus.publish(EngineEvent::DailyChanged);
        written.ok_or_else(|| {
            let words = "The Excel file could not be written. The page says why.";
            Problem::new(500, "report.no_file", words, Uuid::new_v4())
        })
    }
}
