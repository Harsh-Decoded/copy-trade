//! A master that is one XTS account, read through a log in of the Accounts page (brief of part 8; the rule numbers in
//! this module are its numbers). Its trades come from the broker's own list of today, once a second. Nothing here sends,
//! changes or cancels an order.

mod commands;
mod link;
mod look;
mod reader;
pub(super) mod state;
mod store;
pub mod view;

pub use self::commands::AccountDraft;
pub use self::look::{AccountRead, FilesCompared};
pub(super) use self::reader::spawn;
pub use self::state::{Answer, Comparison, Decision as PositionDecision};

#[cfg(test)]
mod tests;
