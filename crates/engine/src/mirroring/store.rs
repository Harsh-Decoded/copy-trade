//! The tables of mirroring. Every function takes the caller's transaction or pool.

use std::collections::HashMap;

use domain::master_file::TradedContract;
use domain::mirroring::{ClientPosition, IntradayStops, Ledger, MirrorRules, Missed, MissedKind, Product};
use domain::refusal::AfterRefusal;
use domain::users::UserId;
use jiff::Timestamp;
use jiff::civil::{Date, Time};
use rust_decimal::Decimal;
use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{PgConnection, PgExecutor, Postgres, Row};

use super::problems_of::LEFT_OPEN;
use super::state::{Killed, Place, Position, RefusalStop, Run, RunState, SavedRules, Waits, WaitsWhy, Why};
use crate::platform::codes::{
    contract_columns, product_code, read_contract, read_product, read_segment, segment_code, unreadable,
};
use crate::platform::config::Mode;
use crate::problems::Alerts;

const fn run_code(run: Run) -> &'static str {
    match run {
        Run::Stopped => "stopped",
        Run::Running => "running",
        Run::Paused => "paused",
    }
}

const fn why_code(why: Why) -> &'static str {
    match why {
        Why::Mirror => "mirror",
        Why::Correct => "correct",
        Why::Close => "close",
        Why::Risk => "risk",
    }
}

const WAITS: [(WaitsWhy, &str); 5] = [
    (WaitsWhy::JoinedLater, "joined_later"),
    (WaitsWhy::Missed, "missed"),
    (WaitsWhy::Recounted, "recounted"),
    (WaitsWhy::Closed, "closed"),
    (WaitsWhy::Limit, "limit"),
];

fn waits_code(why: WaitsWhy) -> &'static str {
    WAITS.iter().find(|(one, _)| *one == why).map_or("missed", |(_, code)| code)
}

fn read_waits(row: &PgRow) -> Result<Option<Waits>, sqlx::Error> {
    let code: Option<&str> = row.try_get("waits_why")?;
    let words: Option<String> = row.try_get("waits_words")?;
    let (Some(code), Some(words)) = (code, words) else { return Ok(None) };
    let why = WAITS.iter().find(|(_, one)| *one == code).ok_or_else(|| unreadable("waits_why"))?.0;
    Ok(Some(Waits { why, words }))
}

pub(super) const fn missed_code(kind: MissedKind) -> &'static str {
    match kind {
        MissedKind::Entry => "entry",
        MissedKind::LeftOpen => "left_open",
    }
}

pub(crate) fn moment(row: &PgRow, column: &str) -> Result<Timestamp, sqlx::Error> {
    Ok(row.try_get::<jiff_sqlx::Timestamp, _>(column)?.to_jiff())
}

type Statement<'q> = Query<'q, Postgres, PgArguments>;

/// Binds segment, symbol, series, expiry, strike, option_type and product, in this order.
fn bind_contract<'q>(statement: Statement<'q>, contract: &'q TradedContract, product: Product) -> Statement<'q> {
    let (series, strike, option_type) = contract_columns(contract);
    statement
        .bind(segment_code(contract.segment))
        .bind(&contract.symbol)
        .bind(series)
        .bind(contract.expiry().map(jiff_sqlx::Date::from))
        .bind(strike)
        .bind(option_type)
        .bind(product_code(product))
}

// --- Whether it runs, and the rules --------------------------------------------------------------------------------

pub(super) async fn run_state(conn: impl PgExecutor<'_>) -> Result<Option<RunState>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT mode::text AS mode, run::text AS run, since, c.name, words, trading_day, killed_at, killed_words, \
                k.name AS killed_by \
         FROM mirror_state LEFT JOIN app_user c ON c.user_id = changed_by LEFT JOIN app_user k ON k.user_id = killed_by",
    )
    .fetch_optional(conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let runs = [Run::Stopped, Run::Running, Run::Paused];
    let run: &str = row.try_get("run")?;
    let killed_at: Option<jiff_sqlx::Timestamp> = row.try_get("killed_at")?;
    Ok(Some(RunState {
        mode: Mode::parse(row.try_get("mode")?).ok_or_else(|| unreadable("mode"))?,
        run: runs.into_iter().find(|one| run_code(*one) == run).ok_or_else(|| unreadable("run"))?,
        since: moment(&row, "since")?,
        by: row.try_get("name")?,
        words: row.try_get("words")?,
        day: row.try_get::<jiff_sqlx::Date, _>("trading_day")?.to_jiff(),
        killed: match killed_at {
            Some(at) => Some(Killed {
                since: at.to_jiff(),
                by: row.try_get("killed_by")?,
                words: row.try_get::<Option<String>, _>("killed_words")?.unwrap_or_default(),
            }),
            None => None,
        },
    }))
}

pub(super) async fn save_run_state(
    conn: &mut PgConnection,
    state: &RunState,
    by: Option<&UserId>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO mirror_state (mode, run, since, changed_by, words, trading_day) \
         VALUES ($1::app_mode, $2::mirror_run, $3, $4, $5, $6) \
         ON CONFLICT (is_only) DO UPDATE SET mode = excluded.mode, run = excluded.run, since = excluded.since, \
             changed_by = excluded.changed_by, words = excluded.words, trading_day = excluded.trading_day",
    )
    .bind(state.mode.as_str())
    .bind(run_code(state.run))
    .bind(jiff_sqlx::Timestamp::from(state.since))
    .bind(by.map(UserId::as_str))
    .bind(&state.words)
    .bind(jiff_sqlx::Date::from(state.day))
    .execute(conn)
    .await?;
    Ok(())
}

