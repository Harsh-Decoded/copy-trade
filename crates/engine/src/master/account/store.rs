//! The tables of a master that is one XTS account. Its trades and unread rows stand in the tables of the files, without
//! a kind of file; a count number belongs to one master. Every function takes the caller's transaction or pool.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use domain::ist::ist;
use domain::master_file::{AccountCode, AdjustedBy, Adjustment, FileTrade, TradedContract};
use domain::mirroring::{Product, Segment};
use domain::users::UserId;
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgExecutor, Row};

use super::state::{About, Answer, Comparison, Place, Question, Settings, UnreadLine};
use crate::master::book::BookTrade;
use crate::master::view::LineView;
use crate::platform::codes::{
    contract_columns, product_code, read_contract, read_product, read_segment, read_side, segment_code, side_code,
    unreadable,
};

fn at(row: &PgRow, column: &str) -> Result<Timestamp, sqlx::Error> {
    Ok(row.try_get::<jiff_sqlx::Timestamp, _>(column)?.to_jiff())
}

fn day(row: &PgRow, column: &str) -> Result<Date, sqlx::Error> {
    Ok(row.try_get::<jiff_sqlx::Date, _>(column)?.to_jiff())
}

pub(super) async fn settings(conn: impl PgExecutor<'_>, master_id: i64) -> Result<Option<Settings>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT m.name, a.log_in_id, a.account, a.segments::text[] AS segments, a.count_from, a.count_no, a.compared_on, \
                a.compared_at, a.comparison::text AS comparison, a.read_to_end, a.version \
         FROM master_account a JOIN master m USING (master_id) WHERE master_id = $1",
    )
    .bind(master_id)
    .fetch_optional(conn)
    .await?;
    row.map(|row| {
        let segments: Vec<String> = row.try_get("segments")?;
        Ok(Settings {
            master_id,
            master_name: row.try_get("name")?,
            log_in_id: row.try_get("log_in_id")?,
            account: AccountCode::parse(row.try_get("account")?).map_err(|_| unreadable("account"))?,
            segments: segments.iter().map(|code| read_segment(code)).collect::<Result<BTreeSet<_>, _>>()?,
            count_from: day(&row, "count_from")?,
            count_no: row.try_get("count_no")?,
            compared_on: day(&row, "compared_on")?,
            compared_at: at(&row, "compared_at")?,
            comparison: match row.try_get("comparison")? {
                "same" => Comparison::Same,
                "decided" => Comparison::Decided,
                "went_on" => Comparison::WentOn,
                _ => return Err(unreadable("comparison")),
            },
            read_to_end: day(&row, "read_to_end")?,
            version: row.try_get("version")?,
        })
    })
    .transpose()
}

const fn comparison_code(comparison: Comparison) -> &'static str {
    match comparison {
        Comparison::Same => "same",
        Comparison::Decided => "decided",
        Comparison::WentOn => "went_on",
    }
}

pub(super) async fn save_settings(
    conn: &mut PgConnection,
    settings: &Settings,
    by: &UserId,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO master_account (master_id, log_in_id, account, segments, count_from, count_no, compared_on, \
                                     compared_at, comparison, read_to_end, version, created_at, updated_at, \
                                     updated_by) \
         VALUES ($1, $2, $3, $4::text[]::market_segment[], $5, $6, $7, $8, $13::master_comparison, $9, $10, $11, $11, \
                 $12) \
         ON CONFLICT (master_id) DO UPDATE SET log_in_id = $2, account = $3, segments = $4::text[]::market_segment[], \
             count_from = $5, count_no = $6, compared_on = $7, compared_at = $8, comparison = $13::master_comparison, \
             read_to_end = $9, version = $10, updated_at = $11, updated_by = $12",
    )
    .bind(settings.master_id)
    .bind(settings.log_in_id)
    .bind(settings.account.as_str())
    .bind(settings.segments.iter().map(|segment| segment_code(*segment)).collect::<Vec<_>>())
    .bind(jiff_sqlx::Date::from(settings.count_from))
    .bind(settings.count_no)
    .bind(jiff_sqlx::Date::from(settings.compared_on))
    .bind(jiff_sqlx::Timestamp::from(settings.compared_at))
    .bind(jiff_sqlx::Date::from(settings.read_to_end))
    .bind(settings.version)
    .bind(jiff_sqlx::Timestamp::from(now))
    .bind(by.as_str())
    .bind(comparison_code(settings.comparison))
    .execute(conn)
    .await?;
    Ok(())
}

