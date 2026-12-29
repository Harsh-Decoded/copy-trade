//! Which trades may go to the clients (rules 13, 14 and 17). A trade counts for the master at once; only handing it on
//! waits.

use std::collections::BTreeSet;

use jiff::civil::Date;

use crate::master_file::TradedContract;
use crate::mirroring::Product;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Waiting {
    /// The day whose earlier positions were compared with the broker's list, or which a person let go on without.
    pub compared_on: Option<Date>,
    /// Contracts a person must decide about.
    pub contracts: BTreeSet<(TradedContract, Product)>,
}

impl Waiting {
    pub fn may_pass_on(&self, contract: &TradedContract, product: Product, today: Date) -> bool {
        self.compared_on == Some(today) && !self.contracts.contains(&(contract.clone(), product))
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{NIFTY, NIFTY_FUTURE, TODAY, contracts};
    use super::*;

    #[test]
    fn rule_13_nothing_is_passed_on_before_the_comparison_of_the_day_and_then_only_open_contracts_wait() {
        let contracts = contracts();
        let contract = |(segment, number)| contracts.numbered(segment, number).unwrap().contract.clone();
        let (option, future) = (contract(NIFTY), contract(NIFTY_FUTURE));
        let mut waiting = Waiting { compared_on: TODAY.yesterday().ok(), contracts: BTreeSet::new() };
        assert!(!waiting.may_pass_on(&future, Product::Nrml, TODAY));
        waiting.compared_on = Some(TODAY);
        waiting.contracts.insert((option.clone(), Product::Nrml));
        assert!(waiting.may_pass_on(&future, Product::Nrml, TODAY));
        assert!(!waiting.may_pass_on(&option, Product::Nrml, TODAY));
        assert!(waiting.may_pass_on(&option, Product::Mis, TODAY), "held in another way");
        waiting.contracts.clear();
        assert!(waiting.may_pass_on(&option, Product::Nrml, TODAY));
    }
}
