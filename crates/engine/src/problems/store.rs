//! The table of problems.

use domain::users::UserId;
use jiff::Timestamp;
use sqlx::{PgConnection, PgExecutor};

use super::{NewProblem, Raised};
use crate::status::Light;

/// Saves the problems that are not open already and answers which these are.
pub(crate) async fn raise_all(
    conn: &mut PgConnection,
    problems: &[NewProblem],
    now: Timestamp,
) -> Result<Vec<Raised>, sqlx::Error> {
    let mut raised = Vec::new();
    for problem in problems {
        let saved = sqlx::query(
            "INSERT INTO problem (mode, kind, key, light, title, details, to_do, client_id, step_id, raised_at) \
             VALUES ($1::app_mode, $2, $3, $4::problem_light, $5, $6, $7, $8, $9, $10) \
             ON CONFLICT (key) WHERE done_at IS NULL DO NOTHING",
        )
        .bind(problem.mode.map(|mode| mode.as_str()))
        .bind(problem.kind)
        .bind(&problem.key)
        .bind(if problem.light == Light::Bad { "bad" } else { "warn" })
        .bind(&problem.title)
        .bind(&problem.details)
        .bind(&problem.to_do)
        .bind(problem.client_id)
        .bind(problem.step_id)
        .bind(jiff_sqlx::Timestamp::from(now))
        .execute(&mut *conn)
        .await?;
        if saved.rows_affected() > 0 {
            let title = match problem.mode {
                Some(mode) => format!("{}: {}", mode.words(), problem.title),
                None => problem.title.clone(),
            };
            raised.push(Raised { light: problem.light, title });
        }
    }
    Ok(raised)
}

/// Whether any of them was open.
pub(crate) async fn solve(conn: impl PgExecutor<'_>, keys: &[String], now: Timestamp) -> Result<bool, sqlx::Error> {
    let solved = sqlx::query("UPDATE problem SET done_at = $2 WHERE key = ANY($1) AND done_at IS NULL")
        .bind(keys)
        .bind(jiff_sqlx::Timestamp::from(now))
        .execute(conn)
        .await?;
    Ok(solved.rows_affected() > 0)
}

/// The title; None when it was done already.
pub(super) async fn mark_done(
    conn: &mut PgConnection,
    id: i64,
    by: &UserId,
    now: Timestamp,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "UPDATE problem SET done_at = $2, done_by = $3 WHERE problem_id = $1 AND done_at IS NULL RETURNING title",
    )
    .bind(id)
    .bind(jiff_sqlx::Timestamp::from(now))
    .bind(by.as_str())
    .fetch_optional(conn)
    .await
}

/// The keys that are open and start with `prefix`.
pub(super) async fn open_keys(conn: impl PgExecutor<'_>, prefix: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT key FROM problem WHERE done_at IS NULL AND starts_with(key, $1)")
        .bind(prefix)
        .fetch_all(conn)
        .await
}
