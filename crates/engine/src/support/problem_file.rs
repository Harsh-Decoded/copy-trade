//! The problem file (rules 40 to 42): one zip for the person who helps, with the logs, the state of the app and what the
//! person says. No key, password, name of a person or a client, code or server address is in it. A key or password in
//! what goes in means no file, and the finished file is searched for every code the app knows too. The app sends it
//! nowhere.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use domain::ist::{day_bounds, ist, ist_day};
use domain::rights::Permission;
use jiff::civil::Date;
use jiff::{Span, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::hidden::Hidden;
use super::in_json::{any_text, object};
use super::this_pc::{ThisPc, pc_of};
use super::{DatabaseSize, database_size, old_names};
use crate::access::{Person, SessionId};
use crate::accounts::Accounts;
use crate::accounts::view::AccountsView;
use crate::actions::read::{ActionRow, newest};
use crate::actions::{Action, ActionCode};
use crate::backup::when;
use crate::command::{Commands, wrong_field};
use crate::daily::Daily;
use crate::daily::old_files::logs_since;
use crate::dashboard;
use crate::engine::About;
use crate::health::Health;
use crate::market_data::MarketData;
use crate::market_data::view::MarketDataView;
use crate::masters::{Masters, MastersView};
use crate::mirroring::Mirroring;
use crate::office::Office;
use crate::platform::config::{DB_PASSWORD_VAR, Mode, Secret};
use crate::platform::disk;
use crate::platform::own_database::OwnDatabase;
use crate::problem::Problem;
use crate::problems::Problems;
use crate::problems::view::{ProblemsQuery, ProblemsView};

/// The most the person can write about what happened.
const WORDS_MAX: usize = 5_000;
const ACTIONS_MAX: i64 = 1_000;
/// A log that fills up without end must not make a file that nobody can send.
const MOST_OF_A_LOG: u64 = 50 * 1024 * 1024;

const READ_ME: &str = "read me first.txt";
const STATE: &str = "state.json";
const ACTIONS: &str = "actions.jsonl";

/// The logs of how many days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogsOf {
    Today,
    ThreeDays,
    FourteenDays,
}

impl LogsOf {
    fn first_day(self, today: Date) -> Date {
        let before = match self {
            LogsOf::Today => 0,
            LogsOf::ThreeDays => 2,
            LogsOf::FourteenDays => 13,
        };
        today.saturating_sub(Span::new().days(before))
    }

    const fn words(self) -> &'static str {
        match self {
            LogsOf::Today => "today",
            LogsOf::ThreeDays => "the last 3 days",
            LogsOf::FourteenDays => "the last 14 days",
        }
    }
}

/// The dialog as a person fills it in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemDraft {
    /// What happened, in the person's own words.
    pub words: String,
    pub logs_of: LogsOf,
}

/// The parts of the app that say how they are.
pub(crate) struct Sources<'a> {
    pub commands: Commands,
    pub about: &'a About,
    pub health: Health,
    pub masters: &'a Masters,
    pub accounts: &'a Accounts,
    pub market_data: &'a MarketData,
    pub mirroring: &'a Mirroring,
    pub problems: &'a Problems,
    pub daily: &'a Daily,
    pub office: &'a Office,
    pub own_database: Option<&'a OwnDatabase>,
}

/// The name that the file window suggests, such as "problem 2026-12-28 1940.zip".
pub(crate) fn name(now: Timestamp) -> String {
    format!("problem {}.zip", now.to_zoned_datetime(ist()).strftime("%Y-%m-%d %H%M"))
}

