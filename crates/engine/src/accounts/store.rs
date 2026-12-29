//! The tables of the log ins and clients. Every function takes the caller's transaction or pool.

use std::collections::BTreeSet;

use domain::accounts::Account;
use domain::log_in::StaysOut;
use domain::mirroring::{ClientSettings, Multiple, Rounding, Size};
use domain::users::UserId;
use jiff::Timestamp;
use rust_decimal::Decimal;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgExecutor, Row};

use super::state::{Out, SavedClient, SavedLogIn};
use crate::brokers::xts::interactive::KeyKind;
use crate::brokers::{ApiVersion, ServerAddress};
use crate::platform::codes::{product_code, read_product, read_segment, segment_code, unreadable};

/// Held while the codes of the master or of the clients change, so that both checks of rule 11 see the other's change.
const ACCOUNT_CODES_LOCK: i64 = 4_110_001;

const fn rounding_code(rounding: Rounding) -> &'static str {
    match rounding {
        Rounding::Down => "down",
        Rounding::Nearest => "nearest",
    }
}

/// The columns stays_out, out_since and out_words, which two tables have.
pub(crate) fn read_out(row: &PgRow) -> Result<Option<Out>, sqlx::Error> {
    let Some(code) = row.try_get::<Option<&str>, _>("stays_out")? else { return Ok(None) };
    Ok(Some(Out {
        why: StaysOut::parse(code).ok_or_else(|| unreadable("stays_out"))?,
        since: row.try_get::<jiff_sqlx::Timestamp, _>("out_since")?.to_jiff(),
        words: row.try_get("out_words")?,
    }))
}

pub(super) async fn log_ins(conn: impl PgExecutor<'_>) -> Result<Vec<SavedLogIn>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT log_in_id, name, server, api_version, user_id, kind::text AS kind, client_codes, segments, \
                stays_out::text AS stays_out, out_since, out_words, counts_lots_since, version \
         FROM xts_log_in ORDER BY log_in_id",
    )
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let api_version: Option<&str> = row.try_get("api_version")?;
            Ok(SavedLogIn {
                id: row.try_get("log_in_id")?,
                name: row.try_get("name")?,
                server: ServerAddress::parse(row.try_get("server")?).map_err(|_| unreadable("server"))?,
                api_version: ApiVersion::parse(api_version.unwrap_or_default())
                    .map_err(|_| unreadable("api_version"))?,
                user_id: row.try_get("user_id")?,
                kind: KeyKind::parse(row.try_get("kind")?).ok_or_else(|| unreadable("kind"))?,
                client_codes: row.try_get("client_codes")?,
                segments: row.try_get("segments")?,
                out: read_out(row)?,
                counts_lots_since: row
                    .try_get::<Option<jiff_sqlx::Timestamp>, _>("counts_lots_since")?
                    .map(jiff_sqlx::Timestamp::to_jiff),
                version: row.try_get("version")?,
            })
        })
        .collect()
}

/// Saves a new log in and gives its number.
pub(super) async fn add_log_in(
    conn: &mut PgConnection,
    log_in: &SavedLogIn,
    by: &UserId,
    at: Timestamp,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO xts_log_in (name, server, api_version, user_id, kind, client_codes, segments, version, created_at, \
                                 updated_at, updated_by) \
         VALUES ($1, $2, $3, $4, $5::xts_key_kind, $6, $7, $8, $9, $9, $10) RETURNING log_in_id",
    )
    .bind(&log_in.name)
    .bind(log_in.server.to_string())
    .bind(log_in.api_version.as_ref().map(ApiVersion::as_str))
    .bind(&log_in.user_id)
    .bind(log_in.kind.as_str())
    .bind(&log_in.client_codes)
    .bind(&log_in.segments)
    .bind(log_in.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .fetch_one(conn)
    .await
}

/// Saves what a person changed.
pub(super) async fn change_log_in(
    conn: &mut PgConnection,
    log_in: &SavedLogIn,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE xts_log_in SET name = $2, server = $3, api_version = $4, version = $5, updated_at = $6, \
                               updated_by = $7, counts_lots_since = $8 WHERE log_in_id = $1",
    )
    .bind(log_in.id)
    .bind(&log_in.name)
    .bind(log_in.server.to_string())
    .bind(log_in.api_version.as_ref().map(ApiVersion::as_str))
    .bind(log_in.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .bind(log_in.counts_lots_since.map(jiff_sqlx::Timestamp::from))
    .execute(&mut *conn)
    .await?;
    save_answer(conn, log_in).await
}

