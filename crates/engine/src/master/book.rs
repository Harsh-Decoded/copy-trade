//! The master's trades in memory, as saved: what the page shows and, from part 5 on, what is mirrored.

use std::collections::{BTreeMap, HashMap, HashSet};

use domain::master_file::{AdjustedBy, Adjustment, FileKind, FileTrade, also_in};
use domain::mirroring::Segment;
use jiff::Timestamp;
use jiff::civil::Date;

/// One file: a kind, a segment and a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FileId {
    pub kind: FileKind,
    pub segment: Segment,
    pub day: Date,
}

/// A trade with the place it was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BookTrade {
    /// Its number in the table; 0 until it is saved.
    pub id: i64,
    pub line: u64,
    pub read_at: Timestamp,
    pub trade: FileTrade,
    /// Mirroring was given it, or never gets it.
    pub is_passed_on: bool,
}

/// A trade that counts, with every file it stands in: none when it comes from an XTS account.
#[derive(Debug, Clone, Copy)]
pub(super) struct Counted<'b> {
    pub files: &'static [FileKind],
    pub kind: Option<FileKind>,
    pub trade: &'b BookTrade,
    /// The same trade in the other kind of file.
    pub twin: Option<&'b BookTrade>,
}

impl Counted<'_> {
    /// One of its two places is enough: a trade is mirrored once.
    pub fn is_passed_on(&self) -> bool {
        self.trade.is_passed_on || self.twin.is_some_and(|twin| twin.is_passed_on)
    }
}

#[derive(Debug, Default)]
pub(super) struct Book {
    files: BTreeMap<FileId, Vec<BookTrade>>,
    /// Changes of the position that no trade shows. A new count of the files keeps them.
    pub adjustments: Vec<Adjustment>,
}

impl Book {
    pub fn of_file(&self, file: FileId) -> &[BookTrade] {
        self.files.get(&file).map_or(&[], Vec::as_slice)
    }

    pub fn add(&mut self, file: FileId, trades: Vec<BookTrade>) {
        if !trades.is_empty() {
            self.files.entry(file).or_default().extend(trades);
        }
    }

    pub fn replace(&mut self, file: FileId, trades: Vec<BookTrade>) {
        self.files.insert(file, trades);
    }

    /// Marks trades, by their numbers, as given to mirroring.
    pub fn passed_on(&mut self, ids: &HashSet<i64>) {
        for trade in self.files.values_mut().flatten().filter(|trade| ids.contains(&trade.id)) {
            trade.is_passed_on = true;
        }
    }

    /// Forgets everything read from one kind of file: it is counted again.
    pub fn forget(&mut self, kind: FileKind) {
        self.files.retain(|file, _| file.kind != kind);
    }

    /// What persons took over from the broker, instead of what was known of it before.
    pub fn use_taken_over(&mut self, taken_over: Vec<Adjustment>) {
        self.adjustments.retain(|one| one.by != AdjustedBy::Person);
        self.adjustments.extend(taken_over);
    }

    /// Every trade that counts, once, although it may stand in both kinds of file (rule 3). `counts_from` gives the
    /// first day of a kind (rule 9).
    pub fn counted(&self, counts_from: impl Fn(FileKind) -> Option<Date>) -> Vec<Counted<'_>> {
        let counts = |file: &FileId| counts_from(file.kind).is_some_and(|first| file.day >= first);
        let mut counted = Vec::new();
        for (file, trades) in self.files.iter().filter(|(file, _)| counts(file)) {
            let other = FileId { kind: other_kind(file.kind), ..*file };
            let others = if counts(&other) { self.of_file(other) } else { &[] };
            // XTS comes first, so a trade in both files is the one of XTS.
            let (xts, gets) =
                if file.kind == FileKind::Xts { (trades.as_slice(), others) } else { (others, trades.as_slice()) };
            let same = also_in(&plain(gets), &plain(xts));
            if file.kind == FileKind::Xts {
                let twins: HashMap<usize, &BookTrade> =
                    same.into_iter().zip(gets).filter_map(|(at, twin)| Some((at?, twin))).collect();
                counted.extend(trades.iter().enumerate().map(|(at, trade)| {
                    let twin = twins.get(&at).copied();
                    let files: &[FileKind] = if twin.is_some() { &FileKind::ALL } else { &[FileKind::Xts] };
                    Counted { files, kind: Some(FileKind::Xts), trade, twin }
                }));
            } else {
                let only_here = trades.iter().zip(same).filter(|(_, same)| same.is_none());
                counted.extend(only_here.map(|(trade, _)| Counted {
                    files: &[FileKind::Gets],
                    kind: Some(FileKind::Gets),
                    trade,
                    twin: None,
                }));
            }
        }
        counted
    }
}

pub(super) fn plain(trades: &[BookTrade]) -> Vec<&FileTrade> {
    trades.iter().map(|trade| &trade.trade).collect()
}

const fn other_kind(kind: FileKind) -> FileKind {
    match kind {
        FileKind::Xts => FileKind::Gets,
        FileKind::Gets => FileKind::Xts,
    }
}
