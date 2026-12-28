//! The calls that send, change and cancel an order. Only the desk of LIVE mirroring makes them (brief of part 6). Each is
//! tried once: what the broker says is told apart from no answer at all, because an order without a clear answer may be
//! in the market and is never sent again.
//!
//! A development build makes these calls only on this computer, where the pretend XTS runs (addendum C.1).
//!
//! UNVERIFIED until the first LIVE order: the quantity goes in lots, as the document says ("In terms of Lots"), while the
//! books count units (seen); changing an order has the fields of XTS's own public example client.

use std::time::Duration;

use domain::mirroring::{Product, Segment, Side};
use reqwest::Method;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::{Value, json};

use super::super::rest::{Call, XtsError, send};
use super::super::segment_name;
use super::{ApiSession, InteractiveClient};
use crate::accounts::sessions::broker_words;

/// Without an answer in this time an order is looked for in the order book.
const ORDER_TIMEOUT: Duration = Duration::from_secs(5);
/// Every order of the app is a limit order: the exchanges take no market orders from programs.
const ORDER_TYPE: &str = "LIMIT";
const VALIDITY: &str = "DAY";

/// One order as the broker is asked to place it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewOrder {
    pub segment: Segment,
    /// The exchange's number of the contract.
    pub number: u64,
    pub product: Product,
    pub side: Side,
    pub lots: u64,
    pub limit_price: Decimal,
    /// At most 20 letters and digits.
    pub tag: String,
}

/// An order at the broker, for changing or cancelling it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedOrder {
    /// The broker's number of it.
    pub order_id: String,
    pub tag: String,
}

/// What became of a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome<T> {
    /// The broker took it. The order book says what follows.
    Taken(T),
    /// The broker refused it with these words.
    Refused(String),
    /// It did not reach the broker, or the broker did not look at it: it may be tried again.
    NotSent(String),
    /// The broker ended the session and did not look at it.
    SessionEnded(String),
    /// Nobody knows: no answer in time, or one that the app cannot read.
    Unclear(String),
}

impl InteractiveClient {
    /// Sends an order; gives the broker's number of it.
    pub async fn place(&self, session: &ApiSession, client: Option<&str>, order: &NewOrder) -> Outcome<String> {
        let answer = self.ask(session, Method::POST, &[], Some(place_body(order, client))).await;
        match outcome(answer) {
            Outcome::Taken(result) => match order_id(&result) {
                Some(id) => Outcome::Taken(id),
                None => Outcome::Unclear("The broker's answer has no order number.".to_owned()),
            },
            Outcome::Refused(why) => Outcome::Refused(why),
            Outcome::NotSent(why) => Outcome::NotSent(why),
            Outcome::SessionEnded(why) => Outcome::SessionEnded(why),
            Outcome::Unclear(why) => Outcome::Unclear(why),
        }
    }

    /// Gives an order in the market another price. `order` is the whole order as it shall be.
    pub async fn change_price(
        &self,
        session: &ApiSession,
        client: Option<&str>,
        placed: &PlacedOrder,
        order: &NewOrder,
    ) -> Outcome<Value> {
        let Ok(id) = placed.order_id.parse::<u64>() else {
            return Outcome::Refused("The broker's order number is not a number.".to_owned());
        };
        outcome(self.ask(session, Method::PUT, &[], Some(change_body(id, order, client))).await)
    }

    /// Takes an order out of the market. Whatever the answer, the order book says what the order did.
    pub async fn cancel(&self, session: &ApiSession, client: Option<&str>, placed: &PlacedOrder) -> Outcome<Value> {
        let mut query = vec![("appOrderID", placed.order_id.as_str()), ("orderUniqueIdentifier", placed.tag.as_str())];
        query.extend(client.map(|client| ("clientID", client)));
        outcome(self.ask(session, Method::DELETE, &query, None).await)
    }

