//! The client list as an Excel file: its columns, written and read back (part 9, rules 9 and 10). What the cells mean is
//! checked in [`super::list`].

use std::collections::BTreeMap;
use std::io::{self, BufReader, Cursor, Read};

use calamine::{Data, Reader, Xlsx};
use domain::accounts::Account;
use domain::mirroring::{Product, Rounding, Segment, Size};
use rust_decimal::Decimal;
use rust_xlsxwriter::{DataValidation, Format, Workbook, Worksheet, XlsxError};
use zip::ZipArchive;

use super::state::SavedClient;
use crate::excel;

const SHEET: &str = "Clients";
/// The choice lists and the text format of the codes reach this far below the head.
const PREPARED_ROWS: u32 = 1000;
/// More rows than this are no client list.
const ROWS_MAX: usize = 5000;
/// A list of that many rows unpacks to a few MB. A small file can unpack to far more than the memory of the PC.
const UNPACKED_MAX: u64 = 100_000_000;
const PRODUCTS_BETWEEN: &str = " + ";

/// A column of the file, in the order of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Column {
    Name,
    Code,
    Pro,
    LogIn,
    Master,
    SizeIs,
    Size,
    Rounding,
    OneLot,
    Segment(Segment),
    Products,
    TradeAs,
    LargestPosition,
    LargestOrder,
    LowFunds,
    Mirror,
}

impl Column {
    pub const ALL: [Column; 19] = [
        Column::Name,
        Column::Code,
        Column::Pro,
        Column::LogIn,
        Column::Master,
        Column::SizeIs,
        Column::Size,
        Column::Rounding,
        Column::OneLot,
        Column::Segment(Segment::NseFo),
        Column::Segment(Segment::BseFo),
        Column::Segment(Segment::NseCash),
        Column::Segment(Segment::BseCash),
        Column::Products,
        Column::TradeAs,
        Column::LargestPosition,
        Column::LargestOrder,
        Column::LowFunds,
        Column::Mirror,
    ];

    pub const fn head(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Code => "Code",
            Column::Pro => "PRO",
            Column::LogIn => "Log in",
            Column::Master => "Master",
            Column::SizeIs => "Size is",
            Column::Size => "Size",
            Column::Rounding => "Rounding",
            Column::OneLot => "One lot at least",
            Column::Segment(segment) => segment.words(),
            Column::Products => "Products",
            Column::TradeAs => "Trade as",
            Column::LargestPosition => "Largest position",
            Column::LargestOrder => "Largest order",
            Column::LowFunds => "Low funds",
            Column::Mirror => "Mirror",
        }
    }

    /// The line of the second sheet.
    const fn about(self) -> &'static str {
        match self {
            Column::Name => "The name of the client, as the app shows it.",
            Column::Code => {
                "The client code at the broker. It says which client the row is: a code that the app knows changes that \
                 client, another one adds a client."
            }
            Column::Pro => {
                "yes for the dealer’s own account, which has no code. Then the log in says which client the row is."
            }
            Column::LogIn => "The name of the XTS log in that the client trades through, as on the page Accounts.",
            Column::Master => {
                "The name of the master that the client follows. Empty: none yet, so nothing is mirrored."
            }
            Column::SizeIs => "times: a multiple of the master. lots: a fixed number of lots for each master order.",
            Column::Size => "With times 0.25 to 5, at most two decimals. With lots a whole number from 1.",
            Column::Rounding => "down, or nearest for the nearest whole lot.",
            Column::OneLot => "yes: at least one lot, also when the size gives less than one.",
            Column::Segment(_) => "yes: trades of this segment are mirrored for the client.",
            Column::Products => {
                "Which of the master’s products are mirrored: NRML, MIS, CNC, with a plus sign or a comma between them."
            }
            Column::TradeAs => "same: the client trades the master’s product. Or NRML, MIS or CNC for every trade.",
            Column::LargestPosition => "The most units that the client holds of one contract. Empty: no limit.",
            Column::LargestOrder => "The most units of one order. Empty: no limit.",
            Column::LowFunds => "Below this amount in rupees the funds are marked Low. 0 never warns.",
            Column::Mirror => {
                "Only shown. A file never switches a client on or off: that is done on the page Accounts."
            }
        }
    }

    /// Excel cuts such a list at every comma, so no choice may hold one.
    const fn choices(self) -> &'static [&'static str] {
        match self {
            Column::Pro | Column::OneLot | Column::Segment(_) => &["yes", "no"],
            Column::SizeIs => &["times", "lots"],
            Column::Rounding => &["down", "nearest"],
            Column::Products => &["NRML + MIS + CNC", "NRML + MIS", "NRML", "MIS", "CNC"],
            Column::TradeAs => &["same", "NRML", "MIS", "CNC"],
            _ => &[],
        }
    }

    const fn width(self) -> f64 {
        match self {
            Column::Name => 26.0,
            Column::LogIn | Column::Master | Column::Products => 18.0,
            Column::OneLot | Column::LargestPosition | Column::LargestOrder => 15.0,
            Column::Code | Column::LowFunds => 13.0,
            _ => 10.0,
        }
    }
}

