//! Trades that counted and no longer stand in the broker's list (rule 17). A shorter answer alone never removes one.

use std::collections::{HashMap, HashSet};

use jiff::{SignedDuration, Timestamp};

use super::sorting::TradeKey;

/// How long a trade must be missing before a person is asked.
const ASKED_AFTER: SignedDuration = SignedDuration::from_secs(10);

/// Since when each trade of today is missing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Missing {
    since: HashMap<TradeKey, Timestamp>,
}

impl Missing {
    /// Takes one whole list in and gives the trades that are missing long enough to ask a person. `counted` are today's
    /// trades of the master that count, without those a person decided to keep.
    pub fn look(
        &mut self,
        counted: impl IntoIterator<Item = TradeKey>,
        in_list: &HashSet<TradeKey>,
        now: Timestamp,
    ) -> Vec<TradeKey> {
        let before = std::mem::take(&mut self.since);
        let missing = counted.into_iter().filter(|key| !in_list.contains(key));
        self.since = missing.map(|key| (key.clone(), before.get(&key).copied().unwrap_or(now))).collect();
        let is_long = |since: &Timestamp| now.duration_since(*since) >= ASKED_AFTER;
        self.since.iter().filter(|(_, since)| is_long(since)).map(|(key, _)| key.clone()).collect()
    }

    /// Whether the last list did not have it, also while it is too early to ask about it.
    pub fn is_gone(&self, key: &TradeKey) -> bool {
        self.since.contains_key(key)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{NIFTY, contracts};
    use super::*;
    use crate::mirroring::Side;

    fn key(number: &str) -> TradeKey {
        let contract = contracts().numbered(NIFTY.0, NIFTY.1).unwrap().contract.clone();
        TradeKey { contract, side: Side::Buy, number: number.to_owned() }
    }

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_798_430_000 + second).unwrap()
    }

    #[test]
    fn rule_17_a_trade_that_is_missing_for_ten_seconds_is_asked_about() {
        let mut missing = Missing::default();
        let counted = [key("1"), key("2")];
        let list = HashSet::from([key("1")]);
        assert_eq!(missing.look(counted.clone(), &list, at(0)), []);
        assert_eq!(missing.look(counted.clone(), &list, at(9)), []);
        assert!(missing.is_gone(&key("2")) && !missing.is_gone(&key("1")), "it is not clear yet what this means");
        assert_eq!(missing.look(counted.clone(), &list, at(10)), [key("2")]);
        assert_eq!(missing.look(counted, &list, at(60)), [key("2")], "until a person decides");
    }

    #[test]
    fn rule_17_one_empty_or_shorter_answer_changes_nothing() {
        let mut missing = Missing::default();
        let counted = [key("1"), key("2")];
        let whole = HashSet::from(counted.clone());
        assert_eq!(missing.look(counted.clone(), &HashSet::new(), at(0)), []);
        assert_eq!(missing.look(counted.clone(), &whole, at(1)), [], "it came back");
        assert_eq!(missing.look(counted.clone(), &HashSet::new(), at(9)), []);
        assert_eq!(missing.look(counted, &HashSet::new(), at(12)), [], "the time starts again");
    }
}
