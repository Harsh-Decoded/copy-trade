//! What a client should hold next to the master's position, whatever happened before (brief of part 7, rule 2). The
//! mirroring itself goes trade by trade; this is what its result is compared with.

use super::size::{cut_to_largest, multiple_target};
use super::{ClientSettings, Contract, Product, Segment, Size};

impl ClientSettings {
    /// None when this is not mirrored to the client now: switched off, another segment or product, or no contract in
    /// today's list. With fixed lots only the app knows how many master orders there were, so `target`, what it last
    /// gave, stands as long as the master holds the contract. `product` is the master's.
    pub fn should_hold(
        &self,
        segment: Segment,
        product: Product,
        master: i64,
        target: i64,
        contract: Option<&Contract>,
    ) -> Option<i64> {
        let is_mirrored = self.is_on && self.segments.contains(&segment) && self.products.contains(&product);
        let lot = contract.filter(|_| is_mirrored)?.lot();
        let wanted = match self.size {
            Size::Multiple(size) => multiple_target(master, size, lot, self.rounding, self.at_least_one_lot),
            Size::FixedLots(_) if master == 0 => 0,
            Size::FixedLots(_) => target,
        };
        let should = cut_to_largest(wanted, self.largest_position, lot);
        Some(if self.is_long_only(product) { should.max(0) } else { should })
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::*;
    use crate::mirroring::{Multiple, Rounding};

    fn client(size: Size) -> ClientSettings {
        ClientSettings {
            is_on: true,
            size,
            rounding: Rounding::Down,
            at_least_one_lot: false,
            largest_position: Some(520),
            largest_order: None,
            segments: [Segment::NseFo, Segment::NseCash].into(),
            products: [Product::Nrml, Product::Cnc].into(),
            other_product: None,
        }
    }

    fn lot(lot: i64) -> Contract {
        Contract::new(lot, Decimal::new(5, 2), None).unwrap()
    }

    #[test]
    fn rule_2_the_masters_position_times_the_size_in_whole_lots_up_to_the_largest_position() {
        let one_and_a_half = client(Size::Multiple(Multiple::new(Decimal::new(15, 1)).unwrap()));
        let should = |master| one_and_a_half.should_hold(Segment::NseFo, Product::Nrml, master, 0, Some(&lot(65)));
        assert_eq!((should(130), should(-65), should(0)), (Some(195), Some(-65), Some(0)));
        assert_eq!(should(-1300), Some(-520), "cut to the largest position");
        let short_shares = one_and_a_half.should_hold(Segment::NseCash, Product::Cnc, -100, 0, Some(&lot(1)));
        assert_eq!(short_shares, Some(0), "delivery is never sold short");
    }

    #[test]
    fn rule_2_with_fixed_lots_it_is_what_the_app_last_gave_while_the_master_holds() {
        let fixed = client(Size::FixedLots(2));
        let should = |master, target| fixed.should_hold(Segment::NseFo, Product::Nrml, master, target, Some(&lot(65)));
        assert_eq!((should(650, 260), should(650, 0), should(0, 260)), (Some(260), Some(0), Some(0)));
    }

    #[test]
    fn what_is_not_mirrored_to_the_client_has_no_answer() {
        let on = client(Size::FixedLots(1));
        let contract = lot(65);
        assert_eq!(on.should_hold(Segment::BseFo, Product::Nrml, 20, 20, Some(&contract)), None);
        assert_eq!(on.should_hold(Segment::NseFo, Product::Mis, 65, 65, Some(&contract)), None);
        assert_eq!(on.should_hold(Segment::NseFo, Product::Nrml, 65, 65, None), None);
        let off = ClientSettings { is_on: false, ..on };
        assert_eq!(off.should_hold(Segment::NseFo, Product::Nrml, 65, 65, Some(&contract)), None);
    }
}
