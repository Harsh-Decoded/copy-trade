//! What mirroring asks of Market Data: today's contracts, prices, and whether everything is there.

use std::sync::Arc;

use domain::contract_list::{ContractList, ListedContract};
use domain::master_file::TradedContract;
use domain::mirroring::{Quote, Segment};
use domain::price_feed::is_live;
use jiff::civil::Date;

use super::MarketData;
use super::view::{Now, market_data};
use crate::brokers::xts::InstrumentRef;
use crate::status::Mark;

/// The newest price of a contract, and whether it is live. An old one is better than none for a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct KnownPrice {
    pub quote: Quote,
    pub is_live: bool,
}

/// What the check before a start looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FeedFacts {
    pub light: Mark,
    pub is_connected: bool,
    pub clock_behind_ms: Option<i64>,
    /// Segments without a contract list of today.
    pub missing_lists: Vec<Segment>,
}

impl MarketData {
    /// The contracts of `day`; None when no segment of that day is loaded.
    pub(crate) async fn contracts(&self, day: Date) -> Option<Arc<ContractList>> {
        self.shared.state.lock().await.lists.of(day).cloned()
    }

    pub(crate) fn price(&self, contract: &ListedContract) -> KnownPrice {
        let prices = self.shared.prices();
        let instrument = InstrumentRef { segment: contract.contract.segment, instrument_id: contract.number };
        let Some(price) = prices.by_instrument.get(&instrument) else { return KnownPrice::default() };
        let touchline = &price.touchline;
        KnownPrice {
            quote: Quote { last: Some(touchline.last_price), bid: touchline.bid, ask: touchline.ask },
            is_live: is_live(prices.connected_since.is_some(), prices.connected_since, price.received_at),
        }
    }

    /// The contracts that clients hold: their prices are followed too, also when the master holds them no more.
    pub(crate) fn also_follow(&self, contracts: Vec<TradedContract>) {
        let mut also = self.shared.also_followed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *also != contracts {
            *also = contracts;
            self.shared.wake_follower.notify_one();
        }
    }

    /// The contracts that clients hold at the broker, also those that they opened alone.
    pub(crate) fn follow_if_possible(&self, contracts: Vec<TradedContract>) {
        let mut followed = self.shared.followed_if_possible.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *followed != contracts {
            *followed = contracts;
            self.shared.wake_follower.notify_one();
        }
    }

    pub(crate) async fn facts(&self, day: Date) -> FeedFacts {
        let state = self.shared.state.lock().await;
        let now = Now { at: self.commands().clock.now(), days: &self.shared.days };
        let prices = self.shared.prices();
        FeedFacts {
            light: market_data(&state, &prices, &[], &now).light,
            is_connected: prices.connected_since.is_some(),
            clock_behind_ms: prices.clock_behind(),
            missing_lists: state.lists.missing(day),
        }
    }
}
