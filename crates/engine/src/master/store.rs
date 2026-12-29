//! The tables of the masters and their files. Every function takes the caller's transaction or pool. A count number
//! belongs to one master, so what was read under it needs no other name.

use std::collections::{BTreeMap, BTreeSet};

use domain::ist::ist;
use domain::master_file::{AccountCode, FileKind, FileTrade, Layout};
use domain::mirroring::Segment;
use domain::users::UserId;
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{PgConnection, PgExecutor, Row};

use super::book::{BookTrade, FileId};
use super::source::Source;
use super::tail::Cursor;
use crate::platform::codes::{
    contract_columns, product_code, read_contract, read_product, read_segment, read_side, segment_code, side_code,
    unreadable,
};

/// A master as it is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SavedMaster {
    pub id: i64,
    pub name: String,
    pub version: i64,
}

impl SavedMaster {
    /// The words of the record of actions, with the master they are about in front.
    pub(super) fn says(&self, details: &str) -> String {
        format!("{}: {details}", self.name)
    }
}

/// The most of a line that is kept.
const LINE_TEXT_MAX: usize = 2000;

pub(super) fn kind_code(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Xts => "xts",
        FileKind::Gets => "gets",
    }
}

fn read_kind(code: &str) -> Result<FileKind, sqlx::Error> {
    FileKind::ALL.into_iter().find(|kind| kind_code(*kind) == code).ok_or_else(|| unreadable("kind"))
}

fn number(row: &PgRow, column: &str) -> Result<u64, sqlx::Error> {
    u64::try_from(row.try_get::<i64, _>(column)?).map_err(|_| unreadable(column))
}

fn count(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

/// The masters that were not deleted, oldest first.
pub(crate) async fn masters(conn: impl PgExecutor<'_>) -> Result<Vec<SavedMaster>, sqlx::Error> {
    let rows: Vec<(i64, String, i64)> =
        sqlx::query_as("SELECT master_id, name, version FROM master WHERE deleted_at IS NULL ORDER BY master_id")
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().map(|(id, name, version)| SavedMaster { id, name, version }).collect())
}

/// Adds a master of files and gives its number.
pub(crate) async fn add_master(
    conn: &mut PgConnection,
    name: &str,
    by: &UserId,
    at: Timestamp,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO master (name, kind, created_at, updated_at, updated_by) VALUES ($1, 'files', $2, $2, $3) \
         RETURNING master_id",
    )
    .bind(name)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .fetch_one(conn)
    .await
}

pub(crate) async fn save_master(
    conn: &mut PgConnection,
    master: &SavedMaster,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE master SET name = $2, version = $3, updated_at = $4, updated_by = $5 WHERE master_id = $1")
        .bind(master.id)
        .bind(&master.name)
        .bind(master.version)
        .bind(jiff_sqlx::Timestamp::from(at))
        .bind(by.as_str())
        .execute(conn)
        .await?;
    Ok(())
}

/// Its files or its account are not read any more; what was read stays in the records.
pub(crate) async fn delete_master(
    conn: &mut PgConnection,
    id: i64,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    for sql in [
        "UPDATE master SET deleted_at = $2, updated_at = $2, updated_by = $3 WHERE master_id = $1",
        "UPDATE master_source SET is_on = false, updated_at = $2, updated_by = $3 WHERE master_id = $1",
    ] {
        sqlx::query(sql).bind(id).bind(jiff_sqlx::Timestamp::from(at)).bind(by.as_str()).execute(&mut *conn).await?;
    }
    // The settings alone: they would keep the log in and the account from being used for anything else.
    sqlx::query("DELETE FROM master_account WHERE master_id = $1").bind(id).execute(&mut *conn).await?;
    Ok(())
}

pub(crate) async fn is_there(conn: impl PgExecutor<'_>, master: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT FROM master WHERE master_id = $1 AND deleted_at IS NULL)")
        .bind(master)
        .fetch_one(conn)
        .await
}

/// The name of another master that is read under one of these codes, from files or as an XTS account.
pub(super) async fn other_master_among(
    conn: impl PgExecutor<'_>,
    master: i64,
    codes: &[String],
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.account, m.name \
         FROM (SELECT master_id, account FROM master_source WHERE is_on \
               UNION ALL SELECT master_id, account FROM master_account) s JOIN master m USING (master_id) \
         WHERE master_id <> $1 AND upper(s.account) = ANY($2) ORDER BY master_id LIMIT 1",
    )
    .bind(master)
    .bind(codes)
    .fetch_optional(conn)
    .await
}

