//! The Dashboard of part 1: users, free disk space and the latest actions of the day.

use jiff::civil::Date;
use serde::Serialize;
use sqlx::PgPool;

use crate::actions::read::{self, ActionRow};
use crate::platform::disk;
use crate::users;

const LATEST_ROWS: i64 = 8;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DashboardView {
    pub users: i64,
    /// Admins who are switched on.
    pub admins: i64,
    pub free_disk: FreeDisk,
    /// Today's, newest first.
    pub latest: Vec<ActionRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FreeDisk {
    /// Such as "212 GB"; `None` when it cannot be read.
    pub words: Option<String>,
    /// Less than the app needs to start.
    pub low: bool,
}

pub(crate) fn free_disk(data_dir: &std::path::Path) -> FreeDisk {
    let free = disk::free_bytes(data_dir)
        .inspect_err(|e| tracing::warn!(event = "disk.unreadable", error = %e, "Cannot read the free disk space"))
        .ok();
    FreeDisk { words: free.map(disk::in_words), low: free.is_some_and(|bytes| bytes < disk::NEEDED_BYTES) }
}

pub(crate) async fn view(pool: &PgPool, today: Date, data_dir: &std::path::Path) -> Result<DashboardView, sqlx::Error> {
    let (users, admins) = users::counts(pool).await?;
    let latest = read::latest(pool, today, LATEST_ROWS).await?;
    Ok(DashboardView { users, admins, free_disk: free_disk(data_dir), latest })
}
