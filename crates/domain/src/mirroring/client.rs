//! What one client mirrors, and whether a trade may go out for it now.

use std::collections::BTreeSet;
use std::fmt;

use jiff::civil::Time;

use super::{Product, Rounding, Segment, Size};

/// How one client follows the master.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientSettings {
    pub is_on: bool,
    pub size: Size,
    pub rounding: Rounding,
    /// A size that comes to less than one lot still trades one lot.
    pub at_least_one_lot: bool,
    /// Units; cuts the target.
    pub largest_position: Option<i64>,
    /// Units; only splits an order.
    pub largest_order: Option<i64>,
    pub segments: BTreeSet<Segment>,
    /// The master's products that this client mirrors.
    pub products: BTreeSet<Product>,
    /// The client trades this product, whatever the master's is.
    pub other_product: Option<Product>,
}

impl ClientSettings {
    /// The product of this client's own orders.
    pub fn product_for(&self, master: Product) -> Product {
        self.other_product.unwrap_or(master)
    }

    /// Delivery on either side means the client can only sell shares it has (rule 10).
    pub(super) fn is_long_only(&self, master: Product) -> bool {
        master == Product::Cnc || self.other_product == Some(Product::Cnc)
    }

    /// Whether a master trade may be mirrored for this client. `is_contract_known` is false when the daily contract
    /// list has no lot size for it (rule 19); `now` is the time of day in IST.
    pub fn may_trade(
        &self,
        segment: Segment,
        master: Product,
        is_contract_known: bool,
        stops: &IntradayStops,
        now: Time,
    ) -> MayTrade {
        if stops.is_past(segment, self.product_for(master), now) {
            MayTrade::LeftToBroker
        } else if !is_contract_known {
            MayTrade::No(WhyNot::ContractNotKnown)
        } else if !self.is_on {
            MayTrade::No(WhyNot::SwitchedOff)
        } else if !self.products.contains(&master) {
            MayTrade::No(WhyNot::ProductNotMirrored)
        } else if !self.segments.contains(&segment) {
            MayTrade::No(WhyNot::SegmentNotMirrored)
        } else {
            MayTrade::Yes
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MayTrade {
    Yes,
    /// Entries have stopped for this client, for example after a refused order; exits go on.
    OnlyClose,
    /// Nothing goes out. A missed exit is handed over to a person.
    No(WhyNot),
    /// Too late for an intraday trade: the broker closes the position itself, so nothing is handed over either.
    LeftToBroker,
}

/// Why a master trade is not mirrored for a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WhyNot {
    /// Paused or stopped: nothing goes out for anyone, exits included.
    Paused,
    ContractNotKnown,
    SwitchedOff,
    ProductNotMirrored,
    SegmentNotMirrored,
}

impl fmt::Display for WhyNot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WhyNot::Paused => "Mirroring was paused or stopped",
            WhyNot::ContractNotKnown => "The contract or its lot size is not in today's contract list",
            WhyNot::SwitchedOff => "The client is switched off",
            WhyNot::ProductNotMirrored => "The client does not mirror this product",
            WhyNot::SegmentNotMirrored => "The client does not mirror this segment",
        })
    }
}

/// The last time for intraday (MIS) trades in each segment, in IST (rule 18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntradayStops {
    pub nse_fo: Time,
    pub bse_fo: Time,
    pub nse_cash: Time,
    pub bse_cash: Time,
}

impl Default for IntradayStops {
    fn default() -> Self {
        let stop = Time::constant(15, 14, 0, 0);
        Self { nse_fo: stop, bse_fo: stop, nse_cash: stop, bse_cash: stop }
    }
}

impl IntradayStops {
    pub fn is_past(&self, segment: Segment, product: Product, now: Time) -> bool {
        let stop = match segment {
            Segment::NseFo => self.nse_fo,
            Segment::BseFo => self.bse_fo,
            Segment::NseCash => self.nse_cash,
            Segment::BseCash => self.bse_cash,
        };
        product == Product::Mis && now >= stop
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::time;

    use super::*;

    fn client() -> ClientSettings {
        ClientSettings {
            is_on: true,
            size: Size::FixedLots(1),
            rounding: Rounding::Down,
            at_least_one_lot: false,
            largest_position: None,
            largest_order: None,
            segments: Segment::ALL.into(),
            products: [Product::Nrml, Product::Mis].into(),
            other_product: None,
        }
    }

    fn may(client: &ClientSettings, segment: Segment, product: Product, hour: i8, minute: i8) -> MayTrade {
        client.may_trade(segment, product, true, &IntradayStops::default(), time(hour, minute, 0, 0))
    }

    #[test]
    fn a_client_mirrors_only_its_own_segments_and_products_while_switched_on() {
        let mut c = client();
        assert_eq!(may(&c, Segment::NseFo, Product::Nrml, 10, 0), MayTrade::Yes);
        assert_eq!(may(&c, Segment::NseCash, Product::Cnc, 10, 0), MayTrade::No(WhyNot::ProductNotMirrored));
        c.segments = [Segment::NseCash].into();
        assert_eq!(may(&c, Segment::NseFo, Product::Nrml, 10, 0), MayTrade::No(WhyNot::SegmentNotMirrored));
        c.is_on = false;
        assert_eq!(may(&c, Segment::NseCash, Product::Nrml, 10, 0), MayTrade::No(WhyNot::SwitchedOff));
    }

    #[test]
    fn rule_18_intraday_trades_stop_at_1514_in_each_segment() {
        let c = client();
        for segment in Segment::ALL {
            assert_eq!(may(&c, segment, Product::Mis, 15, 13), MayTrade::Yes);
            assert_eq!(may(&c, segment, Product::Mis, 15, 14), MayTrade::LeftToBroker);
            assert_eq!(may(&c, segment, Product::Nrml, 15, 14), MayTrade::Yes);
        }
        let stops = IntradayStops { bse_fo: time(15, 20, 0, 0), ..Default::default() };
        let at = time(15, 15, 0, 0);
        assert_eq!(c.may_trade(Segment::BseFo, Product::Mis, true, &stops, at), MayTrade::Yes);
        assert_eq!(c.may_trade(Segment::NseFo, Product::Mis, true, &stops, at), MayTrade::LeftToBroker);
    }

    #[test]
    fn the_clients_own_product_decides_what_intraday_and_delivery_mean() {
        let mut c = client();
        c.other_product = Some(Product::Mis);
        assert_eq!(c.product_for(Product::Nrml), Product::Mis);
        assert_eq!(may(&c, Segment::NseFo, Product::Nrml, 15, 14), MayTrade::LeftToBroker);
        c.other_product = Some(Product::Nrml);
        assert_eq!(may(&c, Segment::NseFo, Product::Mis, 15, 14), MayTrade::Yes);
        assert!(!c.is_long_only(Product::Mis) && c.is_long_only(Product::Cnc));
        c.other_product = Some(Product::Cnc);
        assert!(c.is_long_only(Product::Mis));
    }

    #[test]
    fn rule_19_nothing_is_mirrored_for_a_contract_that_is_not_known() {
        let answer =
            client().may_trade(Segment::NseFo, Product::Nrml, false, &IntradayStops::default(), time(10, 0, 0, 0));
        assert_eq!(answer, MayTrade::No(WhyNot::ContractNotKnown));
        assert!(WhyNot::ContractNotKnown.to_string().contains("contract list"));
    }
}
