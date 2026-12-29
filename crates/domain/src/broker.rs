//! Trades and positions as the broker lists them for one account, in the app's own words. The adapter of the broker's
//! API makes them from its answers; the rules compare them with what the app knows.

use jiff::civil::DateTime;
use rust_decimal::Decimal;

use crate::mirroring::{Product, Segment, Side};

/// One execution of today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerTrade {
    /// The account it belongs to, as the broker writes it.
    pub account: String,
    /// The exchange's number of the trade.
    pub trade_id: String,
    pub order_id: String,
    pub segment: Segment,
    /// The exchange's number of the contract.
    pub number: u64,
    pub product: Product,
    pub side: Side,
    /// Always units, never lots.
    pub units: i64,
    pub price: Decimal,
    /// Indian time.
    pub at: DateTime,
    /// What the program that sent the order wrote on it; empty when it wrote nothing.
    pub tag: String,
}

/// The net position in one contract and one way of holding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerPosition {
    pub account: String,
    pub segment: Segment,
    pub number: u64,
    pub product: Product,
    /// Above zero bought, below zero sold. Always units, never lots.
    pub units: i64,
    pub average_price: Decimal,
    /// Profit or loss of today in rupees, when the broker says it.
    pub result_today: Option<Decimal>,
}

/// A row of a list that could not be read. A person sees `why`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadRow {
    pub trade_id: Option<String>,
    pub segment: Option<Segment>,
    /// The exchange's number of the contract.
    pub number: Option<u64>,
    pub why: String,
}

/// The whole list of today's trades. An account without a trade today has an empty one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrokerTrades {
    pub trades: Vec<BrokerTrade>,
    pub unread: Vec<UnreadRow>,
    /// Rows of segments the app does not know, such as currency.
    pub other_segments: u64,
}

/// The whole list of positions.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrokerPositions {
    pub positions: Vec<BrokerPosition>,
    pub unread: Vec<UnreadRow>,
    pub other_segments: u64,
    /// Profit or loss of today over every row, also those of other segments and those that could not be read. None when
    /// one of them does not say it.
    pub result_today: Option<Decimal>,
}
