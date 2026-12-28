//! The rules of the app without any I/O: who may do what, passwords, the lock after wrong tries, and Indian time.
//! Everything here is a plain function or type, so every rule has a fast test (standard 6.3).

pub mod ist;
pub mod password;
pub mod rights;
pub mod users;
