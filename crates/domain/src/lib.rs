//! The rules of the app without any I/O: who may do what, passwords, the lock after wrong tries, Indian time, how
//! the master's trade files and XTS accounts are read, the client accounts and their XTS log ins, the daily contract list, and what each
//! client buys or sells when the master trades, and how other office PCs get in.
//! Everything here is a plain function or type, so every rule has a fast test (standard 6.3).

pub mod accounts;
pub mod broker;
pub mod contract_list;
pub mod corrections;
pub mod daily;
pub mod ist;
pub mod log_in;
pub mod master_account;
pub mod master_file;
pub mod mirroring;
pub mod office;
pub mod order_book;
pub mod password;
pub mod price_feed;
pub mod refusal;
pub mod rights;
pub mod risk;
pub mod trading_days;
pub mod users;