pub(crate) async fn save(
    sources: Sources<'_>,
    session: SessionId,
    draft: &ProblemDraft,
    path: &Path,
) -> Result<(), Problem> {
    let commands = sources.commands.clone();
    let person = commands.gate(session, Permission::DailyWork, ActionCode::ProblemFileSaved).await?;
    let words = draft.words.trim();
    if words.chars().count() > WORDS_MAX {
        return Err(wrong_field("words", "Use at most 5,000 characters."));
    }
    let now = commands.clock.now();
    let today = ist_day(now);
    let from = draft.logs_of.first_day(today);
    let restored_at = sources.runs_since_restore(now).await?.filter(|at| ist_day(*at) >= from);
    let logs = logs(&sources.about.log_folder, restored_at.map_or(from, ist_day));
    let actions = newest(&commands.pool, (day_bounds(from).0, day_bounds(today).1), ACTIONS_MAX);
    let actions = actions.await.map_err(|e| commands.database_problem(&e))?;
    let state = sources.state(session, now).await?;
    // Last, so that a client who is added meanwhile is known here when anything above names it.
    let hidden = sources.hidden(&ThisPc::from_environment(), &state).await?;
    if hidden.has_secret(words) {
        return Err(wrong_field("words", "A key or password of the app is in your words. Take it out."));
    }
    let made = Made {
        head: head(&person, (sources.about, sources.mirroring.door().await.mode), now),
        words: words.to_owned(),
        logs_of: draft.logs_of,
        state,
        actions,
        logs,
        restored_at,
        hidden,
    };
    let trace_id = Uuid::new_v4();
    let details = format!("Logs of {}", draft.logs_of.words());
    let action = Action::done(now, (&person).into(), ActionCode::ProblemFileSaved, details, trace_id);
    let finished = tokio::task::spawn_blocking(move || made.finished()).await;
    let bytes = match finished.map_err(io::Error::other).and_then(|finished| finished) {
        Ok(Finished::Safe(bytes)) => bytes,
        Ok(Finished::Holds { part }) => {
            tracing::error!(event = "problem_file.not_safe", trace_id = %trace_id.simple(), part = %part, "The problem file held something that must not leave this PC");
            commands.save_alone(&action.refused("not_safe")).await?;
            let words = format!(
                "The file was not saved: the app found a key, a password or a code in “{part}” that it could not hide. \
                 Tell this to the person who helps you."
            );
            return Err(Problem::new(422, "problem_file.not_safe", words, trace_id));
        }
        Err(e) => return Err(not_written(&e, trace_id)),
    };
    let to = path.to_owned();
    let put = async move {
        let put = tokio::task::spawn_blocking(move || disk::put(&bytes, &to)).await.map_err(io::Error::other);
        put.and_then(|put| put).map_err(|e| not_written(&e, trace_id))
    };
    commands.save_file(&action, path, put).await
}

fn not_written(error: &io::Error, trace_id: Uuid) -> Problem {
    tracing::warn!(event = "problem_file.not_written", trace_id = %trace_id.simple(), error = %error, "The problem file could not be written");
    Problem::new(422, "problem_file.not_written", format!("The file could not be written: {error}."), trace_id)
}

/// Without the keys the finished file cannot be searched, so there is none.
fn no_keys(error: &impl std::fmt::Display) -> Problem {
    let trace_id = Uuid::new_v4();
    tracing::warn!(event = "problem_file.no_keys", trace_id = %trace_id.simple(), error = %error, "The keys could not be read to search the problem file for them");
    let words = format!("The file was not saved, because the app could not search it for your keys: {error}.");
    Problem::new(503, "problem_file.no_keys", words, trace_id)
}

fn head(person: &Person, (about, mode): (&About, Mode), now: Timestamp) -> String {
    format!(
        "Made on {} IST by {} ({}).\nVersion {}, code {}, {}.",
        now.to_zoned_datetime(ist()).strftime("%-d %b %Y, %H:%M:%S"),
        person.user_id,
        person.right.words(),
        about.version,
        about.commit,
        mode.words(),
    )
}

