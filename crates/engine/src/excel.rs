//! What every Excel file of the app has in common. A text is always written as a text, so Excel never works it out as a
//! formula, whatever a name begins with.

pub(crate) mod sheets;

use std::io;
use std::path::{Path, PathBuf};

use domain::ist::ist;
use jiff::Timestamp;
use jiff::civil::DateTime;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use rust_xlsxwriter::{ExcelDateTime, Format, FormatAlign, FormatBorder, Workbook, Worksheet, XlsxError};
use uuid::Uuid;

use crate::platform::{disk, folders};
use crate::problem::Problem;

/// Lines of one sheet, without the lines above the table: Excel shows no more than 1,048,576.
pub(crate) const LINES_MAX: i64 = 1_048_570;
/// Excel refuses a cell with more than 32,767 letters.
const LETTERS_MAX: usize = 32_000;
/// The line of the head of a table; the first line says what the sheet is.
const HEAD_ROW: u32 = 2;

/// The head of a table.
pub(crate) fn head() -> Format {
    Format::new()
        .set_bold()
        .set_background_color("E7EBF0")
        .set_border_bottom(FormatBorder::Thin)
        .set_align(FormatAlign::VerticalCenter)
}

/// A cell of a table. Numbers and times stay what they are, so Excel can count and sort them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cell {
    Empty,
    Text(String),
    Number(i64),
    /// With its sign: + bought, - sold.
    Units(i64),
    Price(Decimal),
    /// Rupees, with its sign.
    Money(Decimal),
    /// Shown in Indian time.
    At(Timestamp),
}

impl Cell {
    pub fn text(words: impl AsRef<str>) -> Self {
        Cell::Text(words.as_ref().to_owned())
    }

    /// An empty cell for what is not there.
    pub fn or_empty<T>(value: Option<T>, cell: impl FnOnce(T) -> Self) -> Self {
        value.map_or(Cell::Empty, cell)
    }
}

/// The head of a column and its width in letters.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Column(pub &'static str, pub f64);

struct Formats {
    units: Format,
    number: Format,
    price: Format,
    money: Format,
    at: Format,
}

impl Formats {
    fn new() -> Self {
        let of = |format: &str| Format::new().set_num_format(format);
        Self {
            units: of("+#,##0;-#,##0;0"),
            number: of("#,##0"),
            price: of("#,##0.00##"),
            money: of("+#,##0.00;-#,##0.00;0.00"),
            at: of("dd mmm yyyy hh:mm:ss"),
        }
    }
}

/// One sheet that is written line by line. The lines go to a file of the system while they are written, so that a long
/// period does not fill the memory.
pub(crate) struct Table<'b> {
    sheet: &'b mut Worksheet,
    formats: Formats,
    row: u32,
    columns: u16,
}

impl<'b> Table<'b> {
    /// `about` stands above the table, such as "TEST, orders of 28 Dec 2026".
    pub fn new(book: &'b mut Workbook, name: &str, about: &str, columns: &[Column]) -> Result<Self, XlsxError> {
        let sheet = book.add_worksheet_with_low_memory()?;
        sheet.set_name(name)?;
        for (at, Column(_, width)) in (0_u16..).zip(columns) {
            sheet.set_column_width(at, *width)?;
        }
        sheet.set_landscape().set_freeze_panes(HEAD_ROW + 1, 0)?;
        sheet.write_string_with_format(0, 0, about, &Format::new().set_bold())?;
        let format = head();
        for (at, Column(words, _)) in (0_u16..).zip(columns) {
            sheet.write_string_with_format(HEAD_ROW, at, *words, &format)?;
        }
        let columns = u16::try_from(columns.len()).unwrap_or(u16::MAX);
        Ok(Self { sheet, formats: Formats::new(), row: HEAD_ROW, columns })
    }

    pub fn line(&mut self, cells: impl IntoIterator<Item = Cell>) -> Result<(), XlsxError> {
        self.row += 1;
        for (at, cell) in (0_u16..).zip(cells) {
            self.cell(at, cell)?;
        }
        Ok(())
    }