/// A number for a new count, never used before.
pub(super) async fn next_count(conn: &mut PgConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT nextval('master_count_no')").fetch_one(conn).await
}

pub(super) async fn sources(conn: impl PgExecutor<'_>, master: i64) -> Result<Vec<Source>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT kind::text AS kind, is_on, account, folder, count_from, segments::text[] AS segments, layouts, count_no, \
                version FROM master_source WHERE master_id = $1 ORDER BY kind",
    )
    .bind(master)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let segments: Vec<String> = row.try_get("segments")?;
            let Json(changed_layouts): Json<BTreeMap<Segment, Vec<Layout>>> = row.try_get("layouts")?;
            Ok(Source {
                kind: read_kind(row.try_get("kind")?)?,
                is_on: row.try_get("is_on")?,
                account: AccountCode::parse(row.try_get("account")?).map_err(|_| unreadable("account"))?,
                folder: row.try_get("folder")?,
                count_from: row.try_get::<jiff_sqlx::Date, _>("count_from")?.to_jiff(),
                segments: segments.iter().map(|code| read_segment(code)).collect::<Result<BTreeSet<_>, _>>()?,
                changed_layouts,
                count_no: row.try_get("count_no")?,
                version: row.try_get("version")?,
            })
        })
        .collect()
}

pub(super) async fn save_source(
    conn: &mut PgConnection,
    master: i64,
    source: &Source,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO master_source (kind, is_on, account, folder, count_from, segments, layouts, count_no, version, \
                                    created_at, updated_at, updated_by, master_id) \
         VALUES ($1::master_file_kind, $2, $3, $4, $5, $6::text[]::market_segment[], $7, $8, $9, $10, $10, $11, $12) \
         ON CONFLICT (master_id, kind) DO UPDATE SET is_on = $2, account = $3, folder = $4, count_from = $5, \
             segments = $6::text[]::market_segment[], layouts = $7, count_no = $8, version = $9, updated_at = $10, \
             updated_by = $11",
    )
    .bind(kind_code(source.kind))
    .bind(source.is_on)
    .bind(source.account.as_str())
    .bind(&source.folder)
    .bind(jiff_sqlx::Date::from(source.count_from))
    .bind(source.segments.iter().map(|segment| segment_code(*segment)).collect::<Vec<_>>())
    .bind(Json(&source.changed_layouts))
    .bind(source.count_no)
    .bind(source.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .bind(master)
    .execute(conn)
    .await?;
    Ok(())
}

/// How far one file was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Progress {
    pub cursor: Cursor,
    pub other_lines: u64,
    pub is_finished: bool,
}

pub(super) async fn files(
    conn: impl PgExecutor<'_>,
    kind: FileKind,
    count_no: i64,
) -> Result<BTreeMap<(Segment, Date), Progress>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT segment::text AS segment, day, read_to, lines, other_lines, head_mark, end_mark, whole_mark, is_finished \
         FROM master_file WHERE kind = $1::master_file_kind AND count_no = $2",
    )
    .bind(kind_code(kind))
    .bind(count_no)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let key = (read_segment(row.try_get("segment")?)?, row.try_get::<jiff_sqlx::Date, _>("day")?.to_jiff());
            let cursor = Cursor {
                read_to: number(row, "read_to")?,
                lines: number(row, "lines")?,
                head: row.try_get::<i64, _>("head_mark")?.cast_unsigned(),
                end: row.try_get::<i64, _>("end_mark")?.cast_unsigned(),
                whole: row.try_get::<i64, _>("whole_mark")?.cast_unsigned(),
            };
            let progress =
                Progress { cursor, other_lines: number(row, "other_lines")?, is_finished: row.try_get("is_finished")? };
            Ok((key, progress))
        })
        .collect()
}

pub(super) async fn save_file(
    conn: &mut PgConnection,
    file: FileId,
    count_no: i64,
    progress: &Progress,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO master_file (kind, count_no, segment, day, read_to, lines, other_lines, head_mark, end_mark, \
                                  whole_mark, is_finished, created_at, updated_at) \
         VALUES ($1::master_file_kind, $2, $3::market_segment, $4, $5, $6, $7, $8, $9, $10, $11, $12, $12) \
         ON CONFLICT (kind, count_no, segment, day) DO UPDATE SET read_to = $5, lines = $6, other_lines = $7, \
             head_mark = $8, end_mark = $9, whole_mark = $10, is_finished = $11, updated_at = $12",
    )
    .bind(kind_code(file.kind))
    .bind(count_no)
    .bind(segment_code(file.segment))
    .bind(jiff_sqlx::Date::from(file.day))
    .bind(count(progress.cursor.read_to))
    .bind(count(progress.cursor.lines))
    .bind(count(progress.other_lines))
    .bind(progress.cursor.head.cast_signed())
    .bind(progress.cursor.end.cast_signed())
    .bind(progress.cursor.whole.cast_signed())
    .bind(progress.is_finished)
    .bind(jiff_sqlx::Timestamp::from(at))
    .execute(conn)
    .await?;
    Ok(())
}

