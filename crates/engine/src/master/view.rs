//! What the Master source page and the Master light show.

use domain::ist::{ist, ist_day};
use domain::master_file::{FileKind, Layout, positions};
use domain::mirroring::{Product, Segment, Side};
use domain::trading_days::TradingDays;
use jiff::civil::{Date, Time, time};
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::BTreeMap;

use super::account::state::Today;
use super::account::view::{self as account_view, AccountView};
use super::book::Counted;
use super::source::{Source, file_words};
use super::state::{FileState, Running, State, Status};
use super::store::SavedLine;
use super::{APP_TAG, Holding};
pub use crate::platform::codes::price_words;
pub use crate::status::{Latest, Light, Mark};

/// Rule 13: from this time on a missing file is a warning.
const FILE_EXPECTED_AT: Time = time(9, 30, 0, 0);
/// The newest trades of today that the page lists.
const MOST_TRADES: usize = 2000;

pub(super) const fn segment_words(segment: Segment) -> &'static str {
    segment.words()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MasterView {
    pub id: i64,
    pub name: String,
    /// Sent back with another name or Delete.
    pub version: i64,
    /// The Master light at the top.
    pub light: Mark,
    /// Such as "Master TESTM1 (XTS files), TM01 (GETS files)".
    pub title: Option<String>,
    pub sources: Vec<SourceView>,
    /// Set for a master that is one XTS account; it has no files then.
    pub account: Option<AccountView>,
    pub notices: Vec<Notice>,
    pub positions: usize,
    pub trades_today: usize,
    pub lines_not_read: i64,
    /// The newest thing that was read, for the line at the bottom.
    pub latest: Option<Latest>,
    /// Rule 16: why another account cannot become this master now. Filled in with the list of all masters.
    pub in_the_way: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceView {
    pub kind: FileKind,
    pub is_on: bool,
    pub account: String,
    pub folder: String,
    pub count_from: Date,
    pub chosen: Vec<Segment>,
    pub changed_columns: BTreeMap<Segment, Vec<Layout>>,
    /// Sent back with a change, so nobody overwrites what another admin changed meanwhile.
    pub version: i64,
    pub mark: Mark,
    pub last_read_at: Option<Timestamp>,
    pub segments: Vec<SegmentView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SegmentView {
    pub segment: Segment,
    pub name: &'static str,
    /// Trades of the master in today's file; None when the segment is off.
    pub trades: Option<usize>,
    pub last_trade: Option<String>,
    pub mark: Mark,
}

/// Something a person must know or do. The page writes the sentences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "about", rename_all = "snake_case")]
pub enum Notice {
    FolderLost {
        kind: FileKind,
        folder: String,
        since: Timestamp,
        problem: String,
    },
    CannotOpen {
        kind: FileKind,
        segment: &'static str,
        problem: String,
    },
    WrittenAgain(WrittenAgain),
    LinesNotRead {
        count: i64,
    },
    NoFile {
        kind: FileKind,
        segments: Vec<&'static str>,
    },
    /// The year has no holiday list, so a day without a file cannot be told from a holiday.
    NoHolidays {
        year: i16,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WrittenAgain {
    pub id: u64,
    pub kind: FileKind,
    pub segment: Segment,
    pub name: &'static str,
    pub day: Date,
    pub since: Timestamp,
    pub account: String,
    pub trades_before: usize,
    pub trades_now: usize,
    /// How many contracts were compared.
    pub contracts: usize,
    pub differences: Vec<DifferenceView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DifferenceView {
    pub contract: String,
    pub before: i64,
    pub now: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PositionView {
    pub contract: String,
    pub segment: &'static str,
    pub product: Product,
    pub from: Vec<FileKind>,
    pub earlier_days: i64,
    pub bought_today: i64,
    pub sold_today: i64,
    pub now: i64,
    /// None when no counted trade tells of the position.
    pub last_trade_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TradeView {
    pub at: Timestamp,
    pub from: Vec<FileKind>,
    pub contract: String,
    pub product: Product,
    pub is_buy: bool,
    pub units: i64,
    pub price: String,
    pub order: Option<String>,
    /// How long after the trade it was read, in tenths of a second.
    pub read_after_tenths: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineView {
    pub id: i64,
    pub read_at: Timestamp,
    pub file: String,
    pub day: Date,
    pub line: Option<u64>,
    /// How many later lines with the same reason this entry stands for.
    pub more: i64,
    pub reason: String,
    pub text: Option<String>,
    pub seen_at: Option<Timestamp>,
    pub seen_by: Option<String>,
}

impl From<SavedLine> for LineView {
    fn from(line: SavedLine) -> Self {
        Self {
            id: line.id,
            read_at: line.read_at,
            file: file_words(line.file.kind, line.file.segment),
            day: line.file.day,
            line: line.line,
            more: line.more,
            reason: line.reason,
            text: line.text,
            seen_at: line.seen_at,
            seen_by: line.seen_by,
        }
    }
}

pub(super) fn moment(at: jiff::civil::DateTime) -> Timestamp {
    at.to_zoned_datetime(ist()).map_or(Timestamp::UNIX_EPOCH, |at| at.timestamp())
}

/// Everything the page needs again and again.
pub(super) struct Now<'d> {
    pub at: Timestamp,
    pub days: &'d TradingDays,
}

impl Now<'_> {
    fn today(&self) -> Date {
        ist_day(self.at)
    }

    fn of_account<'t>(&'t self, state: &'t State) -> Today<'t> {
        Today { now: self.at, days: self.days, contracts: &state.listed, app_tag: APP_TAG }
    }

    fn file_is_late(&self) -> bool {
        self.days.is_trading_day(self.today()) && self.at.to_zoned_datetime(ist()).time() >= FILE_EXPECTED_AT
    }
}

pub(super) fn master(state: &State, now: &Now<'_>) -> MasterView {
    let counted = state.counted();
    let today = now.today();
    let notices = notices(state, now);
    let sources: Vec<SourceView> = state.sources.values().map(|running| source(state, running, now)).collect();
    let lines_not_read = lines_not_read(state);
    let held = held(state, &counted, now);
    let account = state.account.as_ref().map(|account| account_view::account(account, &held, &now.of_account(state)));
    let named = state.sources.values().filter(|running| running.source.is_on);
    let files = named.map(|r| format!("{} ({} files)", r.source.account.as_str(), r.source.kind.words()));
    let names: Vec<String> = files.chain(account.iter().map(|one| format!("{} (XTS account)", one.account))).collect();
    MasterView {
        id: state.master.id,
        name: state.master.name.clone(),
        version: state.master.version,
        light: light(state, &sources, account.as_ref(), &notices),
        title: (!names.is_empty()).then(|| format!("Master {}", names.join(", "))),
        sources,
        positions: held.len(),
        trades_today: counted.iter().filter(|one| one.trade.trade.at.date() == today).count(),
        lines_not_read,
        latest: latest(state, &counted, now),
        in_the_way: None,
        account,
        notices,
    }
}

fn light(state: &State, sources: &[SourceView], account: Option<&AccountView>, notices: &[Notice]) -> Mark {
    let of_account =
        state.account.as_ref().zip(account).map(|(account, view)| account_view::light(account, &view.notices));
    if state.sources.is_empty() && of_account.is_none() {
        return Mark::new(Light::None, "not set up");
    }
    if of_account.is_none() && sources.iter().all(|source| !source.is_on) {
        return Mark::new(Light::None, "switched off");
    }
    let of_notices = notices.iter().map(|notice| match notice {
        Notice::FolderLost { .. } => (Light::Bad, "folder not reachable"),
        Notice::CannotOpen { .. } => (Light::Bad, "file cannot be opened"),
        Notice::WrittenAgain(_) => (Light::Warn, "a file was written again"),
        Notice::LinesNotRead { .. } => (Light::Warn, "lines not read"),
        Notice::NoFile { .. } => (Light::Warn, "no file yet"),
        Notice::NoHolidays { .. } => (Light::Warn, "no holiday list"),
    });
    let of_notices = of_notices.map(|(light, words)| Mark::new(light, words));
    let usual = of_account.unwrap_or_else(|| Mark::new(Light::Ok, "reading"));
    of_notices.chain([usual]).max_by_key(|mark| mark.light).unwrap_or_else(|| Mark::new(Light::Ok, "reading"))
}

fn lines_not_read(state: &State) -> i64 {
    let of_files = state.sources.values().flat_map(|running| running.new_lines.values()).map(|unseen| unseen.count);
    of_files.sum::<i64>() + state.account.as_ref().map_or(0, account_view::not_read)
}

fn notices(state: &State, now: &Now<'_>) -> Vec<Notice> {
    let today = now.today();
    let mut notices = Vec::new();
    for running in state.sources.values().filter(|running| running.source.is_on) {
        let Source { kind, folder, account, segments, .. } = &running.source;
        if let Some(lost) = &running.unreachable {
            notices.push(Notice::FolderLost {
                kind: *kind,
                folder: folder.clone(),
                since: lost.since,
                problem: lost.words.clone(),
            });
        }
        let mut without_file = Vec::new();
        for (&(segment, day), file) in running.files.iter().filter(|((segment, _), _)| segments.contains(segment)) {
            match &file.status {
                Status::CannotOpen(problem) => notices.push(Notice::CannotOpen {
                    kind: *kind,
                    segment: segment_words(segment),
                    problem: problem.clone(),
                }),
                Status::NoFile if day == today && now.file_is_late() => without_file.push(segment_words(segment)),
                _ => {}
            }
            if let Some(again) = &file.again
                && let Some((id, compared)) = again.asked()
            {
                let views = compared.recount.differences.iter().map(|difference| DifferenceView {
                    contract: difference.contract.to_string(),
                    before: difference.before,
                    now: difference.now,
                });
                notices.push(Notice::WrittenAgain(WrittenAgain {
                    id,
                    kind: *kind,
                    segment,
                    name: segment_words(segment),
                    day,
                    since: again.since,
                    account: account.as_str().to_owned(),
                    trades_before: compared.trades_before,
                    trades_now: compared.new_file.trades.len(),
                    contracts: compared.recount.contracts,
                    differences: views.collect(),
                }));
            }
        }
        if !without_file.is_empty() {
            notices.push(Notice::NoFile { kind: *kind, segments: without_file });
        }
    }
    let count = lines_not_read(state);
    // An account says it in its own words.
    if count > 0 && state.account.is_none() {
        notices.push(Notice::LinesNotRead { count });
    }
    if (!state.sources.is_empty() || state.account.is_some()) && !now.days.covers(today) {
        notices.push(Notice::NoHolidays { year: today.year() });
    }
    notices
}

fn source(state: &State, running: &Running, now: &Now<'_>) -> SourceView {
    let source = &running.source;
    let segments: Vec<SegmentView> =
        Segment::ALL.into_iter().map(|segment| segment_view(state, running, segment, now)).collect();
    let mark = if !source.is_on {
        Mark::new(Light::None, "Off")
    } else if running.unreachable.is_some() {
        Mark::new(Light::Bad, "Folder not reachable")
    } else if running.files.values().any(|file| matches!(file.status, Status::CannotOpen(_))) {
        Mark::new(Light::Bad, "File cannot be opened")
    } else if running.files.values().any(|file| file.again.as_ref().is_some_and(|again| again.asked().is_some())) {
        Mark::new(Light::Warn, "Needs you")
    } else if running.last_read_at.is_none() {
        Mark::new(Light::None, "Reading earlier trades")
    } else {
        Mark::new(Light::Ok, "Reading")
    };
    SourceView {
        kind: source.kind,
        is_on: source.is_on,
        account: source.account.as_str().to_owned(),
        folder: source.folder.clone(),
        count_from: source.count_from,
        chosen: source.segments.iter().copied().collect(),
        changed_columns: source.changed_layouts.clone(),
        version: source.version,
        mark,
        last_read_at: running.last_read_at,
        segments,
    }
}

fn segment_view(state: &State, running: &Running, segment: Segment, now: &Now<'_>) -> SegmentView {
    let source = &running.source;
    let name = segment_words(segment);
    let off = |words: &str| SegmentView {
        segment,
        name,
        trades: None,
        last_trade: None,
        mark: Mark::new(Light::None, words),
    };
    if source.layouts(segment).is_empty() {
        return off("Needs a sample file");
    }
    if !source.segments.contains(&segment) {
        return off("Off");
    }
    let id = super::book::FileId { kind: source.kind, segment, day: now.today() };
    let trades = state.book.of_file(id);
    let last = trades.iter().map(|trade| trade.trade.at).max();
    let new_lines = running.new_lines.get(&segment).map_or(0, |unseen| unseen.count);
    // An earlier day's file that waits for a person is told here too.
    let waiting = running.files.iter().find(|((of, _), file)| *of == segment && file.again.is_some());
    let file = waiting.map(|(_, file)| file).or_else(|| state.file(id));
    SegmentView {
        segment,
        name,
        trades: Some(trades.len()),
        last_trade: last.map(|at| at.strftime("%H:%M:%S").to_string()),
        mark: file_mark(running, file, trades.len(), new_lines, now),
    }
}

fn file_mark(running: &Running, file: Option<&FileState>, trades: usize, new_lines: i64, now: &Now<'_>) -> Mark {
    if !running.source.is_on {
        return Mark::new(Light::None, "Off");
    }
    if running.unreachable.is_some() {
        return Mark::new(Light::Bad, "Waiting for the folder");
    }
    let Some(file) = file else { return Mark::new(Light::None, "Not read yet") };
    if let Some(again) = &file.again {
        return match again.asked() {
            None => Mark::new(Light::Warn, "Written again, counting"),
            Some((_, compared)) => {
                let count = compared.recount.differences.len();
                let word = if count == 1 { "difference" } else { "differences" };
                Mark::new(Light::Warn, format!("Written again, {count} {word}"))
            }
        };
    }
    match &file.status {
        Status::CannotOpen(_) => Mark::new(Light::Bad, "Cannot be opened"),
        Status::NoFile if !now.days.is_trading_day(now.today()) => Mark::new(Light::None, "No trading today"),
        Status::NoFile if now.file_is_late() => Mark::new(Light::Warn, "No file yet"),
        Status::NoFile => Mark::new(Light::None, "No file yet"),
        Status::NotLooked => Mark::new(Light::None, "Not read yet"),
        Status::Read if new_lines > 0 => {
            let word = if new_lines == 1 { "line" } else { "lines" };
            Mark::new(Light::Warn, format!("Reading, {new_lines} {word} unread"))
        }
        Status::Read if trades == 0 => Mark::new(Light::None, "No trades of the master yet"),
        Status::Read => Mark::new(Light::Ok, "Reading"),
    }
}

fn latest(state: &State, counted: &[Counted<'_>], now: &Now<'_>) -> Option<Latest> {
    let of_kind = |(&kind, running): (&FileKind, &'_ Running)| {
        let segments = running.new_lines.iter();
        segments.map(|(&segment, unseen)| (unseen.last_read_at, kind, segment)).max_by_key(|(at, ..)| *at)
    };
    let line = state.sources.iter().filter_map(of_kind).max_by_key(|(at, ..)| *at).map(|(at, kind, segment)| Latest {
        at,
        words: format!("A line of {} could not be read", file_words(kind, segment)),
    });
    let of_account = state.account.as_ref().and_then(|account| account_view::latest(account, &now.of_account(state)));
    latest_trade(state, counted).into_iter().chain(line).chain(of_account).max_by_key(|latest| latest.at)
}

fn latest_trade(state: &State, counted: &[Counted<'_>]) -> Option<Latest> {
    let last = counted.iter().max_by_key(|one| (one.trade.read_at, one.trade.trade.at))?;
    let trade = &last.trade.trade;
    let account = match last.kind {
        Some(kind) => &state.sources.get(&kind)?.source.account,
        None => &state.account.as_ref()?.settings.account,
    }
    .as_str();
    let did = if trade.side == Side::Buy { "bought" } else { "sold" };
    let words = format!("{account} {did} {} {} at {}", trade.units, trade.contract, price_words(trade.price));
    Some(Latest { at: last.trade.read_at, words })
}

pub(super) fn held(state: &State, counted: &[Counted<'_>], now: &Now<'_>) -> Vec<domain::master_file::Held> {
    let today = now.today();
    let trades = counted.iter().map(|one| (one.files, &one.trade.trade));
    positions(trades, &state.book.adjustments, today, now.days.session_of(today))
}

pub(super) fn position_rows(state: &State, now: &Now<'_>) -> Vec<PositionView> {
    let counted = state.counted();
    held(state, &counted, now)
        .into_iter()
        .map(|row| PositionView {
            now: row.now(),
            contract: row.contract.to_string(),
            segment: segment_words(row.contract.segment),
            product: row.product,
            from: row.from.into_iter().collect(),
            earlier_days: row.earlier_days,
            bought_today: row.bought_today,
            sold_today: row.sold_today,
            last_trade_at: row.last_trade.map(moment),
        })
        .collect()
}

/// In the order of the page. A contract that is held in two ways has one price, so it is here once.
pub(super) fn holdings(state: &State, now: &Now<'_>) -> Vec<Holding> {
    let counted = state.counted();
    let mut holdings: Vec<Holding> = Vec::new();
    for row in held(state, &counted, now) {
        let (now, is_held) = (row.now(), row.now() != 0);
        match holdings.last_mut().filter(|last| last.contract == row.contract) {
            Some(last) => {
                last.now += now;
                last.is_held |= is_held;
            }
            None => holdings.push(Holding { now, is_held, contract: row.contract }),
        }
    }
    holdings
}

/// Today's trades, newest first.
pub(super) fn trade_rows(state: &State, now: &Now<'_>) -> Vec<TradeView> {
    let today = now.today();
    let mut counted = state.counted();
    counted.retain(|one| one.trade.trade.at.date() == today);
    counted.sort_by_key(|one| Reverse((one.trade.trade.at, one.trade.line)));
    counted.truncate(MOST_TRADES);
    counted
        .into_iter()
        .map(|one| {
            let trade = &one.trade.trade;
            let at = moment(trade.at);
            // The two PCs' clocks can differ by a little; a trade is never read before it happened.
            let waited = one.trade.read_at.duration_since(at).max(SignedDuration::ZERO);
            TradeView {
                at,
                from: one.files.to_vec(),
                contract: trade.contract.to_string(),
                product: trade.product,
                is_buy: trade.side == Side::Buy,
                units: trade.units,
                price: price_words(trade.price),
                order: trade.order.clone(),
                read_after_tenths: i64::try_from(waited.as_millis() / 100).unwrap_or(i64::MAX),
            }
        })
        .collect()
}
