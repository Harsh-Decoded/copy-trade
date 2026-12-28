//! The order book: the account's orders of today, whoever sent them (`GET <api>/orders`), with what each has filled, in
//! units (seen).

use domain::order_book::{BrokerOrder, OrderBook, Standing};
use rust_decimal::Decimal;
use serde_json::Value;

use super::super::rest::XtsError;
use super::rows::{Row, rows};
use super::trades::says;
use super::{ApiSession, InteractiveClient, Reading};

/// Words of a refusal that mean an account without an order today. UNVERIFIED: the document shows no such answer. "Data
/// not available" is not among them: a server also says it when it is out of order, and an order that is missing would
/// then look as if it had never arrived.
const NOTHING_YET: [&str; 4] = ["no order", "order not found", "orders not found", "no record"];

impl InteractiveClient {
    /// Today's orders of one account; a dealer's key names the client, a client's own key names none. A refusal that names
    /// the session or token means the broker ended it. One try: the caller reads again later.
    pub async fn order_book(&self, session: &ApiSession, client: Option<&str>) -> Result<OrderBook, XtsError> {
        match self.read(session, Reading::Orders, client).await {
            Err(XtsError::Refused { status, description, .. }) if status < 500 && says(&description, &NOTHING_YET) => {
                Ok(OrderBook::default())
            }
            answer => read_order_book(&answer?),
        }
    }
}

fn read_order_book(result: &Value) -> Result<OrderBook, XtsError> {
    let mut book = OrderBook::default();
    for row in rows(result, ["orderBook", "OrderBook"], "orders")?.iter().map(Row) {
        match read_order(row) {
            Some(order) => book.orders.push(order),
            None => book.unread += 1,
        }
    }
    Ok(book)
}

fn read_order(row: Row<'_>) -> Option<BrokerOrder> {
    let filled = row.units("CumulativeQuantity").filter(|units| *units >= 0)?;
    let word = row.text("OrderStatus")?;
    Some(BrokerOrder {
        account: row.text("ClientID").unwrap_or_default(),
        order_id: row.text("AppOrderID").filter(|id| id != "0")?,
        tag: row.text("OrderUniqueIdentifier").unwrap_or_default(),
        number: row.contract_number(),
        units: row.units("OrderQuantity").filter(|units| *units >= 0)?,
        filled,
        // The document's own example shows an average price on an order with nothing filled.
        average_price: row.amount("OrderAverageTradedPrice").filter(|price| filled > 0 && *price > Decimal::ZERO),
        standing: Standing::read(&word),
        word,
        reason: row.text("CancelRejectReason").unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use rust_decimal_macros::dec;
    use serde_json::json;

    use super::*;

    /// The document's example, whole.
    fn documents_row() -> Value {
        json!({
            "LoginID": "SYMP1", "ClientID": "SYMP1", "AppOrderID": 648_468_730, "OrderReferenceID": "",
            "GeneratedBy": "TWSAPI", "ExchangeOrderID": "1005239196374108", "OrderCategoryType": "NORMAL",
            "ExchangeSegment": "NSECM", "ExchangeInstrumentID": 16921, "OrderSide": "BUY", "OrderType": "Limit",
            "ProductType": "NRML", "TimeInForce": "DAY", "OrderPrice": 254.55, "OrderQuantity": 15,
            "OrderStopPrice": 0, "OrderStatus": "New", "OrderAverageTradedPrice": 250.4, "LeavesQuantity": 1,
            "CumulativeQuantity": 0, "OrderDisclosedQuantity": 0, "OrderGeneratedDateTime": "14-05-2021 11:17:29",
            "ExchangeTransactTime": "14-05-2021 11:17:30", "LastUpdateDateTime": "14-05-2021 11:17:29",
            "OrderExpiryDate": "01-01-1980 00:00:00", "CancelRejectReason": "", "OrderUniqueIdentifier": "123abc",
            "OrderLegStatus": "SingleOrderLeg", "BoLegDetails": 0, "IsSpread": false, "BoEntryOrderId": "",
            "MessageCode": 9004, "MessageVersion": 4, "TokenID": 0, "ApplicationType": 0, "SequenceNumber": 0
        })
    }

    #[test]
    fn part_6_reads_the_documents_order_book() {
        let book = read_order_book(&json!([documents_row()])).unwrap();
        let order = BrokerOrder {
            account: "SYMP1".into(),
            order_id: "648468730".into(),
            tag: "123abc".into(),
            number: Some(16921),
            units: 15,
            filled: 0,
            average_price: None,
            standing: Standing::Open,
            word: "New".into(),
            reason: String::new(),
        };
        assert_eq!(book, OrderBook { orders: vec![order], unread: 0 });
        assert_eq!(read_order_book(&json!({ "orderBook": [] })).unwrap(), OrderBook::default());
        assert!(read_order_book(&json!("no")).is_err());
    }

    #[test]
    fn part_6_reads_fills_and_refusals_written_as_text_and_counts_what_it_cannot_read() {
        let with = |changes: Value| {
            let mut row = documents_row();
            for (name, value) in changes.as_object().unwrap() {
                row[name] = value.clone();
            }
            row
        };
        let book = read_order_book(&json!([
            with(json!({ "OrderStatus": "PartiallyFilled", "OrderQuantity": "130", "CumulativeQuantity": "65",
                "OrderAverageTradedPrice": "101.25" })),
            with(json!({ "OrderStatus": "Rejected", "CancelRejectReason": "RMS: Margin Exceeds" })),
            with(json!({ "AppOrderID": 0 })),
            with(json!({ "CumulativeQuantity": null })),
            with(json!({ "OrderStatus": "" })),
        ]))
        .unwrap();
        assert_eq!(book.unread, 3);
        let [part, refused] = &book.orders[..] else { panic!("{book:?}") };
        assert_eq!((part.units, part.filled, part.average_price), (130, 65, Some(dec!(101.25))));
        assert_eq!((refused.standing, refused.reason.as_str()), (Standing::Refused, "RMS: Margin Exceeds"));
    }
}