/// A master that was only named becomes one that is read as an XTS account.
pub(super) async fn save_kind(conn: &mut PgConnection, master_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE master SET kind = 'account' WHERE master_id = $1").bind(master_id).execute(conn).await?;
    Ok(())
}

/// Segments that a person switched off: what was counted in them stays in the records and counts no more.
pub(super) async fn stop_segments(
    conn: &mut PgConnection,
    settings: &Settings,
    segments: &BTreeSet<Segment>,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    let codes: Vec<_> = segments.iter().map(|segment| segment_code(*segment)).collect();
    for sql in [
        "UPDATE master_trade SET withdrawn_at = $4 WHERE master_id = $1 AND count_no = $2 AND kind IS NULL \
             AND withdrawn_at IS NULL AND segment = ANY($3::text[]::market_segment[])",
        "UPDATE master_account_adjustment SET withdrawn_at = $4 WHERE master_id = $1 AND count_no = $2 \
             AND withdrawn_at IS NULL AND segment = ANY($3::text[]::market_segment[])",
        "UPDATE master_question \
         SET closed_at = CASE WHEN answer IS NULL THEN coalesce(closed_at, $4) END, is_left_out = false \
         WHERE master_id = $1 AND count_no = $2 AND segment = ANY($3::text[]::market_segment[]) \
             AND (is_left_out OR (answer IS NULL AND closed_at IS NULL))",
    ] {
        sqlx::query(sql)
            .bind(settings.master_id)
            .bind(settings.count_no)
            .bind(&codes)
            .bind(jiff_sqlx::Timestamp::from(now))
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// The earlier positions were compared, or a person let the day go on without.
pub(super) async fn save_compared(
    conn: &mut PgConnection,
    settings: &Settings,
    comparison: Comparison,
    (on, now): (Date, Timestamp),
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE master_account SET compared_on = $2, compared_at = $3, comparison = $4::master_comparison \
         WHERE master_id = $1",
    )
    .bind(settings.master_id)
    .bind(jiff_sqlx::Date::from(on))
    .bind(jiff_sqlx::Timestamp::from(now))
    .bind(comparison_code(comparison))
    .execute(conn)
    .await?;
    Ok(())
}

/// They are to be compared once more. `before` is the day before today.
pub(super) async fn save_not_compared(
    conn: &mut PgConnection,
    settings: &Settings,
    before: Date,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE master_account SET compared_on = $2 WHERE master_id = $1")
        .bind(settings.master_id)
        .bind(jiff_sqlx::Date::from(before))
        .execute(conn)
        .await?;
    Ok(())
}

pub(super) async fn save_read_to_end(
    conn: &mut PgConnection,
    settings: &Settings,
    day: Date,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE master_account SET read_to_end = $2 WHERE master_id = $1")
        .bind(settings.master_id)
        .bind(jiff_sqlx::Date::from(day))
        .execute(conn)
        .await?;
    Ok(())
}

fn saved_trade(row: &PgRow, trade: FileTrade) -> Result<BookTrade, sqlx::Error> {
    Ok(BookTrade {
        id: row.try_get("id")?,
        line: u64::try_from(row.try_get::<i64, _>("line")?).map_err(|_| unreadable("line"))?,
        read_at: at(row, "read_at")?,
        trade,
        is_passed_on: row.try_get("is_passed_on")?,
    })
}

/// Saves a trade and gives its number in the records. A trade that a person had taken out and that the broker lists
/// again counts again with its first numbers; it is never a second trade (rule 7).
pub(super) async fn save_trade(
    conn: &mut PgConnection,
    settings: &Settings,
    line: usize,
    trade: &FileTrade,
    read_at: Timestamp,
    is_from_before: bool,
) -> Result<BookTrade, sqlx::Error> {
    let (series, strike, option_type) = contract_columns(&trade.contract);
    let traded_at = trade.at.to_zoned_datetime(ist()).map_err(|e| sqlx::Error::Encode(e.into()))?.timestamp();
    let row = sqlx::query(
        "INSERT INTO master_trade (master_id, count_no, segment, day, line, account, trade_number, order_number, symbol, \
                                   series, expiry, strike, option_type, side, product, units, price, traded_at, read_at, \
                                   passed_on_at) \
         VALUES ($1, $2, $3::market_segment, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13::option_type, $14::trade_side, \
                 $15::trade_product, $16, $17, $18, $19, CASE WHEN $20 THEN $19 END) \
         ON CONFLICT (master_id, count_no, day, segment, symbol, series, expiry, strike, option_type, side, trade_number) \
             WHERE kind IS NULL DO UPDATE SET withdrawn_at = NULL, \
                 passed_on_at = CASE WHEN $20 THEN coalesce(master_trade.passed_on_at, $19) \
                                     ELSE master_trade.passed_on_at END \
         RETURNING id, line, units, price, read_at, passed_on_at IS NOT NULL AS is_passed_on",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .bind(segment_code(trade.contract.segment))
    .bind(jiff_sqlx::Date::from(trade.at.date()))
    .bind(i64::try_from(line).unwrap_or(i64::MAX))
    .bind(settings.account.as_str())
    .bind(trade.number.as_deref())
    .bind(trade.order.as_deref())
    .bind(&trade.contract.symbol)
    .bind(series)
    .bind(trade.contract.expiry().map(jiff_sqlx::Date::from))
    .bind(strike)
    .bind(option_type)
    .bind(side_code(trade.side))
    .bind(product_code(trade.product))
    .bind(trade.units)
    .bind(trade.price)
    .bind(jiff_sqlx::Timestamp::from(traded_at))
    .bind(jiff_sqlx::Timestamp::from(read_at))
    .bind(is_from_before)
    .fetch_one(conn)
    .await?;
    let first = FileTrade {
        units: row.try_get("units")?,
        price: row.try_get::<Decimal, _>("price")?.normalize(),
        ..trade.clone()
    };
    saved_trade(&row, first)
}

/// A person says that a trade the broker no longer lists was taken back. It stays in the records and counts no more.
pub(super) async fn withdraw(conn: &mut PgConnection, trade_id: i64, now: Timestamp) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE master_trade SET withdrawn_at = $2 WHERE id = $1 AND withdrawn_at IS NULL")
        .bind(trade_id)
        .bind(jiff_sqlx::Timestamp::from(now))
        .execute(conn)
        .await?;
    Ok(())
}

/// Every trade that counts, in the order in which they were read.
pub(super) async fn trades(conn: impl PgExecutor<'_>, settings: &Settings) -> Result<Vec<BookTrade>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, line, segment::text AS segment, trade_number, order_number, symbol, series, expiry, strike, \
                option_type::text AS option_type, side::text AS side, product::text AS product, units, price, traded_at, \
                read_at, passed_on_at IS NOT NULL AS is_passed_on \
         FROM master_trade WHERE master_id = $1 AND count_no = $2 AND kind IS NULL AND withdrawn_at IS NULL ORDER BY id",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let trade = FileTrade {
                number: row.try_get("trade_number")?,
                order: row.try_get("order_number")?,
                contract: read_contract(row, read_segment(row.try_get("segment")?)?)?,
                product: read_product(row.try_get("product")?)?,
                side: read_side(row.try_get("side")?)?,
                units: row.try_get("units")?,
                price: row.try_get::<Decimal, _>("price")?.normalize(),
                at: at(row, "traded_at")?.to_zoned_datetime(ist()).datetime(),
            };
            saved_trade(row, trade)
        })
        .collect()
}

