//! What a person can do with a master that is one XTS account: try it out, set it up, change it, compare it with the
//! trade files, and decide where the app and the broker differ.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use domain::broker::{BrokerPositions, BrokerTrades};
use domain::contract_list::ContractList;
use domain::ist::ist_day;
use domain::master_file::{AccountCode, FileKind};
use domain::mirroring::Segment;
use domain::rights::Permission;
use domain::trading_days::TradingDays;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;

use super::look::{self, AccountRead, FilesCompared};
use super::state::{Account, Comparison, Decision, FirstLook, Settings, Today};
use super::store;
use crate::access::{Person, SessionId};
use crate::accounts;
use crate::accounts::for_master::OpenSession;
use crate::accounts::sessions::broker_words;
use crate::actions::{self, Action, ActionCode};
use crate::brokers::xts::rest::XtsError;
use crate::command::{Fields, same_version, wrong_field};
use crate::events::EngineEvent;
use crate::master::source::Source;
use crate::master::state::State;
use crate::master::view::LineView;
use crate::master::{APP_TAG, MOST_LINES_LISTED, Master, check_folder, no_such_master};
use crate::mirroring::store::stands_in_the_way;
use crate::problem::Problem;

/// XTS answers each list once a second at most.
const BETWEEN_LOOKS: Duration = Duration::from_millis(1100);
/// The two lists are two requests. A trade in between looks like an earlier position, so two looks must agree.
const MOST_LOOKS: usize = 5;
const MOST_TRIES: usize = 4;

/// An account as a person fills in the form.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AccountDraft {
    pub log_in_id: i64,
    pub account: String,
    pub segments: Vec<Segment>,
    /// The version the person saw; None when nothing was set up.
    pub version: Option<i64>,
}

/// The form after its fields were looked at.
struct Checked {
    log_in_id: i64,
    account: AccountCode,
    segments: BTreeSet<Segment>,
}

/// A look at an account through a log in, with what it was read with.
struct Looked {
    first: FirstLook,
    log_in: String,
    now: Timestamp,
    listed: Arc<ContractList>,
}

/// What a person changes with a draft, and the look at the broker for it.
struct Changes<'c> {
    looked: &'c Looked,
    /// Segments that count from now on.
    added: &'c BTreeSet<Segment>,
    removed: &'c BTreeSet<Segment>,
    /// Something that counted counts no more: only while no client needs it (rule 4).
    takes_away: bool,
}

impl Master {
    // --- Trying out ----------------------------------------------------------------------------------------------

    /// Reads the account as a filled-in form says. Saves nothing but the record of it.
    pub async fn test_read_account(&self, session: SessionId, draft: &AccountDraft) -> Result<AccountRead, Problem> {
        let person = self.commands.gate(session, Permission::ChangeSettings, ActionCode::MasterAccountTested).await?;
        let checked = check(draft)?;
        self.recorded_look(&person, &checked).await
    }

