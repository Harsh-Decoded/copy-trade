//! Reading the master's trade files (brief of part 3; the rule numbers in this module are its numbers). Nothing here
//! opens a file or knows the time: the engine passes the lines in and keeps what comes out.
//!
//! One line of a file is one executed trade of one account. The dealer software writes XTS files (one folder for each
//! segment, the full date in the name) or GETS files (day and month only in the name).

mod contract;
mod count;
mod layout;
mod line;
mod moment;
mod name;

pub use contract::{Kind, OptionType, TradedContract};
pub use count::{AdjustedBy, Adjustment, Difference, Held, Recount, also_in, is_still_held, positions, recount};
pub use layout::{BadLayout, Layout, PriceUnit, Separator, Value, usual_layouts};
pub use line::{AccountCode, BadAccountCode, FileTrade, NotRead, ReadLine, read_line, sample};
pub use name::{FileKind, file_of_day};
