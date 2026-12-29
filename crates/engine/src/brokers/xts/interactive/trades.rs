//! The trade book: the account's executions of today, whoever sent the order (`GET <api>/orders/trades`). One row for each
//! execution, in units (seen).

use domain::broker::{BrokerTrade, BrokerTrades, UnreadRow};
use domain::mirroring::{Segment, Side};
use rust_decimal::Decimal;
use serde_json::Value;

use super::super::rest::XtsError;
use super::rows::{InSegment, Row, lacks, rows};
use super::{ApiSession, Asked, InteractiveClient, Reading};

/// Words of a refusal that mean an account without a trade today. UNVERIFIED: the document shows no such answer.
const NOTHING_YET: [&str; 6] =
    ["no trade", "trade not found", "trades not found", "no data", "data not available", "no record"];

impl InteractiveClient {
    /// Today's trades of one account; a dealer's key names the client (`clientID`), a client's own key names none. A
    /// refusal that names the session or token means the broker ended it. One try: the caller reads again later.
    pub async fn trade_book(&self, session: &ApiSession, client: Option<&str>) -> Result<BrokerTrades, XtsError> {
        book_of(self.read(session, Reading::Trades, client).await)
    }

    /// Waits until the trades may be read again. For a caller that must know when the broker was really asked: the
    /// accounts of one log in share its turns.
    pub async fn turn_of_trades(&self) {
        self.wait_turn(Reading::Trades).await;
    }

    /// Today's trades, right after [`Self::turn_of_trades`]: one request. None when the broker does not offer this key
    /// the list where it was asked for; the next request goes to the other path.
    pub async fn trade_book_now(
        &self,
        session: &ApiSession,
        client: Option<&str>,
    ) -> Result<Option<BrokerTrades>, XtsError> {
        match self.read_once(session, Reading::Trades, client).await {
            Ok(Asked::OtherPath(_)) => Ok(None),
            Ok(Asked::Answer(answer)) => book_of(Ok(answer)).map(Some),
            Err(error) => book_of(Err(error)).map(Some),
        }
    }
}

/// The trades of an answer. A refusal that says there are none is a list without trades.
fn book_of(answer: Result<Value, XtsError>) -> Result<BrokerTrades, XtsError> {
    match answer {
        Err(XtsError::Refused { status, description, .. }) if status < 500 && says(&description, &NOTHING_YET) => {
            Ok(BrokerTrades::default())
        }
        answer => read_trade_book(&answer?),
    }
}

/// Whether a refusal has one of these words in it.
pub(super) fn says(description: &str, words: &[&str]) -> bool {
    let description = description.to_lowercase();
    words.iter().any(|word| description.contains(word))
}

fn read_trade_book(result: &Value) -> Result<BrokerTrades, XtsError> {
    let mut book = BrokerTrades::default();
    for row in rows(result, ["tradeBook", "TradeBook"], "trades")?.iter().map(Row) {
        let segment = match row.segment() {
            InSegment::Known(segment) => Ok(segment),
            InSegment::Unsaid => Err(lacks("ExchangeSegment")),
            InSegment::Other => {
                book.other_segments += 1;
                continue;
            }
        };
        match segment.clone().and_then(|segment| read_trade(row, segment)) {
            Ok(trade) => book.trades.push(trade),
            Err(why) => book.unread.push(UnreadRow {
                trade_id: row.text("ExecutionID"),
                segment: segment.ok(),
                number: row.contract_number(),
                why,
            }),
        }
    }
    Ok(book)
}

