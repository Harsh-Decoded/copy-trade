//! The table of the reports. A row comes from here only as the newest report of its day and mode.

use std::path::{Path, PathBuf};

use domain::users::UserId;
use jiff::Timestamp;
use jiff::civil::Date;
use sqlx::types::Json;
use sqlx::{PgConnection, PgPool, Row};

use super::Report;
use super::content::Content;
use crate::mirroring::store::moment;
use crate::platform::config::Mode;

pub(crate) async fn one(pool: &PgPool, mode: Mode, day: Date) -> Result<Option<Report>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT r.made_at, u.name AS made_by, r.is_late, r.content, r.file, r.file_problem \
         FROM day_report r LEFT JOIN app_user u ON u.user_id = r.made_by WHERE r.mode::text = $1 AND r.day = $2",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Date::from(day))
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else { return Ok(None) };
    Ok(Some(Report {
        day,
        mode,
        made_at: moment(&row, "made_at")?,
        made_by: row.try_get("made_by")?,
        is_late: row.try_get("is_late")?,
        content: row.try_get::<Json<Content>, _>("content")?.0,
        file: row.try_get::<Option<String>, _>("file")?.map(PathBuf::from),
        file_problem: row.try_get("file_problem")?,
    }))
}

/// When the report of a day was made; None when there is none.
pub(crate) async fn made_at(pool: &PgPool, mode: Mode, day: Date) -> Result<Option<Timestamp>, sqlx::Error> {
    let at: Option<jiff_sqlx::Timestamp> =
        sqlx::query_scalar("SELECT made_at FROM day_report WHERE mode::text = $1 AND day = $2")
            .bind(mode.as_str())
            .bind(jiff_sqlx::Date::from(day))
            .fetch_optional(pool)
            .await?;
    Ok(at.map(jiff_sqlx::Timestamp::to_jiff))
}

/// Replaces the one before. Its Excel file is written after this.
pub(crate) async fn save(
    conn: &mut PgConnection,
    report: &Report,
    made_by: Option<&UserId>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO day_report (day, mode, made_at, made_by, is_late, content) VALUES ($1, $2::app_mode, $3, $4, $5, $6) \
         ON CONFLICT (day, mode) DO UPDATE SET made_at = excluded.made_at, made_by = excluded.made_by, \
             is_late = excluded.is_late, content = excluded.content, file = NULL, file_problem = NULL",
    )
    .bind(jiff_sqlx::Date::from(report.day))
    .bind(report.mode.as_str())
    .bind(jiff_sqlx::Timestamp::from(report.made_at))
    .bind(made_by.map(UserId::as_str))
    .bind(report.is_late)
    .bind(Json(&report.content))
    .execute(conn)
    .await?;
    Ok(())
}

pub(crate) async fn save_file(
    pool: &PgPool,
    (mode, day): (Mode, Date),
    file: Option<&Path>,
    problem: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE day_report SET file = $3, file_problem = $4 WHERE mode::text = $1 AND day = $2")
        .bind(mode.as_str())
        .bind(jiff_sqlx::Date::from(day))
        .bind(file.map(|file| file.to_string_lossy()))
        .bind(problem)
        .execute(pool)
        .await?;
    Ok(())
}

/// The days with a report, newest first.
pub(crate) async fn days(pool: &PgPool, mode: Mode) -> Result<Vec<Date>, sqlx::Error> {
    let days: Vec<jiff_sqlx::Date> =
        sqlx::query_scalar("SELECT day FROM day_report WHERE mode::text = $1 ORDER BY day DESC")
            .bind(mode.as_str())
            .fetch_all(pool)
            .await?;
    Ok(days.into_iter().map(jiff_sqlx::Date::to_jiff).collect())
}

/// The modes that a report was made of.
pub(crate) async fn modes(pool: &PgPool) -> Result<Vec<Mode>, sqlx::Error> {
    let codes: Vec<String> = sqlx::query_scalar("SELECT DISTINCT mode::text FROM day_report").fetch_all(pool).await?;
    Ok(codes.iter().filter_map(|code| Mode::parse(code)).collect())
}