pub(super) const fn yes_no(is_yes: bool) -> &'static str {
    if is_yes { "yes" } else { "no" }
}

pub(super) fn products_words(client: &SavedClient, between: &str) -> String {
    client.settings.products.iter().map(|product| product.words()).collect::<Vec<_>>().join(between)
}

/// A client with the names that stand for its numbers.
pub(super) struct Named<'a> {
    pub client: &'a SavedClient,
    pub log_in: &'a str,
    pub master: &'a str,
}

/// The file with these clients; none gives an empty list to fill in.
pub(super) fn made(clients: &[Named<'_>]) -> Result<Workbook, XlsxError> {
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    sheet.set_name(SHEET)?;
    let text = Format::new().set_num_format("@");
    let (units, rupees) = (Format::new().set_num_format("#,##0"), Format::new().set_num_format("#,##0.00"));
    for (at, column) in (0_u16..).zip(Column::ALL) {
        sheet.write_string_with_format(0, at, column.head(), &excel::head())?;
        sheet.set_column_width(at, column.width())?;
        if column == Column::Code {
            // A code typed as 00123 keeps its zeros.
            sheet.set_column_format(at, &text)?;
        }
        if !column.choices().is_empty() {
            let mut choice = DataValidation::new().allow_list_strings(column.choices())?;
            if column == Column::Products {
                // Any other set of them may be typed too.
                choice = choice.show_error_message(false);
            }
            sheet.add_data_validation(1, at, PREPARED_ROWS, at, &choice)?;
        }
    }
    sheet.set_freeze_panes(1, 1)?;
    for (row, named) in (1_u32..).zip(clients) {
        for (at, column) in (0_u16..).zip(Column::ALL) {
            let settings = &named.client.settings;
            match column {
                Column::Size => match settings.size {
                    Size::Multiple(multiple) => sheet.write(row, at, multiple.value())?,
                    Size::FixedLots(lots) => sheet.write(row, at, lots)?,
                },
                Column::LargestPosition => write_units(sheet, row, at, settings.largest_position, &units)?,
                Column::LargestOrder => write_units(sheet, row, at, settings.largest_order, &units)?,
                Column::LowFunds => sheet.write_with_format(row, at, named.client.low_funds, &rupees)?,
                Column::Code => sheet.write_string_with_format(row, at, words(named, column), &text)?,
                _ => sheet.write_string(row, at, words(named, column))?,
            };
        }
    }
    explain(book.add_worksheet())?;
    Ok(book)
}

fn write_units<'a>(
    sheet: &'a mut Worksheet,
    row: u32,
    at: u16,
    units: Option<i64>,
    format: &Format,
) -> Result<&'a mut Worksheet, XlsxError> {
    match units {
        Some(units) => sheet.write_with_format(row, at, units, format),
        None => Ok(sheet),
    }
}

