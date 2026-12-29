//! What a report says (rule 20). It is worked out once and kept as it was then, so an old report never changes when a
//! client is renamed or deleted later.

use std::collections::{BTreeMap, BTreeSet};

use domain::ist::day_bounds;
use domain::mirroring::Product;
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};

use crate::accounts::view::PRO;
use crate::mirroring::records::{self, NotMirrored, PositionRecord, StepRecord};
use crate::mirroring::store::moment;
use crate::platform::codes::shown_price;
use crate::platform::config::Mode;

/// Everything below has a default, so that a report made by an older version can still be read.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Content {
    pub clients: Vec<ClientDay>,
    /// All clients together.
    pub total: Money,
    pub open: Vec<OpenPosition>,
    /// Intraday positions that are not in `open`, because the broker closes them by the end of the day.
    pub closed_by_broker: usize,
    pub problems: Vec<DayProblem>,
    pub not_mirrored: Vec<Missed>,
    pub counts: Counts,
    /// False when Market Data was away: the prices are the last ones that the app saw that day.
    pub has_live_prices: bool,
}

/// Rupees, before brokerage and taxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Money {
    pub booked: Decimal,
    pub open: Decimal,
    pub total: Decimal,
}

impl Money {
    fn new(booked: Decimal, open: Decimal) -> Self {
        let paise = |money: Decimal| {
            let mut money = money.round_dp(2);
            money.rescale(2);
            money
        };
        Self { booked: paise(booked), open: paise(open), total: paise(booked + open) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientDay {
    pub name: String,
    pub account: String,
    /// Every master it followed on that day, the first one first.
    pub masters: Vec<String>,
    pub orders: i64,
    pub filled: i64,
    pub money: Money,
    /// False when a price was missing, so that the open result is not complete.
    pub is_complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenPosition {
    pub client: String,
    pub master: String,
    pub contract: String,
    pub segment: String,
    pub product: String,
    pub has: i64,
    pub should_have: i64,
    /// Why the two differ, when the client waits.
    pub why: Option<String>,
    /// None when no price was known.
    pub price: Option<Decimal>,
    pub open: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DayProblem {
    pub at: Timestamp,
    pub is_red: bool,
    pub title: String,
    pub details: Option<String>,
    /// None when it was not dealt with yet.
    pub done_at: Option<Timestamp>,
    /// The name of the person; None when it was solved by itself.
    pub done_by: Option<String>,
}

/// A master trade that did not reach everyone.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Missed {
    pub at: Timestamp,
    pub master: String,
    pub contract: String,
    /// Without a sign; both when the master bought and sold within one reading.
    pub bought: i64,
    pub sold: i64,
    pub reasons: Vec<Reason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reason {
    pub words: String,
    pub clients: Vec<String>,
    /// The clients still held it, because an exit was missed.
    pub is_left_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Counts {
    pub orders: i64,
    pub filled: i64,
    pub master_trades: i64,
    pub not_mirrored: usize,
    pub problems_open: usize,
}

/// A client as it is called now.
struct Client {
    id: i64,
    name: String,
    account: String,
    masters: Vec<String>,
}

/// The clients there were on that day, with the masters they followed on it.
async fn clients(pool: &PgPool, day: Date) -> Result<Vec<Client>, sqlx::Error> {
    let (from, to) = day_bounds(day);
    let rows = sqlx::query(
        "SELECT c.client_id, c.name, c.code, coalesce(array_agg(m.name ORDER BY l.since) FILTER (WHERE m.name IS NOT NULL), \
                '{}') AS masters \
         FROM client_account c LEFT JOIN client_master l ON l.client_id = c.client_id AND l.since < $2 \
             AND (l.until IS NULL OR l.until > $1) LEFT JOIN master m ON m.master_id = l.master_id \
         WHERE c.created_at < $2 GROUP BY c.client_id ORDER BY c.client_id",
    )
    .bind(jiff_sqlx::Timestamp::from(from))
    .bind(jiff_sqlx::Timestamp::from(to))
    .fetch_all(pool)
    .await?;
    let client = |row: &sqlx::postgres::PgRow| {
        let mut masters: Vec<String> = row.try_get("masters")?;
        masters.dedup();
        Ok(Client {
            id: row.try_get("client_id")?,
            name: row.try_get("name")?,
            account: row.try_get::<Option<String>, _>("code")?.unwrap_or_else(|| PRO.to_owned()),
            masters,
        })
    };
    rows.iter().map(client).collect()
}

/// Everything that was raised that day, also what belongs to no mode, such as a file that could not be read.
async fn problems(pool: &PgPool, mode: Mode, day: Date) -> Result<Vec<DayProblem>, sqlx::Error> {
    let (from, to) = day_bounds(day);
    let rows = sqlx::query(
        "SELECT raised_at, light = 'bad' AS is_red, title, details, done_at, u.name AS done_by \
         FROM problem LEFT JOIN app_user u ON u.user_id = done_by \
         WHERE raised_at >= $1 AND raised_at < $2 AND (mode IS NULL OR mode = $3::app_mode) ORDER BY raised_at, problem_id",
    )
    .bind(jiff_sqlx::Timestamp::from(from))
    .bind(jiff_sqlx::Timestamp::from(to))
    .bind(mode.as_str())
    .fetch_all(pool)
    .await?;
    let problem = |row: &sqlx::postgres::PgRow| {
        Ok(DayProblem {
            at: moment(row, "raised_at")?,
            is_red: row.try_get("is_red")?,
            title: row.try_get("title")?,
            details: row.try_get("details")?,
            done_at: row.try_get::<Option<jiff_sqlx::Timestamp>, _>("done_at")?.map(jiff_sqlx::Timestamp::to_jiff),
            done_by: row.try_get("done_by")?,
        })
    };
    rows.iter().map(problem).collect()
}

/// Works the report of a day out of what the tables hold.
pub(crate) async fn build(
    pool: &PgPool,
    mode: Mode,
    day: Date,
    has_live_prices: bool,
    is_whole_day: bool,
) -> Result<Content, sqlx::Error> {
    let positions = records::positions(pool, mode, day).await?;
    let orders = records::order_counts(pool, mode, day).await?;
    let mut by_client: BTreeMap<i64, Vec<&PositionRecord>> = BTreeMap::new();
    for position in &positions {
        by_client.entry(position.client_id).or_default().push(position);
    }
    let mut there = clients(pool, day).await?;
    // Whoever was deleted since still belongs to that day.
    let gone = orders.keys().chain(by_client.keys()).copied().filter(|id| there.iter().all(|one| one.id != *id));
    let gone: BTreeSet<i64> = gone.collect();
    there.extend(gone.into_iter().map(|id| Client {
        id,
        name: orders.get(&id).map_or_else(|| "A deleted client".to_owned(), |count| count.client.clone()),
        account: "Deleted".to_owned(),
        masters: Vec::new(),
    }));
    let day_of = |client: &Client| {
        let mine = by_client.get(&client.id).map_or(&[][..], Vec::as_slice);
        let (booked, open, is_complete) = money(mine);
        let count = orders.get(&client.id);
        ClientDay {
            name: client.name.clone(),
            account: client.account.clone(),
            masters: client.masters.clone(),
            orders: count.map_or(0, |count| count.orders),
            filled: count.map_or(0, |count| count.filled),
            money: Money::new(booked, open),
            is_complete,
        }
    };
    let clients: Vec<ClientDay> = there.iter().map(day_of).collect();
    let (booked, open, _) = money(&positions.iter().collect::<Vec<_>>());
    let name_of = |id: i64| there.iter().find(|one| one.id == id).map(|one| one.name.clone()).unwrap_or_default();
    let open_positions = positions.iter().filter(|position| position.is_open());
    let (intraday, open_positions): (Vec<_>, Vec<_>) =
        open_positions.partition(|position| is_whole_day && position.product == Product::Mis.words());
    let open_positions =
        open_positions.into_iter().map(|position| still_open(name_of(position.client_id), position)).collect();
    let problems = problems(pool, mode, day).await?;
    let steps = records::steps(pool, mode, day).await?;
    let master_trades = i64::try_from(steps.len()).unwrap_or(i64::MAX);
    let not_mirrored: Vec<Missed> = steps.iter().map(missed).filter(|missed| !missed.reasons.is_empty()).collect();
    let counts = Counts {
        orders: clients.iter().map(|client| client.orders).sum(),
        filled: clients.iter().map(|client| client.filled).sum(),
        master_trades,
        not_mirrored: not_mirrored.len(),
        problems_open: problems.iter().filter(|problem| problem.done_at.is_none()).count(),
    };
    let total = Money::new(booked, open);
    Ok(Content {
        clients,
        total,
        open: open_positions,
        closed_by_broker: intraday.len(),
        problems,
        not_mirrored,
        counts,
        has_live_prices,
    })
}

/// Booked and open, and whether every price was there.
fn money(positions: &[&PositionRecord]) -> (Decimal, Decimal, bool) {
    let booked = positions.iter().map(|position| position.ledger.closed_today).sum();
    let filled = || positions.iter().filter(|position| position.ledger.units != 0);
    let open = filled().filter_map(|position| position.open()).sum();
    (booked, open, filled().all(|position| position.last.is_some()))
}

fn still_open(client: String, position: &PositionRecord) -> OpenPosition {
    OpenPosition {
        client,
        master: position.master.clone(),
        contract: position.contract.clone(),
        segment: position.segment.to_owned(),
        product: position.product.to_owned(),
        has: position.held,
        should_have: position.target,
        why: position.why.clone().filter(|_| position.held != position.target),
        price: position.last.map(shown_price),
        open: position.open().map(|open| Money::new(Decimal::ZERO, open).open),
    }
}

fn missed(step: &StepRecord) -> Missed {
    let reason = |NotMirrored { is_left_open, words, clients }| Reason { words, clients, is_left_open };
    Missed {
        at: step.traded_at,
        master: step.master.clone(),
        contract: step.contract.clone(),
        bought: step.bought,
        sold: step.sold,
        reasons: step.not_mirrored().into_iter().map(reason).collect(),
    }
}
