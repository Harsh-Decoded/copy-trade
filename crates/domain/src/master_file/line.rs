//! One line of a trade file.

use std::fmt;

use jiff::civil::{Date, DateTime};
use rust_decimal::Decimal;

use super::contract::{BadName, Kind, OptionType, TradedContract};
use super::layout::{Layout, PriceUnit, Separator, Value};
use super::moment;
use crate::contract_list::ContractList;
use crate::mirroring::{Product, Segment, Side};

/// The state of an ordinary trade in XTS files. Any other state is a changed or cancelled one.
const TRADED: &str = "11";
const ACCOUNT_CODE_MAX: usize = 30;

/// The master's account code in one kind of file. Large and small letters are the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountCode(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Write the account code as it stands in the files: letters, digits, hyphen, slash or underscore.")]
pub struct BadAccountCode;

impl AccountCode {
    pub fn parse(text: &str) -> Result<Self, BadAccountCode> {
        let code = text.trim().to_ascii_uppercase();
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | '_' | '.');
        if (1..=ACCOUNT_CODE_MAX).contains(&code.len()) && code.chars().all(allowed) {
            Ok(Self(code))
        } else {
            Err(BadAccountCode)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn is(&self, cell: &str) -> bool {
        self.0.eq_ignore_ascii_case(cell)
    }
}

/// A trade of the master as it stands in the file, or in the broker's list for a master that is an XTS account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTrade {
    /// The exchange's number of the trade. None where the file has none.
    pub number: Option<String>,
    /// The order the trade belongs to. None where the file has none.
    pub order: Option<String>,
    pub contract: TradedContract,
    /// How it is held. Files do not say it ([`Segment::product_of_files`]), the broker's list does.
    pub product: Product,
    pub side: Side,
    pub units: i64,
    pub price: Decimal,
    /// Indian time.
    pub at: DateTime,
}

/// Why a line is not counted. A person sees these words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotRead {
    TooFewColumns { has: usize, needs: usize },
    NoAccount,
    BothSides,
    State(String),
    Side(String),
    Missing(Value),
    NotANumber(Value, String),
    NotAboveZero(Value),
    Expiry(String),
    ContractName(String),
    MonthlyContract(String),
    Time(String),
    OtherDay(Date),
}

impl NotRead {
    /// Reasons that would repeat for every line of a file, such as last year's file under today's name: one entry
    /// stands for all of them.
    pub fn stands_for_many(&self) -> bool {
        matches!(self, NotRead::OtherDay(_) | NotRead::TooFewColumns { .. } | NotRead::NoAccount)
    }
}

impl fmt::Display for NotRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotRead::TooFewColumns { has, needs } => write!(f, "The line has {has} columns, {needs} are needed"),
            NotRead::NoAccount => f.write_str("No account code in the line"),
            NotRead::BothSides => f.write_str("The master is buyer and seller in the same line"),
            NotRead::State(state) => write!(f, "Not a normal trade (state {state})"),
            NotRead::Side(side) => write!(f, "Side “{side}” is neither buy nor sell"),
            NotRead::Missing(value) => write!(f, "{} is empty", value.words()),
            NotRead::NotANumber(value, text) => write!(f, "{} “{text}” is not a number", value.words()),
            NotRead::NotAboveZero(value) => write!(f, "{} is not above zero", value.words()),
            NotRead::Expiry(text) => write!(f, "Expiry “{text}” could not be read"),
            NotRead::ContractName(name) => write!(f, "Contract “{name}” could not be read"),
            NotRead::MonthlyContract(name) => write!(f, "Contract “{name}” does not say its expiry day"),
            NotRead::Time(text) => write!(f, "Time “{text}” could not be read"),
            NotRead::OtherDay(day) => write!(f, "The trade is of {}", day.strftime("%-d %b %Y")),
        }
    }
}

/// What a line turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadLine {
    Trade(FileTrade),
    /// A trade of another account: a number, not stored (rule 4).
    Other,
    Not(NotRead),
}

/// The cells of a line under the layout it is written in.
struct Cells<'l> {
    layout: &'l Layout,
    cells: Vec<&'l str>,
}

