//! The lights and short words that several pages show.

use jiff::Timestamp;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Light {
    /// Nothing is set up, or everything is switched off.
    None,
    Ok,
    Warn,
    Bad,
}

/// One word or two for a state, with its colour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mark {
    pub light: Light,
    pub words: String,
}

impl Mark {
    pub fn new(light: Light, words: impl Into<String>) -> Self {
        Self { light, words: words.into() }
    }
}

/// The newest thing that happened, for the line at the bottom of the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Latest {
    pub at: Timestamp,
    pub words: String,
}
