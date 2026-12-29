//! What helps when somebody asks which version runs and what went wrong (brief of part 9, rules 39 to 42).

pub mod changes;
pub(crate) mod hidden;
mod in_json;
mod old_names;
pub mod problem_file;
pub(crate) mod this_pc;

use serde::Serialize;
use sqlx::{PgPool, Row};

use self::changes::Version;
use crate::dashboard::FreeDisk;
use crate::engine::About;

/// The section Version of the Settings page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VersionView {
    pub about: About,
    /// None while the database does not answer.
    pub database: Option<DatabaseSize>,
    pub free_disk: FreeDisk,
    /// Newest first.
    pub changes: &'static [Version],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DatabaseSize {
    pub tables: i64,
    pub bytes: i64,
}

pub(crate) async fn database_size(pool: &PgPool) -> Result<DatabaseSize, sqlx::Error> {
    let row = sqlx::query(
        "SELECT (SELECT count(*) FROM pg_tables WHERE schemaname = 'public' AND tablename <> '_sqlx_migrations') AS tables, \
                pg_database_size(current_database()) AS bytes",
    )
    .fetch_one(pool)
    .await?;
    Ok(DatabaseSize { tables: row.try_get("tables")?, bytes: row.try_get("bytes")? })
}