impl Sources<'_> {
    /// When the app first ran on a restored backup. What was logged until then may name a client, a user or a server
    /// that the restored database does not know, so nothing would find it.
    async fn runs_since_restore(&self, now: Timestamp) -> Result<Option<Timestamp>, Problem> {
        let database = |e| self.commands.database_problem(&e);
        let Some(restore) = self.daily.last_restore().await.map_err(database)? else { return Ok(None) };
        let first: Option<jiff_sqlx::Timestamp> =
            sqlx::query_scalar("SELECT min(at) FROM action_record WHERE action = $1 AND at >= $2")
                .bind(ActionCode::Started.as_str())
                .bind(jiff_sqlx::Timestamp::from(restore.at))
                .fetch_one(&self.commands.pool)
                .await
                .map_err(database)?;
        Ok(Some(first.map_or(now, jiff_sqlx::Timestamp::to_jiff)))
    }

    /// Everything that must not be in the file.
    async fn hidden(&self, this_pc: &ThisPc, state: &Value) -> Result<Hidden, Problem> {
        let mut hidden = Hidden::default();
        // First, so that an account that is a master is not only one of the other codes of its log in.
        self.masters.tell_hidden(&mut hidden).await;
        self.accounts.tell_hidden(&mut hidden).await.map_err(|e| no_keys(&e))?;
        self.market_data.tell_hidden(&mut hidden).await.map_err(|e| no_keys(&e))?;
        match self.own_database {
            Some(own) => {
                for password in own.both_passwords().await.map_err(|e| no_keys(&e))? {
                    hidden.secret(&password);
                }
            }
            // The database of a development copy.
            None => {
                if let Ok(password) = std::env::var(DB_PASSWORD_VAR) {
                    hidden.secret(&Secret::new(password));
                }
            }
        }
        if let Some(key) = self.office.certificate_key().await.map_err(|e| no_keys(&e))? {
            hidden.secret(&key);
        }
        for (id, name) in self.office.every_name().await.map_err(|e| self.commands.database_problem(&e))? {
            hidden.office_pc(id, &name);
        }
        hidden.this_pc(this_pc);
        tell_pcs(state, &mut hidden);
        old_names::tell_hidden(&self.commands.pool, &mut hidden)
            .await
            .map_err(|e| self.commands.database_problem(&e))?;
        Ok(hidden)
    }

    async fn state(&self, session: SessionId, now: Timestamp) -> Result<Value, Problem> {
        let about = self.about;
        let size = database_size(&self.commands.pool).await.map_err(|e| self.commands.database_problem(&e))?;
        let DatabaseSize { tables, bytes } = size;
        let backups = self.daily.backups(session).await?;
        let run = self.mirroring.now(session).await?;
        let rules = self.mirroring.rules(session).await?.now;
        let problems = self.problems.list(session, ProblemsQuery::default()).await?;
        Ok(json!({
            "made_at": now,
            "app": {
                "version": about.version,
                "commit": about.commit,
                "built_at": about.built_at,
                "data_folder": about.data_folder,
                "log_folder": about.log_folder,
                "log_level": about.log_level,
                "free_disk": dashboard::free_disk(&about.data_folder),
            },
            "database": { "server": about.database, "state": self.health.database, "tables": tables, "bytes": bytes },
            "settings": { "end_of_day": self.daily.end_of_day(session).await?, "mirroring": rules },
            "mirroring": { "mode": run.mode, "run": run.run, "since": run.since, "why": run.words, "killed": run.killed, "no_new_positions": run.stops },
            "problems": problems_state(&problems),
            "office_pcs": self.office.overview(session).await?,
            "backup": {
                "folder": backups.folder,
                "second_folder": backups.second_folder,
                "second": backups.second,
                "failed": backups.failed,
                "is_late": backups.is_late,
                "last_restore": backups.last_restore,
                "newest": backups.backups.first(),
                "kept": backups.backups.len(),
            },
            "masters": masters_state(&self.masters.overview(session).await?),
            "accounts": accounts_state(&self.accounts.overview(session).await?),
            "market_data": market_data_state(&self.market_data.overview(session).await?),
        }))
    }
}