/// In a database that comes from a backup: stopped, whatever ran when the backup was made, and in TEST. Only when a client
/// had something real open the app stays in LIVE, which it never leaves then. Nobody knows what was closed since the
/// backup, so no master trade touches these positions until a person has compared them with the broker.
pub(crate) async fn stop_after_restore(conn: &mut PgConnection, at: Timestamp, words: &str) -> Result<(), sqlx::Error> {
    // Orders on their way count as done here as everywhere. What does not happen of them is taken out of the part that is
    // left open once the broker has told it.
    sqlx::query(
        "UPDATE client_position SET left_open = held + left_open, held = 0, target = 0, is_waiting = true, \
             waits_why = 'recounted', waits_words = $1 \
         WHERE mode = 'live' AND (held <> 0 OR left_open <> 0 OR filled <> 0)",
    )
    .bind(words)
    .execute(&mut *conn)
    .await?;
    let is_live: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM client_position WHERE mode = 'live' AND (held <> 0 OR left_open <> 0)) \
             OR EXISTS (SELECT FROM client_order WHERE mode = 'live' AND ended_at IS NULL)",
    )
    .fetch_one(&mut *conn)
    .await?;
    let (mode, words) = if is_live {
        (Mode::Live, format!("{words}. Compare the positions with the broker before you start"))
    } else {
        (Mode::Test, words.to_owned())
    };
    sqlx::query(
        "UPDATE mirror_state SET mode = $1::app_mode, run = 'stopped', since = $2, changed_by = NULL, words = $3",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(words)
    .execute(conn)
    .await?;
    Ok(())
}

/// The kill switch, on or off. Called once mirroring is saved as stopped.
pub(super) async fn save_killed(
    conn: &mut PgConnection,
    killed: Option<&Killed>,
    by: Option<&UserId>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE mirror_state SET killed_at = $1, killed_words = $2, killed_by = $3")
        .bind(killed.map(|killed| jiff_sqlx::Timestamp::from(killed.since)))
        .bind(killed.map(|killed| &killed.words))
        .bind(killed.and(by).map(UserId::as_str))
        .execute(conn)
        .await?;
    Ok(())
}

pub(super) async fn save_day(conn: &mut PgConnection, day: Date) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE mirror_state SET trading_day = $1").bind(jiff_sqlx::Date::from(day)).execute(conn).await?;
    Ok(())
}

pub(super) async fn rules(conn: impl PgExecutor<'_>) -> Result<SavedRules, sqlx::Error> {
    let Some(row) =
        sqlx::query("SELECT *, after_refusal::text AS after_refusal FROM mirror_rule").fetch_optional(conn).await?
    else {
        return Ok(SavedRules::default());
    };
    let time = |column: &str| -> Result<Time, sqlx::Error> { Ok(row.try_get::<jiff_sqlx::Time, _>(column)?.to_jiff()) };
    let number = |column: &str| -> Result<u32, sqlx::Error> {
        u32::try_from(row.try_get::<i32, _>(column)?).map_err(|_| unreadable("mirror_rule"))
    };
    let mirror = MirrorRules {
        limit_percent: MirrorRules::check_limit_percent(row.try_get("limit_percent")?)
            .map_err(|_| unreadable("limit_percent"))?,
        opening_orders_a_minute: MirrorRules::check_opening_orders(number("opening_orders")?)
            .map_err(|_| unreadable("opening_orders"))?,
        entry_waits: MirrorRules::check_entry_waits(number("entry_waits")?).map_err(|_| unreadable("entry_waits"))?,
        intraday_stops: IntradayStops {
            nse_fo: time("mis_stop_nse_fo")?,
            bse_fo: time("mis_stop_bse_fo")?,
            nse_cash: time("mis_stop_nse_cash")?,
            bse_cash: time("mis_stop_bse_cash")?,
        },
    };
    let alerts = Alerts {
        shows_message: row.try_get("shows_message")?,
        plays_sound: row.try_get("plays_sound")?,
        also_yellow: row.try_get("also_yellow")?,
    };
    let after_refusal: &str = row.try_get("after_refusal")?;
    let after_refusal = AfterRefusal::parse(after_refusal).ok_or_else(|| unreadable("after_refusal"))?;
    Ok(SavedRules { mirror, after_refusal, alerts, version: Some(row.try_get("version")?) })
}

pub(super) async fn save_rules(
    conn: &mut PgConnection,
    rules: &SavedRules,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    let (mirror, stops) = (&rules.mirror, &rules.mirror.intraday_stops);
    sqlx::query(
        "INSERT INTO mirror_rule (limit_percent, opening_orders, entry_waits, mis_stop_nse_fo, mis_stop_bse_fo, \
                                  mis_stop_nse_cash, mis_stop_bse_cash, shows_message, plays_sound, also_yellow, \
                                  version, updated_at, updated_by, after_refusal) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14::after_refusal) \
         ON CONFLICT (is_only) DO UPDATE SET limit_percent = excluded.limit_percent, \
             opening_orders = excluded.opening_orders, entry_waits = excluded.entry_waits, \
             mis_stop_nse_fo = excluded.mis_stop_nse_fo, mis_stop_bse_fo = excluded.mis_stop_bse_fo, \
             mis_stop_nse_cash = excluded.mis_stop_nse_cash, mis_stop_bse_cash = excluded.mis_stop_bse_cash, \
             shows_message = excluded.shows_message, plays_sound = excluded.plays_sound, \
             also_yellow = excluded.also_yellow, version = excluded.version, updated_at = excluded.updated_at, \
             updated_by = excluded.updated_by, after_refusal = excluded.after_refusal",
    )
    .bind(mirror.limit_percent)
    .bind(i32::try_from(mirror.opening_orders_a_minute).unwrap_or(i32::MAX))
    .bind(i32::try_from(mirror.entry_waits.as_secs()).unwrap_or(i32::MAX))
    .bind(jiff_sqlx::Time::from(stops.nse_fo))
    .bind(jiff_sqlx::Time::from(stops.bse_fo))
    .bind(jiff_sqlx::Time::from(stops.nse_cash))
    .bind(jiff_sqlx::Time::from(stops.bse_cash))
    .bind(rules.alerts.shows_message)
    .bind(rules.alerts.plays_sound)
    .bind(rules.alerts.also_yellow)
    .bind(rules.version.unwrap_or(1))
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .bind(rules.after_refusal.code())
    .execute(conn)
    .await?;
    Ok(())
}

