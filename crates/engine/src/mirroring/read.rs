//! Reads the steps of a day and what every client got from them, for the Orders page and the Dashboard (rules 17 to
//! 19). Everything comes from the tables, so an earlier day reads the same as today.

use std::collections::HashMap;

use domain::mirroring::Product;
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

use super::problems_of::LEFT_OPEN;
use super::store::moment;
use super::view::DayView;
use crate::platform::codes::{read_contract, read_product, read_segment, unreadable};
use crate::platform::config::Mode;

pub(super) struct StepRow {
    pub id: i64,
    pub mode: Mode,
    pub master: String,
    pub contract: String,
    pub segment: &'static str,
    pub product: Product,
    pub bought: i64,
    pub sold: i64,
    pub before: i64,
    pub after: i64,
    pub price: Decimal,
    pub traded_at: Timestamp,
    pub read_at: Timestamp,
}

pub(super) struct ResultRow {
    pub step_id: i64,
    pub client_id: i64,
    pub client: String,
    pub size: String,
    pub held: i64,
    pub target: i64,
    /// "entry" or "left_open".
    pub missed: Option<String>,
    pub missed_units: i64,
    pub words: Option<String>,
}

pub(super) struct OrderRow {
    pub id: i64,
    pub step_id: i64,
    pub client_id: i64,
    pub units: i64,
    pub opens: bool,
    pub limit: Decimal,
    pub state: String,
    pub words: Option<String>,
    pub created_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub filled: i64,
    pub average: Option<Decimal>,
}

/// What the page is asked for.
#[derive(Debug, Clone)]
pub(super) struct Steps<'q> {
    pub mode: Mode,
    pub day: Date,
    pub only_problems: bool,
    /// Part of a contract's or a client's name.
    pub text: &'q str,
    /// Only steps with a smaller number, for the next page.
    pub before: Option<i64>,
    pub most: i64,
}

fn step(row: &PgRow) -> Result<StepRow, sqlx::Error> {
    let segment = read_segment(row.try_get("segment")?)?;
    Ok(StepRow {
        id: row.try_get("step_id")?,
        mode: Mode::parse(row.try_get("mode")?).ok_or_else(|| unreadable("mode"))?,
        master: row.try_get("master")?,
        contract: read_contract(row, segment)?.to_string(),
        segment: segment.words(),
        product: read_product(row.try_get("product")?)?,
        bought: row.try_get("bought")?,
        sold: row.try_get("sold")?,
        before: row.try_get("units_before")?,
        after: row.try_get("units_after")?,
        price: row.try_get("price")?,
        traded_at: moment(row, "traded_at")?,
        read_at: moment(row, "read_at")?,
    })
}

const STEP_COLUMNS: &str = "SELECT s.step_id, s.mode::text AS mode, m.name AS master, s.segment::text AS segment, s.symbol, s.series, s.expiry, \
     s.strike, s.option_type::text AS option_type, s.product::text AS product, s.bought, s.sold, s.units_before, \
     s.units_after, s.price, s.traded_at, s.read_at FROM master_step s JOIN master m USING (master_id)";

