//! The orders that the pretend XTS takes: placed in lots, listed in units, filled, refused, changed and cancelled as a test
//! says. An order that the broker takes can still be refused a moment later, which only the order book shows.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use jiff::civil::DateTime;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::dataset::segment_name;
use crate::portfolio::{Fill, indian_time, rupees};
use crate::world::World;

/// Order calls that a key may make in any second.
const CALLS_A_SECOND: usize = 10;

/// What happens to an order that the exchange has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filling {
    #[default]
    AtOnce,
    /// It waits.
    Never,
    /// So many units fill, the rest waits.
    Part(i64),
    /// It waits until its price was changed so many times.
    AfterPriceChanges(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderState {
    New,
    PartiallyFilled,
    Filled,
    Cancelled,
    Rejected,
}

/// An order that the pretend broker took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PretendOrder {
    pub id: String,
    pub account: String,
    pub tag: String,
    pub number: u64,
    pub product: String,
    /// Above zero bought, below zero sold. Units, as the books count.
    pub units: i64,
    /// With the same sign.
    pub filled: i64,
    /// The prices it had, in paise: the last one counts.
    pub prices: Vec<i64>,
    pub state: OrderState,
    pub reason: String,
    segment: u16,
    paid: i64,
    at: DateTime,
}

#[derive(Debug, Default)]
pub(crate) struct Exchange {
    pub orders: Vec<PretendOrder>,
    pub filling: Filling,
    pub filling_of: HashMap<String, Filling>,
    /// Orders that will be refused after the broker took them, with these words.
    pub refusals: VecDeque<String>,
    /// So many of the next answers to an order never come, though the order was taken.
    pub lost_answers: u32,
    pub ignores_cancels: bool,
    /// Counts the quantity of an order in units, as a broker might against the document.
    pub counts_units: bool,
    calls: HashMap<&'static str, VecDeque<Instant>>,
}

impl Exchange {
    /// Notes an order call of a key. False when it is one too many in this second.
    pub fn takes_call(&mut self, key: &'static str) -> bool {
        let now = Instant::now();
        let calls = self.calls.entry(key).or_default();
        while calls.front().is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(1)) {
            calls.pop_front();
        }
        calls.push_back(now);
        calls.len() <= CALLS_A_SECOND
    }
}

impl PretendOrder {
    fn is_open(&self) -> bool {
        matches!(self.state, OrderState::New | OrderState::PartiallyFilled)
    }

    fn changes(&self) -> u32 {
        u32::try_from(self.prices.len()).unwrap_or(u32::MAX).saturating_sub(1)
    }
}