/// Another folder may hold the days that had no file in the earlier one.
pub(super) async fn look_again(conn: &mut PgConnection, kind: FileKind, count_no: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE master_file SET is_finished = false WHERE kind = $1::master_file_kind AND count_no = $2 AND read_to = 0",
    )
    .bind(kind_code(kind))
    .bind(count_no)
    .execute(conn)
    .await?;
    Ok(())
}

pub(super) async fn save_trades(
    conn: &mut PgConnection,
    master: i64,
    file: FileId,
    source: &Source,
    trades: &mut [BookTrade],
) -> Result<(), sqlx::Error> {
    for BookTrade { id, line, read_at, trade, is_passed_on } in trades {
        let (series, strike, option_type) = contract_columns(&trade.contract);
        let traded_at = trade.at.to_zoned_datetime(ist()).map_err(|e| sqlx::Error::Encode(e.into()))?.timestamp();
        *id = sqlx::query_scalar(
            "INSERT INTO master_trade (kind, count_no, segment, day, line, account, trade_number, order_number, symbol, \
                                       series, expiry, strike, option_type, side, product, units, price, traded_at, \
                                       read_at, master_id, passed_on_at) \
             VALUES ($1::master_file_kind, $2, $3::market_segment, $4, $5, $6, $7, $8, $9, $10, $11, $12, \
                     $13::option_type, $14::trade_side, $15::trade_product, $16, $17, $18, $19, $20, \
                     CASE WHEN $21 THEN $19 END) \
             RETURNING id",
        )
        .bind(kind_code(file.kind))
        .bind(source.count_no)
        .bind(segment_code(file.segment))
        .bind(jiff_sqlx::Date::from(file.day))
        .bind(count(*line))
        .bind(source.account.as_str())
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
        .bind(jiff_sqlx::Timestamp::from(*read_at))
        .bind(master)
        .bind(*is_passed_on)
        .fetch_one(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Mirroring has these trades now.
pub(crate) async fn pass_on(conn: &mut PgConnection, ids: &[i64], at: Timestamp) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE master_trade SET passed_on_at = $2 WHERE id = ANY($1) AND passed_on_at IS NULL")
        .bind(ids)
        .bind(jiff_sqlx::Timestamp::from(at))
        .execute(conn)
        .await?;
    Ok(())
}

/// The new file is right: what was counted from the earlier one stays in the records and counts no more.
pub(super) async fn withdraw_trades(
    conn: &mut PgConnection,
    file: FileId,
    count_no: i64,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE master_trade SET withdrawn_at = $5 WHERE kind = $1::master_file_kind AND count_no = $2 \
             AND segment = $3::market_segment AND day = $4 AND withdrawn_at IS NULL",
    )
    .bind(kind_code(file.kind))
    .bind(count_no)
    .bind(segment_code(file.segment))
    .bind(jiff_sqlx::Date::from(file.day))
    .bind(jiff_sqlx::Timestamp::from(at))
    .execute(conn)
    .await?;
    Ok(())
}

/// Every trade of a kind that was not withdrawn.
pub(super) async fn trades(
    conn: impl PgExecutor<'_>,
    kind: FileKind,
    count_no: i64,
) -> Result<Vec<(FileId, BookTrade)>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, segment::text AS segment, day, line, trade_number, order_number, symbol, series, expiry, strike, \
                option_type::text AS option_type, side::text AS side, product::text AS product, units, price, \
                traded_at, read_at, passed_on_at IS NOT NULL AS is_passed_on \
         FROM master_trade WHERE kind = $1::master_file_kind AND count_no = $2 AND withdrawn_at IS NULL ORDER BY id",
    )
    .bind(kind_code(kind))
    .bind(count_no)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let segment = read_segment(row.try_get("segment")?)?;
            let day = row.try_get::<jiff_sqlx::Date, _>("day")?.to_jiff();
            let trade = FileTrade {
                number: row.try_get("trade_number")?,
                order: row.try_get("order_number")?,
                contract: read_contract(row, segment)?,
                product: read_product(row.try_get("product")?)?,
                side: read_side(row.try_get("side")?)?,
                units: row.try_get("units")?,
                price: row.try_get::<Decimal, _>("price")?.normalize(),
                at: row.try_get::<jiff_sqlx::Timestamp, _>("traded_at")?.to_jiff().to_zoned_datetime(ist()).datetime(),
            };
            let read_at = row.try_get::<jiff_sqlx::Timestamp, _>("read_at")?.to_jiff();
            let trade = BookTrade {
                id: row.try_get("id")?,
                line: number(row, "line")?,
                read_at,
                trade,
                is_passed_on: row.try_get("is_passed_on")?,
            };
            Ok((FileId { kind, segment, day }, trade))
        })
        .collect()
}

