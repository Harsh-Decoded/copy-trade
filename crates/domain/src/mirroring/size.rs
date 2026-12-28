//! From the master's position to a client's target: the size, the rounding and the largest position (rules 1 to 5).

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;

use super::{MasterStep, Side};

/// A multiple of the master from 0.25 to 5, with up to two decimals. Kept in hundredths, so that every quantity is
/// worked out in whole numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Multiple(i64);

const HUNDRED: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadSize {
    #[error("Use a size from 0.25 to 5 with at most two decimals.")]
    Multiple,
    #[error("Use at least 1 lot.")]
    Lots,
}

impl Multiple {
    pub fn new(value: Decimal) -> Result<Self, BadSize> {
        let hundredths = value.checked_mul(Decimal::from(HUNDRED)).filter(Decimal::is_integer);
        match hundredths.and_then(|h| h.to_i64()) {
            Some(h) if (25..=500).contains(&h) => Ok(Self(h)),
            _ => Err(BadSize::Multiple),
        }
    }

    pub fn value(self) -> Decimal {
        Decimal::new(self.0, 2).normalize()
    }
}

/// How large a client trades.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Multiple(Multiple),
    /// This many lots for each master order, whatever its quantity.
    FixedLots(u32),
}

impl Size {
    pub fn fixed_lots(lots: u32) -> Result<Self, BadSize> {
        if lots == 0 { Err(BadSize::Lots) } else { Ok(Size::FixedLots(lots)) }
    }
}

/// What happens to a part of a lot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rounding {
    #[default]
    Down,
    /// To the nearest lot; exactly half a lot goes up.
    Nearest,
}

/// The target for the master's net position times the size, in whole lots.
pub(super) fn multiple_target(
    master_net: i64,
    size: Multiple,
    lot: i64,
    rounding: Rounding,
    at_least_one: bool,
) -> i64 {
    let wanted = master_net.abs() * size.0;
    let one_lot = lot * HUNDRED;
    let lots = match rounding {
        Rounding::Down => wanted / one_lot,
        Rounding::Nearest => (2 * wanted + one_lot) / (2 * one_lot),
    };
    let lots = if lots == 0 && master_net != 0 && at_least_one { 1 } else { lots };
    master_net.signum() * lots * lot
}

/// The target with a fixed number of lots: `units` further with a master order, flat whenever the master is, and never
/// on the opposite side of the master.
pub(super) fn fixed_target(target: i64, step: &MasterStep, units: i64) -> i64 {
    let way = step.after.signum();
    // After a turn the old side is closed first, so counting starts from zero.
    let base = if target.signum() == way { target } else { 0 };
    let moved = match step.side {
        _ if !step.is_first_of_order => base,
        Side::Buy => base + units,
        Side::Sell => base - units,
    };
    if moved.signum() == way { moved } else { 0 }
}

/// The largest position cuts the target to whole lots (rule 5).
pub(super) fn cut_to_largest(target: i64, largest: Option<i64>, lot: i64) -> i64 {
    match largest {
        Some(units) if target.abs() > units => target.signum() * (units / lot * lot),
        _ => target,
    }
}

/// The part of the way from `held` to `target` that makes the position smaller. Never opens, adds or changes sides.
pub(super) fn only_smaller(held: i64, target: i64) -> i64 {
    if held.signum() * target.signum() <= 0 {
        0
    } else if target.abs() < held.abs() {
        target
    } else {
        held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(text: &str) -> Multiple {
        Multiple::new(text.parse().unwrap()).unwrap()
    }

    #[test]
    fn rule_1_a_size_is_from_a_quarter_to_five_with_two_decimals() {
        for good in ["0.25", "1", "1.5", "2.75", "5", "5.00"] {
            assert!(Multiple::new(good.parse().unwrap()).is_ok(), "{good}");
        }
        for bad in ["0", "0.24", "5.01", "-1", "1.255", "10", "79228162514264337593543950335"] {
            assert_eq!(Multiple::new(bad.parse().unwrap()), Err(BadSize::Multiple), "{bad}");
        }
        assert_eq!(times("1.50").value().to_string(), "1.5");
        assert_eq!(Size::fixed_lots(0), Err(BadSize::Lots));
        assert_eq!(Size::fixed_lots(2), Ok(Size::FixedLots(2)));
    }

    #[test]
    fn rule_1_parts_of_a_lot_go_down_or_to_the_nearest_lot() {
        let down = |net, size| multiple_target(net, times(size), 65, Rounding::Down, false);
        let nearest = |net, size| multiple_target(net, times(size), 65, Rounding::Nearest, false);
        assert_eq!((down(130, "1.5"), down(65, "1.5"), down(65, "0.5")), (195, 65, 0));
        assert_eq!((nearest(65, "1.5"), nearest(65, "0.5"), nearest(65, "0.49")), (130, 65, 0));
        assert_eq!((down(-130, "1.5"), nearest(-65, "0.5")), (-195, -65));
    }

    #[test]
    fn at_least_one_lot_never_lets_a_small_size_miss_a_trade() {
        let target = |net| multiple_target(net, times("0.25"), 65, Rounding::Down, true);
        assert_eq!((target(65), target(-65), target(0), target(520)), (65, -65, 0, 130));
    }

    #[test]
    fn rule_5_the_largest_position_cuts_the_target_to_whole_lots() {
        assert_eq!(cut_to_largest(650, Some(300), 65), 260);
        assert_eq!(cut_to_largest(-650, Some(300), 65), -260);
        assert_eq!(cut_to_largest(260, Some(300), 65), 260);
        assert_eq!(cut_to_largest(65, Some(64), 65), 0);
        assert_eq!(cut_to_largest(650, None, 65), 650);
    }

    #[test]
    fn only_smaller_never_opens_adds_or_changes_sides() {
        assert_eq!((only_smaller(130, 65), only_smaller(130, 195), only_smaller(130, -65)), (65, 130, 0));
        assert_eq!((only_smaller(-130, -65), only_smaller(-130, -195), only_smaller(-130, 0)), (-65, -130, 0));
        assert_eq!(only_smaller(0, 65), 0);
    }
}