// --- Positions -----------------------------------------------------------------------------------------------------

pub(super) async fn positions(conn: impl PgExecutor<'_>, mode: Mode) -> Result<HashMap<Place, Position>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT client_id, master_id, segment::text AS segment, symbol, series, expiry, strike, \
                option_type::text AS option_type, product::text AS product, traded_as::text AS traded_as, held, target, \
                is_waiting, waits_why::text AS waits_why, waits_words, filled, average, closed_today, \
                left_open, filled_at, last_price \
         FROM client_position WHERE mode = $1::app_mode",
    )
    .bind(mode.as_str())
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let segment = read_segment(row.try_get("segment")?)?;
            let place = Place {
                client_id: row.try_get("client_id")?,
                master_id: row.try_get("master_id")?,
                contract: read_contract(row, segment)?,
                product: read_product(row.try_get("product")?)?,
            };
            let position = Position {
                rules: ClientPosition {
                    held: row.try_get("held")?,
                    target: row.try_get("target")?,
                    is_waiting: row.try_get("is_waiting")?,
                },
                traded_as: read_product(row.try_get("traded_as")?)?,
                waits: read_waits(row)?,
                ledger: Ledger {
                    units: row.try_get("filled")?,
                    average: row.try_get("average")?,
                    closed_today: row.try_get("closed_today")?,
                },
                left_open: row.try_get("left_open")?,
                filled_at: row
                    .try_get::<Option<jiff_sqlx::Timestamp>, _>("filled_at")?
                    .map(jiff_sqlx::Timestamp::to_jiff),
                last: row.try_get("last_price")?,
            };
            Ok((place, position))
        })
        .collect()
}

pub(super) async fn save_position(
    conn: &mut PgConnection,
    mode: Mode,
    place: &Place,
    position: &Position,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    let statement = sqlx::query(
        "INSERT INTO client_position (mode, client_id, master_id, traded_as, held, target, is_waiting, waits_why, waits_words, \
                                      filled, average, closed_today, filled_at, last_price, updated_at, segment, symbol, \
                                      series, expiry, strike, option_type, product, left_open) \
         VALUES ($1::app_mode, $2, $3, $4::trade_product, $5, $6, $7, $8::waits_why, $9, $10, $11, $12, $13, $14, \
                 $15, $16::market_segment, $17, $18, $19, $20, $21::option_type, $22::trade_product, $23) \
         ON CONFLICT (mode, client_id, master_id, segment, symbol, series, expiry, strike, option_type, product) \
         DO UPDATE SET traded_as = excluded.traded_as, held = excluded.held, target = excluded.target, \
             is_waiting = excluded.is_waiting, waits_why = excluded.waits_why, \
             waits_words = excluded.waits_words, filled = excluded.filled, \
             average = excluded.average, closed_today = excluded.closed_today, \
             filled_at = excluded.filled_at, last_price = excluded.last_price, updated_at = excluded.updated_at, \
             left_open = excluded.left_open",
    )
    .bind(mode.as_str())
    .bind(place.client_id)
    .bind(place.master_id)
    .bind(product_code(position.traded_as))
    .bind(position.rules.held)
    .bind(position.rules.target)
    .bind(position.rules.is_waiting)
    .bind(position.waits.as_ref().map(|waits| waits_code(waits.why)))
    .bind(position.waits.as_ref().map(|waits| &waits.words))
    .bind(position.ledger.units)
    .bind(position.ledger.average)
    .bind(position.ledger.closed_today)
    .bind(position.filled_at.map(jiff_sqlx::Timestamp::from))
    .bind(position.last)
    .bind(jiff_sqlx::Timestamp::from(at));
    bind_contract(statement, &place.contract, place.product).bind(position.left_open).execute(conn).await?;
    Ok(())
}