/// A line that was not counted, or a day without a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NewLine {
    pub line: Option<u64>,
    pub text: Option<String>,
    pub reason: String,
    /// Lines with the same key share one entry until a person has seen it.
    pub same_as: Option<String>,
}

pub(super) async fn save_line(
    conn: &mut PgConnection,
    file: FileId,
    count_no: i64,
    new: &NewLine,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    if let Some(same_as) = &new.same_as {
        let counted = sqlx::query(
            "UPDATE master_line SET more = more + 1 WHERE kind = $1::master_file_kind AND count_no = $2 \
                 AND segment = $3::market_segment AND same_as = $4 AND seen_at IS NULL",
        )
        .bind(kind_code(file.kind))
        .bind(count_no)
        .bind(segment_code(file.segment))
        .bind(same_as)
        .execute(&mut *conn)
        .await?;
        if counted.rows_affected() > 0 {
            return Ok(());
        }
    }
    // A zero sign cannot be stored as text.
    let text = new.text.as_ref().map(|text| text.replace('\0', "").chars().take(LINE_TEXT_MAX).collect::<String>());
    sqlx::query(
        "INSERT INTO master_line (kind, count_no, segment, day, line, line_text, reason, same_as, read_at) \
         VALUES ($1::master_file_kind, $2, $3::market_segment, $4, $5, $6, $7, $8, $9)",
    )
    .bind(kind_code(file.kind))
    .bind(count_no)
    .bind(segment_code(file.segment))
    .bind(jiff_sqlx::Date::from(file.day))
    .bind(new.line.map(count))
    .bind(text)
    .bind(new.reason.replace('\0', ""))
    .bind(&new.same_as)
    .bind(jiff_sqlx::Timestamp::from(at))
    .execute(conn)
    .await?;
    Ok(())
}

/// The texts of the lines of a file that were not counted: a file written again has them again.
pub(super) async fn line_texts(
    conn: impl PgExecutor<'_>,
    file: FileId,
    count_no: i64,
) -> Result<BTreeSet<String>, sqlx::Error> {
    let texts: Vec<String> = sqlx::query_scalar(
        "SELECT line_text FROM master_line WHERE kind = $1::master_file_kind AND count_no = $2 \
             AND segment = $3::market_segment AND day = $4 AND line_text IS NOT NULL",
    )
    .bind(kind_code(file.kind))
    .bind(count_no)
    .bind(segment_code(file.segment))
    .bind(jiff_sqlx::Date::from(file.day))
    .fetch_all(conn)
    .await?;
    Ok(texts.into_iter().collect())
}

/// A line of "Lines not read" to read again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NamedLine {
    pub id: i64,
    pub no: u64,
    pub text: String,
}

/// The BSE F&O lines that were not counted, by file: the only ones that name a contract in one word.
pub(super) async fn named_lines(
    conn: impl PgExecutor<'_>,
    kind: FileKind,
    count_no: i64,
) -> Result<BTreeMap<FileId, Vec<NamedLine>>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, day, line, line_text FROM master_line WHERE kind = $1::master_file_kind AND count_no = $2 \
             AND segment = 'bse_fo' AND line IS NOT NULL AND line_text IS NOT NULL AND same_as IS NULL ORDER BY line",
    )
    .bind(kind_code(kind))
    .bind(count_no)
    .fetch_all(conn)
    .await?;
    let mut files: BTreeMap<FileId, Vec<NamedLine>> = BTreeMap::new();
    for row in &rows {
        let day = row.try_get::<jiff_sqlx::Date, _>("day")?.to_jiff();
        let line = NamedLine { id: row.try_get("id")?, no: number(row, "line")?, text: row.try_get("line_text")? };
        files.entry(FileId { kind, segment: Segment::BseFo, day }).or_default().push(line);
    }
    Ok(files)
}

pub(super) async fn delete_lines(conn: &mut PgConnection, ids: &[i64]) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM master_line WHERE id = ANY($1)").bind(ids).execute(conn).await?;
    Ok(())
}