    fn cell(&mut self, at: u16, cell: Cell) -> Result<(), XlsxError> {
        let (sheet, row, formats) = (&mut *self.sheet, self.row, &self.formats);
        match cell {
            Cell::Empty => sheet,
            Cell::Text(words) => sheet.write_string(row, at, shortened(words))?,
            Cell::Number(number) => sheet.write_number_with_format(row, at, whole(number), &formats.number)?,
            Cell::Units(units) => sheet.write_number_with_format(row, at, whole(units), &formats.units)?,
            Cell::Price(price) => sheet.write_number_with_format(row, at, decimal(price), &formats.price)?,
            Cell::Money(money) => sheet.write_number_with_format(row, at, decimal(money), &formats.money)?,
            Cell::At(moment) => {
                let moment = date_time(moment.to_zoned_datetime(ist()).datetime())?;
                sheet.write_datetime_with_format(row, at, &moment, &formats.at)?
            }
        };
        Ok(())
    }

    /// The buttons that sort and filter, once every line is there.
    pub fn end(self) -> Result<(), XlsxError> {
        self.sheet.autofilter(HEAD_ROW, 0, self.row, self.columns.saturating_sub(1))?;
        Ok(())
    }

    /// As [`Table::end`], with a line of sums below it that is never sorted or filtered away.
    pub fn end_with(mut self, sums: impl IntoIterator<Item = Cell>) -> Result<(), XlsxError> {
        let last = self.row;
        // An empty line between them, or Excel takes the sums for a line of the table.
        self.row += 1;
        self.line(sums)?;
        self.sheet.autofilter(HEAD_ROW, 0, last, self.columns.saturating_sub(1))?;
        Ok(())
    }
}

#[expect(clippy::cast_precision_loss, reason = "an Excel number has 15 digits, far more than units or lines have")]
fn whole(number: i64) -> f64 {
    number as f64
}

/// Excel knows no exact decimals. 15 digits are enough for every price and sum here.
fn decimal(number: Decimal) -> f64 {
    number.to_f64().unwrap_or_default()
}

fn date_time(at: DateTime) -> Result<ExcelDateTime, XlsxError> {
    let year = u16::try_from(at.year()).unwrap_or_default();
    let (month, day) = (at.month().unsigned_abs(), at.day().unsigned_abs());
    let (hour, minute, second) = (at.hour().unsigned_abs(), at.minute().unsigned_abs(), at.second().unsigned_abs());
    let milli = at.millisecond().unsigned_abs();
    ExcelDateTime::from_ymd(year, month, day)?.and_hms_milli(hour.into(), minute, second, milli)
}

fn shortened(words: String) -> String {
    if words.chars().count() <= LETTERS_MAX { words } else { words.chars().take(LETTERS_MAX).chain(['…']).collect() }
}

fn not_written(words: String) -> Problem {
    Problem::new(422, "excel.not_written", words, Uuid::new_v4())
}

/// Writes a finished file; its folder is made when it is missing. A folder on a PC that is off ends the try.
pub(crate) async fn put(bytes: Vec<u8>, path: PathBuf) -> io::Result<()> {
    let put = move || {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        disk::put(&bytes, &path)
    };
    folders::work(folders::ANSWER_TIME, put).await
}

/// Puts the finished workbook together. Away from the threads that mirror, because a long period takes seconds.
pub(crate) async fn bytes(made: Result<Workbook, XlsxError>) -> Result<Vec<u8>, Problem> {
    let not_made = |e: &dyn std::fmt::Display| {
        tracing::error!(event = "excel.not_made", error = %e, "An Excel file could not be made");
        not_written("The Excel file could not be made. The app log says why.".into())
    };
    let mut book = made.map_err(|e| not_made(&e))?;
    let bytes = tokio::task::spawn_blocking(move || book.save_to_buffer()).await.map_err(|e| not_made(&e))?;
    bytes.map_err(|e| not_made(&e))
}

/// Writes the file of [`bytes`] where a person chose.
pub(crate) async fn write(bytes: Vec<u8>, path: &Path) -> Result<(), Problem> {
    let to = path.to_owned();
    let written = tokio::task::spawn_blocking(move || disk::put(&bytes, &to)).await.map_err(io::Error::other);
    written.and_then(|written| written).map_err(|e| {
        tracing::warn!(event = "excel.not_written", error = %e, "An Excel file could not be written");
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        not_written(if path.exists() && e.kind() != io::ErrorKind::StorageFull {
            format!("{name} could not be written. If it is open in Excel, close it there and try again.")
        } else {
            format!("{name} could not be written: {e}.")
        })
    })
}
