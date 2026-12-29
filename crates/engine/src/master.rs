//! One master: its trades, read from the trade files of the dealer software (brief of part 3; the rule numbers in this
//! module are its numbers) or, in [`account`], from one XTS account. [`reader`] reads the files five times a second,
//! [`view`] says what the page shows, and the commands here set everything up. Nothing here writes to a trade file or sends anything to a broker.

pub mod account;
mod book;
pub(crate) mod handover;
mod reader;
mod source;
mod state;
pub(crate) mod store;
mod tail;
mod take_over;
mod test_read;
pub mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use domain::contract_list::ContractList;
use domain::ist::{ist_day, start_of_day};
use domain::master_file::{AccountCode, FileKind, Layout, TradedContract, usual_layouts};
use domain::mirroring::Segment;
use domain::rights::Permission;
use domain::trading_days::TradingDays;
use jiff::Span;
use jiff::civil::Date;
use serde::Deserialize;
use sqlx::PgPool;
use tokio::sync::{Mutex, Notify, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

pub use self::reader::Choice;
use self::source::{Source, file_words};
use self::state::State;
use self::store::SavedMaster;
pub use self::test_read::{SegmentLook, TestRead};
use self::view::{LineView, MasterView, Now, PositionView, TradeView};
use crate::access::{Person, SessionId};
use crate::accounts::{self, Accounts};
use crate::actions::{self, Action, ActionCode};
use crate::clock::Clock;
use crate::command::{Commands, Fields, same_version, wrong_field};
use crate::events::{EngineEvent, EventBus};
use crate::mirroring::{self, TAG_START as APP_TAG};
use crate::problem::Problem;

/// GETS uses a file name again after a year.
const MOST_DAYS_BACK: i64 = 364;
const MOST_LINES_LISTED: i64 = 500;
/// A test read of a folder that does not answer ends after this long.
const TEST_READ_TIME: Duration = Duration::from_secs(60);

/// What the readers and the commands share.
#[derive(Debug)]
struct Shared {
    pool: PgPool,
    clock: Arc<dyn Clock>,
    bus: EventBus,
    wake_health: Arc<Notify>,
    days: TradingDays,
    state: Mutex<State>,
    wake_xts: Notify,
    wake_gets: Notify,
    /// Rings when there may be something new to mirror; one for all masters.
    new_trades: Arc<Notify>,
    wake_account: Notify,
    /// The log in that reads a master that is an XTS account.
    accounts: Accounts,
    /// The readers, while they run.
    running: std::sync::Mutex<Option<Readers>>,
}

#[derive(Debug)]
struct Readers {
    stop: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
}

impl Shared {
    fn wake(&self, kind: FileKind) -> &Notify {
        match kind {
            FileKind::Xts => &self.wake_xts,
            FileKind::Gets => &self.wake_gets,
        }
    }
}

/// A master and its files. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct Master {
    shared: Arc<Shared>,
    commands: Commands,
}

/// One kind of file as a person fills in the form.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SourceDraft {
    pub kind: FileKind,
    pub account: String,
    pub folder: String,
    pub count_from: Date,
    pub segments: Vec<Segment>,
    /// Columns that differ from the usual ones.
    #[serde(default)]
    pub columns: BTreeMap<Segment, Vec<Layout>>,
    /// The version the person saw; None when nothing was set up.
    pub version: Option<i64>,
}

/// A contract that a master, or any of several, holds or traded today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Holding {
    pub contract: TradedContract,
    /// Units held now: above zero bought, below zero sold. The sum when several masters hold it.
    pub now: i64,
    /// Two masters can hold the opposite of each other, so the sum does not say it.
    pub is_held: bool,
}

/// Another account as the master (rule 16). An empty code switches that kind of file off.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MasterChange {
    pub accounts: BTreeMap<FileKind, String>,
    pub count_from: Date,
    /// The versions the person saw.
    pub versions: BTreeMap<FileKind, i64>,
}

/// A person's decision about a file that was written again (rule 14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Decision {
    pub kind: FileKind,
    pub segment: Segment,
    pub day: Date,
    /// The comparison the person saw.
    pub id: u64,
    pub choice: Choice,
}

