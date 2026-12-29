//! What the engine knows about the master's files while it runs. The tables hold the same; this is what is read on from.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use domain::contract_list::ContractList;
use domain::master_file::{
    AccountCode, AdjustedBy, FileKind, FileTrade, Layout, NotRead, ReadLine, Recount, TradedContract, read_line,
};
use domain::mirroring::Segment;
use jiff::Timestamp;
use jiff::civil::Date;
use sqlx::PgPool;

use super::account::state::Account;
use super::book::{Book, BookTrade, Counted, FileId};
use super::source::Source;
use super::store::{self, NewLine, Progress, SavedMaster};
use super::tail::Cursor;
use super::take_over;

/// What the last look at a file found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum Status {
    #[default]
    NotLooked,
    Read,
    NoFile,
    CannotOpen(String),
}

#[derive(Debug, Default)]
pub(super) struct FileState {
    pub progress: Progress,
    pub status: Status,
    /// Set while a file that was written again waits (rule 14).
    pub again: Option<Again>,
    /// When every byte that was read was last compared with the file.
    pub compared_at: Option<Timestamp>,
}

/// A file that was written again.
#[derive(Debug)]
pub(super) struct Again {
    pub since: Timestamp,
    /// When the whole new file was last looked at, and when it was last seen to change.
    pub looked_at: Option<Timestamp>,
    pub changed_at: Timestamp,
    /// The new file against what was counted.
    pub compared: Option<Compared>,
    /// The record says already that a person is needed.
    pub is_recorded: bool,
}

impl Again {
    pub fn new(since: Timestamp) -> Self {
        Self { since, looked_at: None, changed_at: since, compared: None, is_recorded: false }
    }

    /// What a person is asked about.
    pub fn asked(&self) -> Option<(u64, &Compared)> {
        let compared = self.compared.as_ref()?;
        Some((compared.id?, compared))
    }
}

#[derive(Debug)]
pub(super) struct Compared {
    /// Set when a person must decide. A new number whenever the differences change, so a person decides about what is
    /// on the screen.
    pub id: Option<u64>,
    pub recount: Recount,
    pub trades_before: usize,
    pub new_file: Parsed,
    pub cursor: Cursor,
}

/// One kind of file that is set up.
#[derive(Debug)]
pub(super) struct Running {
    pub source: Source,
    pub files: BTreeMap<(Segment, Date), FileState>,
    pub unreachable: Option<Unreachable>,
    pub last_read_at: Option<Timestamp>,
    /// Entries of "Lines not read" that nobody has seen.
    pub new_lines: BTreeMap<Segment, store::Unseen>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Unreachable {
    pub since: Timestamp,
    pub words: String,
}

#[derive(Debug)]
pub(super) struct State {
    pub master: SavedMaster,
    pub sources: BTreeMap<FileKind, Running>,
    pub book: Book,
    /// Set for a master that is one XTS account; it has no files then.
    pub account: Option<Account>,
    /// Today's contracts, for the names of BSE that leave the expiry day out. Empty until the list is loaded.
    pub listed: Arc<ContractList>,
    pub next_id: u64,
    /// Contracts whose position changed when a file was counted again, until mirroring heard of it.
    pub recounted: Vec<TradedContract>,
}

impl State {
    /// Reads everything that was saved.
    pub async fn load(pool: &PgPool, master: SavedMaster) -> Result<Self, sqlx::Error> {
        let sources = store::sources(pool, master.id).await?;
        let mut state = Self {
            master,
            sources: BTreeMap::new(),
            book: Book::default(),
            account: None,
            listed: Arc::default(),
            next_id: 0,
            recounted: Vec::new(),
        };
        state.load_account(pool).await?;
        for source in sources {
            state.load_source(pool, source).await?;
        }
        state.book.use_taken_over(take_over::saved(pool, state.master.id).await?);
        Ok(state)
    }

