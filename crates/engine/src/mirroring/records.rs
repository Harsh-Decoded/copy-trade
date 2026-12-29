//! What a day left behind, for its report and for the Excel downloads: orders, master trades with what every client got,
//! and positions. Reading only, and only from the tables, so that an earlier day reads the same as today.

use std::collections::HashMap;

use domain::ist::day_bounds;
use domain::mirroring::{Ledger, Product};
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use sqlx::{PgPool, Row};

use super::follow::is_as_it_should_be;
use super::read::{StepRow, Steps};
use super::store::moment;
use super::view::{self, Outcome, ResultLine};
use crate::accounts::view::PRO;
use crate::platform::codes::{read_contract, read_product, read_segment};
use crate::platform::config::Mode;
use crate::status::Mark;

/// Every mode the app knows, so that the indexes that begin with the mode are used.
const ANY_MODE: &str = "mode = ANY(enum_range(NULL::app_mode))";

/// One order of a client.
#[derive(Debug, Clone)]
pub(crate) struct OrderRecord {
    pub at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub client: String,
    /// None for a client that was deleted since.
    pub account: Option<String>,
    pub master: Option<String>,
    pub contract: String,
    pub segment: &'static str,
    pub product: &'static str,
    /// With their sign, as what was filled.
    pub units: i64,
    pub filled: i64,
    pub limit: Decimal,
    pub average: Option<Decimal>,
    pub opens: bool,
    pub state: Mark,
    pub why: &'static str,
    /// The user ID of the person who asked for it.
    pub asked_by: Option<String>,
    pub words: Option<String>,
    pub broker_order_id: Option<String>,
}

/// One change of a master's position, with what every client got from it.
#[derive(Debug, Clone)]
pub(crate) struct StepRecord {
    pub traded_at: Timestamp,
    pub read_at: Timestamp,
    pub master: String,
    pub contract: String,
    pub segment: &'static str,
    pub product: &'static str,
    /// Without a sign.
    pub bought: i64,
    pub sold: i64,
    pub before: i64,
    pub after: i64,
    pub price: Decimal,
    pub results: Vec<ResultLine>,
}

/// What a client did not get, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NotMirrored {
    /// An exit was missed, so the client still holds it; else an entry was.
    pub is_left_open: bool,
    pub words: String,
    pub clients: Vec<String>,
}

impl StepRecord {
    fn new(row: StepRow, results: Vec<ResultLine>) -> Self {
        Self {
            traded_at: row.traded_at,
            read_at: row.read_at,
            master: row.master,
            contract: row.contract,
            segment: row.segment,
            product: row.product.words(),
            bought: row.bought,
            sold: row.sold,
            before: row.before,
            after: row.after,
            price: row.price,
            results,
        }
    }

    /// Opened or added to a position, or turned it round.
    fn is_entry(&self) -> bool {
        self.after != 0 && (self.after.signum() != self.before.signum() || self.after.abs() > self.before.abs())
    }

    /// The clients that did not get it, those with the same reason together. Somebody without an order because of its
    /// own settings or position got what it should.
    pub fn not_mirrored(&self) -> Vec<NotMirrored> {
        let mut groups: Vec<NotMirrored> = Vec::new();
        for result in &self.results {
            let is_right = || result.words.as_deref().is_some_and(is_as_it_should_be);
            let is_left_open = match result.outcome {
                Outcome::LeftOpen => true,
                Outcome::Missed => false,
                Outcome::Failed => !self.is_entry(),
                Outcome::NoOrder if self.is_entry() && !is_right() => false,
                Outcome::NoOrder | Outcome::NotNeeded | Outcome::Filled | Outcome::Moving => continue,
            };
            let words = result.words.clone().unwrap_or_else(|| "The order was not filled".to_owned());
            match groups.iter_mut().find(|one| one.is_left_open == is_left_open && one.words == words) {
                Some(group) => group.clients.push(result.client.clone()),
                None => groups.push(NotMirrored { is_left_open, words, clients: vec![result.client.clone()] }),
            }
        }
        groups
    }
}

