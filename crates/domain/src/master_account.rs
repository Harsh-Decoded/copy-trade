//! Reading a master that is one XTS account (brief of part 8; the rule numbers in this module are its numbers). The
//! engine asks the broker for its lists and hands them in; what counts, what a person must decide and when to read again
//! is decided here.

mod earlier;
mod missing;
mod sorting;
#[cfg(test)]
mod testing;
mod times;
mod waiting;
mod with_files;

pub use earlier::{BrokerHolds, EarlierDifference, Settled, broker_holds, earlier_differences, missed_since, settle};
pub use missing::Missing;
pub use sorting::{Reading, Sorted, TradeKey, sort};
pub use times::{NO_ANSWER_AFTER, is_busy, is_read_to_the_end, is_silent, is_wanted, next_read};
pub use waiting::Waiting;
pub use with_files::{WithFiles, with_files};