impl Master {
    pub(crate) async fn load(
        commands: Commands,
        accounts: Accounts,
        saved: SavedMaster,
        new_trades: Arc<Notify>,
    ) -> Result<Self, sqlx::Error> {
        let state = Mutex::new(State::load(&commands.pool, saved).await?);
        let Commands { pool, clock, bus, wake_health, .. } = commands.clone();
        let days = crate::calendar::trading_days();
        let shared = Shared {
            pool,
            clock,
            bus,
            wake_health,
            days,
            state,
            wake_xts: Notify::new(),
            wake_gets: Notify::new(),
            new_trades,
            wake_account: Notify::new(),
            accounts,
            running: std::sync::Mutex::default(),
        };
        Ok(Self { shared: Arc::new(shared), commands })
    }

    /// Starts reading: each kind of file on its own, so one that does not answer does not hold up the other, and the XTS
    /// account of a master that is one.
    pub(crate) fn start(&self) {
        let stop = watch::Sender::new(false);
        let files = FileKind::ALL.map(|kind| reader::spawn(Arc::clone(&self.shared), kind, stop.subscribe()));
        let account = account::spawn(Arc::clone(&self.shared), stop.subscribe());
        let tasks = files.into_iter().chain([account]).collect();
        *self.readers() = Some(Readers { stop, tasks });
    }

    /// Ends when nothing is read any more.
    pub(crate) async fn stop(&self) {
        let Some(readers) = self.readers().take() else { return };
        let _ = readers.stop.send(true);
        for task in readers.tasks {
            let _ = task.await;
        }
    }