/// The PCs that the folders of the settings are on. A log line may name one without its folder.
fn tell_pcs(state: &Value, hidden: &mut Hidden) {
    any_text(state, &mut |text| {
        if let Some(pc) = pc_of(text) {
            hidden.other_pc(pc);
        }
        false
    });
}

fn masters_state(view: &MastersView) -> Value {
    let one = |master: &crate::master::view::MasterView| {
        json!({
            "name": master.name,
            "light": master.light,
            "files": master.sources,
            "account": master.account,
            "problems": master.notices,
            "contracts_held": master.positions,
            "trades_today": master.trades_today,
            "lines_not_read": master.lines_not_read,
        })
    };
    view.masters.iter().map(one).collect()
}

/// The settings and states, without the funds: how much money a client has helps nobody to find a fault.
fn accounts_state(view: &AccountsView) -> Value {
    let log_ins: Vec<Value> = view
        .log_ins
        .iter()
        .map(|log_in| {
            json!({
                "name": log_in.name,
                "is_encrypted": log_in.is_encrypted,
                "api_version": log_in.api_version,
                "kind": log_in.kind,
                "codes": log_in.codes,
                "clients_here": log_in.clients_here,
                "state": log_in.state,
                "since": log_in.since,
                "last_answer": log_in.last_answer,
            })
        })
        .collect();
    let clients: Vec<Value> = view
        .clients
        .iter()
        .map(|client| {
            json!({
                "name": client.name,
                "log_in": client.log_in,
                "is_on": client.is_on,
                "state": client.state,
                "size": client.size,
                "segments": client.segments,
                "funds_read_at": client.funds.as_ref().map(|funds| funds.at),
                "funds_problem": client.funds_problem,
            })
        })
        .collect();
    json!({ "light": view.light, "log_ins": log_ins, "clients": clients, "problems": view.notices })
}

fn market_data_state(view: &MarketDataView) -> Value {
    let feed = view.feed.as_ref().map(|feed| {
        json!({
            "is_encrypted": feed.is_encrypted,
            "state": feed.state,
            "since": feed.since,
            "followed": feed.followed,
            "allowed": feed.allowed,
            "newest_at": feed.newest_at,
            "clock_behind_ms": feed.clock_behind_ms,
        })
    });
    json!({ "light": view.light, "feed": feed, "problem": view.notice, "list_day": view.list_day, "lists": view.lists })
}

/// Without the names of the people who marked them as done.
fn problems_state(view: &ProblemsView) -> Value {
    let rows: Vec<Value> = view
        .rows
        .iter()
        .map(|row| {
            json!({
                "at": row.at,
                "kind": row.mark.words,
                "light": row.mark.light,
                "title": row.title,
                "details": row.details,
                "step": row.step_id,
                "done_at": row.done_at,
            })
        })
        .collect();
    json!({ "open": view.open, "latest": rows })
}

/// What goes into the file, before anything is hidden.
struct Made {
    head: String,
    words: String,
    logs_of: LogsOf,
    state: Value,
    actions: Vec<ActionRow>,
    logs: Vec<Log>,
    /// The first run on a restored backup, when that is within the days of the logs.
    restored_at: Option<Timestamp>,
    hidden: Hidden,
}

struct Log {
    name: String,
    path: PathBuf,
    /// The app writes on. What comes after this may name somebody who was not known yet.
    bytes: u64,
}

fn logs(folder: &Path, from: Date) -> Vec<Log> {
    let log = |(name, path): (String, PathBuf)| {
        let bytes = std::fs::metadata(&path).map_or(0, |file| file.len());
        Log { name, path, bytes }
    };
    logs_since(folder, from).into_iter().map(log).collect()
}

enum Finished {
    Safe(Vec<u8>),
    /// A key was in this part, or a code is still in it.
    Holds {
        part: String,
    },
}

