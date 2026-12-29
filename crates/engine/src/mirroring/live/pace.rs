//! At most ten order calls a second for each log in, whatever they do (rule 7 of part 6).

use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::Instant;

const CALLS: usize = 10;
/// A little more than the second of the rule: the broker counts when a call arrives, not when it leaves.
const WINDOW: Duration = Duration::from_millis(1_100);

#[derive(Debug, Default)]
pub(super) struct Pace(VecDeque<Instant>);

impl Pace {
    /// Counts one call when there is room for it.
    pub fn takes(&mut self, now: Instant) -> bool {
        while self.0.front().is_some_and(|at| now.duration_since(*at) >= WINDOW) {
            self.0.pop_front();
        }
        let has_room = self.0.len() < CALLS;
        if has_room {
            self.0.push_back(now);
        }
        has_room
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_6_rule_7_ten_calls_in_a_second_and_no_more() {
        let (mut pace, start) = (Pace::default(), Instant::now());
        for call in 0..10 {
            assert!(pace.takes(start + Duration::from_millis(call * 10)));
        }
        assert!(!pace.takes(start + Duration::from_millis(1_050)));
        assert!(pace.takes(start + Duration::from_millis(1_100)), "the first one is over");
        assert!(!pace.takes(start + Duration::from_millis(1_105)));
    }
}
