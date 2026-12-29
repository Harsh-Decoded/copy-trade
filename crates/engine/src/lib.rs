//! The engine: everything the app does without a window. The desktop shell starts it, asks it and shows what it says.
//! Every command checks the person's right here ([`access`]), never only on the screen.

pub mod access;
pub mod accounts;
pub mod actions;
pub mod brokers;
pub mod calendar;
pub mod clock;
mod command;
pub mod corrections;
pub mod dashboard;
pub mod engine;
pub mod events;
pub mod health;
pub mod market_data;
pub mod master;
pub mod masters;
pub mod mirroring;
pub mod platform;
pub mod problem;
pub mod problems;
pub mod risk;
pub mod status;
pub mod users;

pub use engine::{About, Engine};
pub use platform::startup::{EngineOptions, StartupReport, VersionInfo, start};