    /// Reads the account of the saved settings and shows what comes out.
    pub async fn test_read_account_saved(&self, session: SessionId) -> Result<AccountRead, Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::MasterAccountTested).await?;
        let Settings { log_in_id, account, segments, .. } = self.account_settings().await?;
        self.recorded_look(&person, &Checked { log_in_id, account, segments }).await
    }

    async fn recorded_look(&self, person: &Person, checked: &Checked) -> Result<AccountRead, Problem> {
        let looked = self.look(checked, &checked.segments).await?;
        let files = self.files_with(&checked.account, looked.now, &looked.listed).await;
        let Looked { first, log_in, now, .. } = &looked;
        let read = look::account_read(&checked.account, log_in, *now, first, files);
        let details = self.saved().await.says(&look::in_words(&read));
        let action = Action::done(*now, person.into(), ActionCode::MasterAccountTested, details, Uuid::new_v4())
            .values(None, Some(serde_json::json!({ "account": read.account })));
        self.commands.save_alone(&action).await?;
        Ok(read)
    }

    /// "Compare with the files": the same day must give the same trades (the proof of this part).
    pub async fn compare_with_files(&self, session: SessionId, folder: &str) -> Result<FilesCompared, Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::MasterAccountCompared).await?;
        let settings = self.account_settings().await?;
        let folder = check_folder(folder).map_err(|words| wrong_field("folder", words))?;
        let listed = self.contract_list().await;
        let source = self.source_of(folder, &settings).await?;
        let day = ist_day(self.shared.clock.now());
        let for_files = Arc::clone(&listed);
        let files = self.reading(move || look::day_of_files(&source, day, &for_files)).await?;
        let (open, _) = self.shared.accounts.try_for_master(settings.log_in_id, &settings.account).await?;
        // After the files: the broker's list is the newer one, so what only the files have is a real difference.
        let trades = trades(&open).await?;
        let now = self.shared.clock.now();
        let today = self.today(now, &listed);
        let compared = look::compare(&settings, &files, &trades, &today);
        let details = self.saved().await.says(&look::compared_in_words(&compared));
        let action = Action::done(now, (&person).into(), ActionCode::MasterAccountCompared, details, Uuid::new_v4());
        self.commands.save_alone(&action).await?;
        Ok(compared)
    }

    /// The files of a folder as they would be read for the account. Columns that a person changed for this folder count.
    async fn source_of(&self, folder: String, settings: &Settings) -> Result<Source, Problem> {
        let saved = self.sources_of_all().await.map_err(|e| self.commands.database_problem(&e))?;
        let same = saved.into_iter().map(|(_, source)| source);
        let same = same.into_iter().find(|source| source.kind == FileKind::Xts && source.folder == folder);
        Ok(Source {
            kind: FileKind::Xts,
            is_on: true,
            account: settings.account.clone(),
            folder,
            count_from: ist_day(self.shared.clock.now()),
            segments: settings.segments.clone(),
            changed_layouts: same.map(|source| source.changed_layouts).unwrap_or_default(),
            count_no: 0,
            version: 0,
        })
    }

    async fn sources_of_all(&self) -> Result<Vec<(String, Source)>, sqlx::Error> {
        let mut all = Vec::new();
        for master in crate::master::store::masters(&self.shared.pool).await? {
            let sources = crate::master::store::sources(&self.shared.pool, master.id).await?;
            all.extend(sources.into_iter().filter(|source| source.is_on).map(|source| (master.name.clone(), source)));
        }
        Ok(all)
    }

    /// The masters whose files of today hold trades of the account: then the files are the better source (rule 3). It
    /// is advice only, so files that cannot be read say nothing here.
    async fn files_with(&self, account: &AccountCode, now: Timestamp, listed: &Arc<ContractList>) -> Vec<String> {
        let sources = match self.sources_of_all().await {
            Ok(sources) => sources,
            Err(e) => {
                tracing::warn!(event = "master.sources_not_read", error = %e, "Could not look for the account in the files");
                return Vec::new();
            }
        };
        let (account, listed, day) = (account.clone(), Arc::clone(listed), ist_day(now));
        let look = move || {
            let of_account =
                sources.into_iter().map(|(name, source)| (name, Source { account: account.clone(), ..source }));
            let mut names: Vec<String> =
                of_account.filter(|(_, source)| look::has_trades(source, day, &listed)).map(|(name, _)| name).collect();
            names.dedup();
            names
        };
        self.reading(look).await.unwrap_or_default()
    }

    // --- Settings ------------------------------------------------------------------------------------------------

    /// Saves the account and starts reading it. Rule 2: the account is read first, and only what worked is saved.
    pub async fn save_account(&self, session: SessionId, draft: &AccountDraft) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::ChangeSettings, ActionCode::MasterAccountChanged).await?;
        let checked = check(draft)?;
        let before = self.before(draft).await?;
        let same = before.as_ref().filter(|before| before.account == checked.account);
        let none = BTreeSet::new();
        let counted = same.map_or(&none, |before| &before.segments);
        let added: BTreeSet<Segment> = checked.segments.difference(counted).copied().collect();
        let removed: BTreeSet<Segment> = counted.difference(&checked.segments).copied().collect();
        let takes_away = before.is_some() && (same.is_none() || !removed.is_empty());
        if takes_away {
            self.may_change(self.saved().await.id).await?;
        }
        let looked = self.look(&checked, &added).await?;

        let mut state = self.shared.state.lock().await;
        same_version(state.account.as_ref().map(|account| account.settings.version), draft.version)?;
        if !state.sources.is_empty() {
            return Err(reads_files());
        }
        // The one of now: what was read and compared went on meanwhile.
        let current = state.account.as_ref().map(|account| account.settings.clone());
        let changes = Changes { looked: &looked, added: &added, removed: &removed, takes_away };
        self.save_settings(&mut state, &person, &checked, current, &changes).await?;
        self.shared.wake_account.notify_one();
        self.changed();
        Ok(())
    }

    /// The settings that the person saw.
    async fn before(&self, draft: &AccountDraft) -> Result<Option<Settings>, Problem> {
        let state = self.shared.state.lock().await;
        if !state.sources.is_empty() {
            return Err(reads_files());
        }
        let before = state.account.as_ref().map(|account| account.settings.clone());
        same_version(before.as_ref().map(|before| before.version), draft.version)?;
        Ok(before)
    }

    async fn save_settings(
        &self,
        state: &mut State,
        person: &Person,
        checked: &Checked,
        before: Option<Settings>,
        changes: &Changes<'_>,
    ) -> Result<(), Problem> {
        let Changes { looked: Looked { first, log_in, now, .. }, added, removed, takes_away } = changes;
        let (now, today, trace_id) = (*now, ist_day(*now), Uuid::new_v4());
        let code = match &before {
            None => ActionCode::MasterAccountAdded,
            Some(before) if before.account != checked.account => ActionCode::MasterChanged,
            Some(_) => ActionCode::MasterAccountChanged,
        };
        let same = before.clone().filter(|before| before.account == checked.account);
        let mut settings = match same {
            Some(same) => Settings {
                log_in_id: checked.log_in_id,
                segments: checked.segments.clone(),
                version: same.version + 1,
                ..same
            },
            None => Settings {
                master_id: state.master.id,
                master_name: state.master.name.clone(),
                log_in_id: checked.log_in_id,
                account: checked.account.clone(),
                segments: checked.segments.clone(),
                count_from: today,
                count_no: 0,
                compared_on: today,
                compared_at: now,
                comparison: Comparison::Same,
                read_to_end: trading_day_before(today, &self.shared.days),
                version: before.as_ref().map_or(1, |before| before.version + 1),
            },
        };
        if !first.positions_not_read.is_empty() && !added.is_empty() {
            // Earlier positions of the segments that start now may be hidden in these rows: new trades wait until they
            // are compared (rule 13).
            settings.compared_on = today.yesterday().unwrap_or(today);
        }
        let log_ins = before.as_ref().map(|before| before.log_in_id);
        let log_in_before = state.account.as_ref().map(|account| account.link.log_in.clone()).unwrap_or_default();
        let details = settings.says(&format!("read through “{log_in}”"));
        let action = Action::done(now, person.into(), code, details, trace_id)
            .values(before.as_ref().map(|before| before.visible(&log_in_before)), Some(settings.visible(log_in)));

        let codes = [settings.account.as_str().to_owned()];
        let mut tx = self.shared.pool.begin().await.map_err(|e| self.commands.database_problem(&e))?;
        let taken = async {
            accounts::store::lock_codes(&mut tx).await?;
            let is_there = crate::master::store::is_there(&mut *tx, settings.master_id).await?;
            let is_log_in_there = accounts::for_master::is_there(&mut *tx, settings.log_in_id).await?;
            let of_another = of_another(&mut tx, settings.master_id, &codes).await?;
            // Asked again: mirroring may have started while the broker was read.
            let in_the_way = if *takes_away { stands_in_the_way(&mut *tx, settings.master_id).await? } else { None };
            Ok((is_there, is_log_in_there, of_another, in_the_way))
        };
        let (is_there, is_log_in_there, of_another, in_the_way) =
            taken.await.map_err(|e| self.commands.database_problem(&e))?;
        if !is_there {
            return Err(no_such_master());
        }
        if !is_log_in_there {
            return Err(wrong_field("log_in_id", "This log in was deleted meanwhile. Choose another one."));
        }
        if let Some(problem) = of_another {
            return Err(problem);
        }
        if let Some(words) = in_the_way {
            return Err(Problem::new(409, "master.in_use", words, Uuid::new_v4()));
        }
        let saved = async {
            if settings.count_no == 0 {
                settings.count_no = crate::master::store::next_count(&mut tx).await?;
            }
            store::save_kind(&mut tx, settings.master_id).await?;
            if !removed.is_empty() {
                store::stop_segments(&mut tx, &settings, removed, now).await?;
            }
            first.save(&mut tx, &settings, person, now).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await?;
            state.load_account(&self.shared.pool).await
        };
        saved.await.map_err(|e| self.commands.database_problem(&e))?;
        // Another log in has not answered anything yet, and an account of its own neither.
        if log_ins != Some(checked.log_in_id)
            && let Some(account) = &mut state.account
        {
            account.link.starts_again();
        }
        tracing::info!(event = "master.account_set", by = %person.user_id, action = code.as_str(), trace_id = %trace_id.simple(), "The XTS account of a master was set");
        Ok(())
    }

    // --- Daily work ----------------------------------------------------------------------------------------------

    /// Rules 13, 14 and 17: a person says whose number is right.
    pub async fn decide_positions(&self, session: SessionId, decisions: &[Decision]) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::MasterPositionDecided).await?;
        if decisions.is_empty() {
            return Ok(());
        }
        let mut state = self.shared.state.lock().await;
        let State { account, book, recounted, .. } = &mut *state;
        let account = account.as_mut().ok_or_else(no_account)?;
        let at = (&person, self.shared.clock.now());
        let decided = account.decide(&self.shared.pool, &mut book.adjustments, decisions, at).await;
        let Some(changed) = decided.map_err(|e| self.commands.database_problem(&e))? else {
            let words = "The numbers changed meanwhile. Look at the new ones, then decide.";
            return Err(Problem::new(409, "master.question_changed", words, Uuid::new_v4()));
        };
        recounted.extend(changed);
        // What waited for the decision goes to the clients now, or after one more comparison.
        self.shared.new_trades.notify_one();
        self.shared.wake_account.notify_one();
        self.changed();
        Ok(())
    }

    /// Rule 13: the day goes on with the app's count.
    pub async fn go_on(&self, session: SessionId) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::MasterWentOn).await?;
        let now = self.shared.clock.now();
        self.on_account(async |account| match account.waits_for_comparison(ist_day(now)) {
            true => account.go_on(&self.shared.pool, &person, now).await,
            false => Ok(()),
        })
        .await?;
        self.shared.new_trades.notify_one();
        Ok(())
    }

    /// The positions are compared once more, such as when the broker's list was not ready.
    pub async fn compare_positions_again(&self, session: SessionId) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::MasterComparedAgain).await?;
        let now = self.shared.clock.now();
        self.on_account(async |account| account.compare_again(&self.shared.pool, &person, now).await).await?;
        self.shared.wake_account.notify_one();
        Ok(())
    }

    async fn on_account(
        &self,
        change: impl AsyncFnOnce(&mut Account) -> Result<(), sqlx::Error>,
    ) -> Result<(), Problem> {
        let mut state = self.shared.state.lock().await;
        let account = state.account.as_mut().ok_or_else(no_account)?;
        change(account).await.map_err(|e| self.commands.database_problem(&e))?;
        self.changed();
        Ok(())
    }

    /// The rows that were not counted. None when this master is no account.
    pub(in crate::master) async fn account_lines(
        &self,
        since: Timestamp,
    ) -> Option<Result<Vec<LineView>, sqlx::Error>> {
        let settings = self.shared.state.lock().await.account.as_ref()?.settings.clone();
        Some(store::lines(&self.shared.pool, &settings, since, MOST_LINES_LISTED).await)
    }

    /// Marks a row of the account as seen. The caller asked for the right.
    pub(in crate::master) async fn account_line_seen(
        &self,
        state: &mut State,
        person: &Person,
        id: i64,
    ) -> Result<(), Problem> {
        let account = state.account.as_mut().ok_or_else(no_account)?;
        let (now, trace_id) = (self.shared.clock.now(), Uuid::new_v4());
        let marked = async {
            let mut tx = self.shared.pool.begin().await?;
            // Someone else was first: the page reads the list again and shows who.
            let Some(line) = store::mark_seen(&mut tx, &account.settings, id, &person.user_id, now).await? else {
                return Ok(None);
            };
            let details = account.settings.says(&format!("{}: {}", line.text.unwrap_or_default(), line.reason));
            let action = Action::done(now, person.into(), ActionCode::MasterLineSeen, details, trace_id);
            actions::save(&mut tx, &action).await?;
            let unseen = store::unseen(&mut *tx, &account.settings).await?;
            tx.commit().await?;
            Ok(Some(unseen))
        };
        match marked.await.map_err(|e| self.commands.database_problem(&e))? {
            Some(unseen) => {
                account.unseen = unseen;
                self.changed();
            }
            None => self.shared.bus.publish(EngineEvent::MasterChanged),
        }
        Ok(())
    }

    // --- What the commands share ---------------------------------------------------------------------------------

    async fn account_settings(&self) -> Result<Settings, Problem> {
        let state = self.shared.state.lock().await;
        state.account.as_ref().map(|account| account.settings.clone()).ok_or_else(no_account)
    }

    fn today<'t>(&'t self, now: Timestamp, listed: &'t ContractList) -> Today<'t> {
        Today { now, days: &self.shared.days, contracts: listed, app_tag: APP_TAG }
    }

    /// Reads the account's trades and positions, for these segments, until two looks after each other agree.
    async fn look(&self, checked: &Checked, segments: &BTreeSet<Segment>) -> Result<Looked, Problem> {
        // Said before the broker is asked: a test read that works must also be one that can be saved.
        let codes = [checked.account.as_str().to_owned()];
        let of_another = async {
            let mut conn = self.shared.pool.acquire().await?;
            of_another(&mut conn, self.saved().await.id, &codes).await
        };
        if let Some(problem) = of_another.await.map_err(|e| self.commands.database_problem(&e))? {
            return Err(problem);
        }
        let listed = self.contract_list().await;
        let without: Vec<_> = segments.iter().filter(|segment| !listed.has(**segment)).map(|s| s.words()).collect();
        if !without.is_empty() {
            let words = format!(
                "Today's contract list of {} is not loaded yet. The broker names contracts by number only, so nothing \
                 can be read without it.",
                without.join(", ")
            );
            return Err(Problem::new(409, "master.no_contracts", words, Uuid::new_v4()));
        }
        let (open, log_in) = self.shared.accounts.try_for_master(checked.log_in_id, &checked.account).await?;
        let mut before: Option<FirstLook> = None;
        for _ in 0..MOST_LOOKS {
            let trades = trades(&open).await?;
            let positions = positions(&open).await?;
            let now = self.shared.clock.now();
            let of = (&checked.account, segments);
            let first = FirstLook::of(&trades, &positions, of, &self.today(now, &listed));
            if before.is_some_and(|before| before.earlier == first.earlier) {
                return Ok(Looked { first, log_in, now, listed });
            }
            before = Some(first);
            tokio::time::sleep(BETWEEN_LOOKS).await;
        }
        let words =
            "The master is trading right now, so its positions change between two looks. Try again in a moment.";
        Err(Problem::new(409, "master.trading_now", words, Uuid::new_v4()))
    }
}