impl Made {
    fn finished(&self) -> io::Result<Finished> {
        let mut file = Parts::new(&self.hidden);
        let mut cut = Vec::new();
        for log in &self.logs {
            if file.log(log, self.restored_at)? {
                cut.push(log.name.as_str());
            }
        }
        file.state(&self.state)?;
        file.actions(self.actions.iter().rev().map(action_line))?;
        file.text(READ_ME, &self.read_me(&cut))?;
        file.finished()
    }

    fn read_me(&self, cut: &[&str]) -> String {
        let words = if self.words.is_empty() { "Nothing was written." } else { &self.words };
        let cut = if cut.is_empty() {
            String::new()
        } else {
            format!("\nToo large, so only the newest 50 MB are here: {}.", cut.join(", "))
        };
        let restored = self.restored_at.map_or_else(String::new, |at| {
            format!(
                "\nA backup was restored, and the app runs on it since {}. The logs from before are left out, because \
                 they may name somebody whom the app does not know any more. The database log begins on the next day.",
                when(at)
            )
        });
        let (actions, logs_of) = (self.actions.len(), self.logs_of.words());
        format!(
            "{}\n\nWHAT HAPPENED\n{words}\n\nWHAT IS HERE\n\
             {STATE}: version, settings, the state of each connection and the latest problems at that moment.\n\
             {ACTIONS}: the latest {actions} actions of {logs_of}, the oldest first.\n\
             logs: the app log and the database log of {logs_of}.{cut}{restored}\n\n\
             WHAT IS HIDDEN\n\
             Names and codes are numbers, the same ones as in the app log: “Client” with the number of client_id, \
             “Log in” with the number of log_in_id. “User” with a user ID is the name of that person. The addresses of \
             the servers, the Windows user and the names of the PCs are hidden too; ~ is the folder of the Windows \
             user. There is no key and no password: the app searched for every one it knows.\n",
            self.head
        )
    }
}

/// An action without the name of the person and without the values before and after.
fn action_line(row: &ActionRow) -> Value {
    json!({
        "at": row.at,
        "who": row.user_id.as_deref().unwrap_or(&row.actor),
        "pc": row.pc,
        "right": row.right,
        "action": row.action,
        "title": row.title,
        "done": row.done,
        "reason": row.reason,
        "subject": row.subject,
        "details": row.details,
        "trace_id": row.trace_id.simple().to_string(),
    })
}

/// The one way into the file: everything is searched for keys as it is, then passes through what is hidden.
struct Parts<'h> {
    zip: ZipWriter<Cursor<Vec<u8>>>,
    hidden: &'h Hidden,
    /// The part that is being written.
    part: String,
    /// The first part with a key or password. Hiding a code inside a key would leave the rest of the key, so the
    /// finished text alone cannot tell.
    holds: Option<String>,
}

impl<'h> Parts<'h> {
    fn new(hidden: &'h Hidden) -> Self {
        Self { zip: ZipWriter::new(Cursor::new(Vec::new())), hidden, part: String::new(), holds: None }
    }

    fn begin(&mut self, name: &str) -> io::Result<()> {
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        name.clone_into(&mut self.part);
        Ok(self.zip.start_file(name, options)?)
    }

    fn look_for_keys(&mut self, text: &str) {
        if self.holds.is_none() && self.hidden.has_secret(text) {
            self.holds = Some(self.part.clone());
        }
    }

    fn text(&mut self, name: &str, text: &str) -> io::Result<()> {
        self.begin(name)?;
        self.look_for_keys(text);
        self.zip.write_all(self.hidden.replaced(text).as_bytes())
    }

    fn state(&mut self, state: &Value) -> io::Result<()> {
        self.begin(STATE)?;
        let state = self.hide(state);
        Ok(serde_json::to_writer_pretty(&mut self.zip, &state)?)
    }

    /// One action a line.
    fn actions(&mut self, actions: impl Iterator<Item = Value>) -> io::Result<()> {
        self.begin(ACTIONS)?;
        for action in actions {
            let action = self.hide(&action);
            writeln!(self.zip, "{action}")?;
        }
        Ok(())
    }