impl<'l> Cells<'l> {
    /// The first layout whose columns the line has; None with the best match when it has too few for all of them.
    fn split(line: &'l str, layouts: &'l [Layout]) -> Result<Self, NotRead> {
        let mut best: Option<(usize, usize)> = None;
        for layout in layouts {
            let cells = split(line, layout.separator);
            let needs = layout.fewest_columns();
            if cells.len() >= needs {
                return Ok(Self { layout, cells });
            }
            if best.is_none_or(|(has, _)| cells.len() > has) {
                best = Some((cells.len(), needs));
            }
        }
        let (has, needs) = best.unwrap_or_default();
        Err(NotRead::TooFewColumns { has, needs })
    }

    fn get(&self, value: Value) -> Option<&'l str> {
        let column = *self.layout.columns.get(&value)?;
        self.cells.get(column).copied()
    }

    fn filled(&self, value: Value) -> Result<&'l str, NotRead> {
        self.get(value).filter(|cell| !cell.is_empty()).ok_or(NotRead::Missing(value))
    }

    fn optional(&self, value: Value) -> Option<String> {
        self.get(value).filter(|cell| !cell.is_empty() && *cell != "0").map(str::to_owned)
    }

    fn above_zero(&self, value: Value) -> Result<Decimal, NotRead> {
        let cell = self.filled(value)?;
        let number: Decimal = cell.replace(',', "").parse().map_err(|_| NotRead::NotANumber(value, cell.to_owned()))?;
        if number > Decimal::ZERO { Ok(number) } else { Err(NotRead::NotAboveZero(value)) }
    }
}

fn split(line: &str, separator: Separator) -> Vec<&str> {
    line.split(separator.sign()).map(|cell| cell.trim().trim_matches('"').trim()).collect()
}

/// Whose trade it is, and which side when the line carries both.
enum Whose {
    Masters(Option<Side>),
    Others,
}

fn whose(cells: &Cells<'_>, master: &AccountCode) -> Result<Whose, NotRead> {
    if cells.layout.has(Value::Account) {
        return match cells.get(Value::Account) {
            Some(cell) if master.is(cell) => Ok(Whose::Masters(None)),
            Some("") | None => Err(NotRead::NoAccount),
            Some(_) => Ok(Whose::Others),
        };
    }
    let (buyer, seller) = (cells.get(Value::Buyer).unwrap_or(""), cells.get(Value::Seller).unwrap_or(""));
    match (master.is(buyer), master.is(seller)) {
        (true, true) => Err(NotRead::BothSides),
        (true, false) => Ok(Whose::Masters(Some(Side::Buy))),
        (false, true) => Ok(Whose::Masters(Some(Side::Sell))),
        (false, false) if buyer.is_empty() && seller.is_empty() => Err(NotRead::NoAccount),
        (false, false) => Ok(Whose::Others),
    }
}

/// Reads one complete line of the file of `day` (rules 4 to 7).
pub fn read_line(
    line: &str,
    segment: Segment,
    layouts: &[Layout],
    master: &AccountCode,
    day: Date,
    listed: &ContractList,
) -> ReadLine {
    let cells = match Cells::split(line, layouts) {
        Ok(cells) => cells,
        Err(reason) => return ReadLine::Not(reason),
    };
    match whose(&cells, master) {
        Ok(Whose::Others) => ReadLine::Other,
        Ok(Whose::Masters(side)) => match trade(&cells, segment, side, day, listed) {
            Ok(trade) => ReadLine::Trade(trade),
            Err(reason) => ReadLine::Not(reason),
        },
        Err(reason) => ReadLine::Not(reason),
    }
}

fn trade(
    cells: &Cells<'_>,
    segment: Segment,
    side: Option<Side>,
    day: Date,
    listed: &ContractList,
) -> Result<FileTrade, NotRead> {
    let at = moment_of(cells, day)?;
    if cells.layout.has(Value::State) {
        let state = cells.get(Value::State).unwrap_or("");
        if state != TRADED {
            return Err(NotRead::State(state.to_owned()));
        }
    }
    let side = match side {
        Some(side) => side,
        None => read_side(cells.filled(Value::Side)?)?,
    };
    let order = match side {
        _ if cells.layout.has(Value::OrderNumber) => Value::OrderNumber,
        Side::Buy => Value::BuyOrderNumber,
        Side::Sell => Value::SellOrderNumber,
    };
    let price = cells.above_zero(Value::Price)?;
    let price = match cells.layout.price_unit {
        PriceUnit::Rupees => price,
        PriceUnit::Paise => price / Decimal::ONE_HUNDRED,
    };
    Ok(FileTrade {
        number: cells.optional(Value::TradeNumber),
        order: cells.optional(order),
        contract: contract(cells, segment, listed)?,
        product: segment.product_of_files(),
        side,
        units: units(cells)?,
        price: price.normalize(),
        at,
    })
}