/// Rules 3 and 5: an account is a client or one master, never two of them.
async fn of_another(conn: &mut PgConnection, master: i64, codes: &[String]) -> Result<Option<Problem>, sqlx::Error> {
    if let Some((code, name)) = accounts::store::client_among(&mut *conn, codes).await? {
        let words = format!("{code} is the client {name}. A client cannot be the master.");
        return Ok(Some(taken_problem("master.is_client", words)));
    }
    let other = crate::master::store::other_master_among(&mut *conn, master, codes).await?;
    Ok(other.map(|(code, name)| taken_problem("master.is_master", format!("{code} is already the master {name}."))))
}

async fn trades(open: &OpenSession) -> Result<BrokerTrades, Problem> {
    patiently(|| open.trades()).await
}

async fn positions(open: &OpenSession) -> Result<BrokerPositions, Problem> {
    patiently(|| open.positions()).await
}

/// The readers ask the same server every second, so a request of a person can come too soon after one of theirs.
async fn patiently<T, A>(ask: impl Fn() -> A) -> Result<T, Problem>
where
    A: Future<Output = Result<T, XtsError>>,
{
    let mut tries = 1;
    loop {
        match ask().await {
            Ok(answer) => return Ok(answer),
            Err(XtsError::TooManyRequests) if tries < MOST_TRIES => {
                tries += 1;
                tokio::time::sleep(BETWEEN_LOOKS).await;
            }
            Err(e) => {
                let trace_id = Uuid::new_v4();
                tracing::warn!(event = "master.account_not_read", trace_id = %trace_id.simple(), reason = e.code(), error = %e, "A look at an account did not work");
                return Err(Problem::new(502, "master.account_not_read", broker_words(&e), trace_id));
            }
        }
    }
}