    fn readers(&self) -> std::sync::MutexGuard<'_, Option<Readers>> {
        self.shared.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) async fn saved(&self) -> SavedMaster {
        self.shared.state.lock().await.master.clone()
    }

    pub(crate) async fn renamed(&self, saved: SavedMaster) {
        let mut state = self.shared.state.lock().await;
        if let Some(account) = &mut state.account {
            account.settings.master_name.clone_from(&saved.name);
        }
        state.master = saved;
    }

    /// Today's contracts, for a master that is added later.
    pub(crate) async fn contract_list(&self) -> Arc<ContractList> {
        Arc::clone(&self.shared.state.lock().await.listed)
    }

    pub(crate) async fn view(&self) -> MasterView {
        view::master(&*self.shared.state.lock().await, &self.now())
    }

    fn now(&self) -> Now<'_> {
        Now { at: self.shared.clock.now(), days: &self.shared.days }
    }

    /// What the master holds and traded today, for the prices (rule 18 of part 4).
    pub(crate) async fn holdings(&self) -> Vec<Holding> {
        view::holdings(&*self.shared.state.lock().await, &self.now())
    }

    /// Takes over the day's contracts, and an empty list when the day is over.
    pub(crate) async fn use_contract_list(&self, listed: Arc<ContractList>) {
        let mut state = self.shared.state.lock().await;
        state.listed = listed;
        if !state.listed.is_empty()
            && let Err(e) = reader::read_named_again(&self.shared, &mut state).await
        {
            tracing::warn!(event = "master.not_saved", error = %e, "Could not read the lines without an expiry day again");
            self.shared.wake_health.notify_one();
        }
    }

    // --- What the page shows -------------------------------------------------------------------------------------

    pub async fn positions(&self, session: SessionId) -> Result<Vec<PositionView>, Problem> {
        self.commands.access.allow(session, Permission::SeePages)?;
        Ok(view::position_rows(&*self.shared.state.lock().await, &self.now()))
    }

    /// Today's trades, newest first.
    pub async fn trades(&self, session: SessionId) -> Result<Vec<TradeView>, Problem> {
        self.commands.access.allow(session, Permission::SeePages)?;
        Ok(view::trade_rows(&*self.shared.state.lock().await, &self.now()))
    }

    /// Lines not read: the ones nobody has seen, then today's.
    pub async fn lines(&self, session: SessionId) -> Result<Vec<LineView>, Problem> {
        self.commands.access.allow(session, Permission::SeePages)?;
        let since = start_of_day(ist_day(self.shared.clock.now()));
        if let Some(lines) = self.account_lines(since).await {
            return lines.map_err(|e| self.commands.database_problem(&e));
        }
        let lines = store::lines(&self.shared.pool, self.saved().await.id, since, MOST_LINES_LISTED).await;
        lines
            .map(|lines| lines.into_iter().map(LineView::from).collect())
            .map_err(|e| self.commands.database_problem(&e))
    }

    // --- Daily work ----------------------------------------------------------------------------------------------

    /// Looks at the files now instead of within the next second.
    pub fn try_now(&self, session: SessionId, kind: FileKind) -> Result<(), Problem> {
        self.commands.access.allow(session, Permission::DailyWork)?;
        self.shared.wake(kind).notify_one();
        Ok(())
    }

    /// Reads the files of the saved settings and shows what comes out.
    pub async fn test_read_saved(&self, session: SessionId) -> Result<Vec<TestRead>, Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::MasterTestRead).await?;
        let sources: Vec<Source> = {
            let state = self.shared.state.lock().await;
            state.sources.values().filter(|r| r.source.is_on).map(|r| r.source.clone()).collect()
        };
        let mut reads = Vec::new();
        for source in sources {
            reads.push(self.recorded_test_read(&person, source).await?);
        }
        Ok(reads)
    }

    pub async fn mark_seen(&self, session: SessionId, id: i64) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::MasterLineSeen).await?;
        let (now, trace_id) = (self.shared.clock.now(), Uuid::new_v4());
        let mut state = self.shared.state.lock().await;
        if state.account.is_some() {
            return self.account_line_seen(&mut state, &person, id).await;
        }
        let mut tx = self.shared.pool.begin().await.map_err(|e| self.commands.database_problem(&e))?;
        let marked = store::mark_seen(&mut tx, state.master.id, id, &person.user_id, now).await;
        let Some(line) = marked.map_err(|e| self.commands.database_problem(&e))? else {
            // Someone else was first: the page reads the list again and shows who.
            self.shared.bus.publish(EngineEvent::MasterChanged);
            return Ok(());
        };
        let place = line.line.map_or(String::new(), |line| format!(" line {line}:"));
        let details = format!("{}:{place} {}", file_words(line.file.kind, line.file.segment), line.reason);
        let action =
            Action::done(now, (&person).into(), ActionCode::MasterLineSeen, state.master.says(&details), trace_id);
        let count_no = state.sources.get(&line.file.kind).map_or(0, |running| running.source.count_no);
        let saved = async {
            actions::save(&mut tx, &action).await?;
            let new_lines = store::new_lines(&mut *tx, line.file.kind, count_no).await?;
            tx.commit().await?;
            Ok(new_lines)
        };
        let new_lines = saved.await.map_err(|e| self.commands.database_problem(&e))?;
        if let Some(running) = state.sources.get_mut(&line.file.kind) {
            running.new_lines = new_lines;
        }
        self.changed();
        Ok(())
    }

    /// Rule 14: a person says which count is right.
    pub async fn decide(&self, session: SessionId, decision: Decision) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::MasterFileDecided).await?;
        let trace_id = Uuid::new_v4();
        let file = book::FileId { kind: decision.kind, segment: decision.segment, day: decision.day };
        let mut state = self.shared.state.lock().await;
        let changed = || {
            let words = "The file changed meanwhile. Look at the new numbers, then decide.";
            Problem::new(409, "master.file_changed", words, trace_id)
        };
        let source = state.sources.get(&file.kind).map(|running| running.source.clone()).ok_or_else(changed)?;
        let again = state.file_mut(file).and_then(|known| known.again.as_mut()).ok_or_else(changed)?;
        let Some(compared) = again.compared.take_if(|compared| compared.id == Some(decision.id)) else {
            return Err(changed());
        };
        let chosen = match decision.choice {
            Choice::NewFile => "the new file is right",
            Choice::EarlierCount => "the earlier count is right",
        };
        let differences = compared.recount.differences.iter();
        let numbers: Vec<_> = differences
            .map(|one| serde_json::json!({ "contract": one.contract.to_string(), "before": one.before, "new_file": one.now }))
            .collect();
        let details = format!("{}, {}: {chosen}", file_words(file.kind, file.segment), day_words(file.day));
        let action = Action::done(
            self.shared.clock.now(),
            (&person).into(),
            ActionCode::MasterFileDecided,
            state.master.says(&details),
            trace_id,
        )
        .values(Some(serde_json::json!(numbers)), None);
        let accepted =
            reader::accept(&self.shared, &mut state, &source, file, &compared, decision.choice, &action).await;
        if let Err(e) = accepted {
            if let Some(again) = state.file_mut(file).and_then(|known| known.again.as_mut()) {
                again.compared = Some(compared);
            }
            return Err(self.commands.database_problem(&e));
        }
        tracing::info!(event = "master.file_decided", by = %person.user_id, trace_id = %trace_id.simple(), "Decided about a file written again");
        Ok(())
    }

    // --- Settings ------------------------------------------------------------------------------------------------

    /// What a folder holds, while a person fills in the form.
    pub async fn look_at(&self, session: SessionId, kind: FileKind, folder: &str) -> Result<Vec<SegmentLook>, Problem> {
        self.commands.access.allow(session, Permission::ChangeSettings)?;
        let folder = check_folder(folder).map_err(|words| wrong_field("folder", words))?;
        let today = ist_day(self.shared.clock.now());
        self.reading(move || test_read::look_at(kind, Path::new(&folder), today)).await
    }

    /// Reads the files as a filled-in form says. Saves nothing but the record of it.
    pub async fn test_read(&self, session: SessionId, draft: &SourceDraft) -> Result<TestRead, Problem> {
        let person = self.commands.gate(session, Permission::ChangeSettings, ActionCode::MasterTestRead).await?;
        let source = self.check(draft)?;
        self.recorded_test_read(&person, source).await
    }

    /// Saves a kind of file and starts reading it (rule 15: only when a line can be read).
    pub async fn save(&self, session: SessionId, draft: &SourceDraft) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::ChangeSettings, ActionCode::MasterSourceChanged).await?;
        let mut source = self.check(draft)?;
        self.readable(&source).await?;
        let mut state = self.shared.state.lock().await;
        if state.account.is_some() {
            let words = "This master is read from an XTS account. Add another master for the files.";
            return Err(Problem::new(409, "master.is_account", words, Uuid::new_v4()));
        }
        let before = state.sources.get(&source.kind).map(|running| running.source.clone());
        same_version(before.as_ref().map(|before| before.version), draft.version)?;
        if let Some(before) = &before {
            source.count_no = before.count_no;
            source.version = before.version + 1;
            if before.account != source.account {
                self.may_change(state.master.id).await?;
            }
        }
        let code = if before.is_some() { ActionCode::MasterSourceChanged } else { ActionCode::MasterSourceAdded };
        let details = format!("{} files, account {}", source.kind.words(), source.account.as_str());
        self.save_sources(&mut state, &person, code, details, vec![(before, source)]).await
    }

    /// Switches a kind of file on or off. What was read stays counted; switched on again, the missed trades are read.
    pub async fn switch(&self, session: SessionId, kind: FileKind, on: bool) -> Result<(), Problem> {
        let code = if on { ActionCode::MasterSourceOn } else { ActionCode::MasterSourceOff };
        let person = self.commands.gate(session, Permission::ChangeSettings, code).await?;
        let mut state = self.shared.state.lock().await;
        let Some(before) = state.sources.get(&kind).map(|running| running.source.clone()) else {
            return Err(Problem::new(404, "master.not_set_up", "These files are not set up.", Uuid::new_v4()));
        };
        if before.is_on == on {
            return Ok(());
        }
        let source = Source { is_on: on, version: before.version + 1, ..before.clone() };
        let details = format!("{} files", kind.words());
        self.save_sources(&mut state, &person, code, details, vec![(Some(before), source)]).await
    }

    /// Rule 16: another account becomes the master. Folders and columns stay.
    pub async fn change_master(&self, session: SessionId, change: &MasterChange) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::ChangeSettings, ActionCode::MasterChanged).await?;
        self.may_change(self.saved().await.id).await?;
        let (before, sources) = self.changed_master(change).await?;
        for source in sources.iter().filter(|source| source.is_on) {
            self.readable(source).await?;
        }
        let mut state = self.shared.state.lock().await;
        for source in &before {
            same_version(state.sources.get(&source.kind).map(|r| r.source.version), Some(source.version))?;
        }
        let on = sources.iter().filter(|source| source.is_on);
        let named: Vec<_> = on.map(|s| format!("{} ({} files)", s.account.as_str(), s.kind.words())).collect();
        let details = format!("the master is now {}", named.join(", "));
        let changes = before.into_iter().map(Some).zip(sources).collect();
        self.save_sources(&mut state, &person, ActionCode::MasterChanged, details, changes).await
    }

    /// The test read of the Change master form.
    pub async fn test_read_change(&self, session: SessionId, change: &MasterChange) -> Result<Vec<TestRead>, Problem> {
        let person = self.commands.gate(session, Permission::ChangeSettings, ActionCode::MasterTestRead).await?;
        let (_, sources) = self.changed_master(change).await?;
        let mut reads = Vec::new();
        for source in sources.into_iter().filter(|source| source.is_on) {
            reads.push(self.recorded_test_read(&person, source).await?);
        }
        Ok(reads)
    }

    /// Rule 16: only while mirroring is stopped and no client holds a position of this master.
    pub(crate) async fn may_change(&self, master: i64) -> Result<(), Problem> {
        let stands = mirroring::store::stands_in_the_way(&self.shared.pool, master).await;
        match stands.map_err(|e| self.commands.database_problem(&e))? {
            None => Ok(()),
            Some(words) => Err(Problem::new(409, "master.in_use", words, Uuid::new_v4())),
        }
    }

    /// The saved sources and what the change makes of them.
    async fn changed_master(&self, change: &MasterChange) -> Result<(Vec<Source>, Vec<Source>), Problem> {
        let state = self.shared.state.lock().await;
        let mut fields = Fields::default();
        self.check_count_from(change.count_from, &mut fields);
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for running in state.sources.values() {
            let source = &running.source;
            same_version(Some(source.version), change.versions.get(&source.kind).copied())?;
            let typed = change.accounts.get(&source.kind).map_or("", |typed| typed.trim());
            let mut new = Source { version: source.version + 1, ..source.clone() };
            if typed.is_empty() {
                new.is_on = false;
            } else if let Some(account) =
                fields.check(&format!("account_{}", field_of(source.kind)), AccountCode::parse(typed))
            {
                new = Source { is_on: true, account, count_from: change.count_from, ..new };
            }
            before.push(source.clone());
            after.push(new);
        }
        if after.iter().all(|source| !source.is_on) && fields.is_right() {
            let field = before.first().map_or("xts", |source| field_of(source.kind));
            fields.wrong(&format!("account_{field}"), "Write the account code of the new master.");
        }
        if fields.is_right() { Ok((before, after)) } else { Err(fields.problem()) }
    }

    /// The form's fields (rules 9 and 15).
    fn check(&self, draft: &SourceDraft) -> Result<Source, Problem> {
        let mut fields = Fields::default();
        let account = fields.check("account", AccountCode::parse(&draft.account));
        let folder = fields.check("folder", check_folder(&draft.folder));
        self.check_count_from(draft.count_from, &mut fields);
        let segments: BTreeSet<Segment> = draft.segments.iter().copied().collect();
        if segments.is_empty() {
            fields.wrong("segments", "Tick at least one segment.");
        }
        if let Some(segment) = segments.iter().find(|segment| usual_layouts(draft.kind, **segment).is_empty()) {
            fields.wrong("segments", format!("{} needs a sample file first.", segment.words()));
        }
        let mut changed_layouts = BTreeMap::new();
        for (&segment, layouts) in &draft.columns {
            let usual = usual_layouts(draft.kind, segment);
            let same_shape = usual.len() == layouts.len()
                && usual.iter().zip(layouts).all(|(usual, layout)| {
                    usual.separator == layout.separator
                        && usual.price_unit == layout.price_unit
                        && layout.columns.keys().all(|value| usual.has(*value))
                });
            if !same_shape {
                fields.wrong("columns", format!("{}: these are not the columns of its files.", segment.words()));
            } else if let Some(Err(bad)) =
                usual.iter().zip(layouts).map(|(usual, layout)| layout.check(usual)).find(Result::is_err)
            {
                fields.wrong("columns", format!("{}: {bad}", segment.words()));
            } else if usual != *layouts {
                changed_layouts.insert(segment, layouts.clone());
            }
        }
        match (account, folder) {
            (Some(account), Some(folder)) if fields.is_right() => Ok(Source {
                kind: draft.kind,
                is_on: true,
                account,
                folder,
                count_from: draft.count_from,
                segments,
                changed_layouts,
                count_no: 0,
                version: 1,
            }),
            _ => Err(fields.problem()),
        }
    }

    fn check_count_from(&self, count_from: Date, fields: &mut Fields) {
        let today = ist_day(self.shared.clock.now());
        let first = today.checked_sub(Span::new().days(MOST_DAYS_BACK)).unwrap_or(Date::MIN);
        if count_from > today {
            fields.wrong("count_from", "Choose today or an earlier day.");
        } else if count_from < first {
            fields.wrong("count_from", format!("Choose a day from {} on.", day_words(first)));
        }
    }

    async fn recorded_test_read(&self, person: &Person, source: Source) -> Result<TestRead, Problem> {
        let read = self.run_test_read(source).await?;
        let details = self.saved().await.says(&test_read::in_words(&read));
        let action = Action::done(read.at, person.into(), ActionCode::MasterTestRead, details, Uuid::new_v4())
            .values(None, Some(serde_json::json!({ "account": read.account })));
        self.commands.save_alone(&action).await?;
        Ok(read)
    }

    async fn run_test_read(&self, source: Source) -> Result<TestRead, Problem> {
        let now = self.shared.clock.now();
        let listed = Arc::clone(&self.shared.state.lock().await.listed);
        self.reading(move || test_read::run(&source, ist_day(now), now, &listed)).await
    }

    /// Rule 15.
    async fn readable(&self, source: &Source) -> Result<(), Problem> {
        if self.run_test_read(source.clone()).await?.can_save {
            return Ok(());
        }
        let words = format!(
            "Not saved: no line of the {} files could be read. Press Test read to see why.",
            source.kind.words()
        );
        Err(Problem::new(422, "master.nothing_readable", words, Uuid::new_v4()))
    }

    /// Reads files on a thread of their own.
    async fn reading<T: Send + 'static>(&self, read: impl FnOnce() -> T + Send + 'static) -> Result<T, Problem> {
        match tokio::time::timeout(TEST_READ_TIME, tokio::task::spawn_blocking(read)).await {
            Ok(Ok(read)) => Ok(read),
            Ok(Err(e)) => {
                let trace_id = Uuid::new_v4();
                tracing::error!(event = "master.test_read_failed", trace_id = %trace_id.simple(), error = %e, "A test read ended early");
                Err(Problem::new(500, "master.test_read_failed", "The files could not be read.", trace_id))
            }
            Err(_) => {
                let words = "The folder does not answer. Is the PC on and connected?";
                Err(Problem::new(503, "master.folder_silent", words, Uuid::new_v4()))
            }
        }
    }

    /// Saves changed sources with one record, then reads on from what their count number holds.
    async fn save_sources(
        &self,
        state: &mut State,
        person: &Person,
        code: ActionCode,
        details: String,
        mut changes: Vec<(Option<Source>, Source)>,
    ) -> Result<(), Problem> {
        let master = state.master.id;
        let (now, trace_id) = (self.shared.clock.now(), Uuid::new_v4());
        let before: Vec<_> = changes.iter().filter_map(|(before, _)| before.as_ref().map(Source::visible)).collect();
        let after: Vec<_> = changes.iter().map(|(_, after)| after.visible()).collect();
        let values = |list: Vec<serde_json::Value>| (!list.is_empty()).then_some(serde_json::Value::Array(list));
        let mut action = Action::done(now, person.into(), code, state.master.says(&details), trace_id)
            .values(values(before), values(after));
        let codes: Vec<String> =
            changes.iter().filter(|(_, s)| s.is_on).map(|(_, s)| s.account.as_str().to_ascii_uppercase()).collect();
        let mut tx = self.shared.pool.begin().await.map_err(|e| self.commands.database_problem(&e))?;
        let client = async {
            accounts::store::lock_codes(&mut tx).await?;
            let is_there = store::is_there(&mut *tx, master).await?;
            Ok((is_there, accounts::store::client_among(&mut *tx, &codes).await?))
        };
        let (is_there, client) = client.await.map_err(|e| self.commands.database_problem(&e))?;
        if !is_there {
            return Err(no_such_master());
        }
        if let Some((code, name)) = client {
            let words = format!("{code} is the client {name}. A client cannot be the master.");
            return Err(is_taken("master.is_client", &code, words, &changes));
        }
        let other = store::other_master_among(&mut *tx, master, &codes).await;
        if let Some((code, name)) = other.map_err(|e| self.commands.database_problem(&e))? {
            let words = format!("{code} is already the master {name}.");
            return Err(is_taken("master.is_master", &code, words, &changes));
        }
        let saved = async {
            let ended = take_over::end(&mut tx, master, &changes, now).await?;
            action.details.push_str(&take_over::ended_words(ended));
            for (before, source) in &mut changes {
                if before.as_ref().is_none_or(|before| !source.reads_the_same_as(before)) {
                    source.count_no = store::next_count(&mut tx).await?;
                }
                store::save_source(&mut tx, master, source, &person.user_id, now).await?;
                if before.as_ref().is_some_and(|before| before.folder != source.folder) {
                    store::look_again(&mut tx, source.kind, source.count_no).await?;
                }
            }
            actions::save(&mut tx, &action).await?;
            let taken_over = take_over::saved(&mut *tx, master).await?;
            tx.commit().await?;
            state.book.use_taken_over(taken_over);
            for (_, source) in changes {
                let kind = source.kind;
                state.load_source(&self.shared.pool, source).await?;
                self.shared.wake(kind).notify_one();
            }
            Ok(())
        };
        saved.await.map_err(|e| self.commands.database_problem(&e))?;
        tracing::info!(event = "master.changed", by = %person.user_id, action = code.as_str(), trace_id = %trace_id.simple(), "The master's files were set");
        self.changed();
        Ok(())
    }

    fn changed(&self) {
        self.shared.bus.publish(EngineEvent::MasterChanged);
        self.shared.bus.publish(EngineEvent::ActionsChanged);
    }
}

