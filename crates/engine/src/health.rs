//! Whether the database answers: the light in the header, the Dashboard and the red banner.

use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// How often the engine asks the database whether it answers.
pub const RECHECK_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DatabaseHealth {
    Up {
        since: Timestamp,
        /// Such as "PostgreSQL 18.7 on 127.0.0.1:54440".
        server: String,
    },
    Down {
        since: Timestamp,
        /// Plain words for the person, such as "connection refused".
        problem: String,
    },
}

impl DatabaseHealth {
    pub fn is_up(&self) -> bool {
        matches!(self, DatabaseHealth::Up { .. })
    }
}

/// The health snapshot sent to the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub database: DatabaseHealth,
}