/// The cells that hold words.
fn words(named: &Named<'_>, column: Column) -> String {
    let settings = &named.client.settings;
    let words = match column {
        Column::Name => &named.client.name,
        Column::Code => named.client.account.code().unwrap_or_default(),
        Column::Pro => yes_no(named.client.account == Account::Pro),
        Column::LogIn => named.log_in,
        Column::Master => named.master,
        Column::SizeIs => match settings.size {
            Size::Multiple(_) => "times",
            Size::FixedLots(_) => "lots",
        },
        Column::Rounding => match settings.rounding {
            Rounding::Down => "down",
            Rounding::Nearest => "nearest",
        },
        Column::OneLot => yes_no(settings.at_least_one_lot),
        Column::Segment(segment) => yes_no(settings.segments.contains(&segment)),
        Column::Products => return products_words(named.client, PRODUCTS_BETWEEN),
        Column::TradeAs => settings.other_product.map_or("same", Product::words),
        Column::Mirror => {
            if settings.is_on {
                "on"
            } else {
                "off"
            }
        }
        Column::Size | Column::LargestPosition | Column::LargestOrder | Column::LowFunds => "",
    };
    words.to_owned()
}

fn explain(sheet: &mut Worksheet) -> Result<(), XlsxError> {
    sheet.set_name("What the columns mean")?;
    sheet.set_column_width(0, 18)?;
    sheet.set_column_width(1, 110)?;
    sheet.write_string_with_format(0, 0, "Column", &excel::head())?;
    sheet.write_string_with_format(0, 1, "What to write", &excel::head())?;
    let wrapped = Format::new().set_text_wrap();
    for (row, column) in (1_u32..).zip(Column::ALL) {
        sheet.write_string(row, 0, column.head())?;
        sheet.write_string_with_format(row, 1, column.about(), &wrapped)?;
    }
    let after = u32::try_from(Column::ALL.len()).unwrap_or_default() + 2;
    for (row, line) in (after..).zip([
        "Load the file on the page Accounts, “Load list”. The app first shows what each row would do; nothing is saved before.",
        "A client that is not in the file stays as it is. A file never deletes a client.",
        "A new client starts switched off. Keys never stand in this file.",
    ]) {
        sheet.write_string(row, 0, line)?;
    }
    sheet.set_freeze_panes(1, 0)?;
    Ok(())
}

/// A row of the file as its cells read; empty cells are left out.
#[derive(Debug, Clone)]
pub(super) struct ReadRow {
    /// As Excel counts it.
    pub number: u32,
    cells: BTreeMap<Column, Result<String, &'static str>>,
}

impl ReadRow {
    /// The text of a cell; `Err` when it holds something that is no text or number.
    pub fn text(&self, column: Column) -> Result<&str, &'static str> {
        match self.cells.get(&column) {
            Some(Ok(text)) => Ok(text),
            Some(Err(words)) => Err(words),
            None => Ok(""),
        }
    }
}

#[derive(Debug)]
pub(super) struct ReadList {
    letters: BTreeMap<Column, String>,
    pub rows: Vec<ReadRow>,
}

impl ReadList {
    /// Such as "F6".
    pub fn cell(&self, column: Column, row: u32) -> String {
        format!("{}{row}", self.letters.get(&column).map_or("", String::as_str))
    }
}

/// Reads the file, or says why it is no client list. Cell by cell: a single stray value far below or beside the list
/// would make a table of the whole sheet too large for the memory.
pub(super) fn read(bytes: Vec<u8>) -> Result<ReadList, String> {
    if unpacked_is_too_large(&bytes)? {
        return Err("This file is too large for a client list. Is it the right one?".into());
    }
    let mut book: Xlsx<_> = Xlsx::new(BufReader::new(Cursor::new(bytes))).map_err(not_excel)?;
    let names = book.sheet_names();
    let name = names.iter().find(|name| name.eq_ignore_ascii_case(SHEET)).or(names.first()).cloned();
    let mut cells = book.worksheet_cells_reader(&name.unwrap_or_default()).map_err(not_excel)?;
    let (mut head_row, mut heads, mut places) = (None, BTreeMap::new(), None);
    let mut rows: BTreeMap<u32, BTreeMap<Column, Result<String, &'static str>>> = BTreeMap::new();
    while let Some(cell) = cells.next_cell_with_formula().map_err(not_excel)? {
        let (row, place) = cell.pos;
        let text = text(&cell.value.into(), cell.formula.is_some());
        if matches!(&text, Ok(text) if text.is_empty()) {
            continue;
        }
        if *head_row.get_or_insert(row) == row {
            heads.extend(text.map(|text| (place, text)));
            continue;
        }
        let places = match &places {
            Some(places) => places,
            None => places.insert(places_of(&heads)?),
        };
        if let Some(column) = places.get(&place) {
            rows.entry(row).or_default().insert(*column, text);
        }
        if rows.len() > ROWS_MAX {
            return Err(format!("This list has more than {ROWS_MAX} rows. Is it the right file?"));
        }
    }
    let places = places.map_or_else(|| places_of(&heads), Ok)?;
    if rows.is_empty() {
        return Err("There is no client in this file.".into());
    }
    let letters = places.into_iter().map(|(place, column)| (column, letters_of(place)));
    let rows = rows.into_iter().map(|(row, cells)| ReadRow { number: row + 1, cells });
    Ok(ReadList { letters: letters.collect(), rows: rows.collect() })
}

