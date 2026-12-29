//! The sheets of records that both the report and the downloads have or could have: which columns, and what stands in
//! them (rule 16).

use domain::rights::AccessRight;
use rust_xlsxwriter::{Workbook, XlsxError};

use super::{Cell, Column, Table};
use crate::actions::read::ActionRow;
use crate::mirroring::records::{OrderRecord, PositionRecord, StepRecord};

pub(crate) fn orders_table<'b>(book: &'b mut Workbook, about: &str) -> Result<Table<'b>, XlsxError> {
    let columns = [
        Column("Time (IST)", 21.0),
        Column("Client", 24.0),
        Column("Account", 18.0),
        Column("Master", 20.0),
        Column("Contract", 32.0),
        Column("Segment", 12.0),
        Column("Product", 9.0),
        Column("Opens or closes", 16.0),
        Column("Units", 11.0),
        Column("Limit price", 12.0),
        Column("State", 13.0),
        Column("Filled units", 12.0),
        Column("Average price", 14.0),
        Column("Finished (IST)", 21.0),
        Column("Because of", 14.0),
        Column("Asked by", 14.0),
        Column("Broker's order number", 24.0),
        Column("Words", 60.0),
    ];
    Table::new(book, "Orders", &format!("{about} Units: + bought, - sold."), &columns)
}

pub(crate) fn order_line(order: OrderRecord) -> [Cell; 18] {
    [
        Cell::At(order.at),
        Cell::Text(order.client),
        order.account.map_or_else(|| Cell::text("Deleted"), Cell::Text),
        Cell::or_empty(order.master, Cell::Text),
        Cell::Text(order.contract),
        Cell::text(order.segment),
        Cell::text(order.product),
        Cell::text(if order.opens { "Opens" } else { "Closes" }),
        Cell::Units(order.units),
        Cell::Price(order.limit),
        Cell::text(order.state.words),
        Cell::Units(order.filled),
        Cell::or_empty(order.average, Cell::Price),
        Cell::or_empty(order.ended_at, Cell::At),
        Cell::text(order.why),
        Cell::or_empty(order.asked_by, Cell::Text),
        Cell::or_empty(order.broker_order_id, Cell::Text),
        Cell::or_empty(order.words, Cell::Text),
    ]
}

pub(crate) fn trades_table<'b>(book: &'b mut Workbook, about: &str) -> Result<Table<'b>, XlsxError> {
    let columns = [
        Column("Traded (IST)", 21.0),
        Column("Read by the app (IST)", 22.0),
        Column("Master", 20.0),
        Column("Contract", 32.0),
        Column("Segment", 12.0),
        Column("Product", 9.0),
        Column("Bought", 11.0),
        Column("Sold", 11.0),
        Column("Price", 12.0),
        Column("Master had", 12.0),
        Column("Master has", 12.0),
        Column("Client", 24.0),
        Column("Size", 14.0),
        Column("What happened", 16.0),
        Column("Units", 11.0),
        Column("Filled after (ms)", 16.0),
        Column("Why", 70.0),
    ];
    let about = format!("{about} One line for each client of a trade. Units: + bought, - sold.");
    Table::new(book, "Master trades", &about, &columns)
}

/// One line for each client that the trade was for, and one for a trade that was for nobody.
pub(crate) fn trade_lines(step: StepRecord) -> Vec<Vec<Cell>> {
    let trade = [
        Cell::At(step.traded_at),
        Cell::At(step.read_at),
        Cell::Text(step.master),
        Cell::Text(step.contract),
        Cell::text(step.segment),
        Cell::text(step.product),
        Cell::Units(step.bought),
        Cell::Units(-step.sold),
        Cell::Price(step.price.round_dp(4)),
        Cell::Units(step.before),
        Cell::Units(step.after),
    ];
    if step.results.is_empty() {
        let nobody = [Cell::Empty, Cell::Empty, Cell::text("No client")];
        return vec![trade.into_iter().chain(nobody).collect()];
    }
    let line = |result: crate::mirroring::view::ResultLine| {
        let result = [
            Cell::Text(result.client),
            Cell::Text(result.size),
            Cell::text(result.mark.words),
            Cell::Units(result.signed_units),
            Cell::or_empty(result.filled_after_ms, Cell::Number),
            Cell::or_empty(result.words, Cell::Text),
        ];
        trade.iter().cloned().chain(result).collect()
    };
    step.results.into_iter().map(line).collect()
}

pub(crate) fn positions_table<'b>(book: &'b mut Workbook, about: &str) -> Result<Table<'b>, XlsxError> {
    let columns = [
        Column("Client", 24.0),
        Column("Master", 20.0),
        Column("Contract", 32.0),
        Column("Segment", 12.0),
        Column("Product", 9.0),
        Column("Has", 11.0),
        Column("Should have", 13.0),
        Column("Counts from (price)", 19.0),
        Column("Last price", 12.0),
        Column("Booked today (Rs)", 18.0),
        Column("Open (Rs)", 16.0),
        Column("Why the two differ", 60.0),
    ];
    Table::new(book, "Positions", &format!("{about} Units: + bought, - sold."), &columns)
}

pub(crate) fn position_line(client: String, position: PositionRecord) -> [Cell; 12] {
    let open = position.open().map(|open| open.round_dp(2));
    let is_filled = position.ledger.units != 0;
    [
        Cell::Text(client),
        Cell::Text(position.master),
        Cell::Text(position.contract),
        Cell::text(position.segment),
        Cell::text(position.product),
        Cell::Units(position.held),
        Cell::Units(position.target),
        Cell::or_empty(is_filled.then(|| position.ledger.average.round_dp(4)), Cell::Price),
        position.last.map_or_else(|| Cell::text("no price"), Cell::Price),
        Cell::Money(position.ledger.closed_today.round_dp(2)),
        Cell::or_empty(open, Cell::Money),
        Cell::or_empty(position.why, Cell::Text),
    ]
}

pub(crate) fn actions_table<'b>(book: &'b mut Workbook, about: &str) -> Result<Table<'b>, XlsxError> {
    let columns = [
        Column("Time (IST)", 21.0),
        Column("Who", 22.0),
        Column("User ID", 14.0),
        Column("Right", 16.0),
        Column("PC", 18.0),
        Column("Action", 40.0),
        Column("Result", 10.0),
        Column("About", 16.0),
        Column("Details", 70.0),
        Column("Before", 50.0),
        Column("After", 50.0),
        Column("Trace number", 34.0),
    ];
    Table::new(book, "Actions", about, &columns)
}

pub(crate) fn action_line(action: ActionRow) -> [Cell; 12] {
    let value = |value: serde_json::Value| Cell::Text(value.to_string());
    let right = action.right.as_deref().and_then(AccessRight::parse).map(AccessRight::words);
    let who = match (action.name, action.actor.as_str()) {
        // Somebody at this PC who was not logged in to the app.
        (Some(name), "windows_user") => format!("{name} (Windows)"),
        (Some(name), _) => name,
        (None, "system") => "The app itself".to_owned(),
        (None, _) => "Unknown".to_owned(),
    };
    [
        Cell::At(action.at),
        Cell::Text(who),
        Cell::or_empty(action.user_id, Cell::Text),
        Cell::or_empty(right, Cell::text),
        Cell::Text(action.pc),
        Cell::Text(action.title),
        Cell::text(if action.done { "Done" } else { "Refused" }),
        Cell::or_empty(action.subject, Cell::Text),
        Cell::Text(action.details),
        Cell::or_empty(action.before, value),
        Cell::or_empty(action.after, value),
        Cell::Text(action.trace_id.simple().to_string()),
    ]
}
