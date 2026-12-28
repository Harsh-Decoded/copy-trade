//! The tables of the Market Data log in and of the contract list. Every function takes the caller's transaction or pool.

use std::collections::BTreeMap;

use domain::contract_list::ListedContract;
use domain::mirroring::{Contract, Segment};
use domain::users::UserId;
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use sqlx::{PgConnection, PgExecutor, Row};

use super::state::{Loaded, SavedFeed};
use crate::accounts::store::read_out;
use crate::brokers::ServerAddress;
use crate::platform::codes::{contract_columns, read_contract, read_segment, segment_code, unreadable};

/// Rows of one INSERT.
const ROWS_AT_ONCE: usize = 10_000;

pub(super) async fn feed(conn: impl PgExecutor<'_>) -> Result<Option<SavedFeed>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT server, user_id, stays_out::text AS stays_out, out_since, out_words, version FROM market_data_log_in",
    )
    .fetch_optional(conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    Ok(Some(SavedFeed {
        server: ServerAddress::parse(row.try_get("server")?).map_err(|_| unreadable("server"))?,
        user_id: row.try_get("user_id")?,
        out: read_out(&row)?,
        version: row.try_get("version")?,
    }))
}

/// Saves the settings as a person changed them.
pub(super) async fn save_feed(
    conn: &mut PgConnection,
    feed: &SavedFeed,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO market_data_log_in (server, user_id, version, created_at, updated_at, updated_by) \
         VALUES ($1, $2, $3, $4, $4, $5) \
         ON CONFLICT (only_one) DO UPDATE SET server = $1, user_id = $2, version = $3, updated_at = $4, updated_by = $5, \
             stays_out = NULL, out_since = NULL, out_words = NULL",
    )
    .bind(feed.server.to_string())
    .bind(&feed.user_id)
    .bind(feed.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

/// Saves whether the app stays logged out.
pub(super) async fn save_out(conn: &mut PgConnection, feed: &SavedFeed) -> Result<(), sqlx::Error> {
    let out = feed.out.as_ref();
    sqlx::query(
        "UPDATE market_data_log_in SET user_id = $1, stays_out = $2::why_logged_out, out_since = $3, out_words = $4",
    )
    .bind(&feed.user_id)
    .bind(out.map(|out| out.why.as_str()))
    .bind(out.map(|out| jiff_sqlx::Timestamp::from(out.since)))
    .bind(out.and_then(|out| out.words.as_deref()))
    .execute(conn)
    .await?;
    Ok(())
}

/// Replaces the list of one segment. The list of the day before goes (rule 22).
pub(super) async fn save_list(
    conn: &mut PgConnection,
    segment: Segment,
    loaded: &Loaded,
    contracts: &[ListedContract],
) -> Result<(), sqlx::Error> {
    let segment = segment_code(segment);
    sqlx::query("DELETE FROM contract_list WHERE segment = $1::market_segment")
        .bind(segment)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO contract_list (segment, day, loaded_at, contracts, unread) \
         VALUES ($1::market_segment, $2, $3, $4, $5)",
    )
    .bind(segment)
    .bind(jiff_sqlx::Date::from(loaded.day))
    .bind(jiff_sqlx::Timestamp::from(loaded.at))
    .bind(count(loaded.contracts))
    .bind(count(loaded.unread))
    .execute(&mut *conn)
    .await?;
    for rows in contracts.chunks(ROWS_AT_ONCE) {
        save_rows(conn, segment, rows).await?;
    }
    Ok(())
}

fn count(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// The columns of many rows, one list for each.
#[derive(Default)]
struct Columns<'r> {
    numbers: Vec<i64>,
    names: Vec<&'r str>,
    symbols: Vec<&'r str>,
    series: Vec<Option<&'r str>>,
    expiries: Vec<Option<jiff_sqlx::Date>>,
    strikes: Vec<Option<Decimal>>,
    option_types: Vec<Option<&'static str>>,
    lots: Vec<i64>,
    price_steps: Vec<Decimal>,
    freezes: Vec<Option<i64>>,
}