fn not_excel<E>(_: E) -> String {
    "This is no Excel file (.xlsx) that the app can read. Save it in Excel as .xlsx.".to_owned()
}

/// Counted while unpacking: what the file says about its own size can be wrong.
fn unpacked_is_too_large(bytes: &[u8]) -> Result<bool, String> {
    let mut parts = ZipArchive::new(Cursor::new(bytes)).map_err(not_excel)?;
    let mut left = UNPACKED_MAX;
    for at in 0..parts.len() {
        let part = parts.by_index(at).map_err(not_excel)?;
        let size = io::copy(&mut part.take(left + 1), &mut io::sink()).map_err(not_excel)?;
        if size > left {
            return Ok(true);
        }
        left -= size;
    }
    Ok(false)
}

/// Where the columns stand. The column Mirror is only shown, so nobody misses it and nothing is read from it.
fn places_of(heads: &BTreeMap<u32, String>) -> Result<BTreeMap<u32, Column>, String> {
    let mut places = BTreeMap::new();
    for column in Column::ALL.into_iter().filter(|column| *column != Column::Mirror) {
        let Some((place, _)) = heads.iter().find(|(_, text)| text.eq_ignore_ascii_case(column.head())) else {
            let words = "Use a list that this app saved, or its empty list, and keep the first line as it is.";
            return Err(format!("The column “{}” is missing on the sheet “{SHEET}”. {words}", column.head()));
        };
        places.insert(*place, column);
    }
    Ok(places)
}

/// The text of a cell as a person reads it; a number without the zeros that only Excel adds.
fn text(cell: &Data, is_formula: bool) -> Result<String, &'static str> {
    let text = match cell {
        Data::Empty => String::new(),
        Data::String(text) | Data::DateTimeIso(text) | Data::DurationIso(text) => text.trim().to_owned(),
        Data::Int(number) => number.to_string(),
        Data::Float(number) => {
            Decimal::try_from(*number).map_or_else(|_| number.to_string(), |number| number.normalize().to_string())
        }
        Data::Bool(is_yes) => yes_no(*is_yes).to_owned(),
        Data::DateTime(_) => return Err("There is a date here."),
        Data::Error(_) => return Err("Excel shows an error here."),
    };
    if text.is_empty() && is_formula {
        // An empty limit means no limit, so a missing result must never pass as an empty cell.
        return Err("This formula has no result yet. Open the file in Excel, save it, and choose it again.");
    }
    Ok(text)
}