fn check(draft: &AccountDraft) -> Result<Checked, Problem> {
    let mut fields = Fields::default();
    let account = fields.check("account", AccountCode::parse(&draft.account.trim().to_ascii_uppercase()));
    let segments: BTreeSet<Segment> = draft.segments.iter().copied().collect();
    if segments.is_empty() {
        fields.wrong("segments", "Tick at least one segment.");
    }
    match account {
        Some(account) if fields.is_right() => Ok(Checked { log_in_id: draft.log_in_id, account, segments }),
        _ => Err(fields.problem()),
    }
}

/// So that the first morning after a set-up is not taken for one after a missed day (rule 14).
fn trading_day_before(day: Date, days: &TradingDays) -> Date {
    day.yesterday().map_or(day, |yesterday| days.session_of(yesterday))
}

fn taken_problem(code: &'static str, words: String) -> Problem {
    let mut fields = Fields::default();
    fields.wrong("account", words.clone());
    fields.problem_as(code, words)
}

fn reads_files() -> Problem {
    let words = "This master is read from trade files. Add another master for the XTS account.";
    Problem::new(409, "master.is_files", words, Uuid::new_v4())
}

fn no_account() -> Problem {
    Problem::new(404, "master.no_account", "This master is not read from an XTS account.", Uuid::new_v4())
}