/// The entries of a segment that nobody has seen yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unseen {
    pub count: i64,
    pub last_read_at: Timestamp,
}

pub(super) async fn new_lines(
    conn: impl PgExecutor<'_>,
    kind: FileKind,
    count_no: i64,
) -> Result<BTreeMap<Segment, Unseen>, sqlx::Error> {
    let rows: Vec<(String, i64, jiff_sqlx::Timestamp)> = sqlx::query_as(
        "SELECT segment::text, count(*), max(read_at) FROM master_line \
         WHERE kind = $1::master_file_kind AND count_no = $2 AND seen_at IS NULL GROUP BY segment",
    )
    .bind(kind_code(kind))
    .bind(count_no)
    .fetch_all(conn)
    .await?;
    let unseen = |count, at: jiff_sqlx::Timestamp| Unseen { count, last_read_at: at.to_jiff() };
    rows.into_iter().map(|(segment, count, at)| Ok((read_segment(&segment)?, unseen(count, at)))).collect()
}

/// An entry of "Lines not read".
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SavedLine {
    pub id: i64,
    pub file: FileId,
    pub line: Option<u64>,
    pub text: Option<String>,
    pub reason: String,
    pub more: i64,
    pub read_at: Timestamp,
    pub seen_at: Option<Timestamp>,
    /// The name of the person.
    pub seen_by: Option<String>,
}

fn read_line(row: &PgRow) -> Result<SavedLine, sqlx::Error> {
    Ok(SavedLine {
        id: row.try_get("id")?,
        file: FileId {
            kind: read_kind(row.try_get("kind")?)?,
            segment: read_segment(row.try_get("segment")?)?,
            day: row.try_get::<jiff_sqlx::Date, _>("day")?.to_jiff(),
        },
        line: row.try_get::<Option<i64>, _>("line")?.and_then(|line| u64::try_from(line).ok()),
        text: row.try_get("line_text")?,
        reason: row.try_get("reason")?,
        more: row.try_get("more")?,
        read_at: row.try_get::<jiff_sqlx::Timestamp, _>("read_at")?.to_jiff(),
        seen_at: row.try_get::<Option<jiff_sqlx::Timestamp>, _>("seen_at")?.map(jiff_sqlx::Timestamp::to_jiff),
        seen_by: row.try_get("seen_by")?,
    })
}

const LINE_COLUMNS: &str = "l.id, l.kind::text AS kind, l.segment::text AS segment, l.day, l.line, l.line_text, l.reason, \
                            l.more, l.read_at, l.seen_at, u.name AS seen_by";

/// The entries of the counts in use of one master: all that nobody has seen, and those read since `since`. Newest first.
pub(super) async fn lines(
    conn: impl PgExecutor<'_>,
    master: i64,
    since: Timestamp,
    limit: i64,
) -> Result<Vec<SavedLine>, sqlx::Error> {
    let statement = format!(
        "SELECT {LINE_COLUMNS} FROM master_line l JOIN master_source s ON s.kind = l.kind AND s.count_no = l.count_no \
         LEFT JOIN app_user u ON u.user_id = l.seen_by WHERE s.master_id = $3 \
             AND (l.seen_at IS NULL OR l.read_at >= $1) \
         ORDER BY l.seen_at IS NOT NULL, l.read_at DESC, l.id DESC LIMIT $2"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(statement))
        .bind(jiff_sqlx::Timestamp::from(since))
        .bind(limit)
        .bind(master)
        .fetch_all(conn)
        .await?;
    rows.iter().map(read_line).collect()
}

/// Marks an entry as seen. None when it is gone or someone else was first.
pub(super) async fn mark_seen(
    conn: &mut PgConnection,
    master: i64,
    id: i64,
    by: &UserId,
    at: Timestamp,
) -> Result<Option<SavedLine>, sqlx::Error> {
    let statement = format!(
        "WITH l AS (UPDATE master_line SET seen_at = $2, seen_by = $3 WHERE id = $1 AND seen_at IS NULL \
             AND (kind, count_no) IN (SELECT kind, count_no FROM master_source WHERE master_id = $4) RETURNING *) \
         SELECT {LINE_COLUMNS} FROM l LEFT JOIN app_user u ON u.user_id = l.seen_by"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(statement))
        .bind(id)
        .bind(jiff_sqlx::Timestamp::from(at))
        .bind(by.as_str())
        .bind(master)
        .fetch_optional(conn)
        .await?;
    row.as_ref().map(read_line).transpose()
}