/// Whether an exit that a limit or a person ordered since the limit was reached ended without closing the position, though
/// the broker had it or could have had it, or a person cancelled it. What never went out does not count (rule 28 of part
/// 7), and neither does an order whose rest goes on at a new price: only what was left open has a problem.
pub(super) async fn is_left_to_a_person(
    conn: impl PgExecutor<'_>,
    mode: Mode,
    (place, traded_as): (&Place, Product),
    reached_at: Timestamp,
) -> Result<bool, sqlx::Error> {
    let statement = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM client_order o JOIN problem p ON p.key = 'not_sent:' || o.order_id \
         WHERE o.mode = $1::app_mode AND o.client_id = $2 AND o.master_id = $3 AND o.segment = $4::market_segment \
             AND o.symbol = $5 AND o.series IS NOT DISTINCT FROM $6 AND o.expiry IS NOT DISTINCT FROM $7 \
             AND o.strike IS NOT DISTINCT FROM $8 AND o.option_type IS NOT DISTINCT FROM $9::option_type \
             AND o.product = $10::trade_product AND o.created_at >= $11 AND o.step_id IS NULL AND p.kind = $12 \
             AND (o.state IN ('refused', 'cancelled') OR (o.state = 'not_sent' AND o.sent_at IS NOT NULL)))",
    );
    let (series, strike, option_type) = contract_columns(&place.contract);
    statement
        .bind(mode.as_str())
        .bind(place.client_id)
        .bind(place.master_id)
        .bind(segment_code(place.contract.segment))
        .bind(&place.contract.symbol)
        .bind(series)
        .bind(place.contract.expiry().map(jiff_sqlx::Date::from))
        .bind(strike)
        .bind(option_type)
        .bind(product_code(traded_as))
        .bind(jiff_sqlx::Timestamp::from(reached_at))
        .bind(LEFT_OPEN)
        .fetch_one(conn)
        .await
}

/// Two rows of tables that name a contract are about the same one.
const SAME_CONTRACT: &str = "a.segment = b.segment AND a.symbol = b.symbol AND a.series IS NOT DISTINCT FROM b.series \
     AND a.expiry IS NOT DISTINCT FROM b.expiry AND a.strike IS NOT DISTINCT FROM b.strike \
     AND a.option_type IS NOT DISTINCT FROM b.option_type";

/// A person dealt with what a client had left open there: solves the problems of it that are now over for every client.
/// Called once [`Position::left_open`] is saved. Whether there was one.
pub(super) async fn left_open_is_over(
    conn: &mut PgConnection,
    mode: Mode,
    place: &Place,
    at: Timestamp,
) -> Result<bool, sqlx::Error> {
    // `a` is the client's position that a person changed, `b` the step that was not followed, `c` who is still in it.
    let of_step = SAME_CONTRACT.replace("a.", "c.");
    let sql = format!(
        "UPDATE problem p SET done_at = $11 FROM client_position a JOIN master_step b \
             ON b.mode = a.mode AND b.master_id = a.master_id AND b.product = a.product AND {SAME_CONTRACT} \
         WHERE a.mode = $1::app_mode AND a.client_id = $2 AND a.master_id = $3 AND a.segment = $4::market_segment \
             AND a.symbol = $5 AND a.series IS NOT DISTINCT FROM $6 AND a.expiry IS NOT DISTINCT FROM $7 \
             AND a.strike IS NOT DISTINCT FROM $8 AND a.option_type IS NOT DISTINCT FROM $9::option_type \
             AND a.product = $10::trade_product \
             AND p.step_id = b.step_id AND p.kind = $12 AND p.done_at IS NULL \
             AND NOT EXISTS (SELECT FROM client_position c WHERE c.left_open <> 0 AND c.mode = b.mode \
                 AND c.master_id = b.master_id AND c.product = b.product AND {of_step} \
                 AND (c.client_id = p.client_id OR EXISTS (SELECT FROM step_result r \
                     WHERE r.step_id = b.step_id AND r.client_id = c.client_id AND r.missed = 'left_open')))"
    );
    let statement =
        sqlx::query(sqlx::AssertSqlSafe(sql)).bind(mode.as_str()).bind(place.client_id).bind(place.master_id);
    let statement = bind_contract(statement, &place.contract, place.product);
    let of_steps = statement.bind(jiff_sqlx::Timestamp::from(at)).bind(LEFT_OPEN).execute(&mut *conn).await?;
    // An order of a person or a limit that the end of the app cut off has no step (`problems_of::not_sent`).
    let sql = format!(
        "UPDATE problem p SET done_at = $1 FROM client_order a \
         WHERE a.mode = $2::app_mode AND a.client_id = $3 AND a.master_id = $4 AND a.segment = $5::market_segment \
             AND a.symbol = $6 AND a.step_id IS NULL AND a.state IN ('not_sent', 'refused', 'cancelled') \
             AND p.key = 'not_sent:' || a.order_id AND p.kind = $7 AND p.done_at IS NULL \
             AND NOT EXISTS (SELECT FROM client_position b WHERE b.left_open <> 0 AND b.mode = a.mode \
                 AND b.client_id = a.client_id AND b.master_id = a.master_id AND {SAME_CONTRACT})"
    );
    let statement = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(jiff_sqlx::Timestamp::from(at));
    let statement = statement.bind(mode.as_str()).bind(place.client_id).bind(place.master_id);
    let statement = statement.bind(segment_code(place.contract.segment)).bind(&place.contract.symbol).bind(LEFT_OPEN);
    let of_orders = statement.execute(conn).await?;
    Ok(of_steps.rows_affected() + of_orders.rows_affected() > 0)
}

/// The last price known of a contract, for everyone who holds it.
pub(super) async fn save_last_price(
    conn: &mut PgConnection,
    mode: Mode,
    contract: &TradedContract,
    price: Decimal,
) -> Result<(), sqlx::Error> {
    let (series, strike, option_type) = contract_columns(contract);
    sqlx::query(
        "UPDATE client_position SET last_price = $8 WHERE mode = $1::app_mode \
             AND (held <> 0 OR filled <> 0) AND segment = $2::market_segment AND symbol = $3 AND series IS NOT DISTINCT FROM $4 \
             AND expiry IS NOT DISTINCT FROM $5 AND strike IS NOT DISTINCT FROM $6 \
             AND option_type IS NOT DISTINCT FROM $7::option_type AND last_price IS DISTINCT FROM $8",
    )
    .bind(mode.as_str())
    .bind(segment_code(contract.segment))
    .bind(&contract.symbol)
    .bind(series)
    .bind(contract.expiry().map(jiff_sqlx::Date::from))
    .bind(strike)
    .bind(option_type)
    .bind(price)
    .execute(conn)
    .await?;
    Ok(())
}