/// What a client held in one contract, and what that brought on the day.
#[derive(Debug, Clone)]
pub(crate) struct PositionRecord {
    pub client_id: i64,
    pub master: String,
    pub contract: String,
    pub segment: &'static str,
    pub product: &'static str,
    /// With what was left open.
    pub held: i64,
    pub target: i64,
    /// Why the two differ: the client waits until the master is flat, or a part was not closed with the master.
    pub why: Option<String>,
    pub ledger: Ledger,
    pub last: Option<Decimal>,
}

impl PositionRecord {
    /// The open result; None without a price.
    pub fn open(&self) -> Option<Decimal> {
        self.last.map(|last| self.ledger.open(last))
    }

    /// Whether there is anything to see: something held, or something that should be.
    pub fn is_open(&self) -> bool {
        self.held != 0 || self.target != 0 || self.ledger.units != 0
    }
}

/// How many orders a client had on a day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OrderCount {
    pub client: String,
    pub orders: i64,
    pub filled: i64,
}

fn why_words(code: &str) -> &'static str {
    match code {
        "correct" => "Correct",
        "close" => "Close",
        "risk" => "Limit reached",
        _ => "Mirrored",
    }
}

/// Oldest first, those of a Correct or Close too.
pub(crate) async fn orders(pool: &PgPool, mode: Mode, day: Date) -> Result<Vec<OrderRecord>, sqlx::Error> {
    let (from, to) = day_bounds(day);
    let rows = sqlx::query(
        "SELECT o.created_at, o.ended_at, o.client_name, c.client_id IS NOT NULL AS is_there, c.code, m.name AS master, o.segment::text AS segment, o.symbol, \
                o.series, o.expiry, o.strike, o.option_type::text AS option_type, o.product::text AS product, o.units, \
                o.opens, o.limit_price, o.state::text AS state, o.why::text AS why, o.asked_by, o.words, \
                o.broker_order_id, coalesce(f.units, 0)::bigint AS filled, f.average \
         FROM client_order o LEFT JOIN client_account c USING (client_id) LEFT JOIN master m USING (master_id) \
         LEFT JOIN LATERAL (SELECT sum(units) AS units, round(sum(units * price) / nullif(sum(units), 0), 4) AS average \
                            FROM order_fill WHERE order_id = o.order_id) f ON true \
         WHERE o.mode = $1::app_mode AND o.created_at >= $2 AND o.created_at < $3 ORDER BY o.order_id",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Timestamp::from(from))
    .bind(jiff_sqlx::Timestamp::from(to))
    .fetch_all(pool)
    .await?;
    let record = |row: &sqlx::postgres::PgRow| {
        let segment = read_segment(row.try_get("segment")?)?;
        let (is_there, code): (bool, Option<String>) = (row.try_get("is_there")?, row.try_get("code")?);
        Ok(OrderRecord {
            at: moment(row, "created_at")?,
            ended_at: row.try_get::<Option<jiff_sqlx::Timestamp>, _>("ended_at")?.map(jiff_sqlx::Timestamp::to_jiff),
            client: row.try_get("client_name")?,
            account: is_there.then(|| code.unwrap_or_else(|| PRO.to_owned())),
            master: row.try_get("master")?,
            contract: read_contract(row, segment)?.to_string(),
            segment: segment.words(),
            product: read_product(row.try_get("product")?)?.words(),
            units: row.try_get("units")?,
            filled: row.try_get("filled")?,
            limit: row.try_get("limit_price")?,
            average: row.try_get("average")?,
            opens: row.try_get("opens")?,
            state: view::order_mark(row.try_get("state")?),
            why: why_words(row.try_get("why")?),
            asked_by: row.try_get("asked_by")?,
            words: row.try_get("words")?,
            broker_order_id: row.try_get("broker_order_id")?,
        })
    };
    rows.iter().map(record).collect()
}

/// The orders of each client on a day.
pub(crate) async fn order_counts(
    pool: &PgPool,
    mode: Mode,
    day: Date,
) -> Result<HashMap<i64, OrderCount>, sqlx::Error> {
    let (from, to) = day_bounds(day);
    let rows: Vec<(i64, String, i64, i64)> = sqlx::query_as(
        "SELECT client_id, (array_agg(client_name ORDER BY order_id DESC))[1], count(*), \
                count(*) FILTER (WHERE state = 'filled') \
         FROM client_order WHERE mode = $1::app_mode AND created_at >= $2 AND created_at < $3 GROUP BY client_id",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Timestamp::from(from))
    .bind(jiff_sqlx::Timestamp::from(to))
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(id, client, orders, filled)| (id, OrderCount { client, orders, filled })).collect())
}