pub(super) async fn save_adjustment(
    conn: &mut PgConnection,
    settings: &Settings,
    adjustment: &Adjustment,
    question_id: Option<i64>,
    by: &UserId,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    let Adjustment { contract, product, units, day, .. } = adjustment;
    let (series, strike, option_type) = contract_columns(contract);
    sqlx::query(
        "INSERT INTO master_account_adjustment (master_id, count_no, day, segment, symbol, series, expiry, strike, \
                                                option_type, product, units, question_id, created_at, created_by) \
         VALUES ($1, $2, $3, $4::market_segment, $5, $6, $7, $8, $9::option_type, $10::trade_product, $11, $12, $13, $14)",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .bind(jiff_sqlx::Date::from(*day))
    .bind(segment_code(contract.segment))
    .bind(&contract.symbol)
    .bind(series)
    .bind(contract.expiry().map(jiff_sqlx::Date::from))
    .bind(strike)
    .bind(option_type)
    .bind(product_code(*product))
    .bind(units)
    .bind(question_id)
    .bind(jiff_sqlx::Timestamp::from(now))
    .bind(by.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

pub(super) async fn adjustments(
    conn: impl PgExecutor<'_>,
    settings: &Settings,
) -> Result<Vec<Adjustment>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT day, segment::text AS segment, symbol, series, expiry, strike, option_type::text AS option_type, \
                product::text AS product, units \
         FROM master_account_adjustment \
         WHERE master_id = $1 AND count_no = $2 AND withdrawn_at IS NULL ORDER BY id",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(Adjustment {
                contract: read_contract(row, read_segment(row.try_get("segment")?)?)?,
                product: read_product(row.try_get("product")?)?,
                units: row.try_get("units")?,
                day: day(row, "day")?,
                by: AdjustedBy::Account,
            })
        })
        .collect()
}

