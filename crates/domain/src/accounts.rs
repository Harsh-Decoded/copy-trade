//! The client accounts (brief of part 4; the rule numbers in this module are its numbers).

use std::collections::BTreeSet;
use std::fmt;

use jiff::{SignedDuration, Timestamp};
use rust_decimal::Decimal;

use crate::master_file::{AccountCode, BadAccountCode};
use crate::mirroring::{Product, Segment};

/// What XTS calls a dealer's own account in place of a client code (rule 10).
const PRO_CODE: &str = "*****";
/// Funds older than this show their time (rule 17).
const FUNDS_STAY_FRESH: SignedDuration = SignedDuration::from_mins(3);

/// Below this many rupees a new client's funds are marked Low until a person writes another amount (rule 17).
pub const LOW_FUNDS_START: Decimal = Decimal::from_parts(10_000, 0, 0, false, 0);

/// Whose account the orders of a client go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Account {
    /// An account with a client code. Large and small letters are the same.
    Client(AccountCode),
    /// The dealer's own account.
    Pro,
}

impl Account {
    pub fn parse(is_pro: bool, code: &str) -> Result<Self, BadAccountCode> {
        if is_pro { Ok(Account::Pro) } else { AccountCode::parse(code).map(Account::Client) }
    }

    /// The code that is stored; None for the dealer's own account.
    pub fn code(&self) -> Option<&str> {
        match self {
            Account::Client(code) => Some(code.as_str()),
            Account::Pro => None,
        }
    }

    /// The client that a dealer's calls name.
    pub fn at_broker(&self) -> &str {
        self.code().unwrap_or(PRO_CODE)
    }

    /// Whether the account belongs to a log in with these client codes (rule 12). None when the log in does not say,
    /// so that only reading the funds can tell.
    pub fn belongs_to(&self, codes: &[String]) -> Option<bool> {
        match self {
            _ if codes.is_empty() => None,
            // A dealer's list names the clients, not the dealer's own account.
            Account::Pro => None,
            Account::Client(code) => Some(codes.iter().any(|known| known.trim().eq_ignore_ascii_case(code.as_str()))),
        }
    }
}

/// Such as "TC0101", or "PRO" for the dealer's own account.
impl fmt::Display for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code().unwrap_or("PRO"))
    }
}

/// Why the segments and products of a client cannot be used (rule 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadChoice {
    #[error("Tick at least one segment.")]
    NoSegment,
    #[error("Tick at least one product.")]
    NoProduct,
    #[error("CNC is only for shares. Take away the F&O segments or choose another product.")]
    DeliveryForFo,
}

/// Checks the choices of a client against each other (rule 15).
pub fn check_choices(
    segments: &BTreeSet<Segment>,
    products: &BTreeSet<Product>,
    other_product: Option<Product>,
) -> Result<(), BadChoice> {
    if segments.is_empty() {
        Err(BadChoice::NoSegment)
    } else if products.is_empty() {
        Err(BadChoice::NoProduct)
    } else if other_product == Some(Product::Cnc) && segments.iter().any(|segment| !segment.is_cash()) {
        Err(BadChoice::DeliveryForFo)
    } else {
        Ok(())
    }
}

/// The funds of a client as the broker last gave them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Funds {
    pub available: Decimal,
    pub at: Timestamp,
}

impl Funds {
    /// Only a warning: a low amount stops nothing.
    pub fn is_low(&self, below: Decimal) -> bool {
        self.available < below
    }

    pub fn is_old(&self, now: Timestamp) -> bool {
        now.duration_since(self.at) > FUNDS_STAY_FRESH
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(code: &str) -> Account {
        Account::parse(false, code).unwrap()
    }

    #[test]
    fn rule_11_large_and_small_letters_are_the_same_account() {
        assert_eq!(client(" tc0101 "), client("TC0101"));
        assert_ne!(client("TC0101"), client("TC0102"));
        assert!(Account::parse(false, "").is_err());
    }

    #[test]
    fn rule_10_a_dealers_own_account_has_no_client_code() {
        let pro = Account::parse(true, "whatever stands in the field").unwrap();
        assert_eq!((pro.code(), pro.at_broker(), pro.to_string()), (None, "*****", "PRO".to_owned()));
        assert_eq!((client("tc1").code(), client("tc1").at_broker()), (Some("TC1"), "TC1"));
    }

    #[test]
    fn rule_12_a_client_code_belongs_to_a_log_in_that_names_it() {
        let codes = ["TC0101".to_owned(), "tc0102 ".to_owned()];
        assert_eq!(client("tc0102").belongs_to(&codes), Some(true));
        assert_eq!(client("TC0103").belongs_to(&codes), Some(false));
        assert_eq!(client("TC0103").belongs_to(&[]), None, "a dealer's log in without a list");
        assert_eq!(Account::Pro.belongs_to(&codes), None);
    }

    #[test]
    fn rule_15_impossible_choices_are_refused() {
        let all = BTreeSet::from(Segment::ALL);
        let shares = BTreeSet::from([Segment::NseCash, Segment::BseCash]);
        let products = BTreeSet::from([Product::Nrml]);
        assert_eq!(check_choices(&all, &products, None), Ok(()));
        assert_eq!(check_choices(&all, &products, Some(Product::Mis)), Ok(()));
        assert_eq!(check_choices(&all, &products, Some(Product::Cnc)), Err(BadChoice::DeliveryForFo));
        assert_eq!(check_choices(&shares, &products, Some(Product::Cnc)), Ok(()));
        assert_eq!(check_choices(&BTreeSet::new(), &products, None), Err(BadChoice::NoSegment));
        assert_eq!(check_choices(&all, &BTreeSet::new(), None), Err(BadChoice::NoProduct));
    }

    #[test]
    fn rule_17_low_funds_are_below_the_amount_and_old_ones_older_than_three_minutes() {
        let at: Timestamp = "2026-12-28T05:16:00Z".parse().unwrap();
        let funds = Funds { available: Decimal::from(9_999), at };
        assert!(funds.is_low(LOW_FUNDS_START) && !funds.is_low(Decimal::from(9_999)));
        let after = |secs| at.checked_add(SignedDuration::from_secs(secs)).unwrap();
        assert!(!funds.is_old(after(180)) && funds.is_old(after(181)));
    }
}