/// 0 is A, 26 is AA.
fn letters_of(mut column: u32) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push(char::from(b'A' + u8::try_from(column % 26).unwrap_or_default()));
        if column < 26 {
            return letters.iter().rev().collect();
        }
        column = column / 26 - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_is_named_as_excel_names_it() {
        assert_eq!([0, 5, 25, 26, 27, 52].map(letters_of), ["A", "F", "Z", "AA", "AB", "BA"]);
    }

    #[test]
    fn a_number_reads_as_a_person_wrote_it() {
        assert_eq!(text(&Data::Float(1.5), false), Ok("1.5".into()));
        assert_eq!(text(&Data::Float(10_000.0), false), Ok("10000".into()));
        assert_eq!(text(&Data::Float(0.25), false), Ok("0.25".into()));
        assert_eq!(text(&Data::Bool(true), false), Ok("yes".into()));
        assert_eq!(text(&Data::String("  TC0101 ".into()), false), Ok("TC0101".into()));
    }

    #[test]
    fn an_empty_list_can_be_read_back_but_holds_nobody() {
        let bytes = made(&[]).unwrap().save_to_buffer().unwrap();
        assert_eq!(read(bytes).unwrap_err(), "There is no client in this file.");
        assert!(read(b"no Excel file".to_vec()).unwrap_err().starts_with("This is no Excel file"));
    }

    #[test]
    fn every_choice_reaches_excel_whole() {
        for column in Column::ALL {
            let with_comma = column.choices().iter().find(|choice| choice.contains(','));
            assert_eq!(with_comma, None, "{}", column.head());
        }
    }

    /// The heads, then what the test writes.
    fn with_heads(write: impl FnOnce(&mut Worksheet)) -> Vec<u8> {
        let mut book = Workbook::new();
        let sheet = book.add_worksheet();
        sheet.set_name(SHEET).unwrap();
        for (at, column) in (0_u16..).zip(Column::ALL) {
            sheet.write_string(0, at, column.head()).unwrap();
        }
        write(sheet);
        book.save_to_buffer().unwrap()
    }

    #[test]
    fn a_stray_value_far_away_costs_no_memory_and_is_left_out() {
        let bytes = with_heads(|sheet| {
            sheet.write_string(4, 0, "Kiran Rao").unwrap();
            sheet.write_string(1_048_575, 16_383, "stray").unwrap();
        });
        let list = read(bytes).unwrap();
        assert_eq!(list.rows.iter().map(|row| row.number).collect::<Vec<_>>(), [5]);
        assert_eq!((list.rows[0].text(Column::Name), list.cell(Column::Name, 5)), (Ok("Kiran Rao"), "A5".into()));
    }

    #[test]
    fn a_list_with_too_many_rows_is_refused() {
        let bytes = with_heads(|sheet| {
            for row in 1..=5001 {
                sheet.write_string(row, 0, "Kiran Rao").unwrap();
            }
        });
        assert_eq!(read(bytes).unwrap_err(), "This list has more than 5000 rows. Is it the right file?");
    }

    #[test]
    fn a_small_file_that_unpacks_to_very_much_is_refused() {
        let mut parts = zip::ZipWriter::new(Cursor::new(Vec::new()));
        parts.start_file("xl/sharedStrings.xml", zip::write::SimpleFileOptions::default()).unwrap();
        io::copy(&mut io::repeat(b' ').take(UNPACKED_MAX + 1), &mut parts).unwrap();
        let bytes = parts.finish().unwrap().into_inner();
        assert!(bytes.len() < 1_000_000);
        assert_eq!(read(bytes).unwrap_err(), "This file is too large for a client list. Is it the right one?");
    }

    #[test]
    fn a_formula_without_a_result_is_never_an_empty_cell() {
        let words = "This formula has no result yet. Open the file in Excel, save it, and choose it again.";
        assert_eq!(text(&Data::Empty, true), Err(words));
        assert_eq!(text(&Data::String(String::new()), true), Err(words));
        assert_eq!(text(&Data::Float(3900.0), true), Ok("3900".into()));
        assert_eq!(text(&Data::Empty, false), Ok(String::new()));
        let limit = Column::ALL.iter().position(|column| *column == Column::LargestPosition).unwrap();
        let limit = u16::try_from(limit).unwrap();
        let bytes = with_heads(|sheet| {
            sheet.write_formula(1, limit, rust_xlsxwriter::Formula::new("=1950*2").set_result(" ")).unwrap();
        });
        assert_eq!(read(bytes).unwrap().rows[0].text(Column::LargestPosition), Err(words));
    }

    #[test]
    fn a_missing_column_is_named() {
        let mut book = Workbook::new();
        let sheet = book.add_worksheet();
        sheet.set_name(SHEET).unwrap();
        for (at, column) in (0_u16..).zip(Column::ALL).filter(|(_, column)| *column != Column::Size) {
            sheet.write_string(0, at, column.head()).unwrap();
        }
        let words = read(book.save_to_buffer().unwrap()).unwrap_err();
        assert!(words.starts_with("The column “Size” is missing on the sheet “Clients”."), "{words}");
    }
}