pub(super) async fn save_counts_lots(
    conn: impl PgExecutor<'_>,
    log_in_id: i64,
    since: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE xts_log_in SET counts_lots_since = $2 WHERE log_in_id = $1")
        .bind(log_in_id)
        .bind(jiff_sqlx::Timestamp::from(since))
        .execute(conn)
        .await?;
    Ok(())
}

/// Saves what the broker answered, and whether the app stays out.
pub(super) async fn save_answer(conn: &mut PgConnection, log_in: &SavedLogIn) -> Result<(), sqlx::Error> {
    let out = log_in.out.as_ref();
    sqlx::query(
        "UPDATE xts_log_in SET user_id = $2, kind = $3::xts_key_kind, client_codes = $4, segments = $5, \
             stays_out = $6::why_logged_out, out_since = $7, out_words = $8 WHERE log_in_id = $1",
    )
    .bind(log_in.id)
    .bind(&log_in.user_id)
    .bind(log_in.kind.as_str())
    .bind(&log_in.client_codes)
    .bind(&log_in.segments)
    .bind(out.map(|out| out.why.as_str()))
    .bind(out.map(|out| jiff_sqlx::Timestamp::from(out.since)))
    .bind(out.and_then(|out| out.words.as_deref()))
    .execute(conn)
    .await?;
    Ok(())
}

pub(super) async fn delete_log_in(conn: &mut PgConnection, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM xts_log_in WHERE log_in_id = $1").bind(id).execute(conn).await?;
    Ok(())
}

pub(super) async fn clients(conn: impl PgExecutor<'_>) -> Result<Vec<SavedClient>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT client_id, log_in_id, master_id, name, code, is_on, multiple, fixed_lots, \
                rounding::text AS rounding, at_least_one_lot, largest_position, largest_order, segments::text[] AS segments, \
                products::text[] AS products, other_product::text AS other_product, low_funds, version \
         FROM client_account LEFT JOIN (SELECT client_id, master_id FROM client_master WHERE until IS NULL) AS now \
             USING (client_id) ORDER BY client_id",
    )
    .fetch_all(conn)
    .await?;
    rows.iter().map(read_client).collect()
}

fn read_client(row: &PgRow) -> Result<SavedClient, sqlx::Error> {
    let size = match (row.try_get::<Option<Decimal>, _>("multiple")?, row.try_get::<Option<i32>, _>("fixed_lots")?) {
        (Some(multiple), None) => Multiple::new(multiple).map(Size::Multiple),
        (None, Some(lots)) => Size::fixed_lots(u32::try_from(lots).unwrap_or_default()),
        _ => return Err(unreadable("fixed_lots")),
    }
    .map_err(|_| unreadable("multiple"))?;
    let rounding = match row.try_get("rounding")? {
        "down" => Rounding::Down,
        "nearest" => Rounding::Nearest,
        _ => return Err(unreadable("rounding")),
    };
    let code: Option<&str> = row.try_get("code")?;
    let segments: Vec<String> = row.try_get("segments")?;
    let products: Vec<String> = row.try_get("products")?;
    Ok(SavedClient {
        id: row.try_get("client_id")?,
        log_in_id: row.try_get("log_in_id")?,
        master_id: row.try_get("master_id")?,
        name: row.try_get("name")?,
        account: Account::parse(code.is_none(), code.unwrap_or_default()).map_err(|_| unreadable("code"))?,
        settings: ClientSettings {
            is_on: row.try_get("is_on")?,
            size,
            rounding,
            at_least_one_lot: row.try_get("at_least_one_lot")?,
            largest_position: row.try_get("largest_position")?,
            largest_order: row.try_get("largest_order")?,
            segments: segments.iter().map(|code| read_segment(code)).collect::<Result<BTreeSet<_>, _>>()?,
            products: products.iter().map(|code| read_product(code)).collect::<Result<BTreeSet<_>, _>>()?,
            other_product: row.try_get::<Option<&str>, _>("other_product")?.map(read_product).transpose()?,
        },
        low_funds: row.try_get::<Decimal, _>("low_funds")?.normalize(),
        version: row.try_get("version")?,
    })
}

