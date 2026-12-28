//! What is traded: the segment, the product and the numbers the exchange sets for a contract.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// The four segments of the first version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Segment {
    NseFo,
    BseFo,
    NseCash,
    BseCash,
}

impl Segment {
    pub const ALL: [Segment; 4] = [Segment::NseFo, Segment::BseFo, Segment::NseCash, Segment::BseCash];

    /// As people say it.
    pub const fn words(self) -> &'static str {
        match self {
            Segment::NseFo => "NSE F&O",
            Segment::BseFo => "BSE F&O",
            Segment::NseCash => "NSE cash",
            Segment::BseCash => "BSE cash",
        }
    }

    pub const fn is_cash(self) -> bool {
        matches!(self, Segment::NseCash | Segment::BseCash)
    }

    /// Trade files do not say how a trade is held: F&O counts as NRML, cash as CNC (part 3, rule 11).
    pub const fn product_of_files(self) -> Product {
        if self.is_cash() { Product::Cnc } else { Product::Nrml }
    }
}

/// How a position is held at the broker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Product {
    /// F&O kept overnight.
    Nrml,
    /// Intraday: the broker closes it before the market closes.
    Mis,
    /// Delivery: only shares that are held can be sold.
    Cnc,
}

impl Product {
    pub const ALL: [Product; 3] = [Product::Nrml, Product::Mis, Product::Cnc];

    /// As people and brokers write it.
    pub const fn words(self) -> &'static str {
        match self {
            Product::Nrml => "NRML",
            Product::Mis => "MIS",
            Product::Cnc => "CNC",
        }
    }
}

/// The numbers of one contract that the rules need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    lot: i64,
    price_step: Decimal,
    freeze: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadContract {
    #[error("The lot size must be at least 1.")]
    Lot,
    #[error("The price step must be above zero.")]
    PriceStep,
    #[error("The freeze quantity must be above zero.")]
    Freeze,
}

impl Contract {
    /// `freeze` is the quantity from which the exchange refuses an order; None when the exchange sets none.
    pub fn new(lot: i64, price_step: Decimal, freeze: Option<i64>) -> Result<Self, BadContract> {
        if lot < 1 {
            return Err(BadContract::Lot);
        }
        if price_step <= Decimal::ZERO {
            return Err(BadContract::PriceStep);
        }
        if freeze.is_some_and(|units| units < 1) {
            return Err(BadContract::Freeze);
        }
        Ok(Self { lot, price_step, freeze })
    }

    pub fn lot(&self) -> i64 {
        self.lot
    }

    pub fn price_step(&self) -> Decimal {
        self.price_step
    }

    pub fn freeze(&self) -> Option<i64> {
        self.freeze
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contract_without_sensible_numbers_is_refused() {
        let step = Decimal::new(5, 2);
        assert!(Contract::new(65, step, Some(1801)).is_ok());
        assert_eq!(Contract::new(0, step, None), Err(BadContract::Lot));
        assert_eq!(Contract::new(65, Decimal::ZERO, None), Err(BadContract::PriceStep));
        assert_eq!(Contract::new(65, step, Some(0)), Err(BadContract::Freeze));
    }
}