    /// Takes over new settings and what was read under their count number.
    pub async fn load_source(&mut self, pool: &PgPool, source: Source) -> Result<(), sqlx::Error> {
        let (kind, count_no) = (source.kind, source.count_no);
        let files = store::files(pool, kind, count_no).await?;
        let trades = store::trades(pool, kind, count_no).await?;
        let new_lines = store::new_lines(pool, kind, count_no).await?;
        self.book.forget(kind);
        for (file, trade) in trades {
            self.book.add(file, vec![trade]);
        }
        let files =
            files.into_iter().map(|(key, progress)| (key, FileState { progress, ..FileState::default() })).collect();
        let running = Running { source, files, unreachable: None, last_read_at: None, new_lines };
        self.sources.insert(kind, running);
        Ok(())
    }

    /// Takes over the XTS account as saved, with what was counted under its count number.
    pub async fn load_account(&mut self, pool: &PgPool) -> Result<(), sqlx::Error> {
        if let Some((mut account, adjustments)) = Account::load(pool, self.master.id).await? {
            if let Some(before) = self.account.take() {
                account.link = before.link;
            }
            self.book.adjustments.retain(|one| one.by != AdjustedBy::Account);
            self.book.adjustments.extend(adjustments);
            self.account = Some(account);
        }
        Ok(())
    }

    /// Every trade that counts, from the files or from the account.
    pub fn counted(&self) -> Vec<Counted<'_>> {
        match &self.account {
            Some(account) => account.counted(),
            None => self.book.counted(|kind| self.counts_from(kind)),
        }
    }

    /// Marks trades, by their numbers, as given to mirroring.
    pub fn passed_on(&mut self, ids: &HashSet<i64>) {
        self.book.passed_on(ids);
        if let Some(account) = &mut self.account {
            account.passed_on(ids);
        }
    }

    /// The first day that counts for a kind of file (rule 9).
    pub fn counts_from(&self, kind: FileKind) -> Option<Date> {
        self.sources.get(&kind).map(|running| running.source.count_from)
    }

    pub fn file(&self, file: FileId) -> Option<&FileState> {
        self.sources.get(&file.kind)?.files.get(&(file.segment, file.day))
    }

    pub fn file_mut(&mut self, file: FileId) -> Option<&mut FileState> {
        Some(self.sources.get_mut(&file.kind)?.files.entry((file.segment, file.day)).or_default())
    }
}

/// Lines of a file, sorted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Parsed {
    pub trades: Vec<BookTrade>,
    pub other_lines: u64,
    pub not_read: Vec<NewLine>,
}

impl Parsed {
    pub fn of(
        lines: Vec<(u64, String)>,
        file: FileId,
        layouts: &[Layout],
        account: &AccountCode,
        read_at: Timestamp,
        listed: &ContractList,
    ) -> Self {
        let mut parsed = Self::default();
        for (line, text) in lines {
            match read_line(&text, file.segment, layouts, account, file.day, listed) {
                ReadLine::Trade(trade) => {
                    parsed.trades.push(BookTrade { id: 0, line, read_at, trade, is_passed_on: false })
                }
                ReadLine::Other => parsed.other_lines += 1,
                ReadLine::Not(reason) => parsed.not_read.push(NewLine {
                    line: Some(line),
                    text: Some(text),
                    same_as: reason.stands_for_many().then(|| same_as(&reason, file.day)),
                    reason: reason.to_string(),
                }),
            }
        }
        parsed
    }

    /// Leaves out a trade whose number was read from this file before: a line that stands there twice is one trade.
    pub fn without_repeats(&mut self, read_before: &[BookTrade]) {
        fn key(trade: &FileTrade) -> Option<(String, bool, String)> {
            let number = trade.number.clone()?;
            Some((trade.contract.to_string(), trade.side == domain::mirroring::Side::Buy, number))
        }
        let mut numbers: std::collections::HashSet<_> = read_before.iter().filter_map(|t| key(&t.trade)).collect();
        self.trades.retain(|trade| key(&trade.trade).is_none_or(|key| numbers.insert(key)));
    }
}

fn same_as(reason: &NotRead, day: Date) -> String {
    match reason {
        NotRead::OtherDay(other) => format!("{day} other day {other}"),
        NotRead::TooFewColumns { .. } => format!("{day} too few columns"),
        _ => format!("{day} no account"),
    }
}