    fn hide(&mut self, value: &Value) -> Value {
        self.look_for_keys(&value.to_string());
        let mut value = value.clone();
        self.hidden.hide_in(&mut value);
        value
    }

    /// Adds the newest part of a log; true when its beginning was left out because the log is too large. After a
    /// restore a log begins with the first line that is surely from after it.
    fn log(&mut self, log: &Log, restored_at: Option<Timestamp>) -> io::Result<bool> {
        self.begin(&format!("logs/{}", log.name))?;
        let too_much = log.bytes.saturating_sub(MOST_OF_A_LOG);
        let mut file = File::open(&log.path)?;
        file.seek(SeekFrom::Start(too_much))?;
        let mut lines = BufReader::new(file.take(log.bytes - too_much));
        let mut line = Vec::new();
        if too_much > 0 {
            lines.read_until(b'\n', &mut line)?;
        }
        let mut not_before = restored_at.filter(|at| day_of(&log.name).is_none_or(|day| day <= ist_day(*at)));
        loop {
            line.clear();
            lines.read_until(b'\n', &mut line)?;
            // Nothing would find half a name at the end of half a line.
            let Some(line) = line.strip_suffix(b"\n") else { return Ok(too_much > 0) };
            let line = String::from_utf8_lossy(line);
            if not_before.is_some_and(|from| written_at(&line).is_none_or(|at| at < from)) {
                continue;
            }
            not_before = None;
            self.look_for_keys(&line);
            writeln!(self.zip, "{}", self.hidden.replaced_line(&line))?;
        }
    }

    fn finished(self) -> io::Result<Finished> {
        let bytes = self.zip.finish()?.into_inner();
        let holds = match self.holds {
            Some(part) => Some(part),
            None => first_part_left(&bytes, self.hidden)?,
        };
        Ok(holds.map_or(Finished::Safe(bytes), |part| Finished::Holds { part }))
    }
}

/// The day in the name of a log, such as "app.2026-12-28.log".
fn day_of(name: &str) -> Option<Date> {
    let (_, day) = name.strip_suffix(".log")?.split_at_checked(name.len().checked_sub("2026-12-28.log".len())?)?;
    day.parse().ok()
}

/// The moment of a line of the app log. The database log has none that can be trusted: it is in the time of the PC.
fn written_at(line: &str) -> Option<Timestamp> {
    object(line)?.get("ts")?.as_str()?.parse().ok()
}