const fn about_code(about: &About) -> &'static str {
    match about {
        About::Earlier { .. } => "earlier",
        About::Shares { .. } => "shares",
        About::Missing { .. } => "missing",
    }
}

const fn answer_code(answer: Answer) -> &'static str {
    match answer {
        Answer::Broker => "broker",
        Answer::App => "app",
    }
}

/// Asks a person about a contract and gives the question with its number.
pub(super) async fn ask(
    conn: &mut PgConnection,
    settings: &Settings,
    (contract, product): (TradedContract, Product),
    about: About,
    (day, now): (Date, Timestamp),
) -> Result<Question, sqlx::Error> {
    let (series, strike, option_type) = contract_columns(&contract);
    let (app, broker, trade_id) = match about {
        About::Earlier { app, broker } => (Some(app), Some(broker), None),
        About::Shares { app } => (Some(app), None, None),
        About::Missing { trade_id } => (None, None, Some(trade_id)),
    };
    let id = sqlx::query_scalar(
        "INSERT INTO master_question (master_id, count_no, day, about, segment, symbol, series, expiry, strike, \
                                      option_type, product, app_units, broker_units, trade_id, asked_at) \
         VALUES ($1, $2, $3, $4::master_question_about, $5::market_segment, $6, $7, $8, $9, $10::option_type, \
                 $11::trade_product, $12, $13, $14, $15) RETURNING id",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .bind(jiff_sqlx::Date::from(day))
    .bind(about_code(&about))
    .bind(segment_code(contract.segment))
    .bind(&contract.symbol)
    .bind(series)
    .bind(contract.expiry().map(jiff_sqlx::Date::from))
    .bind(strike)
    .bind(option_type)
    .bind(product_code(product))
    .bind(app)
    .bind(broker)
    .bind(trade_id)
    .bind(jiff_sqlx::Timestamp::from(now))
    .fetch_one(conn)
    .await?;
    Ok(Question { id, contract, product, about, asked_at: now })
}

/// The questions that nobody has answered and that did not go away by themselves.
pub(super) async fn open_questions(
    conn: impl PgExecutor<'_>,
    settings: &Settings,
) -> Result<Vec<Question>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, about::text AS about, segment::text AS segment, symbol, series, expiry, strike, \
                option_type::text AS option_type, product::text AS product, app_units, broker_units, trade_id, asked_at \
         FROM master_question WHERE master_id = $1 AND count_no = $2 AND answer IS NULL AND closed_at IS NULL ORDER BY id",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let about = match row.try_get("about")? {
                "earlier" => About::Earlier { app: row.try_get("app_units")?, broker: row.try_get("broker_units")? },
                "shares" => About::Shares { app: row.try_get("app_units")? },
                "missing" => About::Missing { trade_id: row.try_get("trade_id")? },
                _ => return Err(unreadable("about")),
            };
            Ok(Question {
                id: row.try_get("id")?,
                contract: read_contract(row, read_segment(row.try_get("segment")?)?)?,
                product: read_product(row.try_get("product")?)?,
                about,
                asked_at: at(row, "asked_at")?,
            })
        })
        .collect()
}

