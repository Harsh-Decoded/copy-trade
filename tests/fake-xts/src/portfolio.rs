//! What the pretend accounts traded and hold, as the pretend XTS lists it: today's executions, and positions in units with
//! every value as text and the other spelling of the contract's number, as one broker sends them.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::dataset::{BSE_CASH, NSE_CASH, segment_name};
use crate::world::World;

/// One execution, whoever sent the order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fill {
    pub account: String,
    /// The number of a contract of the list.
    pub number: u64,
    /// "NRML", "MIS", "CNC", or another word that the app cannot read.
    pub product: String,
    /// Above zero bought, below zero sold.
    pub units: i64,
    pub price_paise: i64,
    /// What the program that sent the order wrote on it.
    pub tag: String,
}

/// An execution with the numbers that the broker gave it.
#[derive(Debug, Clone)]
pub(crate) struct Execution {
    pub id: String,
    pub order_id: String,
    pub segment: u16,
    /// Indian time.
    pub at: DateTime,
    pub fill: Fill,
}

/// The account, the contract's number and how it is held.
type Held = (String, u64, String);

/// Everything the accounts traded and were given.
#[derive(Debug, Default)]
pub(crate) struct Portfolio {
    executions: Vec<Execution>,
    /// What a test said is held, and how many executions there were then: later ones change it.
    given: BTreeMap<Held, (i64, i64, usize)>,
    numbered: u64,
}

pub(crate) fn indian_time(at: Timestamp) -> DateTime {
    at.to_zoned_datetime(TimeZone::get("Asia/Kolkata").unwrap_or(TimeZone::UTC)).datetime()
}

pub(crate) fn rupees(paise: i64) -> String {
    format!("{}{}.{:02}", if paise < 0 { "-" } else { "" }, paise.abs() / 100, paise.abs() % 100)
}

fn is_cash(segment: u16) -> bool {
    matches!(segment, NSE_CASH | BSE_CASH)
}

impl Portfolio {
    /// What was held in contracts that expired is gone. The pretend list gives their numbers to the next contracts.
    pub fn forget(&mut self, numbers: &[u64]) {
        self.given.retain(|(_, number, _), _| !numbers.contains(number));
        for (_, _, before) in self.given.values_mut() {
            *before = self.executions[..*before].iter().filter(|one| !numbers.contains(&one.fill.number)).count();
        }
        self.executions.retain(|one| !numbers.contains(&one.fill.number));
    }
}

impl World {
    fn segment_of(&self, number: u64) -> u16 {
        self.contracts.iter().find(|one| one.number == number).map_or(0, |one| one.segment)
    }

    /// Notes an execution now and gives its trade number.
    pub fn execute(&mut self, order_id: Option<String>, fill: Fill) -> String {
        let segment = self.segment_of(fill.number);
        let at = indian_time((self.time)());
        let book = &mut self.portfolio;
        book.numbered += 1;
        let id = (70_000_000 + book.numbered).to_string();
        let order_id = order_id.unwrap_or_else(|| (5_100_000 + book.numbered).to_string());
        book.executions.push(Execution { id: id.clone(), order_id, segment, at, fill });
        id
    }

    pub fn take_back(&mut self, trade_id: &str) {
        self.portfolio.executions.retain(|one| one.id != trade_id);
    }

    pub fn give(&mut self, (account, number, product): (&str, u64, &str), units: i64, price_paise: i64) {
        let held = (account.to_owned(), number, product.to_owned());
        let executions = self.portfolio.executions.len();
        self.portfolio.given.insert(held, (units, price_paise, executions));
    }

    /// Today's executions of an account.
    pub fn trade_book(&self, account: &str) -> Value {
        let today = indian_time((self.time)()).date();
        let of_today =
            self.portfolio.executions.iter().filter(|one| one.fill.account == account && one.at.date() == today);
        of_today.map(trade_row).collect()
    }

    /// The net positions of an account: F&O of every day whose contract is still in the list, shares of today only.
    pub fn positions(&self, account: &str) -> Value {
        let today = indian_time((self.time)()).date();
        // Bought units and paise, sold units and paise.
        let mut held: BTreeMap<Held, [i64; 4]> = BTreeMap::new();
        let mut add = |key: Held, units: i64, price: i64| {
            let sums = held.entry(key).or_insert([0; 4]);
            let side = if units < 0 { 2 } else { 0 };
            sums[side] += units.abs();
            sums[side + 1] += units.abs() * price;
        };
        let Portfolio { executions, given, .. } = &self.portfolio;
        for (key, (units, price, _)) in given.iter().filter(|(key, _)| key.0 == account) {
            add(key.clone(), *units, *price);
        }
        for (at, one) in executions.iter().enumerate().filter(|(_, one)| one.fill.account == account) {
            let key: Held = (one.fill.account.clone(), one.fill.number, one.fill.product.clone());
            let is_later = given.get(&key).is_none_or(|(_, _, before)| at >= *before);
            if is_later && (!is_cash(one.segment) || one.at.date() == today) {
                add(key, one.fill.units, one.fill.price_paise);
            }
        }
        let rows = held.into_iter().filter_map(|(key, sums)| {
            let segment = self.segment_of(key.1);
            (segment != 0).then(|| self.position_row(&key, segment, sums))
        });
        json!({ "positionList": rows.collect::<Vec<_>>() })
    }

    fn position_row(&self, (account, number, product): &Held, segment: u16, sums: [i64; 4]) -> Value {
        let [bought, paid, sold, received] = sums;
        let net = bought - sold;
        let price = self.prices.get(&(segment, *number)).copied().unwrap_or_default();
        let average = |units: i64, paise: i64| rupees(if units == 0 { 0 } else { paise / units });
        json!({
            "AccountID": account, "TradingSymbol": "", "ExchangeSegment": segment_name(segment),
            "ExchangeInstrumentId": number.to_string(), "ProductType": product, "Quantity": net.to_string(),
            "OpenBuyQuantity": bought.to_string(), "OpenSellQuantity": sold.to_string(),
            "BuyAveragePrice": average(bought, paid), "SellAveragePrice": average(sold, received),
            "MTM": rupees(received - paid + net * price),
        })
    }
}

fn trade_row(one: &Execution) -> Value {
    let Execution { id, order_id, segment, at, fill } = one;
    let at = at.strftime("%d-%m-%Y %H:%M:%S").to_string();
    json!({
        "LoginID": fill.account, "ClientID": fill.account, "AppOrderID": order_id, "GeneratedBy": "TWSAPI",
        "ExchangeSegment": segment_name(*segment), "ExchangeInstrumentID": fill.number,
        "OrderSide": if fill.units < 0 { "SELL" } else { "BUY" }, "ProductType": fill.product, "OrderStatus": "Filled",
        "LastTradedQuantity": fill.units.abs(), "LastTradedPrice": rupees(fill.price_paise),
        "LastExecutionTransactTime": at, "ExchangeTransactTime": at, "ExecutionID": id,
        "OrderUniqueIdentifier": fill.tag,
    })
}
