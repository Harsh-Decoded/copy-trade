//! The price connection: when it is opened again, what it follows and when a price is old (brief of part 4; the rule
//! numbers in this module are its numbers).

use std::collections::{BTreeSet, VecDeque};

use jiff::{SignedDuration, Timestamp};

/// At most this many instruments go in one subscription request, and two requests are at least this far apart: brokers
/// refuse more (rule 18).
pub const INSTRUMENTS_A_REQUEST: usize = 100;
pub const BETWEEN_REQUESTS: SignedDuration = SignedDuration::from_secs(10);
/// What a key may follow when the broker does not say otherwise (rule 18).
pub const USUAL_LIMIT: usize = 500;
/// The waits before the connection is opened again, in seconds; the last one repeats (rule 19).
const WAITS: [i64; 6] = [1, 2, 4, 8, 16, 30];
/// So many ends within this time stop the connection until a person acts (rule 19).
const ENDS_THAT_STOP: usize = 3;
const ENDS_WITHIN: SignedDuration = SignedDuration::from_mins(10);

/// How long to wait before try number `tries_before` + 1 in a row (rule 19).
pub fn wait_before(tries_before: usize) -> SignedDuration {
    SignedDuration::from_secs(WAITS[tries_before.min(WAITS.len() - 1)])
}

/// How long to wait before a subscription request that was refused for coming too soon goes again.
pub fn wait_after_refusals(refusals: u32) -> SignedDuration {
    match refusals {
        0 | 1 => SignedDuration::from_secs(10),
        2 => SignedDuration::from_secs(20),
        3 => SignedDuration::from_secs(40),
        _ => SignedDuration::from_secs(60),
    }
}

/// The ends of a connection that had been open, to see when it is too unsteady to go on (rule 19).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ends(VecDeque<Timestamp>);

impl Ends {
    /// Notes an end; true when the connection must stop now.
    pub fn note(&mut self, at: Timestamp) -> bool {
        self.0.push_back(at);
        if self.0.len() > ENDS_THAT_STOP {
            self.0.pop_front();
        }
        self.0.len() == ENDS_THAT_STOP && self.0.front().is_some_and(|first| at.duration_since(*first) <= ENDS_WITHIN)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// What the next subscription request asks for: wanted instruments that are not followed yet, held ones first, at most
/// `limit` in all (rule 18). Both lists are in the order in which they matter.
pub fn next_request<T: Copy + Ord>(held: &[T], traded: &[T], followed: &BTreeSet<T>, limit: usize) -> Vec<T> {
    let room = limit.saturating_sub(followed.len()).min(INSTRUMENTS_A_REQUEST);
    let mut chosen = BTreeSet::new();
    let new = held.iter().chain(traded).copied().filter(|one| !followed.contains(one) && chosen.insert(*one));
    new.take(room).collect()
}

/// The followed instruments to give up so that held ones find room (rule 18): the master traded them today and holds
/// them no more.
pub fn to_give_up<T: Copy + Ord>(held: &[T], followed: &BTreeSet<T>, limit: usize) -> Vec<T> {
    let held: BTreeSet<T> = held.iter().copied().collect();
    let missing = held.difference(followed).count();
    let room = limit.saturating_sub(followed.len());
    followed.difference(&held).copied().take(missing.saturating_sub(room)).take(INSTRUMENTS_A_REQUEST).collect()
}

/// Whether a price may be used: only while the connection it came over is open (rule 20).
pub fn is_live(is_connected: bool, connected_since: Option<Timestamp>, price_at: Timestamp) -> bool {
    is_connected && connected_since.is_some_and(|since| price_at >= since)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> Timestamp {
        Timestamp::from_second(1_798_430_000 + secs).unwrap()
    }

    #[test]
    fn rule_19_the_waits_grow_from_one_second_to_thirty() {
        let waits: Vec<i64> = (0..8).map(|tries| wait_before(tries).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
        let refused: Vec<i64> = (1..6).map(|refusals| wait_after_refusals(refusals).as_secs()).collect();
        assert_eq!(refused, [10, 20, 40, 60, 60]);
    }

    #[test]
    fn rule_19_three_ends_within_ten_minutes_stop_the_connection() {
        let mut ends = Ends::default();
        assert!(!ends.note(at(0)) && !ends.note(at(300)));
        assert!(!ends.note(at(601)), "the first end was more than ten minutes ago");
        assert!(ends.note(at(899)), "300, 601 and 899");
        ends.clear();
        assert!(!ends.note(at(900)));
    }

    #[test]
    fn rule_18_held_contracts_are_followed_first_up_to_the_limit_of_the_key() {
        let followed = BTreeSet::from([1, 2]);
        assert_eq!(next_request(&[2, 5, 4], &[1, 3, 5], &followed, 500), [5, 4, 3]);
        assert_eq!(next_request(&[2, 5, 4], &[1, 3], &followed, 3), [5], "one place is left");
        assert!(next_request(&[5], &[3], &followed, 2).is_empty());
        let many: Vec<i32> = (10..300).collect();
        assert_eq!(next_request(&many, &[], &followed, 500).len(), INSTRUMENTS_A_REQUEST);
    }

    #[test]
    fn rule_18_a_contract_that_was_only_traded_gives_way_to_a_held_one() {
        let followed = BTreeSet::from([1, 2, 3]);
        assert_eq!(to_give_up(&[1, 7], &followed, 3), [2]);
        assert!(to_give_up(&[1, 7], &followed, 4).is_empty(), "there is room");
        assert!(to_give_up(&[1, 2, 3, 7], &followed, 3).is_empty(), "held ones never give way");
    }

    #[test]
    fn rule_20_a_price_without_its_live_connection_is_old() {
        assert!(is_live(true, Some(at(0)), at(5)));
        assert!(!is_live(false, Some(at(0)), at(5)));
        assert!(!is_live(true, Some(at(10)), at(5)), "a price of the connection before");
    }
}
