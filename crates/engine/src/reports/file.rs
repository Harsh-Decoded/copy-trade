//! The Excel file of a report (rule 21): a sheet for each part of the page, and every order of the day.

use std::path::{Path, PathBuf};

use domain::ist::ist;
use jiff::civil::Date;
use rust_xlsxwriter::{Workbook, XlsxError};

use super::content::{Content, Missed};
use super::{Report, content, is_of_whole_day};
use crate::excel::sheets::{order_line, orders_table};
use crate::excel::{Cell, Column, Table};
use crate::mirroring::records::OrderRecord;
use crate::platform::config::Mode;

/// Such as "2026-12-28 report TEST.xlsx". [`crate::daily::old_files`] knows the app's own reports by this name.
pub(crate) fn name(day: Date, mode: Mode) -> String {
    format!("{day} report {}.xlsx", mode.words())
}

pub(crate) fn path(folder: &Path, report: &Report) -> PathBuf {
    folder.join(name(report.day, report.mode))
}

/// The first line of every sheet (rule 15): the mode, the day, and when and by whom it was made.
fn about(report: &Report) -> String {
    let at = report.made_at.to_zoned_datetime(ist());
    let by = report.made_by.as_ref().map_or_else(|| "by itself".to_owned(), |name| format!("by {name}"));
    let on = if at.date() == report.day { String::new() } else { at.strftime(" on %d %b %Y").to_string() };
    let mut words = format!(
        "{}, {}. Made {by}{on} at {} IST.",
        report.mode.words(),
        report.day.strftime("%A %-d %B %Y"),
        at.strftime("%H:%M:%S")
    );
    if !is_of_whole_day(report.day, report.made_at) {
        words.push_str(" The day was not over.");
    }
    if report.is_late {
        words.push_str(" Made later than its time.");
    }
    words
}

pub(crate) fn book(report: &Report, orders: Vec<OrderRecord>) -> Result<Workbook, XlsxError> {
    let mut book = Workbook::new();
    let about = about(report);
    let content = &report.content;
    result(&mut book, &about, content)?;
    still_open(&mut book, &about, content)?;
    problems(&mut book, &about, content)?;
    not_mirrored(&mut book, &about, content)?;
    let mut table = orders_table(&mut book, &about)?;
    for order in orders {
        table.line(order_line(order))?;
    }
    table.end()?;
    Ok(book)
}

/// What a reader has to know about the open results; empty when there is nothing.
fn about_prices(content: &Content) -> String {
    let mut words = String::new();
    let has_open = !content.open.is_empty() || content.closed_by_broker > 0;
    if has_open && !content.has_live_prices {
        words.push_str(" The prices are the last ones that the app saw.");
    }
    if content.closed_by_broker > 0 {
        words.push_str(
            " Intraday positions count at the last price; Still open leaves them out, because the broker closes them.",
        );
    }
    words
}

fn result(book: &mut Workbook, about: &str, content: &Content) -> Result<(), XlsxError> {
    const NOT_COMPLETE: &str = "A price is missing: the open result is not complete";
    let columns = [
        Column("Client", 24.0),
        Column("Account", 18.0),
        Column("Master", 20.0),
        Column("Orders", 9.0),
        Column("Filled", 9.0),
        Column("Not filled", 11.0),
        Column("Booked (Rs)", 16.0),
        Column("Open (Rs)", 16.0),
        Column("Total (Rs)", 16.0),
        Column("Note", 34.0),
    ];
    let about = format!("{about} Before brokerage and taxes.{}", about_prices(content));
    let mut table = Table::new(book, "Result", &about, &columns)?;
    let note = |is_complete: bool| if is_complete { Cell::Empty } else { Cell::text(NOT_COMPLETE) };
    for client in &content.clients {
        table.line([
            Cell::text(&client.name),
            Cell::text(&client.account),
            Cell::text(client.masters.join(", ")),
            Cell::Number(client.orders),
            Cell::Number(client.filled),
            Cell::Number(client.orders - client.filled),
            Cell::Money(client.money.booked),
            Cell::Money(client.money.open),
            Cell::Money(client.money.total),
            note(client.is_complete),
        ])?;
    }
    // Below the lines that Excel sorts and filters, so the sum stays the last line.
    table.end_with([
        Cell::text("All clients"),
        Cell::Empty,
        Cell::Empty,
        Cell::Number(content.counts.orders),
        Cell::Number(content.counts.filled),
        Cell::Number(content.counts.orders - content.counts.filled),
        Cell::Money(content.total.booked),
        Cell::Money(content.total.open),
        Cell::Money(content.total.total),
        note(content.clients.iter().all(|client| client.is_complete)),
    ])
}

