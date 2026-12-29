//! What a test read of an account shows, and the same day from the broker beside the trade files.

use domain::contract_list::ContractList;
use domain::ist::ist_day;
use domain::master_account::{Reading, WithFiles, sort, with_files};
use domain::master_file::{AccountCode, FileKind, FileTrade, Held, file_of_day};
use domain::mirroring::{Product, Segment, Side};
use jiff::Timestamp;
use jiff::civil::Date;
use serde::Serialize;

use super::state::{FirstLook, Settings, Today, UnreadLine};
use crate::master::book::FileId;
use crate::master::reader::read_whole;
use crate::master::source::Source;
use crate::master::state::Parsed;
use crate::master::tail::CannotRead;
use crate::master::test_read::TestLine;
use crate::master::view::{moment, price_words};
use domain::broker::BrokerTrades;

const MOST_TRADES_SHOWN: usize = 2000;
const MOST_LINES_SHOWN: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountRead {
    pub account: String,
    /// The name of the log in it was read through.
    pub log_in: String,
    pub at: Timestamp,
    /// Trades of the account today.
    pub trades: usize,
    /// Indian times, such as "09:15:03".
    pub first: Option<String>,
    pub last: Option<String>,
    /// How many trades and positions could not be read, and the first of them.
    pub not_read: usize,
    pub lines: Vec<TestLine>,
    pub positions: Vec<AccountPosition>,
    /// The trades themselves, newest first.
    pub rows: Vec<AccountTradeView>,
    /// Trades in segments that were not ticked, or that the app does not know.
    pub other_segments: u64,
    /// The masters whose files of today have trades of this account: the files are the better source then (rule 3).
    pub in_files_of: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountPosition {
    pub contract: String,
    pub product: Product,
    pub earlier_days: i64,
    pub bought_today: i64,
    pub sold_today: i64,
    pub now: i64,
}

impl From<&Held> for AccountPosition {
    fn from(row: &Held) -> Self {
        Self {
            contract: row.contract.to_string(),
            product: row.product,
            earlier_days: row.earlier_days,
            bought_today: row.bought_today,
            sold_today: row.sold_today,
            now: row.now(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountTradeView {
    pub at: Timestamp,
    pub contract: String,
    pub product: Product,
    pub is_buy: bool,
    pub units: i64,
    pub price: String,
    pub number: Option<String>,
}

impl From<&FileTrade> for AccountTradeView {
    fn from(trade: &FileTrade) -> Self {
        Self {
            at: moment(trade.at),
            contract: trade.contract.to_string(),
            product: trade.product,
            is_buy: trade.side == Side::Buy,
            units: trade.units,
            price: price_words(trade.price),
            number: trade.number.clone(),
        }
    }
}

fn newest_first(trades: &[FileTrade]) -> Vec<AccountTradeView> {
    let mut trades: Vec<&FileTrade> = trades.iter().collect();
    trades.sort_by_key(|trade| std::cmp::Reverse(trade.at));
    trades.into_iter().take(MOST_TRADES_SHOWN).map(AccountTradeView::from).collect()
}

pub(super) fn account_read(
    account: &AccountCode,
    log_in: &str,
    at: Timestamp,
    first: &FirstLook,
    in_files_of: Vec<String>,
) -> AccountRead {
    let trades = &first.sorted.new_trades;
    let time = |trade: Option<&FileTrade>| trade.map(|trade| trade.at.strftime("%H:%M:%S").to_string());
    let unread = first.unread();
    AccountRead {
        account: account.as_str().to_owned(),
        log_in: log_in.to_owned(),
        at,
        trades: trades.len(),
        first: time(trades.iter().min_by_key(|trade| trade.at)),
        last: time(trades.iter().max_by_key(|trade| trade.at)),
        not_read: unread.len(),
        lines: unread.into_iter().take(MOST_LINES_SHOWN).map(line).collect(),
        positions: first.held.iter().map(AccountPosition::from).collect(),
        rows: newest_first(trades),
        other_segments: first.sorted.of_other_segments,
        in_files_of,
    }
}

fn line(unread: UnreadLine) -> TestLine {
    TestLine {
        segment: unread.segment.map_or("", Segment::words),
        line: None,
        reason: unread.why,
        text: Some(unread.which),
    }
}

/// For the record: "account TESTM1 through “Office dealer”: 222 trades today, 0 not read".
pub(super) fn in_words(read: &AccountRead) -> String {
    let AccountRead { account, log_in, trades, not_read, .. } = read;
    format!("account {account} through “{log_in}”: {trades} trades today, {not_read} not read")
}

/// The same day from the broker and from the files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FilesCompared {
    pub account: String,
    pub at: Timestamp,
    pub day: Date,
    pub segments: Vec<SegmentCompared>,
    pub in_both: usize,
    pub only_files: Vec<AccountTradeView>,
    pub only_account: Vec<AccountTradeView>,
    pub different: Vec<Different>,
    /// Trades of the account that the app could not read, from the broker's list.
    pub not_read: usize,
}

/// One trade number with other numbers in the two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Different {
    pub account: AccountTradeView,
    pub files: AccountTradeView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SegmentCompared {
    pub segment: Segment,
    pub name: &'static str,
    /// Why the segment cannot be compared, such as a missing file.
    pub problem: Option<String>,
    pub in_files: usize,
    pub at_broker: usize,
    pub in_both: usize,
    pub only_files: usize,
    pub only_account: usize,
    pub different: usize,
}

/// The trades of the account in the files of one day, or why a file cannot be read. Blocks while it reads.
pub(super) type DayOfFiles = Vec<(Segment, Result<Vec<FileTrade>, String>)>;

pub(super) fn day_of_files(source: &Source, day: Date, listed: &ContractList) -> DayOfFiles {
    source.segments.iter().map(|&segment| (segment, file_of(source, segment, day, listed))).collect()
}

fn file_of(source: &Source, segment: Segment, day: Date, listed: &ContractList) -> Result<Vec<FileTrade>, String> {
    let layouts = source.layouts(segment);
    if layouts.is_empty() {
        return Err("The app knows no sample of this file yet.".to_owned());
    }
    let lines = match read_whole(source.folder(), &file_of_day(source.kind, segment, day), day) {
        Ok(Some((lines, _))) => lines,
        Ok(None) => return Err("There is no file of today.".to_owned()),
        Err(CannotRead::Folder(words)) => return Err(format!("The folder cannot be reached: {words}")),
        Err(CannotRead::File(words)) => return Err(format!("The file cannot be opened: {words}")),
    };
    let file = FileId { kind: source.kind, segment, day };
    // When a line was read is not shown here.
    let mut parsed = Parsed::of(lines, file, &layouts, &source.account, Timestamp::UNIX_EPOCH, listed);
    parsed.without_repeats(&[]);
    Ok(parsed.trades.into_iter().map(|one| one.trade).collect())
}

/// Whether today's files have a trade of the account. Blocks while it reads.
pub(super) fn has_trades(source: &Source, day: Date, listed: &ContractList) -> bool {
    source.segments.iter().any(|&segment| file_of(source, segment, day, listed).is_ok_and(|trades| !trades.is_empty()))
}

pub(super) fn compare(
    settings: &Settings,
    files: &DayOfFiles,
    trades: &BrokerTrades,
    today: &Today<'_>,
) -> FilesCompared {
    let reading = Reading {
        account: &settings.account,
        segments: &settings.segments,
        today: today.day(),
        contracts: today.contracts,
        app_tag: today.app_tag,
    };
    let sorted = sort(trades, &reading, []);
    let mut compared = FilesCompared {
        account: settings.account.as_str().to_owned(),
        at: today.now,
        day: ist_day(today.now),
        segments: Vec::new(),
        in_both: 0,
        only_files: Vec::new(),
        only_account: Vec::new(),
        different: Vec::new(),
        not_read: sorted.not_read.len(),
    };
    for (segment, in_files) in files {
        let at_broker: Vec<&FileTrade> =
            sorted.new_trades.iter().filter(|trade| trade.contract.segment == *segment).collect();
        let mut row = SegmentCompared {
            segment: *segment,
            name: segment.words(),
            problem: None,
            in_files: 0,
            at_broker: at_broker.len(),
            in_both: 0,
            only_files: 0,
            only_account: 0,
            different: 0,
        };
        match in_files {
            // The broker names contracts by number only: its trades would look as if there were none.
            _ if !today.contracts.has(*segment) => {
                row.problem = Some("Today's contract list is not loaded yet.".to_owned());
            }
            Err(problem) => row.problem = Some(problem.clone()),
            Ok(in_files) => {
                row.in_files = in_files.len();
                let found = with_files(&at_broker, &in_files.iter().collect::<Vec<_>>(), today.contracts);
                compared.add(&mut row, &found);
            }
        }
        compared.segments.push(row);
    }
    compared
}

impl FilesCompared {
    fn add(&mut self, row: &mut SegmentCompared, found: &WithFiles) {
        let WithFiles { in_both, only_account, only_files, different } = found;
        (row.in_both, row.only_account) = (*in_both, only_account.len());
        (row.only_files, row.different) = (only_files.len(), different.len());
        self.in_both += in_both;
        self.only_account.extend(newest_first(only_account));
        self.only_files.extend(newest_first(only_files));
        self.different.extend(different.iter().map(|(account, files)| Different {
            account: AccountTradeView::from(account),
            files: AccountTradeView::from(files),
        }));
    }
}

/// For the record: "account TESTM1 and the XTS files: 217 trades in both, 0 only in the files, 1 only at XTS, 0 with
/// other numbers".
pub(super) fn compared_in_words(compared: &FilesCompared) -> String {
    format!(
        "account {} and the {} files: {} trades in both, {} only in the files, {} only at XTS, {} with other numbers",
        compared.account,
        FileKind::Xts.words(),
        compared.in_both,
        compared.only_files.len(),
        compared.only_account.len(),
        compared.different.len()
    )
}