/// Newest first.
pub(super) async fn steps(pool: &PgPool, asked: &Steps<'_>) -> Result<Vec<StepRow>, sqlx::Error> {
    // The strike is written without its zeros and the expiry as the pages write it, so that "26000 ce" is found.
    let sql = format!(
        "{STEP_COLUMNS} WHERE s.mode = $1::app_mode AND s.day = $2 AND ($3::bigint IS NULL OR s.step_id < $3) \
         AND (NOT $4 OR EXISTS (SELECT FROM step_result r WHERE r.step_id = s.step_id AND r.missed IS NOT NULL)) \
         AND (SELECT coalesce(bool_and(strpos(upper(concat_ws(' ', s.symbol, to_char(s.expiry, 'FMDD Mon'), \
                  trim_scale(s.strike), s.option_type::text, m.name, \
                  (SELECT string_agg(r.client_name, ' ') FROM step_result r WHERE r.step_id = s.step_id))), word) > 0), \
              true) FROM regexp_split_to_table(upper($5), '\\s+') AS word) \
         ORDER BY s.step_id DESC LIMIT $6"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(asked.mode.as_str())
        .bind(jiff_sqlx::Date::from(asked.day))
        .bind(asked.before)
        .bind(asked.only_problems)
        .bind(asked.text.trim())
        .bind(asked.most)
        .fetch_all(pool)
        .await?;
    rows.iter().map(step).collect()
}

pub(super) async fn one_step(pool: &PgPool, id: i64) -> Result<Option<StepRow>, sqlx::Error> {
    let sql = format!("{STEP_COLUMNS} WHERE s.step_id = $1");
    sqlx::query(sqlx::AssertSqlSafe(sql)).bind(id).fetch_optional(pool).await?.as_ref().map(step).transpose()
}

pub(super) async fn results(pool: &PgPool, steps: &[i64]) -> Result<Vec<ResultRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT step_id, client_id, client_name, size, held, target, missed::text AS missed, \
                coalesce(missed_units, 0) AS missed_units, words \
         FROM step_result WHERE step_id = ANY($1) ORDER BY step_id DESC, client_id",
    )
    .bind(steps)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(ResultRow {
                step_id: row.try_get("step_id")?,
                client_id: row.try_get("client_id")?,
                client: row.try_get("client_name")?,
                size: row.try_get("size")?,
                held: row.try_get("held")?,
                target: row.try_get("target")?,
                missed: row.try_get("missed")?,
                missed_units: row.try_get("missed_units")?,
                words: row.try_get("words")?,
            })
        })
        .collect()
}

/// The orders of each step and client, oldest first.
pub(super) async fn orders(pool: &PgPool, steps: &[i64]) -> Result<HashMap<(i64, i64), Vec<OrderRow>>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT o.order_id, o.step_id, o.client_id, o.units, o.opens, o.limit_price, o.state::text AS state, o.words, \
                o.created_at, o.ended_at, coalesce(f.units, 0)::bigint AS filled, f.average \
         FROM client_order o LEFT JOIN LATERAL ( \
             SELECT sum(units) AS units, round(sum(units * price) / nullif(sum(units), 0), 2) AS average \
             FROM order_fill WHERE order_id = o.order_id) f ON true \
         WHERE o.step_id = ANY($1) ORDER BY o.order_id",
    )
    .bind(steps)
    .fetch_all(pool)
    .await?;
    let mut orders: HashMap<(i64, i64), Vec<OrderRow>> = HashMap::new();
    for row in &rows {
        let order = OrderRow {
            id: row.try_get("order_id")?,
            step_id: row.try_get("step_id")?,
            client_id: row.try_get("client_id")?,
            units: row.try_get("units")?,
            opens: row.try_get("opens")?,
            limit: row.try_get("limit_price")?,
            state: row.try_get("state")?,
            words: row.try_get("words")?,
            created_at: moment(row, "created_at")?,
            ended_at: row.try_get::<Option<jiff_sqlx::Timestamp>, _>("ended_at")?.map(jiff_sqlx::Timestamp::to_jiff),
            filled: row.try_get("filled")?,
            average: row.try_get("average")?,
        };
        orders.entry((order.step_id, order.client_id)).or_default().push(order);
    }
    Ok(orders)
}

pub(super) async fn counts(pool: &PgPool, mode: Mode, day: Date) -> Result<DayView, sqlx::Error> {
    let row = sqlx::query(
        "WITH steps AS (SELECT step_id FROM master_step WHERE mode = $1::app_mode AND day = $2) \
         SELECT (SELECT count(*) FROM steps) AS steps, \
                (SELECT count(*) FROM client_order JOIN steps USING (step_id)) AS orders, \
                (SELECT count(*) FROM client_order JOIN steps USING (step_id) WHERE state = 'filled') AS filled, \
                (SELECT count(*) FROM step_result JOIN steps USING (step_id) WHERE missed = 'entry') AS missed, \
                (SELECT count(*) FROM step_result JOIN steps USING (step_id) WHERE missed = 'left_open') AS left_open",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Date::from(day))
    .fetch_one(pool)
    .await?;
    Ok(DayView {
        steps: row.try_get("steps")?,
        orders: row.try_get("orders")?,
        filled: row.try_get("filled")?,
        missed: row.try_get("missed")?,
        left_open: row.try_get("left_open")?,
    })
}

