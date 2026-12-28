//! What a client earned or lost in one contract (rule 23 of part 5), on average prices.

use rust_decimal::Decimal;

/// The filled orders of one client in one contract and product, as money.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ledger {
    /// Filled and still open, with its sign.
    pub units: i64,
    /// What a unit counts from: the average price paid, or since a new day the last price of the day before.
    pub average: Decimal,
    /// Earned or lost today by closing.
    pub closed_today: Decimal,
}

impl Ledger {
    /// Counts a filled order: units above zero were bought, below zero sold.
    #[must_use]
    pub fn fill(self, units: i64, price: Decimal) -> Self {
        let closing = self.closes(units);
        let closed_today = self.closed_today - Decimal::from(closing) * (price - self.average);
        let (kept, opening) = (self.units + closing, units - closing);
        let average = match (kept, opening) {
            (0, 0) => Decimal::ZERO,
            (_, 0) => self.average,
            (0, _) => price,
            _ => {
                let paid = Decimal::from(kept) * self.average + Decimal::from(opening) * price;
                paid / Decimal::from(kept + opening)
            }
        };
        Self { units: kept + opening, average, closed_today }
    }

    /// The app no longer counts a part of the position: a person closes it at the broker, so its result is not known.
    #[must_use]
    pub fn forget(self, units: i64) -> Self {
        let left = self.units + self.closes(units);
        Self { units: left, average: if left == 0 { Decimal::ZERO } else { self.average }, ..self }
    }

    /// The part of a change that makes the position smaller, with the sign of the change.
    fn closes(self, units: i64) -> i64 {
        if self.units.signum() * units.signum() >= 0 { 0 } else { units.signum() * units.abs().min(self.units.abs()) }
    }

    /// What closing everything at the last price would bring.
    pub fn open(self, last: Decimal) -> Decimal {
        Decimal::from(self.units) * (last - self.average)
    }

    /// A new day counts from the last price known; without one from the average as before.
    #[must_use]
    pub fn new_day(self, last: Option<Decimal>) -> Self {
        let average = last.filter(|_| self.units != 0).unwrap_or(self.average);
        Self { average, closed_today: Decimal::ZERO, ..self }
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn after(fills: &[(i64, Decimal)]) -> Ledger {
        fills.iter().fold(Ledger::default(), |ledger, (units, price)| ledger.fill(*units, *price))
    }

    fn dec(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    #[test]
    fn adding_makes_the_average() {
        let ledger = after(&[(65, dec("100")), (65, dec("110"))]);
        assert_eq!(ledger, Ledger { units: 130, average: dec("105"), closed_today: dec("0") });
        assert_eq!(ledger.open(dec("107")), dec("260"));
    }

    #[test]
    fn closing_a_part_books_its_result_and_keeps_the_average() {
        let ledger = after(&[(130, dec("100")), (-65, dec("104"))]);
        assert_eq!(ledger, Ledger { units: 65, average: dec("100"), closed_today: dec("260") });
    }

    #[test]
    fn a_sold_position_earns_when_the_price_falls() {
        let ledger = after(&[(-130, dec("46.30"))]);
        assert_eq!(ledger.open(dec("41.10")), dec("676"));
        assert_eq!(ledger.fill(130, dec("41.10")).closed_today, dec("676"));
    }

    #[test]
    fn a_fill_that_turns_the_position_starts_a_new_average() {
        let ledger = after(&[(65, dec("100")), (-130, dec("90"))]);
        assert_eq!(ledger, Ledger { units: -65, average: dec("90"), closed_today: dec("-650") });
    }

    #[test]
    fn a_part_left_open_is_not_counted_any_more() {
        let ledger = after(&[(130, dec("100"))]).forget(-65);
        assert_eq!(ledger, Ledger { units: 65, average: dec("100"), closed_today: dec("0") });
        assert_eq!(ledger.forget(-65), Ledger::default());
    }

    #[test]
    fn a_new_day_counts_from_the_last_price() {
        let ledger = after(&[(130, dec("100")), (-65, dec("104"))]).new_day(Some(dec("103")));
        assert_eq!(ledger, Ledger { units: 65, average: dec("103"), closed_today: dec("0") });
        assert_eq!(after(&[(65, dec("100"))]).new_day(None).average, dec("100"));
    }
}
