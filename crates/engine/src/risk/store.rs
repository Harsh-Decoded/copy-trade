//! The tables of the limits. Every function takes the caller's transaction or pool.

use std::collections::BTreeMap;

use domain::risk::{ClientDay, DayLimits, ForToday, LimitSide, Rupees, Stop, Watch};
use domain::users::UserId;
use jiff::Timestamp;
use jiff::civil::Date;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgExecutor, Row};

use super::{AtLimit, SavedLimits};
use crate::platform::codes::unreadable;
use crate::platform::config::Mode;

const fn side_code(side: LimitSide) -> &'static str {
    match side {
        LimitSide::Loss => "loss",
        LimitSide::Profit => "profit",
    }
}

fn read_side(code: &str) -> Result<LimitSide, sqlx::Error> {
    let sides = [LimitSide::Loss, LimitSide::Profit];
    sides.into_iter().find(|side| side_code(*side) == code).ok_or_else(|| unreadable("limit side"))
}

fn read_rupees(row: &PgRow, column: &str) -> Result<Option<Rupees>, sqlx::Error> {
    let amount: Option<i64> = row.try_get(column)?;
    amount.map(Rupees::new).transpose().map_err(|_| unreadable(column))
}

fn read_time(row: &PgRow, column: &str) -> Result<Option<Timestamp>, sqlx::Error> {
    Ok(row.try_get::<Option<jiff_sqlx::Timestamp>, _>(column)?.map(jiff_sqlx::Timestamp::to_jiff))
}

pub(super) async fn at_limit(conn: impl PgExecutor<'_>) -> Result<AtLimit, sqlx::Error> {
    let row = sqlx::query("SELECT closes, version FROM at_limit").fetch_optional(conn).await?;
    row.map_or(Ok(AtLimit::default()), |row| {
        Ok(AtLimit { closes: row.try_get("closes")?, version: row.try_get("version")? })
    })
}

pub(super) async fn save_at_limit(
    conn: &mut PgConnection,
    at_limit: AtLimit,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO at_limit (closes, version, created_at, updated_at, updated_by) VALUES ($1, $2, $3, $3, $4) \
         ON CONFLICT (only_one) DO UPDATE SET closes = $1, version = $2, updated_at = $3, updated_by = $4",
    )
    .bind(at_limit.closes)
    .bind(at_limit.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

pub(super) async fn limits(conn: impl PgExecutor<'_>) -> Result<BTreeMap<i64, SavedLimits>, sqlx::Error> {
    let rows = sqlx::query("SELECT client_id, is_on, largest_loss, largest_profit, version FROM day_limit")
        .fetch_all(conn)
        .await?;
    rows.iter()
        .map(|row| {
            let limits = DayLimits {
                is_on: row.try_get("is_on")?,
                loss: read_rupees(row, "largest_loss")?,
                profit: read_rupees(row, "largest_profit")?,
            };
            Ok((row.try_get("client_id")?, SavedLimits { limits, version: row.try_get("version")? }))
        })
        .collect()
}

pub(super) async fn save_limits(
    conn: &mut PgConnection,
    client_id: i64,
    saved: SavedLimits,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO day_limit (client_id, is_on, largest_loss, largest_profit, version, created_at, updated_at, \
                                updated_by) \
         VALUES ($1, $2, $3, $4, $5, $6, $6, $7) \
         ON CONFLICT (client_id) DO UPDATE SET is_on = $2, largest_loss = $3, largest_profit = $4, version = $5, \
                                               updated_at = $6, updated_by = $7",
    )
    .bind(client_id)
    .bind(saved.limits.is_on)
    .bind(saved.limits.loss.map(Rupees::get))
    .bind(saved.limits.profit.map(Rupees::get))
    .bind(saved.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

/// The clients' days on `day`, in one mode.
pub(super) async fn days(
    conn: impl PgExecutor<'_>,
    mode: Mode,
    day: Date,
) -> Result<BTreeMap<i64, ClientDay>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT client_id, stopped_by::text AS stopped_by, stop_limit, stop_result, stopped_at, stop_closes, \
                loss_today, no_loss_limit, profit_today, no_profit_limit, warned_at \
         FROM client_day WHERE mode = $1::app_mode AND day = $2",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Date::from(day))
    .fetch_all(conn)
    .await?;
    rows.iter().map(|row| Ok((row.try_get("client_id")?, read_day(row)?))).collect()
}

fn read_day(row: &PgRow) -> Result<ClientDay, sqlx::Error> {
    let stopped_by: Option<&str> = row.try_get("stopped_by")?;
    let stop = match stopped_by {
        None => None,
        Some(side) => Some(Stop {
            side: read_side(side)?,
            limit: read_rupees(row, "stop_limit")?.ok_or_else(|| unreadable("stop_limit"))?,
            result: row.try_get("stop_result")?,
            at: read_time(row, "stopped_at")?.ok_or_else(|| unreadable("stopped_at"))?,
            closes: row.try_get("stop_closes")?,
        }),
    };
    let for_today = |limit: Option<Rupees>, has_none: bool| {
        if has_none { Some(ForToday::NoLimit) } else { limit.map(ForToday::Limit) }
    };
    Ok(ClientDay {
        stop,
        loss_today: for_today(read_rupees(row, "loss_today")?, row.try_get("no_loss_limit")?),
        profit_today: for_today(read_rupees(row, "profit_today")?, row.try_get("no_profit_limit")?),
        warned_at: read_time(row, "warned_at")?,
        // After a start the 30 seconds of rule 32 begin again.
        watch: Watch::Known,
    })
}

/// Which day of which client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DayKey {
    pub client_id: i64,
    pub mode: Mode,
    pub day: Date,
}

pub(super) async fn save_day(
    conn: &mut PgConnection,
    key: DayKey,
    saved: &ClientDay,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    let limit = |today: Option<ForToday>| match today {
        Some(ForToday::Limit(rupees)) => Some(rupees.get()),
        Some(ForToday::NoLimit) | None => None,
    };
    let has_none = |today: Option<ForToday>| today == Some(ForToday::NoLimit);
    let stop = saved.stop;
    sqlx::query(
        "INSERT INTO client_day (client_id, mode, day, stopped_by, stop_limit, stop_result, stopped_at, stop_closes, \
                                 loss_today, no_loss_limit, profit_today, no_profit_limit, warned_at, created_at, \
                                 updated_at) \
         VALUES ($1, $2::app_mode, $3, $4::limit_side, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $14) \
         ON CONFLICT (client_id, mode, day) DO UPDATE \
         SET stopped_by = $4::limit_side, stop_limit = $5, stop_result = $6, stopped_at = $7, stop_closes = $8, \
             loss_today = $9, no_loss_limit = $10, profit_today = $11, no_profit_limit = $12, warned_at = $13, \
             updated_at = $14",
    )
    .bind(key.client_id)
    .bind(key.mode.as_str())
    .bind(jiff_sqlx::Date::from(key.day))
    .bind(stop.map(|stop| side_code(stop.side)))
    .bind(stop.map(|stop| stop.limit.get()))
    .bind(stop.map(|stop| stop.result))
    .bind(stop.map(|stop| jiff_sqlx::Timestamp::from(stop.at)))
    .bind(stop.map(|stop| stop.closes))
    .bind(limit(saved.loss_today))
    .bind(has_none(saved.loss_today))
    .bind(limit(saved.profit_today))
    .bind(has_none(saved.profit_today))
    .bind(saved.warned_at.map(jiff_sqlx::Timestamp::from))
    .bind(jiff_sqlx::Timestamp::from(at))
    .execute(conn)
    .await?;
    Ok(())
}