/// The master trades of a day, oldest first.
pub(crate) async fn steps(pool: &PgPool, mode: Mode, day: Date) -> Result<Vec<StepRecord>, sqlx::Error> {
    let asked = Steps { mode, day, only_problems: false, text: "", before: None, most: i64::MAX };
    let mut steps = view::with_results(pool, &asked).await?;
    steps.reverse();
    Ok(steps.into_iter().map(|(row, results)| StepRecord::new(row, results)).collect())
}

/// The positions at the end of an earlier day, or those of now for the day that is counted now. One statement, so that a
/// day that ends meanwhile is never read half.
pub(crate) async fn positions(pool: &PgPool, mode: Mode, day: Date) -> Result<Vec<PositionRecord>, sqlx::Error> {
    const COLUMNS: &str = "client_id, master_id, segment, symbol, series, expiry, strike, option_type, traded_as, held, \
                           target, waits_words, left_open, filled, average, closed_today, last_price";
    let sql = format!(
        "SELECT p.client_id, m.name AS master, p.segment::text AS segment, p.symbol, p.series, p.expiry, p.strike, \
                p.option_type::text AS option_type, p.traded_as::text AS traded_as, p.held, p.target, p.waits_words, \
                p.left_open, p.filled, p.average, p.closed_today, p.last_price \
         FROM (SELECT {COLUMNS} FROM client_position \
               WHERE mode = $1::app_mode AND $2 = (SELECT trading_day FROM mirror_state) \
               UNION ALL SELECT {COLUMNS} FROM day_position WHERE mode = $1::app_mode AND day = $2) p \
         JOIN master m USING (master_id) \
         ORDER BY p.client_id, p.symbol, p.expiry, p.strike, p.option_type, p.traded_as, m.name"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(mode.as_str())
        .bind(jiff_sqlx::Date::from(day))
        .fetch_all(pool)
        .await?;
    let record = |row: &sqlx::postgres::PgRow| {
        let segment = read_segment(row.try_get("segment")?)?;
        let product: Product = read_product(row.try_get("traded_as")?)?;
        let (held, target): (i64, i64) = (row.try_get("held")?, row.try_get("target")?);
        let left_open: i64 = row.try_get("left_open")?;
        let waits: Option<String> = row.try_get("waits_words")?;
        let left = (left_open != 0).then(|| "Not closed with the master".to_owned());
        Ok(PositionRecord {
            client_id: row.try_get("client_id")?,
            master: row.try_get("master")?,
            contract: read_contract(row, segment)?.to_string(),
            segment: segment.words(),
            product: product.words(),
            held: held + left_open,
            target,
            why: left.or(waits),
            ledger: Ledger {
                units: row.try_get("filled")?,
                average: row.try_get("average")?,
                closed_today: row.try_get("closed_today")?,
            },
            last: row.try_get("last_price")?,
        })
    };
    rows.iter().map(record).collect()
}

/// The modes that a day belongs to: those in which something happened, and the one that ran at its end or runs now.
/// A TEST in which nothing happened does not count beside LIVE.
pub(crate) async fn modes_of(pool: &PgPool, day: Date) -> Result<Vec<Mode>, sqlx::Error> {
    let sql = format!(
        "SELECT mode::text, bool_or(has_records) FROM (\
             SELECT mode, true AS has_records FROM master_step WHERE {ANY_MODE} AND day = $1 \
             UNION SELECT mode, true FROM day_position WHERE {ANY_MODE} AND day = $1 \
             UNION SELECT p.mode, true FROM client_position p, mirror_state s WHERE s.trading_day = $1 \
             UNION SELECT mode, false FROM day_end WHERE day = $1 \
             UNION SELECT mode, false FROM mirror_state WHERE trading_day = $1) AS of_day GROUP BY mode"
    );
    let found: Vec<(String, bool)> =
        sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(jiff_sqlx::Date::from(day)).fetch_all(pool).await?;
    let is_live = found.iter().any(|(code, _)| code == Mode::Live.as_str());
    let counts =
        found.into_iter().filter(|(code, has_records)| *has_records || !is_live || code != Mode::Test.as_str());
    Ok(known(&counts.map(|(code, _)| code).collect::<Vec<_>>()))
}

/// The modes with any record at all; the one that runs now is always one of them.
pub(crate) async fn modes(pool: &PgPool) -> Result<Vec<Mode>, sqlx::Error> {
    let codes: Vec<String> = sqlx::query_scalar(
        "SELECT one::text FROM unnest(enum_range(NULL::app_mode)) AS one \
         WHERE EXISTS (SELECT FROM client_order WHERE mode = one) OR EXISTS (SELECT FROM master_step WHERE mode = one) \
            OR EXISTS (SELECT FROM mirror_state WHERE mode = one)",
    )
    .fetch_all(pool)
    .await?;
    Ok(known(&codes))
}

/// TEST first.
fn known(codes: &[String]) -> Vec<Mode> {
    [Mode::Test, Mode::Live].into_iter().filter(|mode| codes.iter().any(|code| code == mode.as_str())).collect()
}

/// Whether the masters traded or a client had an order on a day.
pub(crate) async fn has_records(pool: &PgPool, day: Date) -> Result<bool, sqlx::Error> {
    let (from, to) = day_bounds(day);
    let sql = format!(
        "SELECT EXISTS (SELECT FROM master_step WHERE {ANY_MODE} AND day = $1) \
             OR EXISTS (SELECT FROM client_order WHERE {ANY_MODE} AND created_at >= $2 AND created_at < $3)"
    );
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(jiff_sqlx::Date::from(day))
        .bind(jiff_sqlx::Timestamp::from(from))
        .bind(jiff_sqlx::Timestamp::from(to))
        .fetch_one(pool)
        .await
}

/// When the last thing of a day came in: a master trade that was read, or an order that was written or ended. None for
/// a day without any.
pub(crate) async fn last_change(pool: &PgPool, mode: Mode, day: Date) -> Result<Option<Timestamp>, sqlx::Error> {
    let (from, to) = day_bounds(day);
    let at: Option<jiff_sqlx::Timestamp> = sqlx::query_scalar(
        "SELECT greatest((SELECT max(read_at) FROM master_step WHERE mode = $1::app_mode AND day = $2), \
                         (SELECT max(greatest(created_at, ended_at)) FROM client_order \
                          WHERE mode = $1::app_mode AND created_at >= $3 AND created_at < $4))",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Date::from(day))
    .bind(jiff_sqlx::Timestamp::from(from))
    .bind(jiff_sqlx::Timestamp::from(to))
    .fetch_one(pool)
    .await?;
    Ok(at.map(jiff_sqlx::Timestamp::to_jiff))
}

/// The newest day before `day` that the app has seen the end of.
pub(crate) async fn last_ended_day(pool: &PgPool, before: Date) -> Result<Option<Date>, sqlx::Error> {
    let day: Option<jiff_sqlx::Date> = sqlx::query_scalar("SELECT max(day) FROM day_end WHERE day < $1")
        .bind(jiff_sqlx::Date::from(before))
        .fetch_one(pool)
        .await?;
    Ok(day.map(jiff_sqlx::Date::to_jiff))
}

/// How many lines the sheets of a download will have: orders, and master trades with one line for each client.
pub(crate) async fn line_counts(pool: &PgPool, mode: Mode, from: Date, to: Date) -> Result<(i64, i64), sqlx::Error> {
    let (start, _) = day_bounds(from);
    let (_, end) = day_bounds(to);
    sqlx::query_as(
        "SELECT (SELECT count(*) FROM client_order WHERE mode = $1::app_mode AND created_at >= $2 AND created_at < $3), \
                (SELECT count(*) FROM master_step LEFT JOIN step_result USING (step_id) \
                 WHERE mode = $1::app_mode AND day BETWEEN $4 AND $5)",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Timestamp::from(start))
    .bind(jiff_sqlx::Timestamp::from(end))
    .bind(jiff_sqlx::Date::from(from))
    .bind(jiff_sqlx::Date::from(to))
    .fetch_one(pool)
    .await
}

/// The clients as they are called now.
pub(crate) async fn client_names(pool: &PgPool) -> Result<HashMap<i64, String>, sqlx::Error> {
    let names: Vec<(i64, String)> =
        sqlx::query_as("SELECT client_id, name FROM client_account").fetch_all(pool).await?;
    Ok(names.into_iter().collect())
}