/// How much of each client was left open, without a sign, until a person closed it or marked it as done.
pub(super) async fn left_open(pool: &PgPool, mode: Mode) -> Result<HashMap<i64, i64>, sqlx::Error> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT client_id, sum(abs(missed_units))::bigint FROM step_result r JOIN master_step USING (step_id) \
         WHERE mode = $1::app_mode AND missed = 'left_open' AND EXISTS (SELECT FROM problem p \
             WHERE p.step_id = r.step_id AND p.kind = $2 AND p.done_at IS NULL) \
         AND EXISTS (SELECT FROM client_position c WHERE c.mode = master_step.mode AND c.client_id = r.client_id \
             AND c.master_id = master_step.master_id AND c.product = master_step.product AND c.left_open <> 0 \
             AND c.segment = master_step.segment AND c.symbol = master_step.symbol \
             AND c.series IS NOT DISTINCT FROM master_step.series AND c.expiry IS NOT DISTINCT FROM master_step.expiry \
             AND c.strike IS NOT DISTINCT FROM master_step.strike \
             AND c.option_type IS NOT DISTINCT FROM master_step.option_type) \
         GROUP BY client_id",
    )
    .bind(mode.as_str())
    .bind(LEFT_OPEN)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Days with master trades, newest first.
pub(super) async fn days(pool: &PgPool, mode: Mode, most: i64) -> Result<Vec<Date>, sqlx::Error> {
    let days: Vec<jiff_sqlx::Date> =
        sqlx::query_scalar("SELECT DISTINCT day FROM master_step WHERE mode = $1::app_mode ORDER BY day DESC LIMIT $2")
            .bind(mode.as_str())
            .bind(most)
            .fetch_all(pool)
            .await?;
    Ok(days.into_iter().map(jiff_sqlx::Date::to_jiff).collect())
}

/// Steps since a moment that were not mirrored, for the note of a pause.
pub(super) async fn missed_since(pool: &PgPool, mode: Mode, since: Timestamp) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(DISTINCT step_id) FROM step_result JOIN master_step USING (step_id) \
         WHERE mode = $1::app_mode AND read_at >= $2 AND missed IS NOT NULL",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Timestamp::from(since))
    .fetch_one(pool)
    .await
}

/// One trade of a step, with the place it was read from.
pub(super) struct TradeRow {
    /// The kind of file; None when the broker's list of an XTS account gave it.
    pub kind: Option<String>,
    pub segment: &'static str,
    pub line: Option<i64>,
    pub number: Option<String>,
    pub is_buy: bool,
    pub units: i64,
    pub price: Decimal,
    pub traded_at: Timestamp,
    pub read_at: Timestamp,
}

pub(super) async fn trades(pool: &PgPool, step: i64) -> Result<Vec<TradeRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT t.kind::text AS kind, t.segment::text AS segment, t.line, t.trade_number, t.side = 'buy' AS is_buy, \
                t.units, t.price, t.traded_at, t.read_at \
         FROM master_step_trade st JOIN master_trade t ON t.id = st.trade_id WHERE st.step_id = $1 \
         ORDER BY t.traded_at, t.id",
    )
    .bind(step)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(TradeRow {
                kind: row.try_get("kind")?,
                segment: read_segment(row.try_get("segment")?)?.words(),
                line: row.try_get("line")?,
                number: row.try_get("trade_number")?,
                is_buy: row.try_get("is_buy")?,
                units: row.try_get("units")?,
                price: row.try_get("price")?,
                traded_at: moment(row, "traded_at")?,
                read_at: moment(row, "read_at")?,
            })
        })
        .collect()
}