fn read_trade(row: Row<'_>, segment: Segment) -> Result<BrokerTrade, String> {
    let needed = |name: &str| row.text(name).ok_or_else(|| lacks(name));
    let side = match needed("OrderSide")?.to_ascii_uppercase().as_str() {
        "BUY" => Side::Buy,
        "SELL" => Side::Sell,
        _ => return Err(lacks("OrderSide")),
    };
    Ok(BrokerTrade {
        account: needed("ClientID")?,
        trade_id: needed("ExecutionID")?,
        order_id: needed("AppOrderID")?,
        segment,
        number: row.contract_number().ok_or_else(|| lacks("ExchangeInstrumentID"))?,
        product: row.product()?,
        side,
        units: row.units("LastTradedQuantity").filter(|units| *units > 0).ok_or_else(|| lacks("LastTradedQuantity"))?,
        price: row
            .amount("LastTradedPrice")
            .filter(|price| *price > Decimal::ZERO)
            .ok_or_else(|| lacks("LastTradedPrice"))?,
        at: row.time("LastExecutionTransactTime").ok_or_else(|| lacks("LastExecutionTransactTime"))?,
        tag: row.text("OrderUniqueIdentifier").unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use domain::mirroring::Product;
    use jiff::civil::date;
    use rust_decimal_macros::dec;
    use serde_json::json;

    use super::*;

    /// The document's example, whole.
    fn documents_row() -> Value {
        json!({
            "LoginID": "SYMP", "ClientID": "SYMP", "AppOrderID": 648_468_731, "OrderReferenceID": "",
            "GeneratedBy": "TWSAPI", "ExchangeOrderID": "1005239196374109", "OrderCategoryType": "NORMAL",
            "ExchangeSegment": "NSECM", "ExchangeInstrumentID": "16921", "OrderSide": "BUY", "OrderType": "Limit",
            "ProductType": "NRML", "TimeInForce": "DAY", "OrderPrice": 254.55, "OrderQuantity": 1, "OrderStopPrice": 0,
            "OrderStatus": "Filled", "OrderAverageTradedPrice": 254.55, "LeavesQuantity": 0, "CumulativeQuantity": 1,
            "OrderDisclosedQuantity": 0, "OrderGeneratedDateTime": "14-05-2021 11:17:29",
            "ExchangeTransactTime": "14-05-2021 11:17:30", "LastUpdateDateTime": "14-05-2021 11:17:29",
            "OrderUniqueIdentifier": "123abc", "OrderLegStatus": "SingleOrderLeg", "LastTradedPrice": 254.55,
            "LastTradedQuantity": 1, "LastExecutionTransactTime": "14-05-2021 11:17:29", "ExecutionID": "3308927",
            "ExecutionReportIndex": 3, "IsSpread": false, "MessageCode": 9005, "MessageVersion": 4, "TokenID": 0,
            "ApplicationType": 0, "SequenceNumber": 0
        })
    }

    #[test]
    fn part_8_rule_6_reads_the_documents_trade_book() {
        let book = read_trade_book(&json!([documents_row()])).unwrap();
        let trade = BrokerTrade {
            account: "SYMP".into(),
            trade_id: "3308927".into(),
            order_id: "648468731".into(),
            segment: Segment::NseCash,
            number: 16921,
            product: Product::Nrml,
            side: Side::Buy,
            units: 1,
            price: dec!(254.55),
            at: date(2021, 5, 14).at(11, 17, 29, 0),
            tag: "123abc".into(),
        };
        assert_eq!(book, BrokerTrades { trades: vec![trade], ..BrokerTrades::default() });
        for nothing in [json!([]), Value::Null, json!({ "tradeBook": [] })] {
            assert_eq!(read_trade_book(&nothing).unwrap(), BrokerTrades::default());
        }
        assert!(read_trade_book(&json!("no")).is_err() && read_trade_book(&json!({ "x": [] })).is_err());
    }

    #[test]
    fn part_8_rule_11_a_row_the_app_cannot_read_is_named_and_the_others_count() {
        let with = |field: &str, value: Value| {
            let mut row = documents_row();
            row[field] = value;
            row
        };
        let rows = json!([
            with("ProductType", json!("CO")),
            with("ExecutionID", json!("")),
            with("LastTradedQuantity", json!("0")),
            with("OrderSide", json!("?")),
            with("LastExecutionTransactTime", json!("01-01-1980 00:00:00")),
            with("ExchangeSegment", Value::Null),
            with("ExchangeSegment", json!("NSECD")),
            with("LastTradedQuantity", json!("65")),
        ]);
        let book = read_trade_book(&rows).unwrap();
        assert_eq!((book.trades.len(), book.trades[0].units, book.other_segments), (1, 65, 1));
        let whys: Vec<_> = book.unread.iter().map(|row| row.why.as_str()).collect();
        assert_eq!(whys[0], "Held as “CO”: the app knows only NRML, MIS and CNC");
        assert_eq!(whys[1], "The broker's row has no ExecutionID that the app can read");
        assert_eq!(whys.len(), 6);
        let first = &book.unread[0];
        assert_eq!(
            (first.trade_id.as_deref(), first.segment, first.number),
            (Some("3308927"), Some(Segment::NseCash), Some(16921))
        );
        assert_eq!(book.unread[5].segment, None);
    }

    #[test]
    fn a_time_with_an_offset_becomes_indian_time() {
        let mut row = documents_row();
        row["LastExecutionTransactTime"] = json!("2026-12-28T03:50:05Z");
        row["ExchangeSegment"] = json!(2);
        let book = read_trade_book(&json!([row])).unwrap();
        assert_eq!((book.trades[0].at, book.trades[0].segment), (date(2026, 12, 28).at(9, 20, 5, 0), Segment::NseFo));
    }
}
