//! One order as the broker's order book shows it, in the app's own words. The order book is the only truth about what an
//! order did: an answer to a call says at most that the broker heard it.

use rust_decimal::Decimal;

/// How an order stands at the broker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It can still fill, or the broker calls it something the app does not know: then it counts as open, which never
    /// makes the app send it twice.
    Open,
    Filled,
    Cancelled,
    Refused,
}

impl Standing {
    /// Reads the broker's word for it, whatever its letter case.
    pub fn read(word: &str) -> Self {
        let letters: String = word.chars().filter(char::is_ascii_alphabetic).collect::<String>().to_lowercase();
        match letters.as_str() {
            "filled" => Self::Filled,
            "cancelled" | "canceled" | "expired" => Self::Cancelled,
            "rejected" => Self::Refused,
            _ => Self::Open,
        }
    }

    pub const fn is_over(self) -> bool {
        !matches!(self, Self::Open)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerOrder {
    /// The account it belongs to, as the broker writes it.
    pub account: String,
    /// The broker's number of the order.
    pub order_id: String,
    /// What the program that sent it wrote on it; empty when it wrote nothing.
    pub tag: String,
    /// The exchange's number of the contract.
    pub number: Option<u64>,
    /// Always units, never lots.
    pub units: i64,
    pub filled: i64,
    /// `None` while nothing is filled.
    pub average_price: Option<Decimal>,
    pub standing: Standing,
    /// The broker's word for how it stands.
    pub word: String,
    /// Why it was refused or cancelled, in the broker's words; empty when it says nothing.
    pub reason: String,
}

/// Today's orders of one account.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OrderBook {
    pub orders: Vec<BrokerOrder>,
    /// Rows without a number, a quantity or what is filled. While there is one, an order that is missing is not proof
    /// that it never arrived.
    pub unread: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_brokers_words_and_counts_an_unknown_one_as_open() {
        for (word, standing) in [
            ("Filled", Standing::Filled),
            ("FILLED", Standing::Filled),
            ("Cancelled", Standing::Cancelled),
            ("Canceled", Standing::Cancelled),
            ("Rejected", Standing::Refused),
            ("New", Standing::Open),
            ("PendingNew", Standing::Open),
            ("PartiallyFilled", Standing::Open),
            ("Partially Filled", Standing::Open),
            ("PendingCancel", Standing::Open),
            ("Something else", Standing::Open),
            ("", Standing::Open),
        ] {
            assert_eq!(Standing::read(word), standing, "{word}");
        }
        assert!(Standing::Refused.is_over() && !Standing::Open.is_over());
    }
}