fn read_side(cell: &str) -> Result<Side, NotRead> {
    match cell.to_ascii_uppercase().as_str() {
        "1" | "B" | "BUY" => Ok(Side::Buy),
        "2" | "S" | "SELL" => Ok(Side::Sell),
        _ => Err(NotRead::Side(cell.to_owned())),
    }
}

fn units(cells: &Cells<'_>) -> Result<i64, NotRead> {
    let units = cells.above_zero(Value::Quantity)?;
    let whole = if units.is_integer() { units.normalize().to_string().parse().ok() } else { None };
    whole.ok_or_else(|| NotRead::NotANumber(Value::Quantity, units.to_string()))
}

/// A line without a date counts as the day of the file, whose name says it.
fn moment_of(cells: &Cells<'_>, day: Date) -> Result<DateTime, NotRead> {
    let text = cells.filled(Value::Time)?;
    let date_text = cells.layout.has(Value::Date).then(|| cells.get(Value::Date).unwrap_or(""));
    let unreadable = || NotRead::Time([date_text.unwrap_or(""), text].join(" ").trim().to_owned());
    let (date, time) = moment::date_and_time(date_text, text).ok_or_else(unreadable)?;
    match date {
        Some(other) if other != day => Err(NotRead::OtherDay(other)),
        _ => Ok(day.to_datetime(time)),
    }
}

fn contract(cells: &Cells<'_>, segment: Segment, listed: &ContractList) -> Result<TradedContract, NotRead> {
    if cells.layout.has(Value::ContractName) {
        let name = cells.filled(Value::ContractName)?;
        return TradedContract::from_name(segment, name).or_else(|problem| match problem {
            // The day's contract list knows the expiry day that the name leaves out.
            BadName::NoExpiryDay => {
                listed.monthly(segment, name).cloned().ok_or_else(|| NotRead::MonthlyContract(name.to_owned()))
            }
            BadName::Unknown => Err(NotRead::ContractName(name.to_owned())),
        });
    }
    let symbol = cells.filled(Value::Symbol)?.to_ascii_uppercase();
    let kind = if segment.is_cash() {
        Kind::Share { series: cells.get(Value::Series).unwrap_or("").to_ascii_uppercase() }
    } else {
        let text = cells.filled(Value::Expiry)?;
        let expiry = moment::date(text).ok_or_else(|| NotRead::Expiry(text.to_owned()))?;
        match OptionType::from_code(cells.get(Value::OptionType).unwrap_or("")) {
            None => Kind::Future { expiry },
            Some(option_type) => {
                let strike = cells.above_zero(Value::Strike)?;
                Kind::Option { expiry, strike: strike.normalize(), option_type }
            }
        }
    };
    Ok(TradedContract { segment, symbol, kind })
}

