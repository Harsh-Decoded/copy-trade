//! What the Problems tab, the bell and the Dashboard show.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

use crate::status::{Light, Mark};

const A_PAGE: i64 = 100;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct ProblemsQuery {
    pub only_open: bool,
    /// The number of the last row that the page has; None for the newest.
    pub before: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProblemsView {
    pub open: i64,
    /// The worst open one, for the colour of the number.
    pub light: Light,
    pub rows: Vec<ProblemRow>,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProblemRow {
    pub id: i64,
    pub at: Timestamp,
    /// Its kind and colour while it is open.
    pub mark: Mark,
    pub title: String,
    pub details: Option<String>,
    pub to_do: String,
    pub step_id: Option<i64>,
    pub done_at: Option<Timestamp>,
    /// None while it is open, and when it was solved by itself.
    pub done_by: Option<String>,
}

fn row(row: &PgRow) -> Result<ProblemRow, sqlx::Error> {
    let at = |column: &str| -> Result<Option<Timestamp>, sqlx::Error> {
        Ok(row.try_get::<Option<jiff_sqlx::Timestamp>, _>(column)?.map(jiff_sqlx::Timestamp::to_jiff))
    };
    let light = if row.try_get::<bool, _>("is_bad")? { Light::Bad } else { Light::Warn };
    Ok(ProblemRow {
        id: row.try_get("problem_id")?,
        at: at("raised_at")?.unwrap_or_default(),
        mark: Mark::new(light, row.try_get::<String, _>("kind")?),
        title: row.try_get("title")?,
        details: row.try_get("details")?,
        to_do: row.try_get("to_do")?,
        step_id: row.try_get("step_id")?,
        done_at: at("done_at")?,
        done_by: row.try_get("name")?,
    })
}

/// Newest first; open ones are not put before the others, so that the list reads as a history.
pub(super) async fn page(pool: &PgPool, query: &ProblemsQuery) -> Result<ProblemsView, sqlx::Error> {
    let (open, bad): (i64, i64) =
        sqlx::query_as("SELECT count(*), count(*) FILTER (WHERE light = 'bad') FROM problem WHERE done_at IS NULL")
            .fetch_one(pool)
            .await?;
    let rows = sqlx::query(
        "SELECT problem_id, raised_at, light = 'bad' AS is_bad, kind, title, details, to_do, step_id, done_at, name \
         FROM problem LEFT JOIN app_user ON user_id = done_by \
         WHERE (NOT $1 OR done_at IS NULL) AND ($2::bigint IS NULL OR problem_id < $2) \
         ORDER BY problem_id DESC LIMIT $3",
    )
    .bind(query.only_open)
    .bind(query.before)
    .bind(A_PAGE + 1)
    .fetch_all(pool)
    .await?;
    let mut rows: Vec<ProblemRow> = rows.iter().map(row).collect::<Result<_, _>>()?;
    let has_more = rows.len() > A_PAGE as usize;
    rows.truncate(A_PAGE as usize);
    let light = match (open, bad) {
        (0, _) => Light::None,
        (_, 0) => Light::Warn,
        _ => Light::Bad,
    };
    Ok(ProblemsView { open, light, rows, has_more })
}