/// Whether there is anything of today, also of a mode that does not run now.
pub(super) async fn has_positions(conn: &mut PgConnection, mode: Mode) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT FROM client_position WHERE mode = $1::app_mode)")
        .bind(mode.as_str())
        .fetch_one(conn)
        .await
}

/// Keeps what everyone holds at the end of a day, and what the day brought. Also when the app leaves the mode before
/// that; what it brings when it comes back on the same day is added then.
pub(super) async fn end_day(conn: &mut PgConnection, mode: Mode, day: Date, at: Timestamp) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO day_end (mode, day, ended_at) VALUES ($1::app_mode, $2, $3) \
         ON CONFLICT (mode, day) DO UPDATE SET ended_at = excluded.ended_at",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Date::from(day))
    .bind(jiff_sqlx::Timestamp::from(at))
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO day_position (mode, day, client_id, master_id, segment, symbol, series, expiry, strike, option_type, \
                                   product, traded_as, held, target, waits_words, left_open, filled, average, \
                                   closed_today, last_price) \
         SELECT mode, $2, client_id, master_id, segment, symbol, series, expiry, strike, option_type, product, traded_as, \
                held, target, waits_words, left_open, filled, average, closed_today, last_price \
         FROM client_position WHERE mode = $1::app_mode \
             AND (held <> 0 OR target <> 0 OR left_open <> 0 OR filled <> 0 OR closed_today <> 0)",
    )
    .bind(mode.as_str())
    .bind(jiff_sqlx::Date::from(day))
    .execute(conn)
    .await?;
    Ok(())
}

pub(super) async fn delete_position(conn: &mut PgConnection, mode: Mode, place: &Place) -> Result<(), sqlx::Error> {
    let statement = sqlx::query(
        "DELETE FROM client_position WHERE mode = $1::app_mode AND client_id = $2 AND master_id = $3 \
             AND segment = $4::market_segment AND symbol = $5 AND series IS NOT DISTINCT FROM $6 \
             AND expiry IS NOT DISTINCT FROM $7 AND strike IS NOT DISTINCT FROM $8 \
             AND option_type IS NOT DISTINCT FROM $9::option_type AND product = $10::trade_product",
    )
    .bind(mode.as_str())
    .bind(place.client_id)
    .bind(place.master_id);
    bind_contract(statement, &place.contract, place.product).execute(conn).await?;
    Ok(())
}

/// Rule 16: a file was counted again and the master's position is another one. Clients only get smaller until the
/// master is flat.
pub(crate) async fn only_smaller(
    conn: &mut PgConnection,
    master: i64,
    contracts: &[TradedContract],
) -> Result<(), sqlx::Error> {
    for contract in contracts {
        let (series, strike, option_type) = contract_columns(contract);
        sqlx::query(
            "UPDATE client_position SET is_waiting = true, waits_why = 'recounted', waits_words = $8 WHERE master_id = $1 \
                 AND segment = $2::market_segment AND symbol = $3 AND series IS NOT DISTINCT FROM $4 \
                 AND expiry IS NOT DISTINCT FROM $5 AND strike IS NOT DISTINCT FROM $6 \
                 AND option_type IS NOT DISTINCT FROM $7::option_type",
        )
        .bind(master)
        .bind(segment_code(contract.segment))
        .bind(&contract.symbol)
        .bind(series)
        .bind(contract.expiry().map(jiff_sqlx::Date::from))
        .bind(strike)
        .bind(option_type)
        .bind(super::RECOUNTED)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Whether a client holds anything from this app, in TEST or LIVE, or an order of it is on its way.
pub(crate) async fn is_held(conn: impl PgExecutor<'_>, client: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM client_position WHERE client_id = $1 AND (held <> 0 OR filled <> 0)) \
             OR EXISTS (SELECT FROM client_order WHERE client_id = $1 AND ended_at IS NULL)",
    )
    .bind(client)
    .fetch_one(conn)
    .await
}

/// Why another account cannot become this master now; None when nothing stands in the way.
pub(crate) async fn stands_in_the_way(
    conn: impl PgExecutor<'_>,
    master: i64,
) -> Result<Option<&'static str>, sqlx::Error> {
    let (runs, is_held): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS (SELECT FROM mirror_state WHERE run <> 'stopped'), \
                EXISTS (SELECT FROM client_position WHERE master_id = $1 AND (held <> 0 OR filled <> 0))",
    )
    .bind(master)
    .fetch_one(conn)
    .await?;
    Ok(match (runs, is_held) {
        (true, _) => Some("Mirroring is running or paused. Stop it first."),
        (_, true) => Some("Clients still hold positions of this master. Close them first."),
        _ => None,
    })
}

// --- Steps of the master, and what each client got -----------------------------------------------------------------

/// One change of a master's position, to be written.
#[derive(Debug, Clone)]
pub(super) struct NewStep {
    pub master_id: i64,
    pub mode: Mode,
    pub day: Date,
    pub contract: TradedContract,
    pub product: Product,
    pub bought: i64,
    pub sold: i64,
    pub before: i64,
    pub after: i64,
    pub price: Decimal,
    pub traded_at: Timestamp,
    pub read_at: Timestamp,
    pub trades: Vec<i64>,
}