    async fn ask(
        &self,
        session: &ApiSession,
        method: Method,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Value, XtsError> {
        if cfg!(debug_assertions) && !session.api.is_this_computer() {
            let why = "a development build sends orders only to the pretend XTS on this computer";
            return Err(XtsError::Unreachable(why.to_owned()));
        }
        let mut url = session.api.join("/orders");
        for (name, value) in query {
            url.query_pairs_mut().append_pair(name, value);
        }
        send(&self.http, Call { method, url, token: Some(&session.token), body, timeout: ORDER_TIMEOUT }).await
    }
}

fn outcome(answer: Result<Value, XtsError>) -> Outcome<Value> {
    let error = match answer {
        Ok(result) => return Outcome::Taken(result),
        Err(error) => error,
    };
    let words = broker_words(&error);
    match &error {
        XtsError::SessionEnded { .. } => Outcome::SessionEnded(words),
        XtsError::Refused { status, code, description } if is_session_over(*status, code, description) => {
            Outcome::SessionEnded(words)
        }
        XtsError::Unreachable(_) => Outcome::NotSent(words),
        _ if error.is_too_soon() => Outcome::NotSent(words),
        // A server that is out of order may still have passed the order on.
        XtsError::Refused { status, .. } if *status >= 500 => Outcome::Unclear(words),
        XtsError::Refused { description, .. } => Outcome::Refused(description.clone()),
        _ => Outcome::Unclear(words),
    }
}

/// Stricter than for a read: exchanges call the number of a contract a token too, and an order refused for a wrong one must
/// not look like a session that ended.
fn is_session_over(status: u16, code: &str, description: &str) -> bool {
    let words = description.to_lowercase();
    status == 401
        || code.starts_with("e-session")
        || (words.contains("token") && !words.contains("instrument") && !words.contains("contract"))
}

fn order_id(result: &Value) -> Option<String> {
    let id = match result.get("AppOrderID")? {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.trim().to_owned(),
        _ => return None,
    };
    Some(id).filter(|id| !id.is_empty() && id != "0")
}

fn place_body(order: &NewOrder, client: Option<&str>) -> Value {
    let mut body = json!({
        "exchangeSegment": segment_name(order.segment),
        "exchangeInstrumentID": order.number,
        "productType": order.product.words(),
        "orderType": ORDER_TYPE,
        "orderSide": match order.side {
            Side::Buy => "BUY",
            Side::Sell => "SELL",
        },
        "timeInForce": VALIDITY,
        "disclosedQuantity": 0,
        "orderQuantity": order.lots,
        "limitPrice": price(order.limit_price),
        "stopPrice": 0,
        "orderUniqueIdentifier": order.tag,
    });
    name_client(&mut body, client);
    body
}

fn change_body(id: u64, order: &NewOrder, client: Option<&str>) -> Value {
    let mut body = json!({
        "appOrderID": id,
        "modifiedProductType": order.product.words(),
        "modifiedOrderType": ORDER_TYPE,
        "modifiedOrderQuantity": order.lots,
        "modifiedDisclosedQuantity": 0,
        "modifiedLimitPrice": price(order.limit_price),
        "modifiedStopPrice": 0,
        "modifiedTimeInForce": VALIDITY,
        "orderUniqueIdentifier": order.tag,
    });
    name_client(&mut body, client);
    body
}

/// A number, as in the document's example. A price has two decimal places, which a double writes back the same.
fn price(price: Decimal) -> Value {
    json!(price.to_f64())
}

fn name_client(body: &mut Value, client: Option<&str>) {
    if let Some(client) = client {
        body["clientID"] = json!(client);
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal_macros::dec;

    use super::*;

    fn order() -> NewOrder {
        NewOrder {
            segment: Segment::NseFo,
            number: 35_234,
            product: Product::Nrml,
            side: Side::Buy,
            lots: 2,
            limit_price: dec!(184.30),
            tag: "MT4K7Q".to_owned(),
        }
    }

    #[test]
    fn part_6_an_order_goes_in_lots_with_the_documents_fields() {
        let expected = json!({
            "exchangeSegment": "NSEFO", "exchangeInstrumentID": 35_234, "productType": "NRML", "orderType": "LIMIT",
            "orderSide": "BUY", "timeInForce": "DAY", "disclosedQuantity": 0, "orderQuantity": 2, "limitPrice": 184.3,
            "stopPrice": 0, "orderUniqueIdentifier": "MT4K7Q"
        });
        assert_eq!(place_body(&order(), None), expected);
        let sell = NewOrder { side: Side::Sell, ..order() };
        let body = place_body(&sell, Some("TC0101"));
        assert_eq!((body["orderSide"].as_str(), body["clientID"].as_str()), (Some("SELL"), Some("TC0101")));
    }

    #[test]
    fn part_6_a_change_carries_the_whole_order() {
        let expected = json!({
            "appOrderID": 648_468_730, "modifiedProductType": "NRML", "modifiedOrderType": "LIMIT",
            "modifiedOrderQuantity": 2, "modifiedDisclosedQuantity": 0, "modifiedLimitPrice": 184.3,
            "modifiedStopPrice": 0, "modifiedTimeInForce": "DAY", "orderUniqueIdentifier": "MT4K7Q",
            "clientID": "TC0101"
        });
        assert_eq!(change_body(648_468_730, &order(), Some("TC0101")), expected);
    }

    #[test]
    fn part_6_rule_10_only_what_surely_did_not_arrive_may_be_sent_again() {
        let refused = |status, code: &str, description: &str| {
            outcome(Err(XtsError::Refused { status, code: code.into(), description: description.into() }))
        };
        assert_eq!(
            refused(400, "e-orders-0005", "RMS: Margin Exceeds"),
            Outcome::Refused("RMS: Margin Exceeds".into())
        );
        assert!(matches!(refused(400, "e-orders-0007", "Invalid instrument token"), Outcome::Refused(_)));
        assert!(matches!(refused(400, "e-session-0002", "Invalid Token"), Outcome::SessionEnded(_)));
        assert!(matches!(refused(400, "", "Token/Authorization not found"), Outcome::SessionEnded(_)));
        assert!(matches!(refused(500, "e-orders-0001", "Oops"), Outcome::Unclear(_)));
        assert!(matches!(refused(502, "", "HTTP 502"), Outcome::Unclear(_)));
        assert!(matches!(refused(404, "e-apirl-0004", "have reached max limit"), Outcome::NotSent(_)));
        assert!(matches!(outcome(Err(XtsError::TooManyRequests)), Outcome::NotSent(_)));
        assert!(matches!(outcome(Err(XtsError::Unreachable("refused".into()))), Outcome::NotSent(_)));
        assert!(matches!(outcome(Err(XtsError::Broken("reset".into()))), Outcome::Unclear(_)));
        assert!(matches!(outcome(Err(XtsError::Timeout { secs: 5 })), Outcome::Unclear(_)));
        assert!(matches!(outcome(Err(XtsError::BadAnswer("?".into()))), Outcome::Unclear(_)));
    }

    #[test]
    fn reads_the_brokers_number_of_an_order() {
        assert_eq!(order_id(&json!({ "AppOrderID": 2_190_766_863_u64 })).as_deref(), Some("2190766863"));
        assert_eq!(order_id(&json!({ "AppOrderID": "17" })).as_deref(), Some("17"));
        for nothing in [json!({}), json!({ "AppOrderID": 0 }), json!({ "AppOrderID": "" }), Value::Null] {
            assert_eq!(order_id(&nothing), None);
        }
    }
}
