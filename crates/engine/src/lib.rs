//! The engine: everything the app does without a window. The desktop shell starts it, asks it and shows what it says.
//! Every command checks the person's right here ([`access`]), never only on the screen.

pub mod access;
pub mod actions;
pub mod clock;
pub mod dashboard;
pub mod engine;
pub mod events;
pub mod health;
pub mod platform;
pub mod problem;
pub mod users;

pub use engine::{About, Engine};
pub use platform::startup::{EngineOptions, StartupReport, VersionInfo, start};
