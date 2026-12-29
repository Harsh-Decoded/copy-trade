//! From a change of position to orders: splitting, the limit price, lots, and the brake on opening orders.

use std::collections::VecDeque;
use std::time::Duration;

use rust_decimal::Decimal;

use super::{ClientSettings, Contract, Side};

/// How far past the last price a limit order goes, in percent (decision 0003).
pub const LIMIT_PERCENT: Decimal = Decimal::TWO;
/// Opening orders that one client gets in one minute, against a runaway loop (rule 17).
pub const OPENING_ORDERS_A_MINUTE: usize = 30;
const ONE_MINUTE: Duration = Duration::from_secs(60);

/// The quantity of one order: units above zero buy, below zero sell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderSize {
    pub units: i64,
    /// False for an exit, which is never held back.
    pub opens: bool,
}

impl OrderSize {
    pub fn side(&self) -> Side {
        Side::of(self.units)
    }
}

/// The orders that take a client from what it holds to its target, exits first (rule 7).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OrderPlan {
    orders: Vec<OrderSize>,
}

impl OrderPlan {
    /// `closed` lies between `held` and `target`: the position once only the exits are done.
    pub(crate) fn new(held: i64, closed: i64, target: i64, client: &ClientSettings, contract: &Contract) -> Self {
        let sizes = |units, opens| {
            split(units, contract, client.largest_order).into_iter().map(move |units| OrderSize { units, opens })
        };
        // Exits are orders of their own: one that also opens could be refused for margin.
        Self { orders: sizes(closed - held, false).chain(sizes(target - closed, true)).collect() }
    }

    pub fn orders(&self) -> &[OrderSize] {
        &self.orders
    }

    /// Keeps every exit and at most `room` entries. The entries left out have to wait; the answer says how many.
    pub fn hold_back_entries(&mut self, room: usize) -> usize {
        let before = self.orders.len();
        let mut entries = 0;
        self.orders.retain(|order| {
            entries += usize::from(order.opens);
            !order.opens || entries <= room
        });
        before - self.orders.len()
    }
}

/// Splits a change below the exchange's freeze quantity and within the client's largest order (rule 15). One lot is
/// the least that can be ordered, so a limit below one lot still gives orders of one lot.
fn split(units: i64, contract: &Contract, largest_order: Option<i64>) -> Vec<i64> {
    let whole_lots = |limit: i64| (limit / contract.lot()).max(1) * contract.lot();
    let below_freeze = contract.freeze().map(|freeze| whole_lots(freeze - 1));
    let within_order = largest_order.map(whole_lots);
    let most = below_freeze.into_iter().chain(within_order).min().unwrap_or(i64::MAX);
    let mut left = units.abs();
    let mut sizes = Vec::new();
    while left > 0 {
        let size = left.min(most);
        sizes.push(units.signum() * size);
        left -= size;
    }
    sizes
}