/// Another person deleted it meanwhile.
pub(crate) fn no_such_master() -> Problem {
    Problem::new(404, "master.unknown", "This master is not there any more.", Uuid::new_v4())
}

/// Rule 11 of part 4: the trade files hold this app's own trades too, so a client as the master would follow itself. An
/// account is a master only once, or its trades would be mirrored twice.
fn is_taken(problem: &'static str, code: &str, words: String, changes: &[(Option<Source>, Source)]) -> Problem {
    let mut fields = Fields::default();
    fields.wrong("account", words.clone());
    for (_, source) in changes.iter().filter(|(_, source)| source.account.as_str().eq_ignore_ascii_case(code)) {
        fields.wrong(&format!("account_{}", field_of(source.kind)), words.clone());
    }
    fields.problem_as(problem, words)
}

const fn field_of(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Xts => "xts",
        FileKind::Gets => "gets",
    }
}

fn day_words(day: Date) -> String {
    day.strftime("%-d %b %Y").to_string()
}

/// A full path, so it means the same whatever folder the app was started in.
fn check_folder(typed: &str) -> Result<String, &'static str> {
    let folder = typed.trim();
    if folder.is_empty() {
        return Err("Choose the folder of the trade files.");
    }
    if !PathBuf::from(folder).is_absolute() || folder.contains('\0') {
        return Err("Write the full folder, such as \\\\PC\\share\\folder or D:\\folder.");
    }
    Ok(folder.to_owned())
}