pub(super) async fn save_step(conn: &mut PgConnection, step: &NewStep) -> Result<i64, sqlx::Error> {
    let (series, strike, option_type) = contract_columns(&step.contract);
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO master_step (master_id, mode, day, segment, symbol, series, expiry, strike, option_type, product, \
                                  bought, sold, units_before, units_after, price, traded_at, read_at) \
         VALUES ($1, $2::app_mode, $3, $4::market_segment, $5, $6, $7, $8, $9::option_type, $10::trade_product, $11, \
                 $12, $13, $14, $15, $16, $17) RETURNING step_id",
    )
    .bind(step.master_id)
    .bind(step.mode.as_str())
    .bind(jiff_sqlx::Date::from(step.day))
    .bind(segment_code(step.contract.segment))
    .bind(&step.contract.symbol)
    .bind(series)
    .bind(step.contract.expiry().map(jiff_sqlx::Date::from))
    .bind(strike)
    .bind(option_type)
    .bind(product_code(step.product))
    .bind(step.bought)
    .bind(step.sold)
    .bind(step.before)
    .bind(step.after)
    .bind(step.price)
    .bind(jiff_sqlx::Timestamp::from(step.traded_at))
    .bind(jiff_sqlx::Timestamp::from(step.read_at))
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query("INSERT INTO master_step_trade (step_id, trade_id) SELECT $1, unnest($2::bigint[])")
        .bind(id)
        .bind(&step.trades)
        .execute(conn)
        .await?;
    Ok(id)
}

/// What one client got from a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NewResult {
    pub client_id: i64,
    pub client_name: String,
    pub size: String,
    /// Before the step.
    pub held: i64,
    pub target: i64,
    pub missed: Option<Missed>,
    pub words: Option<String>,
}

pub(super) async fn save_result(conn: &mut PgConnection, step: i64, result: &NewResult) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO step_result (step_id, client_id, client_name, size, held, target, missed, missed_units, words) \
         VALUES ($1, $2, $3, $4, $5, $6, $7::missed_kind, $8, $9)",
    )
    .bind(step)
    .bind(result.client_id)
    .bind(&result.client_name)
    .bind(&result.size)
    .bind(result.held)
    .bind(result.target)
    .bind(result.missed.map(|missed| missed_code(missed.kind)))
    .bind(result.missed.map(|missed| missed.side.signed(missed.units)))
    .bind(&result.words)
    .execute(conn)
    .await?;
    Ok(())
}

/// The newest step whose entry waited for room under the brake, for one client; None when the records say nothing.
pub(super) async fn waited_since(
    conn: &mut PgConnection,
    mode: Mode,
    place: &Place,
    words: &str,
) -> Result<Option<i64>, sqlx::Error> {
    let statement = sqlx::query(
        "SELECT step_id FROM master_step s JOIN step_result r USING (step_id) WHERE s.mode = $1::app_mode \
             AND r.client_id = $2 AND s.master_id = $3 AND s.segment = $4::market_segment AND s.symbol = $5 \
             AND s.series IS NOT DISTINCT FROM $6 AND s.expiry IS NOT DISTINCT FROM $7 \
             AND s.strike IS NOT DISTINCT FROM $8 AND s.option_type IS NOT DISTINCT FROM $9::option_type \
             AND s.product = $10::trade_product AND r.words = $11 ORDER BY step_id DESC LIMIT 1",
    )
    .bind(mode.as_str())
    .bind(place.client_id)
    .bind(place.master_id);
    let row = bind_contract(statement, &place.contract, place.product).bind(words).fetch_optional(conn).await?;
    row.map(|row| row.try_get("step_id")).transpose()
}

/// A part of a step did not happen after all. What was left open outweighs a missed entry of the same step.
pub(super) async fn missed_after_all(
    conn: &mut PgConnection,
    step: i64,
    client: i64,
    missed: Missed,
    words: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE step_result SET words = $5, \
             missed = CASE WHEN missed = 'left_open' THEN missed ELSE $3::missed_kind END, \
             missed_units = CASE WHEN missed = $3::missed_kind THEN missed_units + $4 \
                                 WHEN missed = 'left_open' THEN missed_units ELSE $4 END \
         WHERE step_id = $1 AND client_id = $2",
    )
    .bind(step)
    .bind(client)
    .bind(missed_code(missed.kind))
    .bind(missed.side.signed(missed.units))
    .bind(words)
    .execute(conn)
    .await?;
    Ok(())
}

// --- Orders --------------------------------------------------------------------------------------------------------

/// An order to be written before it is sent.
#[derive(Debug, Clone)]
pub(super) struct NewOrder {
    pub place: Place,
    pub client_name: String,
    pub step_id: Option<i64>,
    pub why: Why,
    pub asked_by: Option<UserId>,
    /// The product at the broker, which can differ from the master's.
    pub traded_as: Product,
    pub units: i64,
    pub opens: bool,
    pub limit: Decimal,
    pub fallback: Decimal,
    /// The first order, when this one is a part or the rest of it.
    pub goes_on: Option<i64>,
    /// How often the price was changed already, on the orders that this one goes on from.
    pub price_changes: u32,
}