pub(super) async fn answer(
    conn: &mut PgConnection,
    question_id: i64,
    answer: Answer,
    by: &UserId,
    now: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE master_question SET answer = $2::master_answer, answered_at = $3, answered_by = $4 \
         WHERE id = $1 AND answer IS NULL AND closed_at IS NULL",
    )
    .bind(question_id)
    .bind(answer_code(answer))
    .bind(jiff_sqlx::Timestamp::from(now))
    .bind(by.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

/// Closes questions that went away by themselves.
pub(super) async fn close(conn: &mut PgConnection, questions: &[i64], now: Timestamp) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE master_question SET closed_at = $2 WHERE id = ANY($1) AND answer IS NULL AND closed_at IS NULL",
    )
    .bind(questions)
    .bind(jiff_sqlx::Timestamp::from(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// The trades of a day that a person keeps although the broker lists them no more; nobody is asked about them again.
pub(super) async fn kept(
    conn: impl PgExecutor<'_>,
    settings: &Settings,
    day: Date,
) -> Result<HashSet<i64>, sqlx::Error> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT trade_id FROM master_question \
         WHERE master_id = $1 AND count_no = $2 AND day = $3 AND about = 'missing' AND answer = 'app'",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .bind(jiff_sqlx::Date::from(day))
    .fetch_all(conn)
    .await?;
    Ok(ids.into_iter().collect())
}

/// The shares that a person was asked about on a day (rule 14).
pub(super) async fn shares_asked(
    conn: impl PgExecutor<'_>,
    settings: &Settings,
    day: Date,
) -> Result<BTreeSet<Place>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT segment::text AS segment, symbol, series, expiry, strike, option_type::text AS option_type, \
                product::text AS product \
         FROM master_question \
         WHERE master_id = $1 AND count_no = $2 AND day = $3 AND about = 'shares' AND closed_at IS NULL",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .bind(jiff_sqlx::Date::from(day))
    .fetch_all(conn)
    .await?;
    rows.iter().map(read_place).collect()
}

fn read_place(row: &PgRow) -> Result<Place, sqlx::Error> {
    let contract = read_contract(row, read_segment(row.try_get("segment")?)?)?;
    Ok((contract, read_product(row.try_get("product")?)?))
}

/// The contracts that the day's comparison left out, by the number of the question about their missing trade.
pub(super) async fn left_out(
    conn: impl PgExecutor<'_>,
    settings: &Settings,
) -> Result<BTreeMap<i64, Place>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, segment::text AS segment, symbol, series, expiry, strike, option_type::text AS option_type, \
                product::text AS product \
         FROM master_question WHERE master_id = $1 AND count_no = $2 AND is_left_out",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .fetch_all(conn)
    .await?;
    rows.iter().map(|row| Ok((row.try_get("id")?, read_place(row)?))).collect()
}

/// These are left out now, and no others.
pub(super) async fn save_left_out(
    conn: &mut PgConnection,
    settings: &Settings,
    left_out: &BTreeMap<i64, Place>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE master_question SET is_left_out = NOT is_left_out \
         WHERE master_id = $1 AND count_no = $2 AND is_left_out <> (id = ANY($3)) AND (is_left_out OR id = ANY($3))",
    )
    .bind(settings.master_id)
    .bind(settings.count_no)
    .bind(left_out.keys().copied().collect::<Vec<_>>())
    .execute(conn)
    .await?;
    Ok(())
}

/// The question with whose answer a person took a trade out. None for a trade that was always there.
pub(super) async fn taken_out_by(conn: &mut PgConnection, trade_id: i64) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT max(id) FROM master_question WHERE trade_id = $1 AND answer = 'broker'")
        .bind(trade_id)
        .fetch_one(conn)
        .await
}

