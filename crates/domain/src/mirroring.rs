//! What each client buys or sells when the master trades (brief of part 2; the rule numbers in this module are its
//! numbers unless another part is named). Nothing here sends, stores or reads anything: the engine passes everything in
//! and acts on the answer.
//!
//! Quantities are exchange units (shares or contracts) in whole lots. A position above zero is long, below zero short.
//! For every client, contract and product there is
//! - `held`: what the app has bought or sold for this client and not yet closed, and
//! - `target`: what the client should hold to match the master.
//!
//! An order is simply target minus held. Two rules keep clients safe when a trade is missed: a missed entry is not
//! chased (the client waits until the master is flat), and a missed exit is handed over to a person and forgotten here,
//! so the app never closes something that may already have been closed by hand.

mod client;
mod contract;
mod master;
mod orders;
mod position;
mod result;
mod rules;
mod should;
mod size;
mod working;

pub use client::{ClientSettings, IntradayStops, MayTrade, WhyNot};
pub use contract::{BadContract, Contract, Product, Segment};
pub use master::{MasterPosition, MasterStep, MasterTrade, Side};
pub use orders::{
    LIMIT_PERCENT, NotWholeLots, OPENING_ORDERS_A_MINUTE, OpeningOrders, OrderPlan, OrderSize, limit_price, order_lots,
};
pub use position::{ClientPosition, Followed, Missed, MissedKind};
pub use result::Ledger;
pub use rules::{BadRule, MirrorRules, Quote};
pub use size::{BadSize, Multiple, Rounding, Size};
pub use working::{
    CancelWhy, End, GiveUpWhy, LotProof, Moment, Next, PRICE_CHANGES, Stage, Working, lot_proof, shrink_waiting_exits,
};