fn still_open(book: &mut Workbook, about: &str, content: &Content) -> Result<(), XlsxError> {
    let columns = [
        Column("Client", 24.0),
        Column("Master", 20.0),
        Column("Contract", 32.0),
        Column("Segment", 12.0),
        Column("Product", 9.0),
        Column("Has", 11.0),
        Column("Should have", 13.0),
        Column("Missing", 11.0),
        Column("Price", 12.0),
        Column("Open (Rs)", 16.0),
        Column("Why different", 60.0),
    ];
    let about = format!("{about} Units: + bought, - sold.{}", about_prices(content));
    let mut table = Table::new(book, "Still open", &about, &columns)?;
    for one in &content.open {
        table.line([
            Cell::text(&one.client),
            Cell::text(&one.master),
            Cell::text(&one.contract),
            Cell::text(&one.segment),
            Cell::text(&one.product),
            Cell::Units(one.has),
            Cell::Units(one.should_have),
            Cell::Units(one.should_have - one.has),
            one.price.map_or_else(|| Cell::text("no price"), Cell::Price),
            Cell::or_empty(one.open, Cell::Money),
            Cell::or_empty(one.why.as_ref(), Cell::text),
        ])?;
    }
    table.end()
}

fn problems(book: &mut Workbook, about: &str, content: &Content) -> Result<(), XlsxError> {
    let columns = [
        Column("Time (IST)", 21.0),
        Column("Weight", 9.0),
        Column("What", 60.0),
        Column("Details", 70.0),
        Column("Dealt with", 24.0),
        Column("When (IST)", 21.0),
    ];
    let mut table = Table::new(book, "Problems", about, &columns)?;
    for problem in &content.problems {
        table.line([
            Cell::At(problem.at),
            Cell::text(if problem.is_red { "Red" } else { "Yellow" }),
            Cell::text(&problem.title),
            Cell::or_empty(problem.details.as_ref(), Cell::text),
            Cell::text(dealt_with(problem)),
            Cell::or_empty(problem.done_at, Cell::At),
        ])?;
    }
    table.end()
}

fn dealt_with(problem: &content::DayProblem) -> &str {
    match (&problem.done_at, &problem.done_by) {
        (None, _) => "Not yet",
        (Some(_), Some(name)) => name,
        (Some(_), None) => "Solved by itself",
    }
}

fn not_mirrored(book: &mut Workbook, about: &str, content: &Content) -> Result<(), XlsxError> {
    let columns = [
        Column("Time (IST)", 21.0),
        Column("Master", 20.0),
        Column("Contract", 32.0),
        Column("Bought", 11.0),
        Column("Sold", 11.0),
        Column("What was missed", 17.0),
        Column("Clients", 40.0),
        Column("Why", 70.0),
    ];
    let mut table = Table::new(book, "Not mirrored", about, &columns)?;
    for Missed { at, master, contract, bought, sold, reasons } in &content.not_mirrored {
        for reason in reasons {
            table.line([
                Cell::At(*at),
                Cell::text(master),
                Cell::text(contract),
                Cell::Units(*bought),
                Cell::Units(-sold),
                Cell::text(if reason.is_left_open { "Exit: left open" } else { "Entry" }),
                Cell::text(reason.clients.join(", ")),
                Cell::text(&reason.words),
            ])?;
        }
    }
    table.end()
}