/// A limit `percent` past the last price, so that the order normally fills at once at the best price on offer. Rounded
/// to the price step away from the market, and never below one step (rule 14).
pub fn limit_price(last: Decimal, side: Side, percent: Decimal, contract: &Contract) -> Decimal {
    let step = contract.price_step();
    let past = last * percent / Decimal::ONE_HUNDRED;
    let price = match side {
        Side::Buy => last + past,
        Side::Sell => last - past,
    };
    let over = price % step;
    let rounded = match side {
        Side::Buy if !over.is_zero() => price - over + step,
        _ => price - over,
    };
    rounded.max(step).normalize()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{units} is not a whole number of lots of {lot}, so no order was made.")]
pub struct NotWholeLots {
    pub units: i64,
    pub lot: i64,
}

/// The quantity as the broker takes it: in lots, without a sign. The only place that turns units into lots (rule 16).
pub fn order_lots(units: i64, contract: &Contract) -> Result<u64, NotWholeLots> {
    let lot = contract.lot();
    if units == 0 || units % lot != 0 {
        return Err(NotWholeLots { units, lot });
    }
    Ok((units / lot).unsigned_abs())
}

/// The opening orders of one client in the last minute. Times are a clock that only runs forward.
#[derive(Debug, Clone, Default)]
pub struct OpeningOrders {
    sent: VecDeque<Duration>,
}

impl OpeningOrders {
    /// How many more may go out now.
    pub fn room(&mut self, now: Duration, a_minute: usize) -> usize {
        while self.sent.front().is_some_and(|sent| now.saturating_sub(*sent) >= ONE_MINUTE) {
            self.sent.pop_front();
        }
        a_minute.saturating_sub(self.sent.len())
    }

    pub fn count(&mut self, now: Duration, orders: usize) {
        self.sent.extend(std::iter::repeat_n(now, orders));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn contract(lot: i64, step: &str, freeze: Option<i64>) -> Contract {
        Contract::new(lot, dec(step), freeze).unwrap()
    }

    #[test]
    fn rule_15_large_orders_stay_below_the_freeze_quantity_and_the_largest_order() {
        let nifty = contract(65, "0.05", Some(1801));
        assert_eq!(split(2600, &nifty, None), [1755, 845]);
        assert_eq!(split(-2600, &nifty, Some(1000)), [-975, -975, -650]);
        assert_eq!(split(0, &nifty, None), []);
        assert_eq!(split(130, &nifty, Some(10)), [65, 65], "never less than one lot");
        assert_eq!(
            split(1800, &contract(75, "0.05", Some(1800)), None),
            [1725, 75],
            "the freeze quantity itself is too much"
        );
        assert_eq!(split(500_000, &contract(1, "0.05", None), None), [500_000]);
    }

    #[test]
    fn rule_14_the_limit_is_two_percent_past_the_last_price() {
        let step = contract(65, "0.05", None);
        let price = |last, side| limit_price(dec(last), side, LIMIT_PERCENT, &step).to_string();
        assert_eq!((price("212.35", Side::Buy), price("212.35", Side::Sell)), ("216.6".into(), "208.1".into()));
        assert_eq!(
            (price("100", Side::Buy), price("100", Side::Sell)),
            ("102".into(), "98".into()),
            "already on a step"
        );
        assert_eq!((price("0.05", Side::Buy), price("0.05", Side::Sell)), ("0.1".into(), "0.05".into()));
        let cash = contract(1, "0.1", None);
        assert_eq!(limit_price(dec("1234.5"), Side::Buy, LIMIT_PERCENT, &cash), dec("1259.2"));
        assert_eq!(limit_price(dec("1234.5"), Side::Sell, LIMIT_PERCENT, &cash), dec("1209.8"));
    }

    #[test]
    fn rule_16_the_broker_gets_whole_lots_or_nothing() {
        let nifty = contract(65, "0.05", None);
        assert_eq!((order_lots(195, &nifty), order_lots(-65, &nifty)), (Ok(3), Ok(1)));
        assert_eq!(order_lots(100, &nifty), Err(NotWholeLots { units: 100, lot: 65 }));
        assert!(order_lots(0, &nifty).is_err());
        assert_eq!(order_lots(12, &contract(1, "0.05", None)), Ok(12), "a share is a lot of one");
    }

    #[test]
    fn rule_17_thirty_opening_orders_a_minute() {
        let mut opening = OpeningOrders::default();
        let at = Duration::from_secs;
        assert_eq!(opening.room(at(0), OPENING_ORDERS_A_MINUTE), 30);
        opening.count(at(0), 20);
        opening.count(at(30), 10);
        assert_eq!(opening.room(at(59), OPENING_ORDERS_A_MINUTE), 0);
        assert_eq!(opening.room(at(60), OPENING_ORDERS_A_MINUTE), 20);
        assert_eq!(opening.room(at(90), OPENING_ORDERS_A_MINUTE), 30);
    }

    #[test]
    fn rule_17_exits_are_never_held_back() {
        let size = |units, opens| OrderSize { units, opens };
        let mut plan = OrderPlan { orders: vec![size(-65, false), size(-65, false), size(-65, true), size(-65, true)] };
        assert_eq!(plan.hold_back_entries(1), 1);
        assert_eq!(plan.orders(), [size(-65, false), size(-65, false), size(-65, true)]);
        assert_eq!(plan.hold_back_entries(0), 1);
        assert_eq!(plan.orders(), [size(-65, false), size(-65, false)]);
    }
}