impl World {
    /// Takes an order as the document writes it and gives its number, or why not.
    pub fn place(&mut self, account: &str, request: &Value) -> Result<String, &'static str> {
        let number = request["exchangeInstrumentID"].as_u64().ok_or("Invalid ExchangeInstrumentID")?;
        let listed = self.contracts.iter().find(|one| one.number == number);
        let (segment, lot) = listed.map(|one| (one.segment, one.lot())).ok_or("Invalid ExchangeInstrumentID")?;
        if request["exchangeSegment"] != segment_name(segment) {
            return Err("Invalid ExchangeSegment");
        }
        if request["orderType"] != "LIMIT" || request["timeInForce"] != "DAY" {
            return Err("Only limit orders for the day are allowed");
        }
        let quantity = request["orderQuantity"].as_i64().filter(|lots| *lots > 0).ok_or("Invalid OrderQuantity")?;
        let units = if self.exchange.counts_units { quantity } else { quantity * lot };
        let units = match request["orderSide"].as_str() {
            Some("BUY") => units,
            Some("SELL") => -units,
            _ => return Err("Invalid OrderSide"),
        };
        let price = paise(&request["limitPrice"]).ok_or("Invalid LimitPrice")?;
        let tag = request["orderUniqueIdentifier"].as_str().filter(|tag| tag.len() <= 20);
        let id = (1_100_000_000 + self.exchange.orders.len()).to_string();
        let refusal = self.exchange.refusals.pop_front();
        self.exchange.orders.push(PretendOrder {
            id: id.clone(),
            account: account.to_owned(),
            tag: tag.ok_or("Invalid OrderUniqueIdentifier")?.to_owned(),
            number,
            product: request["productType"].as_str().unwrap_or_default().to_owned(),
            units,
            filled: 0,
            prices: vec![price],
            state: if refusal.is_some() { OrderState::Rejected } else { OrderState::New },
            reason: refusal.unwrap_or_default(),
            segment,
            paid: 0,
            at: indian_time((self.time)()),
        });
        self.fill_what_fills(&id);
        Ok(id)
    }

    pub fn change(&mut self, account: &str, request: &Value) -> Result<String, &'static str> {
        let id = request["appOrderID"].as_u64().ok_or("Invalid AppOrderID")?.to_string();
        let price = paise(&request["modifiedLimitPrice"]).ok_or("Invalid LimitPrice")?;
        let order = self.open_order(account, &id)?;
        if request["modifiedOrderType"] != "LIMIT" || request["modifiedOrderQuantity"].as_i64().is_none() {
            return Err("Invalid order");
        }
        order.prices.push(price);
        self.fill_what_fills(&id);
        Ok(id)
    }

    pub fn cancel(&mut self, account: &str, id: &str) -> Result<String, &'static str> {
        let is_ignored = self.exchange.ignores_cancels;
        let order = self.open_order(account, id)?;
        if !is_ignored {
            order.state = OrderState::Cancelled;
        }
        Ok(id.to_owned())
    }

    fn open_order(&mut self, account: &str, id: &str) -> Result<&mut PretendOrder, &'static str> {
        let mut orders = self.exchange.orders.iter_mut();
        let order = orders.find(|one| one.id == id && one.account == account).ok_or("Order not found")?;
        if order.is_open() { Ok(order) } else { Err("Order is not open") }
    }

    fn fill_what_fills(&mut self, id: &str) {
        let Some(order) = self.exchange.orders.iter().find(|one| one.id == id && one.is_open()) else { return };
        let filling = self.exchange.filling_of.get(&order.account).copied().unwrap_or(self.exchange.filling);
        let units = match filling {
            Filling::AtOnce => i64::MAX,
            Filling::Never => 0,
            Filling::Part(units) if order.filled == 0 => units,
            Filling::Part(_) => 0,
            Filling::AfterPriceChanges(changes) => {
                if order.changes() >= changes {
                    i64::MAX
                } else {
                    0
                }
            }
        };
        self.fill_order(id, units);
    }

    /// Fills so many more units of an open order at the price of the market, at most what is left of it.
    pub fn fill_order(&mut self, id: &str, units: i64) {
        let Some(at) = self.exchange.orders.iter().position(|one| one.id == id && one.is_open()) else { return };
        let order = &self.exchange.orders[at];
        let units = units.min((order.units - order.filled).abs()) * order.units.signum();
        if units == 0 {
            return;
        }
        // Never worse than the order's own price.
        let limit = order.prices.last().copied().unwrap_or_default();
        let market = self.prices.get(&(order.segment, order.number)).copied().unwrap_or(limit);
        let price = if units > 0 { market.min(limit) } else { market.max(limit) };
        let (account, product, tag) = (order.account.clone(), order.product.clone(), order.tag.clone());
        let fill = Fill { account, number: order.number, product, units, price_paise: price, tag };
        self.execute(Some(id.to_owned()), fill);
        let order = &mut self.exchange.orders[at];
        order.filled += units;
        order.paid += units.abs() * price;
        order.state = if order.filled == order.units { OrderState::Filled } else { OrderState::PartiallyFilled };
    }

    /// Today's orders of an account.
    pub fn order_book(&self, account: &str) -> Value {
        let today = indian_time((self.time)()).date();
        let orders = self.exchange.orders.iter().filter(|one| one.account == account && one.at.date() == today);
        orders.map(order_row).collect()
    }
}

fn paise(price: &Value) -> Option<i64> {
    let price = price.as_f64().filter(|price| *price > 0.0 && *price < 10_000_000.0)?;
    format!("{:.0}", price * 100.0).parse().ok()
}

fn order_row(one: &PretendOrder) -> Value {
    let at = one.at.strftime("%d-%m-%Y %H:%M:%S").to_string();
    let filled = one.filled.abs();
    let state = match one.state {
        OrderState::New => "New",
        OrderState::PartiallyFilled => "PartiallyFilled",
        OrderState::Filled => "Filled",
        OrderState::Cancelled => "Cancelled",
        OrderState::Rejected => "Rejected",
    };
    json!({
        "LoginID": one.account, "ClientID": one.account, "AppOrderID": one.id.parse::<u64>().unwrap_or_default(),
        "OrderReferenceID": "", "GeneratedBy": "TWSAPI", "ExchangeOrderID": "", "OrderCategoryType": "NORMAL",
        "ExchangeSegment": segment_name(one.segment), "ExchangeInstrumentID": one.number,
        "OrderSide": if one.units < 0 { "SELL" } else { "BUY" }, "OrderType": "Limit", "ProductType": one.product,
        "TimeInForce": "DAY", "OrderPrice": rupees(one.prices.last().copied().unwrap_or_default()),
        "OrderQuantity": one.units.abs(), "OrderStopPrice": 0, "OrderStatus": state,
        "OrderAverageTradedPrice": rupees(if filled == 0 { 0 } else { one.paid / filled }),
        "LeavesQuantity": one.units.abs() - filled, "CumulativeQuantity": filled, "OrderDisclosedQuantity": 0,
        "OrderGeneratedDateTime": at, "ExchangeTransactTime": at, "LastUpdateDateTime": at,
        "CancelRejectReason": one.reason, "OrderUniqueIdentifier": one.tag,
    })
}