async fn save_rows(conn: &mut PgConnection, segment: &str, rows: &[ListedContract]) -> Result<(), sqlx::Error> {
    let mut columns = Columns::default();
    for row in rows {
        let (series, strike, option_type) = contract_columns(&row.contract);
        columns.numbers.push(row.number.cast_signed());
        columns.names.push(&row.name);
        columns.symbols.push(&row.contract.symbol);
        columns.series.push(series);
        columns.expiries.push(row.contract.expiry().map(jiff_sqlx::Date::from));
        columns.strikes.push(strike);
        columns.option_types.push(option_type);
        columns.lots.push(row.sizes.lot());
        columns.price_steps.push(row.sizes.price_step());
        columns.freezes.push(row.sizes.freeze());
    }
    sqlx::query(
        "INSERT INTO listed_contract (segment, number, name, symbol, series, expiry, strike, option_type, lot, \
                                      price_step, freeze_from) \
         SELECT $1::market_segment, number, name, symbol, series, expiry, strike, option_type::option_type, lot, \
                price_step, freeze_from \
         FROM UNNEST($2::bigint[], $3::text[], $4::text[], $5::text[], $6::date[], $7::numeric[], $8::text[], \
                     $9::bigint[], $10::numeric[], $11::bigint[]) \
              AS new (number, name, symbol, series, expiry, strike, option_type, lot, price_step, freeze_from) \
         ON CONFLICT (segment, number) DO NOTHING",
    )
    .bind(segment)
    .bind(columns.numbers)
    .bind(columns.names)
    .bind(columns.symbols)
    .bind(columns.series)
    .bind(columns.expiries)
    .bind(columns.strikes)
    .bind(columns.option_types)
    .bind(columns.lots)
    .bind(columns.price_steps)
    .bind(columns.freezes)
    .execute(conn)
    .await?;
    Ok(())
}

/// The segments that were loaded on `day`.
pub(super) async fn lists_of(conn: impl PgExecutor<'_>, day: Date) -> Result<BTreeMap<Segment, Loaded>, sqlx::Error> {
    let rows =
        sqlx::query("SELECT segment::text AS segment, loaded_at, contracts, unread FROM contract_list WHERE day = $1")
            .bind(jiff_sqlx::Date::from(day))
            .fetch_all(conn)
            .await?;
    rows.iter()
        .map(|row| {
            let number = |column| Ok::<_, sqlx::Error>(usize::try_from(row.try_get::<i64, _>(column)?).unwrap_or(0));
            let loaded = Loaded {
                day,
                at: row.try_get::<jiff_sqlx::Timestamp, _>("loaded_at")?.to_jiff(),
                contracts: number("contracts")?,
                unread: number("unread")?,
            };
            Ok((read_segment(row.try_get("segment")?)?, loaded))
        })
        .collect()
}

pub(super) async fn contracts_of(conn: impl PgExecutor<'_>, day: Date) -> Result<Vec<ListedContract>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT l.segment::text AS segment, l.number, l.name, l.symbol, l.series, l.expiry, l.strike, \
                l.option_type::text AS option_type, l.lot, l.price_step, l.freeze_from \
         FROM listed_contract l JOIN contract_list c USING (segment) WHERE c.day = $1 ORDER BY l.segment, l.number",
    )
    .bind(jiff_sqlx::Date::from(day))
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let segment = read_segment(row.try_get("segment")?)?;
            let price_step: Decimal = row.try_get("price_step")?;
            Ok(ListedContract {
                contract: read_contract(row, segment)?,
                number: row.try_get::<i64, _>("number")?.cast_unsigned(),
                name: row.try_get("name")?,
                sizes: Contract::new(row.try_get("lot")?, price_step.normalize(), row.try_get("freeze_from")?)
                    .map_err(|_| unreadable("lot"))?,
            })
        })
        .collect()
}