/// Saves a client. A new one has the number 0 and gets its own.
pub(super) async fn save_client(
    conn: &mut PgConnection,
    client: &SavedClient,
    by: &UserId,
    at: Timestamp,
) -> Result<i64, sqlx::Error> {
    let settings = &client.settings;
    let (multiple, fixed_lots) = match settings.size {
        Size::Multiple(multiple) => (Some(multiple.value()), None),
        Size::FixedLots(lots) => (None, Some(i32::try_from(lots).unwrap_or(i32::MAX))),
    };
    let sql = if client.id == 0 {
        "INSERT INTO client_account (log_in_id, name, code, is_on, multiple, fixed_lots, rounding, at_least_one_lot, \
                                     largest_position, largest_order, segments, products, other_product, low_funds, \
                                     version, created_at, updated_at, updated_by) \
         SELECT $2, $3, $4, $5, $6, $7, $8::size_rounding, $9, $10, $11, $12::text[]::market_segment[], \
                $13::text[]::trade_product[], $14::trade_product, $15, $16, $17, $17, $18 WHERE $1 = 0::bigint \
         RETURNING client_id"
    } else {
        "UPDATE client_account SET log_in_id = $2, name = $3, code = $4, is_on = $5, multiple = $6, fixed_lots = $7, \
             rounding = $8::size_rounding, at_least_one_lot = $9, largest_position = $10, largest_order = $11, \
             segments = $12::text[]::market_segment[], products = $13::text[]::trade_product[], \
             other_product = $14::trade_product, low_funds = $15, version = $16, updated_at = $17, updated_by = $18 \
         WHERE client_id = $1 RETURNING client_id"
    };
    let id = sqlx::query_scalar(sql)
        .bind(client.id)
        .bind(client.log_in_id)
        .bind(&client.name)
        .bind(client.account.code())
        .bind(settings.is_on)
        .bind(multiple)
        .bind(fixed_lots)
        .bind(rounding_code(settings.rounding))
        .bind(settings.at_least_one_lot)
        .bind(settings.largest_position)
        .bind(settings.largest_order)
        .bind(settings.segments.iter().map(|segment| segment_code(*segment)).collect::<Vec<_>>())
        .bind(settings.products.iter().map(|product| product_code(*product)).collect::<Vec<_>>())
        .bind(settings.other_product.map(product_code))
        .bind(client.low_funds)
        .bind(client.version)
        .bind(jiff_sqlx::Timestamp::from(at))
        .bind(by.as_str())
        .fetch_one(&mut *conn)
        .await?;
    follow_master(conn, id, client.master_id, by, at).await?;
    Ok(id)
}

/// Puts the client under this master from now on, when it does not follow it already.
async fn follow_master(
    conn: &mut PgConnection,
    client: i64,
    master: Option<i64>,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    let at = jiff_sqlx::Timestamp::from(at);
    sqlx::query(
        "UPDATE client_master SET until = greatest(since, $3), ended_by = $4 \
         WHERE client_id = $1 AND until IS NULL AND master_id IS DISTINCT FROM $2",
    )
    .bind(client)
    .bind(master)
    .bind(at)
    .bind(by.as_str())
    .execute(&mut *conn)
    .await?;
    let Some(master) = master else { return Ok(()) };
    sqlx::query(
        "INSERT INTO client_master (client_id, master_id, since, added_by) SELECT $1, $2, $3, $4 \
         WHERE NOT EXISTS (SELECT FROM client_master WHERE client_id = $1 AND until IS NULL)",
    )
    .bind(client)
    .bind(master)
    .bind(at)
    .bind(by.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

pub(super) async fn delete_client(conn: &mut PgConnection, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM client_account WHERE client_id = $1").bind(id).execute(conn).await?;
    Ok(())
}

/// Until the transaction ends, no other one changes the codes of the master or of the clients.
pub(crate) async fn lock_codes(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(ACCOUNT_CODES_LOCK).execute(conn).await?;
    Ok(())
}

/// The names of the clients that follow a master.
pub(crate) async fn clients_of_master(conn: impl PgExecutor<'_>, master: i64) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT name FROM client_account JOIN client_master USING (client_id) \
         WHERE master_id = $1 AND until IS NULL ORDER BY name",
    )
    .bind(master)
    .fetch_all(conn)
    .await
}

/// Whether the trades of a master are read under this code (rule 11).
pub(super) async fn is_master(conn: impl PgExecutor<'_>, account: &Account) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM master_source WHERE is_on AND upper(account) = $1) \
             OR EXISTS (SELECT FROM master_account WHERE account = $1)",
    )
    .bind(account.code())
    .fetch_one(conn)
    .await
}

/// The name of the client with one of these codes, if there is one (rule 11).
pub(crate) async fn client_among(
    conn: impl PgExecutor<'_>,
    codes: &[String],
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT code, name FROM client_account WHERE code = ANY($1) ORDER BY code LIMIT 1")
        .bind(codes)
        .fetch_optional(conn)
        .await
}
