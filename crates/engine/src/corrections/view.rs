//! What the Positions page shows, and what it asks a person to confirm.

use std::collections::BTreeMap;

use domain::corrections::{ClientRow, MasterDifference, Standing, WaitsFor};
use domain::master_file::TradedContract;
use domain::mirroring::{Product, Side};
use jiff::Timestamp;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::table::{Ask, ClientTable, Line, Moment, Source, Table, key, key_of};
use crate::platform::config::Mode;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PositionsView {
    pub mode: Mode,
    pub masters: Vec<MasterChoice>,
    /// The master whose clients are shown; None when there is none.
    pub master_id: Option<i64>,
    /// Every contract that is compared. What a client opened alone is only in its own rows.
    pub rows: Vec<MasterRow>,
    pub clients: Vec<ClientPositions>,
    pub total: Option<String>,
    /// Whether a client of any master has something for "Close all positions".
    pub is_any_open: bool,
    pub master_differs: Option<MasterDiffers>,
}

impl PositionsView {
    /// Before the first master is added.
    pub fn empty(mode: Mode) -> Self {
        Self {
            mode,
            masters: Vec::new(),
            master_id: None,
            rows: Vec::new(),
            clients: Vec::new(),
            total: None,
            is_any_open: false,
            master_differs: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MasterChoice {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MasterRow {
    pub key: String,
    pub contract: String,
    pub product: Product,
    pub units: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientPositions {
    pub id: i64,
    pub name: String,
    pub account: String,
    pub size: String,
    /// None in TEST, and before the first answer of the broker.
    pub read_at: Option<Timestamp>,
    pub not_read: Option<NotReadView>,
    pub total: Option<String>,
    pub rows: Vec<PositionRow>,
    /// Rows of the broker that have no place here, such as currency or a contract outside today's list.
    pub not_shown: usize,
}

/// Why the broker's positions of a client cannot be used now (rule 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotReadView {
    pub since: Option<Timestamp>,
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PositionRow {
    pub key: String,
    /// The client opened it alone (rule 5).
    pub is_own: bool,
    pub contract: String,
    pub product: Product,
    pub should: Option<i64>,
    pub has: Option<i64>,
    /// What the app opened for the client and does not know to be closed.
    pub counted: i64,
    pub average: Option<String>,
    pub last_price: Option<String>,
    pub result: Option<String>,
    pub standing: StandingView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum StandingView {
    Matches,
    Missing { units: i64 },
    TooMany { units: i64 },
    WrongSide { units: i64 },
    CountDiffers { counted: i64 },
    Waits { why: WaitsView },
    OnItsWay,
    NotRead,
    NotListed,
    NotMirrored,
    ClientsOwn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitsView {
    Missed,
    Recounted,
    ClosedByHand,
    ClosedAtLimit,
    JoinedLater,
}

/// The app's count of the master beside the broker's (rule 20).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MasterDiffers {
    pub log_in: String,
    pub read_at: Timestamp,
    pub rows: Vec<MasterDifferenceView>,
}

/// Sent back with Take over, so that only what the person saw is taken over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasterDifferenceView {
    pub key: String,
    pub contract: String,
    pub product: Product,
    pub counted: i64,
    pub at_broker: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PreviewView {
    pub mode: Mode,
    pub read_at: Timestamp,
    pub lines: Vec<LineView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineView {
    pub master_id: i64,
    pub client_id: i64,
    pub client: String,
    pub account: String,
    pub size: String,
    pub key: String,
    pub contract: String,
    pub product: Product,
    pub master: i64,
    pub from: i64,
    pub to: i64,
    pub standing: StandingView,
    pub result: Option<String>,
    pub order: Option<OrderView>,
    pub refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrderView {
    pub side: SideView,
    pub units: i64,
    pub lots: u64,
    pub orders: usize,
    pub limit: String,
    pub last_price: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SideView {
    Buy,
    Sell,
}

/// What became of one confirmed line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SentView {
    pub client_id: i64,
    pub key: String,
    pub outcome: Outcome,
    pub words: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Sent,
    CountSet,
    /// The client has something else than was confirmed, so nothing was sent (rule 10).
    Changed,
    NotSent,
}

fn rupees(amount: Decimal) -> String {
    format!("{amount:.2}")
}

/// The number of the app that is not the one of the client.
fn differing_count(row: &ClientRow) -> i64 {
    let counted = row.compared.counted();
    // The whole was left open, and mirroring goes on from nothing.
    if row.compared.has == Some(counted) { counted - row.compared.left_open } else { counted }
}

fn standing(row: &ClientRow) -> StandingView {
    match row.standing() {
        Standing::Matches => StandingView::Matches,
        Standing::Missing(units) => StandingView::Missing { units },
        Standing::TooMany(units) => StandingView::TooMany { units },
        Standing::WrongSide(units) => StandingView::WrongSide { units },
        Standing::CountDiffers => StandingView::CountDiffers { counted: differing_count(row) },
        Standing::Waits => StandingView::Waits {
            why: match row.waits_for {
                WaitsFor::MissedEntry => WaitsView::Missed,
                WaitsFor::Recounted => WaitsView::Recounted,
                WaitsFor::ClosedByHand => WaitsView::ClosedByHand,
                WaitsFor::ClosedAtLimit => WaitsView::ClosedAtLimit,
                WaitsFor::JoinedLater => WaitsView::JoinedLater,
            },
        },
        Standing::OnItsWay => StandingView::OnItsWay,
        Standing::NotRead => StandingView::NotRead,
        Standing::NotListed => StandingView::NotListed,
        Standing::NotMirrored => StandingView::NotMirrored,
        Standing::ClientsOwn => StandingView::ClientsOwn,
    }
}

fn position_row(row: &ClientRow) -> PositionRow {
    PositionRow {
        key: key_of(row),
        is_own: row.key.is_own,
        contract: row.key.contract.to_string(),
        product: row.key.product,
        should: row.compared.should,
        has: row.last_known,
        counted: row.compared.counted(),
        average: row.average_price.filter(|_| row.last_known != Some(0)).map(rupees),
        last_price: row.last_price.map(rupees),
        result: row.result_today.map(rupees),
        standing: standing(row),
    }
}

fn not_read(client: &ClientTable<'_>, moment: &Moment<'_>) -> Option<NotReadView> {
    let reading = client.facts.reading.as_ref();
    if moment.source == Source::App {
        return None;
    }
    if let Some(fresh) = reading.filter(|reading| reading.is_fresh(moment.market.now)) {
        let words = "The broker lists no position at all. That counts once it has said so for half a minute.";
        return client.is_doubted().then(|| NotReadView { since: fresh.empty_since, words: words.to_owned() });
    }
    Some(match (&client.facts.trouble, reading) {
        (Some(trouble), _) => NotReadView { since: Some(trouble.since), words: trouble.words.clone() },
        (None, Some(reading)) => {
            NotReadView { since: Some(reading.read_at), words: "The broker's last answer is too old.".to_owned() }
        }
        (None, None) => NotReadView { since: None, words: "The broker has not been asked yet.".to_owned() },
    })
}

fn client_positions(client: &ClientTable<'_>, moment: &Moment<'_>) -> ClientPositions {
    let facts = client.facts;
    ClientPositions {
        id: facts.id,
        name: facts.name.clone(),
        account: facts.account.clone(),
        size: facts.size.clone(),
        read_at: facts.reading.as_ref().filter(|_| moment.source == Source::Broker).map(|reading| reading.read_at),
        not_read: not_read(client, moment),
        total: client.result_today(moment).map(rupees),
        rows: client.rows.iter().map(position_row).collect(),
        not_shown: facts.reading.as_ref().filter(|_| moment.source == Source::Broker).map_or(0, |one| one.not_shown),
    }
}

/// The contracts of the master, and those that only clients still have.
fn master_rows(table: &Table<'_>) -> Vec<MasterRow> {
    let mut all: BTreeMap<(&TradedContract, Product), i64> = BTreeMap::new();
    for row in table.moment.master.iter().filter(|row| row.units != 0) {
        *all.entry((table.moment.market.as_listed(&row.contract), row.product)).or_default() += row.units;
    }
    for row in table.clients.iter().flat_map(|client| &client.rows).filter(|row| !row.key.is_own) {
        all.entry((&row.key.contract, row.key.product)).or_default();
    }
    let view = |((contract, product), units)| MasterRow {
        key: key(false, contract, product),
        contract: contract.to_string(),
        product,
        units,
    };
    all.into_iter().map(view).collect()
}

pub fn difference(one: &MasterDifference) -> MasterDifferenceView {
    MasterDifferenceView {
        key: key(false, &one.contract, one.product),
        contract: one.contract.to_string(),
        product: one.product,
        counted: one.counted,
        at_broker: one.at_broker,
    }
}

/// What the page shows beside the clients of one master.
#[derive(Debug, Default)]
pub struct Beside {
    pub masters: Vec<MasterChoice>,
    pub master_id: Option<i64>,
    pub is_any_open: bool,
    pub master_differs: Option<MasterDiffers>,
}

pub fn positions(table: &Table<'_>, beside: Beside) -> PositionsView {
    let Beside { masters, master_id, is_any_open, master_differs } = beside;
    let results = table.clients.iter().map(|client| client.result_today(&table.moment));
    PositionsView {
        mode: table.moment.mode,
        masters,
        master_id,
        rows: master_rows(table),
        clients: table.clients.iter().map(|client| client_positions(client, &table.moment)).collect(),
        total: results.sum::<Option<Decimal>>().map(rupees),
        is_any_open,
        master_differs,
    }
}

/// The lines of one press for the clients of one master.
pub fn lines(master_id: i64, table: &Table<'_>, ask: &Ask) -> Vec<LineView> {
    table.lines(ask).iter().map(|line| line_view(master_id, line, &table.moment)).collect()
}

fn line_view(master_id: i64, line: &Line<'_>, moment: &Moment<'_>) -> LineView {
    let (facts, row) = (line.client.facts, line.row);
    let order = line.order.as_ref().ok().and_then(Option::as_ref);
    LineView {
        master_id,
        client_id: facts.id,
        client: facts.name.clone(),
        account: facts.account.clone(),
        size: facts.size.clone(),
        key: key_of(row),
        contract: row.key.contract.to_string(),
        product: row.traded_as,
        master: row.compared.master,
        from: line.at.from,
        to: line.at.to,
        standing: standing(row),
        result: row.result_today.map(rupees),
        order: order.map(|order| OrderView {
            side: match order.side {
                Side::Buy => SideView::Buy,
                Side::Sell => SideView::Sell,
            },
            units: order.units,
            lots: order.lots,
            orders: line.orders(moment),
            limit: rupees(order.limit),
            last_price: rupees(order.last_price),
        }),
        refused: line.order.as_ref().err().map(ToString::to_string),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::table::tests::{Day, client};
    use super::super::table::{ReadTrouble, What};
    use super::*;

    fn shown(day: &Day) -> PositionsView {
        positions(&day.table(), Beside::default())
    }

    #[test]
    fn the_page_gets_a_row_for_each_contract_and_each_client() {
        let broker = [("NIFTY", 130), ("FINNIFTY", 60)];
        let view = shown(&Day::new(vec![client(1, &[("NIFTY", 65), ("BANKNIFTY", -30)], &broker)]));
        let page = serde_json::to_value(&view).unwrap();
        assert_eq!(page["mode"], "test");
        assert_eq!(
            page["rows"],
            json!([
                { "key": "NSE F&O BANKNIFTY 29 Dec 2026 FUT NRML", "contract": "BANKNIFTY 29 Dec 2026 FUT", "product": "nrml", "units": -30 },
                { "key": "NSE F&O NIFTY 29 Dec 2026 FUT NRML", "contract": "NIFTY 29 Dec 2026 FUT", "product": "nrml", "units": 65 },
            ])
        );
        let rows = page["clients"][0]["rows"].as_array().unwrap();
        let standings: Vec<_> = rows.iter().map(|row| (row["is_own"].clone(), row["standing"].clone())).collect();
        assert_eq!(
            standings,
            [
                (json!(false), json!({ "is": "missing", "units": 30 })),
                (json!(false), json!({ "is": "too_many", "units": 65 })),
                (json!(true), json!({ "is": "clients_own" })),
            ]
        );
        assert_eq!(rows[1]["average"], "201.50");
        assert_eq!((&rows[1]["result"], &page["total"]), (&json!("1300.00"), &json!("1900.00")));
    }

    #[test]
    fn rule_3_a_client_without_a_fresh_answer_says_why_and_the_total_is_not_known() {
        let mut silent = client(2, &[("NIFTY", 65)], &[("NIFTY", 65)]);
        silent.reading = None;
        let mut day = Day::new(vec![client(1, &[], &[]), silent.clone()]);
        let words = |day: &Day| shown(day).clients[1].not_read.clone().unwrap().words;
        assert_eq!((words(&day).as_str(), shown(&day).total), ("The broker has not been asked yet.", None));
        let since = "2026-12-28T05:29:00Z".parse().unwrap();
        day.clients[1].trouble = Some(ReadTrouble { since, words: "No answer from the server.".to_owned() });
        assert_eq!(words(&day), "No answer from the server.");
        assert_eq!(shown(&day).clients[0].not_read, None);
        let quiet = day.clients[0].reading.as_mut().unwrap();
        (quiet.holdings, quiet.empty_since) = (Vec::new(), Some(quiet.read_at));
        day.clients[0].app = client(1, &[("NIFTY", 65)], &[]).app;
        assert!(shown(&day).clients[0].not_read.as_ref().unwrap().words.starts_with("The broker lists no position"));
        day.source = Source::App;
        assert!(shown(&day).clients.iter().all(|client| client.not_read.is_none() && client.read_at.is_none()));
    }

    #[test]
    fn rule_9_a_person_confirms_the_whole_order() {
        let day = Day::new(vec![client(1, &[("NIFTY", 65), ("BANKNIFTY", -30)], &[("NIFTY", 65)])]);
        let table = day.table();
        let ask = Ask { what: What::Correct, ..Ask::EVERYTHING };
        let page = serde_json::to_value(lines(1, &table, &ask)).unwrap();
        let line = &page[0];
        assert_eq!(
            line["order"],
            json!({ "side": "sell", "units": 30, "lots": 1, "orders": 1, "limit": "470.40", "last_price": "480.00" })
        );
        assert_eq!((&line["master"], &line["from"], &line["to"]), (&json!(-30), &json!(0), &json!(-30)));
        assert_eq!((&line["product"], &line["refused"]), (&json!("nrml"), &json!(null)));
    }
}