/// Reads the finished file again, as the person who gets it will.
fn first_part_left(file: &[u8], hidden: &Hidden) -> io::Result<Option<String>> {
    let mut zip = ZipArchive::new(Cursor::new(file))?;
    for at in 0..zip.len() {
        let mut part = zip.by_index(at)?;
        let mut text = String::new();
        part.read_to_string(&mut text)?;
        let name = part.name()?.into_owned();
        let is_code_left = if name == STATE {
            hidden.is_left_in_value(&serde_json::from_str(&text)?)
        } else {
            text.lines().any(|line| hidden.is_left_in_line(line))
        };
        if is_code_left || hidden.has_secret(&text) {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::support::hidden::StandIn;

    fn made(hidden: Hidden, words: &str) -> Made {
        Made {
            head: "Made on 28 Dec 2026".into(),
            words: words.into(),
            logs_of: LogsOf::Today,
            state: json!({ "name": "Kiran Rao" }),
            actions: Vec::new(),
            logs: Vec::new(),
            restored_at: None,
            hidden,
        }
    }

    fn part(file: &[u8], name: &str) -> String {
        let mut text = String::new();
        ZipArchive::new(Cursor::new(file)).unwrap().by_name(name).unwrap().read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn the_logs_begin_1_3_or_14_days_ago() {
        let today = date(2027, 1, 2);
        assert_eq!(LogsOf::Today.first_day(today), today);
        assert_eq!(LogsOf::ThreeDays.first_day(today), date(2026, 12, 31));
        assert_eq!(LogsOf::FourteenDays.first_day(today), date(2026, 12, 20));
    }

    #[test]
    fn what_the_person_wrote_and_the_state_are_hidden_too() {
        let mut hidden = Hidden::default();
        hidden.name("Kiran Rao", StandIn::Client(2));
        let Finished::Safe(file) = made(hidden, "Kiran Rao got no order").finished().unwrap() else {
            panic!("nothing is left")
        };
        assert!(part(&file, READ_ME).contains("WHAT HAPPENED\nClient 2 got no order\n"));
        assert_eq!(serde_json::from_str::<Value>(&part(&file, STATE)).unwrap(), json!({ "name": "Client 2" }));
    }

    #[test]
    fn a_file_that_still_holds_a_key_is_not_made() {
        let mut hidden = Hidden::default();
        hidden.secret(&Secret::new("planted-key-1"));
        let Finished::Holds { part } = made(hidden, "it said planted-key-1").finished().unwrap() else {
            panic!("the key is found")
        };
        assert_eq!(part, READ_ME);
    }

    /// A log in a folder of its own.
    fn log(name: &str, text: &str) -> Log {
        let folder = std::env::temp_dir().join(format!("problem file {}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, text).unwrap();
        Log { name: name.into(), path, bytes: text.len() as u64 }
    }

    fn safe(made: Made) -> Vec<u8> {
        for log in &made.logs {
            assert!(log.path.exists());
        }
        let finished = made.finished().unwrap();
        for log in &made.logs {
            std::fs::remove_dir_all(log.path.parent().unwrap()).unwrap();
        }
        match finished {
            Finished::Safe(file) => file,
            Finished::Holds { part } => panic!("something is left in {part}"),
        }
    }

    #[test]
    fn a_key_that_holds_a_code_is_found_before_the_code_is_hidden() {
        let hidden = || {
            let mut hidden = Hidden::default();
            hidden.code("TC0101", StandIn::Client(3));
            hidden.secret(&Secret::new("TC0101@99xy"));
            hidden
        };
        let mut in_a_log = made(hidden(), "");
        in_a_log.logs.push(log("app.2026-12-28.log", "{\"said\":\"no TC0101@99xy\"}\n"));
        let mut in_the_state = made(hidden(), "");
        in_the_state.state = json!({ "problem": "TC0101@99xy" });
        for (made, place) in [(in_a_log, "logs/app.2026-12-28.log"), (in_the_state, STATE)] {
            let Finished::Holds { part } = made.finished().unwrap() else { panic!("the key is found") };
            assert_eq!(part, place);
        }
    }

    #[test]
    fn every_part_can_be_read_when_a_code_is_a_number_and_a_name_a_word_of_the_app() {
        let mut hidden = Hidden::default();
        hidden.code("10234", StandIn::Client(3));
        hidden.code("Test", StandIn::LogIn(1));
        let mut made = made(hidden, "10234 got no order");
        made.state = json!({ "app": { "mode": "test" }, "bytes": 10234, "client": "10234" });
        made.logs.push(log("app.2026-12-28.log", "{\"bytes\":10234,\"mode\":\"test\",\"said\":\"10234\"}\n"));
        let file = safe(made);
        let read = |name: &str| serde_json::from_str::<Value>(&part(&file, name)).unwrap();
        assert_eq!(read(STATE), json!({ "app": { "mode": "test" }, "bytes": 10234, "client": "Client 3" }));
        let line = json!({ "bytes": 10234, "mode": "test", "said": "Client 3" });
        assert_eq!(read("logs/app.2026-12-28.log"), line);
    }

    #[test]
    fn the_folders_of_the_app_name_neither_the_windows_user_nor_a_pc() {
        let state = json!({
            "app": { "data_folder": r"C:\Users\Ravi Shah\AppData\Roaming\x" },
            "backup": { "second_folder": r"\\OFFICE2\backup" },
        });
        let mut hidden = Hidden::default();
        let home = Some(r"C:\Users\Ravi Shah".into());
        hidden.this_pc(&ThisPc { windows_user: Some("Ravi Shah".into()), names: vec!["OFFICE".into()], home });
        tell_pcs(&state, &mut hidden);
        let mut made = made(hidden, "OFFICE2 was off");
        made.state = state.clone();
        let line =
            json!({ "data_dir": r"C:\Users\Ravi Shah\AppData", "windows_user": "Ravi Shah", "said": "OFFICE2 is off" });
        made.logs.push(log("app.2026-12-28.log", &format!("{line}\n")));
        let file = safe(made);
        let shown = json!({
            "app": { "data_folder": r"~\AppData\Roaming\x" },
            "backup": { "second_folder": r"\\[other PC]\backup" },
        });
        assert_eq!(serde_json::from_str::<Value>(&part(&file, STATE)).unwrap(), shown);
        let shown = json!({ "data_dir": r"~\AppData", "windows_user": "[Windows user]", "said": "[other PC] is off" });
        assert_eq!(part(&file, "logs/app.2026-12-28.log"), format!("{shown}\n"));
        assert!(part(&file, READ_ME).contains("[other PC] was off"));
    }

    #[test]
    fn what_the_app_logs_after_the_names_were_read_is_not_in_the_file() {
        let mut made = made(Hidden::default(), "");
        let text = "before\nadded Mee";
        let log = log("app.2026-12-28.log", text);
        std::fs::write(&log.path, format!("{text}na Rao\nafter\n")).unwrap();
        made.logs.push(log);
        let file = safe(made);
        assert_eq!(part(&file, "logs/app.2026-12-28.log"), "before\n", "no half name either");
    }

    #[test]
    fn after_a_restore_the_logs_from_before_are_left_out_and_the_file_says_so() {
        let mut made = made(Hidden::default(), "");
        made.restored_at = Some("2026-12-28T05:10:00.5Z".parse().unwrap());
        let line = |at: &str, said: &str| format!("{}\n", json!({ "said": said, "ts": at }));
        let day = line("2026-12-28T05:09:59.999Z", "of TC0199")
            + "of TC0199\n"
            + &line("2026-12-28T05:10:00.500Z", "started")
            + "a line without a time\n";
        let next = line("2026-12-28T20:00:00.000Z", "the next day");
        made.logs.push(log("app.2026-12-28.log", &day));
        made.logs.push(log("postgresql-2026-12-28.log", "2026-12-28 10:39:00.123 IST [7] DETAIL:  TC0199\n"));
        made.logs.push(log("app.2026-12-29.log", &next));
        made.logs.push(log("postgresql-2026-12-29.log", "2026-12-29 00:00:01.000 IST [7] LOG:  ok\n"));
        let file = safe(made);
        let started = line("2026-12-28T05:10:00.500Z", "started");
        assert_eq!(part(&file, "logs/app.2026-12-28.log"), format!("{started}a line without a time\n"));
        assert_eq!(part(&file, "logs/postgresql-2026-12-28.log"), "");
        assert_eq!(part(&file, "logs/app.2026-12-29.log"), next);
        assert_eq!(part(&file, "logs/postgresql-2026-12-29.log"), "2026-12-29 00:00:01.000 IST [7] LOG:  ok\n");
        assert!(part(&file, READ_ME).contains("the app runs on it since 28 Dec 2026, 10:40:00 IST"));
    }

    #[test]
    fn the_day_of_a_log_is_in_its_name() {
        assert_eq!(day_of("app.2026-12-28.log"), Some(date(2026, 12, 28)));
        assert_eq!(day_of("postgresql-2026-12-28.log"), Some(date(2026, 12, 28)));
        assert_eq!(day_of("initdb.log"), None);
    }
}