pub(super) async fn save_order(
    conn: &mut PgConnection,
    mode: Mode,
    order: &NewOrder,
    tag: &str,
    at: Timestamp,
) -> Result<i64, sqlx::Error> {
    let (series, strike, option_type) = contract_columns(&order.place.contract);
    sqlx::query_scalar(
        "INSERT INTO client_order (mode, client_id, client_name, master_id, step_id, why, asked_by, segment, symbol, \
                                   series, expiry, strike, option_type, product, units, opens, limit_price, state, \
                                   app_tag, created_at, replaces) \
         VALUES ($1::app_mode, $2, $3, $4, $5, $6::order_why, $7, $8::market_segment, $9, $10, $11, $12, \
                 $13::option_type, $14::trade_product, $15, $16, $17, 'waiting', $18, $19, $20) RETURNING order_id",
    )
    .bind(mode.as_str())
    .bind(order.place.client_id)
    .bind(&order.client_name)
    .bind(order.place.master_id)
    .bind(order.step_id)
    .bind(why_code(order.why))
    .bind(order.asked_by.as_ref().map(UserId::as_str))
    .bind(segment_code(order.place.contract.segment))
    .bind(&order.place.contract.symbol)
    .bind(series)
    .bind(order.place.contract.expiry().map(jiff_sqlx::Date::from))
    .bind(strike)
    .bind(option_type)
    .bind(product_code(order.traded_as))
    .bind(order.units)
    .bind(order.opens)
    .bind(order.limit)
    .bind(tag)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(order.goes_on)
    .fetch_one(conn)
    .await
}

/// A pretend order is filled whole at once.
pub(super) async fn save_filled(
    conn: &mut PgConnection,
    order: i64,
    units: i64,
    price: Decimal,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    let at = jiff_sqlx::Timestamp::from(at);
    sqlx::query("INSERT INTO order_fill (order_id, units, price, at) VALUES ($1, $2, $3, $4)")
        .bind(order)
        .bind(units)
        .bind(price)
        .bind(at)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE client_order SET state = 'filled', sent_at = $2, ended_at = $2 WHERE order_id = $1")
        .bind(order)
        .bind(at)
        .execute(conn)
        .await?;
    Ok(())
}

/// An order that was not over when the app ended.
#[derive(Debug, Clone)]
pub(super) struct Unfinished {
    pub id: i64,
    /// The first order, when this one is a part or the rest of it.
    pub goes_on: Option<i64>,
    pub step_id: Option<i64>,
    pub place: Place,
    pub client_name: String,
    pub why: Why,
    pub asked_by: Option<UserId>,
    pub traded_as: Product,
    pub units: i64,
    pub opens: bool,
    pub limit: Decimal,
    pub tag: String,
    pub broker_id: Option<String>,
    /// False when it was only written.
    pub was_sent: bool,
    pub written_at: Timestamp,
    /// With the sign of the order.
    pub filled: i64,
    /// Units times price, without a sign.
    pub paid: Decimal,
}

pub(super) async fn unfinished(conn: impl PgExecutor<'_>) -> Result<Vec<(Mode, Unfinished)>, sqlx::Error> {
    // The order has the client's product and the position the master's, which the step knows. An order that a person or
    // a limit asked for has no step: its position is the one that trades in the order's product.
    let sql = format!(
        "SELECT o.order_id, o.replaces, o.step_id, o.mode::text AS mode, o.client_id, o.master_id, o.client_name, \
                o.why::text AS why, o.asked_by, o.product::text AS traded_as, o.units, o.opens, o.limit_price, \
                o.app_tag, o.broker_order_id, o.state::text AS state, o.created_at, f.filled, f.paid, \
                o.segment::text AS segment, o.symbol, o.series, o.expiry, o.strike, o.option_type::text AS option_type, \
                coalesce(s.product, (SELECT a.product FROM client_position a, client_order b \
                    WHERE b.order_id = o.order_id AND a.mode = b.mode AND a.client_id = b.client_id \
                        AND a.master_id = b.master_id AND a.traded_as = b.product AND {SAME_CONTRACT} \
                    ORDER BY a.updated_at DESC LIMIT 1), o.product)::text AS product \
         FROM client_order o LEFT JOIN master_step s USING (step_id) \
             CROSS JOIN LATERAL (SELECT coalesce(sum(units), 0)::bigint AS filled, \
                                        coalesce(sum(abs(units) * price), 0) AS paid \
                                 FROM order_fill WHERE order_fill.order_id = o.order_id) f \
         WHERE o.ended_at IS NULL AND o.master_id IS NOT NULL ORDER BY o.order_id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql)).fetch_all(conn).await?;
    rows.iter()
        .map(|row| {
            let segment = read_segment(row.try_get("segment")?)?;
            let why: &str = row.try_get("why")?;
            let asked_by: Option<&str> = row.try_get("asked_by")?;
            let order = Unfinished {
                id: row.try_get("order_id")?,
                goes_on: row.try_get("replaces")?,
                step_id: row.try_get("step_id")?,
                place: Place {
                    client_id: row.try_get("client_id")?,
                    master_id: row.try_get("master_id")?,
                    contract: read_contract(row, segment)?,
                    product: read_product(row.try_get("product")?)?,
                },
                client_name: row.try_get("client_name")?,
                why: [Why::Mirror, Why::Correct, Why::Close, Why::Risk]
                    .into_iter()
                    .find(|one| why_code(*one) == why)
                    .ok_or_else(|| unreadable("why"))?,
                asked_by: asked_by.map(UserId::parse).transpose().map_err(|_| unreadable("asked_by"))?,
                traded_as: read_product(row.try_get("traded_as")?)?,
                units: row.try_get("units")?,
                opens: row.try_get("opens")?,
                limit: row.try_get("limit_price")?,
                tag: row.try_get("app_tag")?,
                broker_id: row.try_get("broker_order_id")?,
                was_sent: row.try_get::<&str, _>("state")? != "waiting",
                written_at: row.try_get::<jiff_sqlx::Timestamp, _>("created_at")?.to_jiff(),
                filled: row.try_get("filled")?,
                paid: row.try_get("paid")?,
            };
            Ok((Mode::parse(row.try_get("mode")?).ok_or_else(|| unreadable("mode"))?, order))
        })
        .collect()
}

/// How an order ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EndedAs {
    Filled,
    Cancelled,
    Refused,
    NotSent,
}

