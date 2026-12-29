//! The one row of the settings of this part.

use std::path::PathBuf;

use domain::users::UserId;
use jiff::Timestamp;
use sqlx::{PgConnection, PgExecutor, Row};

use super::Settings;

pub(super) async fn settings(conn: impl PgExecutor<'_>) -> Result<Settings, sqlx::Error> {
    let row = sqlx::query(
        "SELECT report_is_on, report_at, report_folder, keep_files_days, second_folder, version FROM daily_use_setting",
    )
    .fetch_one(conn)
    .await?;
    let folder = |column| row.try_get::<Option<String>, _>(column).map(|folder| folder.map(PathBuf::from));
    Ok(Settings {
        report_is_on: row.try_get("report_is_on")?,
        report_at: row.try_get::<jiff_sqlx::Time, _>("report_at")?.to_jiff(),
        report_folder: folder("report_folder")?,
        keep_files_days: row.try_get("keep_files_days")?,
        second_folder: folder("second_folder")?,
        version: row.try_get("version")?,
    })
}

pub(super) async fn save(
    conn: &mut PgConnection,
    settings: &Settings,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    let folder = |folder: &Option<PathBuf>| folder.as_ref().map(|folder| folder.to_string_lossy().into_owned());
    sqlx::query(
        "UPDATE daily_use_setting SET report_is_on = $1, report_at = $2, report_folder = $3, keep_files_days = $4, \
             second_folder = $5, version = $6, updated_at = $7, updated_by = $8",
    )
    .bind(settings.report_is_on)
    .bind(jiff_sqlx::Time::from(settings.report_at))
    .bind(folder(&settings.report_folder))
    .bind(settings.keep_files_days)
    .bind(folder(&settings.second_folder))
    .bind(settings.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .execute(conn)
    .await?;
    Ok(())
}