/// Lists a row that was not counted.
pub(super) async fn save_line(
    conn: &mut PgConnection,
    settings: &Settings,
    line: &UnreadLine,
    (day, now): (Date, Timestamp),
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO master_line (count_no, segment, day, line_text, reason, same_as, read_at) \
         VALUES ($1, $2::market_segment, $3, $4, $5, $6, $7)",
    )
    .bind(settings.count_no)
    .bind(line.segment.map(segment_code))
    .bind(jiff_sqlx::Date::from(day))
    .bind(line.which.replace('\0', ""))
    .bind(line.why.replace('\0', ""))
    .bind(line.key().replace('\0', ""))
    .bind(jiff_sqlx::Timestamp::from(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// The rows of a day that are listed already.
pub(super) async fn listed_lines(
    conn: impl PgExecutor<'_>,
    settings: &Settings,
    day: Date,
) -> Result<HashSet<String>, sqlx::Error> {
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT same_as FROM master_line \
         WHERE count_no = $1 AND kind IS NULL AND day = $2 AND same_as IS NOT NULL",
    )
    .bind(settings.count_no)
    .bind(jiff_sqlx::Date::from(day))
    .fetch_all(conn)
    .await?;
    Ok(keys.into_iter().collect())
}

/// Takes rows from the list again: they can be read now.
pub(super) async fn delete_lines(
    conn: &mut PgConnection,
    settings: &Settings,
    day: Date,
    keys: &[String],
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM master_line WHERE count_no = $1 AND kind IS NULL AND day = $2 AND same_as = ANY($3)")
        .bind(settings.count_no)
        .bind(jiff_sqlx::Date::from(day))
        .bind(keys)
        .execute(conn)
        .await?;
    Ok(())
}

/// How many listed rows nobody has seen yet, for each segment. None: the row does not say its segment.
pub(super) async fn unseen(
    conn: impl PgExecutor<'_>,
    settings: &Settings,
) -> Result<Vec<(Option<Segment>, i64)>, sqlx::Error> {
    let rows: Vec<(Option<String>, i64)> = sqlx::query_as(
        "SELECT segment::text, count(*) FROM master_line \
         WHERE count_no = $1 AND kind IS NULL AND seen_at IS NULL GROUP BY segment",
    )
    .bind(settings.count_no)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(|(segment, count)| Ok((segment.as_deref().map(read_segment).transpose()?, count))).collect()
}

const LINE_COLUMNS: &str = "l.id, l.segment::text AS segment, l.day, l.line_text, l.reason, l.read_at, l.seen_at, \
                            u.name AS seen_by";

fn read_line(row: &PgRow) -> Result<LineView, sqlx::Error> {
    let segment = row.try_get::<Option<&str>, _>("segment")?.map(read_segment).transpose()?;
    Ok(LineView {
        id: row.try_get("id")?,
        read_at: at(row, "read_at")?,
        file: segment.map_or("XTS account".to_owned(), |segment| format!("XTS account, {}", segment.words())),
        day: day(row, "day")?,
        line: None,
        more: 0,
        reason: row.try_get("reason")?,
        text: row.try_get("line_text")?,
        seen_at: row.try_get::<Option<jiff_sqlx::Timestamp>, _>("seen_at")?.map(jiff_sqlx::Timestamp::to_jiff),
        seen_by: row.try_get("seen_by")?,
    })
}

/// The rows that nobody has seen, and those read since `since`. Newest first.
pub(super) async fn lines(
    conn: impl PgExecutor<'_>,
    settings: &Settings,
    since: Timestamp,
    limit: i64,
) -> Result<Vec<LineView>, sqlx::Error> {
    let statement = format!(
        "SELECT {LINE_COLUMNS} FROM master_line l LEFT JOIN app_user u ON u.user_id = l.seen_by \
         WHERE l.count_no = $1 AND l.kind IS NULL AND (l.seen_at IS NULL OR l.read_at >= $2) \
         ORDER BY l.seen_at IS NOT NULL, l.read_at DESC, l.id DESC LIMIT $3"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(statement))
        .bind(settings.count_no)
        .bind(jiff_sqlx::Timestamp::from(since))
        .bind(limit)
        .fetch_all(conn)
        .await?;
    rows.iter().map(read_line).collect()
}

/// Marks a row as seen. None when it is gone or someone else was first.
pub(super) async fn mark_seen(
    conn: &mut PgConnection,
    settings: &Settings,
    id: i64,
    by: &UserId,
    now: Timestamp,
) -> Result<Option<LineView>, sqlx::Error> {
    let statement = format!(
        "WITH l AS (UPDATE master_line SET seen_at = $2, seen_by = $3 \
             WHERE id = $1 AND seen_at IS NULL AND count_no = $4 AND kind IS NULL RETURNING *) \
         SELECT {LINE_COLUMNS} FROM l LEFT JOIN app_user u ON u.user_id = l.seen_by"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(statement))
        .bind(id)
        .bind(jiff_sqlx::Timestamp::from(now))
        .bind(by.as_str())
        .bind(settings.count_no)
        .fetch_optional(conn)
        .await?;
    row.as_ref().map(read_line).transpose()
}