pub(super) async fn save_end(
    conn: &mut PgConnection,
    order: i64,
    ended_as: EndedAs,
    words: Option<&str>,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    let state = match ended_as {
        EndedAs::Filled => "filled",
        EndedAs::Cancelled => "cancelled",
        EndedAs::Refused => "refused",
        EndedAs::NotSent => "not_sent",
    };
    sqlx::query("UPDATE client_order SET state = $2::order_state, words = $3, ended_at = $4 WHERE order_id = $1")
        .bind(order)
        .bind(state)
        .bind(words)
        .bind(jiff_sqlx::Timestamp::from(at))
        .execute(conn)
        .await?;
    Ok(())
}

/// Written before the call, so that an order is never at the broker without the app knowing it.
pub(super) async fn save_sent(
    conn: &mut PgConnection,
    order: i64,
    limit: Decimal,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE client_order SET state = 'sent', limit_price = $2, sent_at = coalesce(sent_at, $3) WHERE order_id = $1",
    )
    .bind(order)
    .bind(limit)
    .bind(jiff_sqlx::Timestamp::from(at))
    .execute(conn)
    .await?;
    Ok(())
}

/// The broker has it.
pub(super) async fn save_arrived(conn: &mut PgConnection, order: i64, broker_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE client_order SET broker_order_id = $2, words = NULL, \
             state = CASE WHEN state = 'unclear' THEN 'sent' ELSE state END WHERE order_id = $1",
    )
    .bind(order)
    .bind(broker_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Nobody knows whether it arrived.
pub(super) async fn save_unclear(conn: &mut PgConnection, order: i64, words: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE client_order SET state = 'unclear', words = $2 WHERE order_id = $1")
        .bind(order)
        .bind(words)
        .execute(conn)
        .await?;
    Ok(())
}

/// The call did not reach the broker, so it can go again.
pub(super) async fn save_waits_again(conn: &mut PgConnection, order: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE client_order SET state = 'waiting', sent_at = NULL WHERE order_id = $1")
        .bind(order)
        .execute(conn)
        .await?;
    Ok(())
}

pub(super) async fn save_limit(conn: &mut PgConnection, order: i64, limit: Decimal) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE client_order SET limit_price = $2 WHERE order_id = $1")
        .bind(order)
        .bind(limit)
        .execute(conn)
        .await?;
    Ok(())
}

/// Another size for an order that was not sent yet.
pub(super) async fn save_units(conn: &mut PgConnection, order: i64, units: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE client_order SET units = $2 WHERE order_id = $1").bind(order).bind(units).execute(conn).await?;
    Ok(())
}

/// A part of an order was filled at the broker.
pub(super) async fn save_fill(
    conn: &mut PgConnection,
    order: i64,
    units: i64,
    price: Decimal,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO order_fill (order_id, units, price, at) VALUES ($1, $2, $3, $4)")
        .bind(order)
        .bind(units)
        .bind(price)
        .bind(jiff_sqlx::Timestamp::from(at))
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE client_order SET state = 'part_filled' WHERE order_id = $1").bind(order).execute(conn).await?;
    Ok(())
}

// --- After a refusal -------------------------------------------------------------------------------------------------

pub(super) async fn refusal_stops(conn: impl PgExecutor<'_>, mode: Mode) -> Result<Vec<RefusalStop>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT client_id, words, created_at FROM refusal_stop WHERE mode = $1::app_mode AND ended_at IS NULL",
    )
    .bind(mode.as_str())
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(RefusalStop {
                client_id: row.try_get("client_id")?,
                since: row.try_get::<jiff_sqlx::Timestamp, _>("created_at")?.to_jiff(),
                words: row.try_get("words")?,
            })
        })
        .collect()
}

pub(super) async fn save_refusal_stop(
    conn: &mut PgConnection,
    mode: Mode,
    stop: &RefusalStop,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO refusal_stop (mode, client_id, words, created_at) VALUES ($1::app_mode, $2, $3, $4)")
        .bind(mode.as_str())
        .bind(stop.client_id)
        .bind(&stop.words)
        .bind(jiff_sqlx::Timestamp::from(stop.since))
        .execute(conn)
        .await?;
    Ok(())
}

pub(super) async fn end_refusal_stop(
    conn: &mut PgConnection,
    mode: Mode,
    client_id: Option<i64>,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE refusal_stop SET ended_at = $3, ended_by = $4 \
         WHERE mode = $1::app_mode AND client_id IS NOT DISTINCT FROM $2 AND ended_at IS NULL",
    )
    .bind(mode.as_str())
    .bind(client_id)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

/// The pretend positions go when the app leaves TEST. Orders and results of the day stay in the records.
pub(super) async fn delete_positions(conn: &mut PgConnection, mode: Mode) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM client_position WHERE mode = $1::app_mode").bind(mode.as_str()).execute(conn).await?;
    Ok(())
}

pub(super) async fn client_names(conn: &mut PgConnection) -> Result<Vec<(i64, String)>, sqlx::Error> {
    sqlx::query_as("SELECT client_id, name FROM client_account").fetch_all(conn).await
}