/// The layout a line is written in and what stands in each of its columns, for the screen that changes columns. None
/// when the line has too few columns.
pub fn sample<'l>(line: &'l str, layouts: &'l [Layout]) -> Option<(&'l Layout, Vec<&'l str>)> {
    Cells::split(line, layouts).ok().map(|cells| (cells.layout, cells.cells))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::master_file::{FileKind, usual_layouts};

    const DAY: Date = date(2026, 12, 28);

    /// A made-up line with these cells filled.
    fn line(separator: char, columns: usize, cells: &[(usize, &str)]) -> String {
        let mut line = vec![""; columns];
        for (column, cell) in cells {
            line[*column] = cell;
        }
        line.join(&separator.to_string())
    }

    fn xts_fo(changed: &[(usize, &str)]) -> String {
        let mut cells = vec![
            (0, "900101"),
            (1, "11"),
            (3, "NIFTY"),
            (4, "29DEC2026"),
            (5, "26000.00"),
            (6, "CE"),
            (13, "2"),
            (14, "130"),
            (15, "84.35"),
            (17, "TESTM1"),
            (21, "28 Dec 2026 10:48:06"),
            (23, "7000412"),
        ];
        cells.extend_from_slice(changed);
        line(',', 27, &cells)
    }

    fn read(kind: FileKind, segment: Segment, line: &str, master: &str) -> ReadLine {
        read_line(
            line,
            segment,
            &usual_layouts(kind, segment),
            &AccountCode::parse(master).unwrap(),
            DAY,
            &ContractList::default(),
        )
    }

    fn read_xts_fo(changed: &[(usize, &str)]) -> ReadLine {
        read(FileKind::Xts, Segment::NseFo, &xts_fo(changed), "TESTM1")
    }

    fn trade(line: ReadLine) -> FileTrade {
        match line {
            ReadLine::Trade(trade) => trade,
            other => panic!("not a trade: {other:?}"),
        }
    }

    fn reason(line: ReadLine) -> String {
        match line {
            ReadLine::Not(reason) => reason.to_string(),
            other => panic!("was read: {other:?}"),
        }
    }

    #[test]
    fn a_trade_of_the_master_in_an_xts_file_is_read() {
        let trade = trade(read_xts_fo(&[]));
        assert_eq!(trade.contract.to_string(), "NIFTY 29 Dec 2026 26000 CE");
        assert_eq!((trade.side, trade.units, trade.price), (Side::Sell, 130, Decimal::new(8435, 2)));
        assert_eq!((trade.number.as_deref(), trade.order.as_deref()), (Some("900101"), Some("7000412")));
        assert_eq!(trade.at.to_string(), "2026-12-28T10:48:06");
    }

    #[test]
    fn a_future_and_a_share_are_read() {
        assert_eq!(trade(read_xts_fo(&[(5, "0"), (6, "XX")])).contract.to_string(), "NIFTY 29 Dec 2026 FUT");
        let cells = [
            (0, "55"),
            (1, "11"),
            (2, "RELIANCE"),
            (3, "EQ"),
            (10, "1"),
            (11, "500"),
            (12, "1482.30"),
            (14, "testm1"),
            (19, "28 Dec 2026 10:15:20"),
        ];
        let share = trade(read(FileKind::Xts, Segment::NseCash, &line(',', 25, &cells), "TESTM1"));
        assert_eq!((share.contract.to_string().as_str(), share.side, share.units), ("RELIANCE", Side::Buy, 500));
        assert_eq!(share.order, None);
    }

    #[test]
    fn a_line_with_both_sides_tells_buy_or_sell_by_the_masters_column() {
        let bse = |changed: &[(usize, &str)]| {
            let mut cells = vec![
                (0, "77"),
                (1, "28 DEC 2026 10:41:52"),
                (2, "11"),
                (7, "SENSEX"),
                (8, "31DEC2026"),
                (9, "85000"),
                (10, "PE"),
                (14, "212.60"),
                (15, "240"),
                (33, "801"),
                (34, "802"),
            ];
            cells.extend_from_slice(changed);
            read(FileKind::Xts, Segment::BseFo, &line(',', 48, &cells), "TESTM1")
        };
        let sold = trade(bse(&[(36, "TESTM1")]));
        assert_eq!((sold.side, sold.order.as_deref()), (Side::Sell, Some("802")));
        let bought = trade(bse(&[(35, "TESTM1")]));
        assert_eq!((bought.side, bought.order.as_deref()), (Side::Buy, Some("801")));
        assert_eq!(bse(&[(35, "ZZ9")]), ReadLine::Other);
        assert_eq!(reason(bse(&[])), "No account code in the line");
        assert_eq!(reason(bse(&[(35, "TESTM1"), (36, "TESTM1")])), "The master is buyer and seller in the same line");
    }

    #[test]
    fn gets_writes_bse_in_two_ways_and_each_line_is_read_in_its_own() {
        let pipe = line(
            '|',
            21,
            &[
                (4, "1134396"),
                (5, "SENSEX26D3185000CE"),
                (6, "B"),
                (7, "360      "),
                (8, "      2.35"),
                (12, "28/12/2026"),
                (13, "09:15:02"),
                (16, "1793763900001000936 "),
                (19, "TM01"),
            ],
        );
        let read_gets = |text: &str| read(FileKind::Gets, Segment::BseFo, text, "TM01");
        let from_pipe = trade(read_gets(&pipe));
        assert_eq!(from_pipe.contract.to_string(), "SENSEX 31 Dec 2026 85000 CE");
        assert_eq!((from_pipe.units, from_pipe.price, from_pipe.number), (360, Decimal::new(235, 2), None));
        assert_eq!(from_pipe.order.as_deref(), Some("1793763900001000936"));
        let monthly = pipe.replace("SENSEX26D3185000CE", "SENSEX26DEC85000CE");
        assert_eq!(reason(read_gets(&monthly)), "Contract “SENSEX26DEC85000CE” does not say its expiry day");
        let comma = line(
            ',',
            46,
            &[
                (0, "78"),
                (1, "28 DEC 2026 09:15:03"),
                (7, "SENSEX"),
                (8, "31DEC2026"),
                (9, "85000"),
                (10, "CE"),
                (14, "2.35"),
                (15, "360"),
                (31, "TM01"),
            ],
        );
        assert_eq!(trade(read_gets(&comma)).contract, from_pipe.contract);
    }

    #[test]
    fn bse_cash_prices_are_in_paise() {
        let cells = [
            (1, "ACE"),
            (2, "12"),
            (3, "15995"),
            (4, "10"),
            (7, "09:20:11"),
            (8, "2026/12/28"),
            (9, "TM01"),
            (10, "S"),
        ];
        let share = trade(read(FileKind::Gets, Segment::BseCash, &line('|', 14, &cells), "TM01"));
        assert_eq!((share.price, share.side), (Decimal::new(15995, 2), Side::Sell));
    }

    #[test]
    fn rule_4_only_the_masters_account_code_counts() {
        assert_eq!(read_xts_fo(&[(17, "TESTM11")]), ReadLine::Other);
        assert_eq!(read_xts_fo(&[(17, "ZZ9"), (14, "6S")]), ReadLine::Other, "another account's bad line is no matter");
        assert_eq!(reason(read_xts_fo(&[(17, "")])), "No account code in the line");
    }

    #[test]
    fn rule_5_only_normal_trades_count() {
        assert_eq!(reason(read_xts_fo(&[(1, "7")])), "Not a normal trade (state 7)");
    }

    #[test]
    fn rule_6_a_line_that_cannot_be_read_says_why() {
        for (changed, why) in [
            ((14, "6S"), "Quantity “6S” is not a number"),
            ((14, "0"), "Quantity is not above zero"),
            ((14, "65.5"), "Quantity “65.5” is not a number"),
            ((14, ""), "Quantity is empty"),
            ((4, "29DEC"), "Expiry “29DEC” could not be read"),
            ((13, "3"), "Side “3” is neither buy nor sell"),
            ((15, "x"), "Price “x” is not a number"),
            ((5, "0"), "Strike price is not above zero"),
            ((3, ""), "Symbol is empty"),
            ((21, "10-48"), "Time “10-48” could not be read"),
        ] {
            assert_eq!(reason(read_xts_fo(&[changed])), why);
        }
        let short = read(FileKind::Xts, Segment::NseFo, "1,2,3", "TESTM1");
        assert_eq!(reason(short), "The line has 3 columns, 24 are needed");
    }

    #[test]
    fn rule_7_a_line_of_another_day_is_reported() {
        assert_eq!(reason(read_xts_fo(&[(21, "28 Dec 2025 10:48:06")])), "The trade is of 28 Dec 2025");
        assert!(NotRead::OtherDay(DAY).stands_for_many(), "last year's GETS file gives one entry, not hundreds");
        assert!(!NotRead::NotAboveZero(Value::Quantity).stands_for_many());
    }

    #[test]
    fn an_account_code_is_checked() {
        assert_eq!(AccountCode::parse(" testm1 ").unwrap().as_str(), "TESTM1");
        for text in ["", "TEST M1", "TESTM1,", &"A".repeat(31)] {
            assert_eq!(AccountCode::parse(text), Err(BadAccountCode), "{text}");
        }
    }
}
