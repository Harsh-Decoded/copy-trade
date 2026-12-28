//! Which column of a line holds which value. Columns count from 0 here and from 1 on the screen.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::FileKind;
use crate::mirroring::Segment;

/// More columns than any known file has; a higher number is a slip of the finger.
const MOST_COLUMNS: usize = 200;

/// What a column can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    TradeNumber,
    State,
    Symbol,
    Series,
    /// The contract in one word, such as SENSEX26N0581000CE, in files that have no symbol, expiry and strike.
    ContractName,
    Expiry,
    Strike,
    OptionType,
    Side,
    Quantity,
    Price,
    Account,
    /// The buyer's and the seller's account, in files whose lines carry both sides of a trade.
    Buyer,
    Seller,
    Date,
    Time,
    OrderNumber,
    BuyOrderNumber,
    SellOrderNumber,
}

impl Value {
    /// As the screen names it.
    pub const fn words(self) -> &'static str {
        match self {
            Value::TradeNumber => "Trade number",
            Value::State => "State",
            Value::Symbol => "Symbol",
            Value::Series => "Series",
            Value::ContractName => "Contract",
            Value::Expiry => "Expiry",
            Value::Strike => "Strike price",
            Value::OptionType => "Call or put",
            Value::Side => "Side",
            Value::Quantity => "Quantity",
            Value::Price => "Price",
            Value::Account => "Account code",
            Value::Buyer => "Buyer's account code",
            Value::Seller => "Seller's account code",
            Value::Date => "Date",
            Value::Time => "Time",
            Value::OrderNumber => "Order number",
            Value::BuyOrderNumber => "Buyer's order number",
            Value::SellOrderNumber => "Seller's order number",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Separator {
    Comma,
    Pipe,
}

impl Separator {
    pub const fn sign(self) -> char {
        match self {
            Separator::Comma => ',',
            Separator::Pipe => '|',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceUnit {
    Rupees,
    Paise,
}

/// One way in which the lines of a file are written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub separator: Separator,
    pub price_unit: PriceUnit,
    pub columns: BTreeMap<Value, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BadLayout {
    #[error("{} has no column.", .0.words())]
    Missing(Value),
    #[error("{}: write a column from 1 to {MOST_COLUMNS}.", .0.words())]
    TooHigh(Value),
    #[error("{} and {} cannot be the same column.", .0.words(), .1.words())]
    SameColumn(Value, Value),
}

impl Layout {
    fn new(separator: Separator, price_unit: PriceUnit, columns: &[(Value, usize)]) -> Self {
        Self { separator, price_unit, columns: columns.iter().copied().collect() }
    }

    /// The fewest columns a line needs to hold every value.
    pub fn fewest_columns(&self) -> usize {
        self.columns.values().max().map_or(0, |last| last + 1)
    }

    pub fn has(&self, value: Value) -> bool {
        self.columns.contains_key(&value)
    }

    /// Whether every value the app needs has a column of its own.
    pub fn check(&self, usual: &Layout) -> Result<(), BadLayout> {
        for value in usual.columns.keys() {
            if !self.has(*value) {
                return Err(BadLayout::Missing(*value));
            }
        }
        let mut taken: BTreeMap<usize, Value> = BTreeMap::new();
        for (&value, &column) in &self.columns {
            if column >= MOST_COLUMNS {
                return Err(BadLayout::TooHigh(value));
            }
            if let Some(other) = taken.insert(column, value) {
                return Err(BadLayout::SameColumn(other, value));
            }
        }
        Ok(())
    }
}

/// The columns the dealer software usually writes. GETS writes its BSE F&O file in either of two ways. Empty where no
/// sample exists: BSE cash of XTS.
pub fn usual_layouts(kind: FileKind, segment: Segment) -> Vec<Layout> {
    use PriceUnit::{Paise, Rupees};
    use Separator::{Comma, Pipe};
    use Value as V;
    let nse_fo = |account| {
        vec![
            (V::TradeNumber, 0),
            (V::Symbol, 3),
            (V::Expiry, 4),
            (V::Strike, 5),
            (V::OptionType, 6),
            (V::Side, 13),
            (V::Quantity, 14),
            (V::Price, 15),
            (V::Account, account),
            (V::Time, 21),
            (V::OrderNumber, 23),
        ]
    };
    let nse_cash = |account| {
        vec![
            (V::TradeNumber, 0),
            (V::Symbol, 2),
            (V::Series, 3),
            (V::Side, 10),
            (V::Quantity, 11),
            (V::Price, 12),
            (V::Account, account),
            (V::Time, 19),
            (V::OrderNumber, 21),
        ]
    };
    let bse_fo = |buyer, seller| {
        vec![
            (V::TradeNumber, 0),
            (V::Time, 1),
            (V::Symbol, 7),
            (V::Expiry, 8),
            (V::Strike, 9),
            (V::OptionType, 10),
            (V::Price, 14),
            (V::Quantity, 15),
            (V::Buyer, buyer),
            (V::Seller, seller),
            (V::BuyOrderNumber, 33),
            (V::SellOrderNumber, 34),
        ]
    };
    let with_state = |mut columns: Vec<(V, usize)>, state| {
        columns.push((V::State, state));
        vec![Layout::new(Comma, Rupees, &columns)]
    };
    match (kind, segment) {
        (FileKind::Xts, Segment::NseFo) => with_state(nse_fo(17), 1),
        (FileKind::Xts, Segment::BseFo) => with_state(bse_fo(35, 36), 2),
        (FileKind::Xts, Segment::NseCash) => with_state(nse_cash(14), 1),
        (FileKind::Xts, Segment::BseCash) => Vec::new(),
        (FileKind::Gets, Segment::NseFo) => vec![Layout::new(Comma, Rupees, &nse_fo(11))],
        (FileKind::Gets, Segment::NseCash) => vec![Layout::new(Comma, Rupees, &nse_cash(8))],
        (FileKind::Gets, Segment::BseFo) => vec![
            Layout::new(Comma, Rupees, &bse_fo(31, 32)),
            Layout::new(
                Pipe,
                Rupees,
                &[
                    (V::ContractName, 5),
                    (V::Side, 6),
                    (V::Quantity, 7),
                    (V::Price, 8),
                    (V::Date, 12),
                    (V::Time, 13),
                    (V::OrderNumber, 16),
                    (V::Account, 19),
                ],
            ),
        ],
        (FileKind::Gets, Segment::BseCash) => vec![Layout::new(
            Pipe,
            Paise,
            &[
                (V::Symbol, 1),
                (V::TradeNumber, 2),
                (V::Price, 3),
                (V::Quantity, 4),
                (V::Time, 7),
                (V::Date, 8),
                (V::Account, 9),
                (V::Side, 10),
                (V::OrderNumber, 12),
            ],
        )],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_usual_layout_is_sound() {
        for kind in FileKind::ALL {
            for segment in Segment::ALL {
                for layout in usual_layouts(kind, segment) {
                    assert_eq!(layout.check(&layout), Ok(()), "{kind:?} {segment:?}");
                }
            }
        }
        assert!(usual_layouts(FileKind::Xts, Segment::BseCash).is_empty(), "no sample exists");
    }

    #[test]
    fn a_layout_with_a_missing_shared_or_far_column_is_refused() {
        let usual = usual_layouts(FileKind::Xts, Segment::NseFo).remove(0);
        let mut layout = usual.clone();
        layout.columns.insert(Value::Price, 14);
        assert_eq!(layout.check(&usual), Err(BadLayout::SameColumn(Value::Quantity, Value::Price)));
        layout.columns.insert(Value::Price, 200);
        assert_eq!(layout.check(&usual), Err(BadLayout::TooHigh(Value::Price)));
        layout.columns.remove(&Value::Price);
        assert_eq!(layout.check(&usual), Err(BadLayout::Missing(Value::Price)));
        assert_eq!(BadLayout::TooHigh(Value::Price).to_string(), "Price: write a column from 1 to 200.");
    }
}
