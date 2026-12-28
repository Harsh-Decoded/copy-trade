//! The rules of mirroring that a person can change (rule 22 of part 5), the same for every client.

use std::time::Duration;

use jiff::civil::Time;
use rust_decimal::Decimal;

use super::{IntradayStops, LIMIT_PERCENT, OPENING_ORDERS_A_MINUTE, Side};

/// How long an entry that has to wait may still go out, unless a person changed it.
const ENTRY_WAITS: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorRules {
    /// How far past the last price a limit goes.
    pub limit_percent: Decimal,
    /// For each client.
    pub opening_orders_a_minute: usize,
    /// After this an entry that could not go out is given up.
    pub entry_waits: Duration,
    pub intraday_stops: IntradayStops,
}

impl Default for MirrorRules {
    fn default() -> Self {
        Self {
            limit_percent: LIMIT_PERCENT,
            opening_orders_a_minute: OPENING_ORDERS_A_MINUTE,
            entry_waits: ENTRY_WAITS,
            intraday_stops: IntradayStops::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadRule {
    #[error("Use 0.1 to 10 percent with at most two decimals.")]
    LimitPercent,
    #[error("Use 1 to 200 orders.")]
    OpeningOrders,
    #[error("Use 5 to 300 seconds.")]
    EntryWaits,
    #[error("Use a time from 09:15 to 15:45.")]
    IntradayStop,
}

impl MirrorRules {
    pub fn check_limit_percent(percent: Decimal) -> Result<Decimal, BadRule> {
        let is_allowed = percent >= Decimal::new(1, 1) && percent <= Decimal::TEN && percent.normalize().scale() <= 2;
        if is_allowed { Ok(percent.normalize()) } else { Err(BadRule::LimitPercent) }
    }

    pub fn check_opening_orders(orders: u32) -> Result<usize, BadRule> {
        if (1..=200).contains(&orders) { Ok(orders as usize) } else { Err(BadRule::OpeningOrders) }
    }

    pub fn check_entry_waits(seconds: u32) -> Result<Duration, BadRule> {
        if (5..=300).contains(&seconds) {
            Ok(Duration::from_secs(u64::from(seconds)))
        } else {
            Err(BadRule::EntryWaits)
        }
    }

    pub fn check_intraday_stop(time: Time) -> Result<Time, BadRule> {
        let (first, last) = (Time::constant(9, 15, 0, 0), Time::constant(15, 45, 0, 0));
        if (first..=last).contains(&time) { Ok(time) } else { Err(BadRule::IntradayStop) }
    }
}

/// The prices of a contract at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Quote {
    pub last: Option<Decimal>,
    /// The best buyer.
    pub bid: Option<Decimal>,
    /// The best seller.
    pub ask: Option<Decimal>,
}

impl Quote {
    /// Where an order would have filled at once: at the best price on the other side, else at the last price.
    pub fn price_for(self, side: Side) -> Option<Decimal> {
        let other_side = match side {
            Side::Buy => self.ask,
            Side::Sell => self.bid,
        };
        other_side.or(self.last)
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn dec(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    #[test]
    fn rule_9_a_pretend_order_fills_at_the_best_price_on_the_other_side() {
        let quote = Quote { last: Some(dec("84.10")), bid: Some(dec("84.05")), ask: Some(dec("84.20")) };
        assert_eq!(quote.price_for(Side::Buy), Some(dec("84.20")));
        assert_eq!(quote.price_for(Side::Sell), Some(dec("84.05")));
        let only_last = Quote { last: Some(dec("84.10")), ..Quote::default() };
        assert_eq!(only_last.price_for(Side::Buy), Some(dec("84.10")));
        assert_eq!(Quote::default().price_for(Side::Buy), None);
    }

    #[test]
    fn rule_22_only_sensible_rules_are_taken() {
        assert_eq!(MirrorRules::check_limit_percent(dec("0.10")), Ok(dec("0.1")));
        for wrong in [dec("0.09"), dec("10.01"), dec("2.005"), dec("-2")] {
            assert_eq!(MirrorRules::check_limit_percent(wrong), Err(BadRule::LimitPercent));
        }
        assert_eq!(MirrorRules::check_opening_orders(200), Ok(200));
        assert_eq!(MirrorRules::check_opening_orders(0), Err(BadRule::OpeningOrders));
        assert_eq!(MirrorRules::check_entry_waits(5), Ok(Duration::from_secs(5)));
        assert_eq!(MirrorRules::check_entry_waits(301), Err(BadRule::EntryWaits));
        assert!(MirrorRules::check_intraday_stop(Time::constant(15, 14, 0, 0)).is_ok());
        assert_eq!(MirrorRules::check_intraday_stop(Time::constant(15, 46, 0, 0)), Err(BadRule::IntradayStop));
    }
}
