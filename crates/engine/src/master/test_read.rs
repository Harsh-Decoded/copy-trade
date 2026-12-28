//! A test read (rule 15): reads the files as they would be read, shows what comes out and changes nothing.

use std::collections::BTreeMap;
use std::path::Path;

use domain::contract_list::ContractList;
use domain::master_file::{FileKind, Layout, Value, file_of_day, positions, sample, usual_layouts};
use domain::mirroring::Segment;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::Serialize;

use super::book::{BookTrade, FileId};
use super::reader::{Lines, read_whole};
use super::source::Source;
use super::state::Parsed;
use super::tail::CannotRead;
use super::view::segment_words;

/// Before the market opens, on a weekend or a holiday, the newest file of these many days is read.
const DAYS_BACK: usize = 10;
const MOST_LINES_SHOWN: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestRead {
    pub kind: FileKind,
    pub account: String,
    pub at: Timestamp,
    pub segments: Vec<SegmentRead>,
    /// What the master would hold after the trades of these files alone.
    pub positions: Vec<TestPosition>,
    /// The first ones.
    pub not_read: Vec<TestLine>,
    /// At least one line could be read, so these settings can be saved.
    pub can_save: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SegmentRead {
    pub segment: Segment,
    pub name: &'static str,
    /// The day of the file; None when there is none.
    pub day: Option<Date>,
    /// Why there is nothing to read.
    pub problem: Option<String>,
    pub lines: u64,
    pub trades: u64,
    pub other_lines: u64,
    pub not_read: u64,
    /// Indian times, such as "09:15:03".
    pub first: Option<String>,
    pub last: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestPosition {
    pub contract: String,
    pub bought: i64,
    pub sold: i64,
    pub net: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestLine {
    pub segment: &'static str,
    pub line: Option<u64>,
    pub reason: String,
    pub text: Option<String>,
}

/// The newest file of a segment, today's when it is there.
fn newest(kind: FileKind, folder: &Path, segment: Segment, today: Date) -> Result<Option<(Date, Lines)>, String> {
    let mut day = today;
    for _ in 0..DAYS_BACK {
        match read_whole(folder, &file_of_day(kind, segment, day), day) {
            Ok(Some((lines, _))) => return Ok(Some((day, lines))),
            Ok(None) => {}
            Err(CannotRead::Folder(words)) => return Err(format!("The folder cannot be reached: {words}")),
            Err(CannotRead::File(words)) => return Err(format!("The file cannot be opened: {words}")),
        }
        let Ok(before) = day.yesterday() else { break };
        day = before;
    }
    Ok(None)
}

/// Blocks while it reads.
pub(super) fn run(source: &Source, today: Date, at: Timestamp, listed: &ContractList) -> TestRead {
    let mut segments = Vec::new();
    let mut all_trades: Vec<BookTrade> = Vec::new();
    let mut not_read = Vec::new();
    for &segment in &source.segments {
        let mut read = SegmentRead {
            segment,
            name: segment_words(segment),
            day: None,
            problem: None,
            lines: 0,
            trades: 0,
            other_lines: 0,
            not_read: 0,
            first: None,
            last: None,
        };
        match newest(source.kind, source.folder(), segment, today) {
            Err(problem) => read.problem = Some(problem),
            Ok(None) => read.problem = Some(format!("No file of the last {DAYS_BACK} days")),
            Ok(Some((day, lines))) => {
                read.day = Some(day);
                read.lines = lines.len() as u64;
                let file = FileId { kind: source.kind, segment, day };
                let mut parsed = Parsed::of(lines, file, &source.layouts(segment), &source.account, at, listed);
                parsed.without_repeats(&[]);
                read.trades = parsed.trades.len() as u64;
                read.other_lines = parsed.other_lines;
                read.not_read = parsed.not_read.len() as u64;
                let time =
                    |trade: Option<&BookTrade>| trade.map(|trade| trade.trade.at.strftime("%H:%M:%S").to_string());
                read.first = time(parsed.trades.iter().min_by_key(|trade| trade.trade.at));
                read.last = time(parsed.trades.iter().max_by_key(|trade| trade.trade.at));
                not_read.extend(parsed.not_read.into_iter().map(|line| TestLine {
                    segment: segment_words(segment),
                    line: line.line,
                    reason: line.reason,
                    text: line.text,
                }));
                all_trades.extend(parsed.trades);
            }
        }
        segments.push(read);
    }
    not_read.truncate(MOST_LINES_SHOWN);
    // Everything counts as today's, whatever day the newest file is of, and nothing has expired.
    let first_day = Date::MIN;
    let trades = all_trades.iter().map(|trade| (&FileKind::ALL[..1], &trade.trade));
    let held = positions(trades, [], first_day, first_day);
    TestRead {
        kind: source.kind,
        account: source.account.as_str().to_owned(),
        at,
        can_save: segments.iter().any(|read| read.trades + read.other_lines > 0),
        segments,
        positions: held
            .into_iter()
            .map(|row| TestPosition {
                net: row.now(),
                contract: row.contract.to_string(),
                bought: row.bought_today,
                sold: row.sold_today,
            })
            .collect(),
        not_read,
    }
}

/// What a folder holds for a segment: the set-up shows it while a person chooses the folder and the columns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SegmentLook {
    pub segment: Segment,
    pub name: &'static str,
    /// False for BSE cash of XTS: no sample file exists, so it cannot be switched on.
    pub has_sample: bool,
    pub day: Option<Date>,
    pub is_today: bool,
    pub problem: Option<String>,
    /// How many columns the last line has.
    pub columns: usize,
    /// Which of the usual layouts the last line has; its columns are the ones to change.
    pub layout: usize,
    /// All the usual layouts of this file. Changed columns are sent back in this shape.
    pub layouts: Vec<Layout>,
    /// The values of that layout with their names and usual columns.
    pub values: Vec<LookValue>,
    /// What stands in each column of the last line of the master or anyone else.
    pub cells: Vec<String>,
}

/// One value and the usual column of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LookValue {
    pub value: Value,
    pub name: &'static str,
    /// Counted from 0.
    pub column: usize,
}

/// Blocks while it reads.
pub(super) fn look_at(kind: FileKind, folder: &Path, today: Date) -> Vec<SegmentLook> {
    Segment::ALL
        .into_iter()
        .map(|segment| {
            let layouts = usual_layouts(kind, segment);
            let mut look = SegmentLook {
                segment,
                name: segment_words(segment),
                has_sample: !layouts.is_empty(),
                day: None,
                is_today: false,
                problem: None,
                columns: 0,
                layout: 0,
                layouts: Vec::new(),
                values: Vec::new(),
                cells: Vec::new(),
            };
            if layouts.is_empty() {
                return look;
            }
            match newest(kind, folder, segment, today) {
                Err(problem) => look.problem = Some(problem),
                Ok(None) => {}
                Ok(Some((day, lines))) => {
                    look.day = Some(day);
                    look.is_today = day == today;
                    if let Some((_, line)) = lines.last() {
                        if let Some((layout, cells)) = sample(line, &layouts) {
                            look.layout = layouts.iter().position(|one| one == layout).unwrap_or(0);
                            look.cells = cells.into_iter().map(str::to_owned).collect();
                        } else {
                            let sign = layouts[0].separator.sign();
                            look.cells = line.split(sign).map(|cell| cell.trim().to_owned()).collect();
                        }
                    }
                    look.columns = look.cells.len();
                }
            }
            let values: &BTreeMap<Value, usize> = &layouts[look.layout].columns;
            look.values =
                values.iter().map(|(&value, &column)| LookValue { value, name: value.words(), column }).collect();
            look.layouts = layouts;
            look
        })
        .collect()
}

/// For the record: "2,871 lines, 218 trades of the master, 3 not read".
pub(super) fn in_words(read: &TestRead) -> String {
    let sum = |count: fn(&SegmentRead) -> u64| read.segments.iter().map(count).sum::<u64>();
    format!(
        "{} files, account {}: {} lines, {} trades of the master, {} not read",
        read.kind.words(),
        read.account,
        sum(|read| read.lines),
        sum(|read| read.trades),
        sum(|read| read.not_read)
    )
}
