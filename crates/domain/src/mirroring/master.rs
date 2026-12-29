//! The master's trades and the net position they make.

use std::collections::HashSet;

use super::Product;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    /// The side of an order that changes a position by `units`.
    pub const fn of(units: i64) -> Self {
        if units < 0 { Side::Sell } else { Side::Buy }
    }

    /// `units` with the sign of this side.
    pub const fn signed(self, units: i64) -> i64 {
        match self {
            Side::Buy => units,
            Side::Sell => -units,
        }
    }
}

/// One executed trade of the master. An order that fills in many pieces makes many trades with the same `order`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MasterTrade {
    pub order: String,
    pub side: Side,
    pub units: i64,
}

/// One trade with the master's net position before and after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MasterStep {
    pub side: Side,
    pub before: i64,
    pub after: i64,
    /// The first trade of its order that leaves the master on this side. A client with a fixed number of lots moves
    /// once for each master order, however many pieces it fills in (rule 3).
    pub is_first_of_order: bool,
}

impl MasterStep {
    /// From long to short or the other way in one trade.
    pub fn turned(&self) -> bool {
        self.before.signum() * self.after.signum() < 0
    }

    /// The master starts, ends or turns a position here, so a waiting client may join again (rule 11).
    pub fn is_fresh_start(&self) -> bool {
        self.before == 0 || self.after == 0 || self.turned()
    }

    /// The master only makes its position smaller.
    pub fn reduces(&self) -> bool {
        self.after.abs() < self.before.abs() && !self.turned()
    }
}

/// The master's net position in one contract and product, counted trade by trade.
#[derive(Debug, Clone, Default)]
pub struct MasterPosition {
    net: i64,
    counted_orders: HashSet<(String, bool)>,
}

impl MasterPosition {
    pub fn net(&self) -> i64 {
        self.net
    }

    /// A change that no trade shows: it is no step for the clients.
    pub fn adjust(&mut self, units: i64, product: Product) {
        self.net += units;
        if product == Product::Cnc {
            // Anything sold beyond this came from shares the master had before.
            self.net = self.net.max(0);
        }
    }

    pub fn apply(&mut self, trade: &MasterTrade, product: Product) -> MasterStep {
        let before = self.net;
        self.adjust(trade.side.signed(trade.units), product);
        let after = self.net;
        let is_first_of_order = after != 0 && self.counted_orders.insert((trade.order.clone(), after > 0));
        MasterStep { side: trade.side, before, after, is_first_of_order }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trade(order: &str, side: Side, units: i64) -> MasterTrade {
        MasterTrade { order: order.to_owned(), side, units }
    }

    #[test]
    fn an_order_that_fills_in_pieces_counts_once_on_each_side() {
        let mut master = MasterPosition::default();
        let first = |step: MasterStep| step.is_first_of_order;
        assert!(first(master.apply(&trade("1", Side::Buy, 65), Product::Nrml)));
        assert!(!first(master.apply(&trade("1", Side::Buy, 65), Product::Nrml)));
        assert!(!first(master.apply(&trade("2", Side::Sell, 130), Product::Nrml)), "flat counts for no side");
        assert!(
            first(master.apply(&trade("2", Side::Sell, 65), Product::Nrml)),
            "the same order turns the master short"
        );
        assert_eq!(master.net(), -65);
    }

    #[test]
    fn delivery_of_the_master_never_goes_short() {
        let mut master = MasterPosition::default();
        let step = master.apply(&trade("1", Side::Sell, 10), Product::Cnc);
        assert_eq!((step.before, step.after), (0, 0));
        let step = master.apply(&trade("2", Side::Buy, 10), Product::Cnc);
        assert_eq!((step.before, step.after), (0, 10));
    }

    #[test]
    fn a_step_knows_whether_the_master_turned_reduced_or_started() {
        let step =
            |before, after| MasterStep { side: Side::of(after - before), before, after, is_first_of_order: true };
        assert!(step(65, -65).turned() && step(65, -65).is_fresh_start() && !step(130, -65).reduces());
        assert!(step(130, 65).reduces() && !step(130, 65).is_fresh_start());
        assert!(step(65, 0).reduces() && step(65, 0).is_fresh_start());
        assert!(step(0, 65).is_fresh_start() && !step(65, 130).is_fresh_start());
    }
}
