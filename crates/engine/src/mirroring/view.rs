//! What the header, the Dashboard and the Orders page show (rules 1, 14, 17 to 19 and 23).

use std::collections::{BTreeMap, HashMap};

use domain::ist::ist_day;
use domain::rights::Permission;
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use super::read::{self, OrderRow, ResultRow, StepRow, Steps, TradeRow};
use super::state::{Killed, Position, RefusalStop, Run, State, WaitsWhy};
use super::{Mirroring, Shared};
use crate::access::SessionId;
use crate::accounts::MirrorClient;
use crate::accounts::view::{account_words, size_words};
use crate::platform::codes::price_words;
use crate::platform::config::Mode;
use crate::problem::Problem;
use crate::status::{Latest, Light, Mark};

/// Steps on one page of Orders.
const A_PAGE: i64 = 50;
/// The latest master trades on the Dashboard.
const LATEST: i64 = 8;
/// Days that the day picker offers.
const DAYS: i64 = 100;
/// The longest text to look for.
const LONGEST_TEXT: usize = 60;

/// What every page shows in its header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunView {
    pub mode: Mode,
    pub run: Run,
    pub since: Timestamp,
    /// None when the app stopped it by itself.
    pub by: Option<String>,
    /// Why the app stopped it.
    pub words: Option<String>,
    /// While the kill switch is on.
    pub killed: Option<Killed>,
    /// Who gets no new positions since an order was refused.
    pub stops: Vec<StopView>,
    /// Orders that are not over, and entries that wait for room.
    pub on_their_way: usize,
    pub latest: Option<Latest>,
}

/// No new positions after a refused order, until a person presses Allow again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StopView {
    /// None for every client.
    pub client_id: Option<i64>,
    pub since: Timestamp,
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DashboardView {
    pub run: RunView,
    pub clients_on: usize,
    pub clients: Vec<ClientResult>,
    /// Rupees, all clients together.
    pub total: String,
    /// Positions that clients hold from this app.
    pub positions: usize,
    /// Master trades since the pause that were not mirrored.
    pub missed_in_pause: i64,
    /// Between the newest trade of today and its reading.
    pub read_after_ms: Option<i64>,
    pub counts: DayView,
    pub steps: Vec<StepLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientResult {
    pub id: i64,
    pub name: String,
    pub account: String,
    pub master: Option<String>,
    pub is_on: bool,
    pub size: String,
    /// Positions it holds from this app.
    pub holds: usize,
    pub against: Mark,
    pub closed: String,
    pub open: String,
    pub total: String,
    /// False while a price is missing, so that the result is not complete.
    pub is_complete: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct DayView {
    pub steps: i64,
    pub orders: i64,
    pub filled: i64,
    /// Entries that were not mirrored.
    pub missed: i64,
    pub left_open: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct OrdersQuery {
    /// None for today.
    pub day: Option<Date>,
    pub only_problems: bool,
    #[serde(default)]
    pub text: String,
    /// The number of the last line that the page has; None for the newest.
    pub before: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrdersView {
    pub mode: Mode,
    pub day: Date,
    /// Days with master trades, newest first, and today.
    pub days: Vec<Date>,
    pub counts: DayView,
    /// The columns.
    pub clients: Vec<Column>,
    pub steps: Vec<StepLine>,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Column {
    pub id: i64,
    pub name: String,
    pub size: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepSide {
    Buy,
    Sell,
    /// Bought and sold within one reading.
    Both,
}

/// One change of a master's position, with what each client got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepLine {
    pub id: i64,
    pub master: String,
    pub contract: String,
    pub segment: &'static str,
    pub product: &'static str,
    pub side: StepSide,
    pub units: i64,
    pub price: String,
    /// What the master held before and after.
    pub before: i64,
    pub after: i64,
    pub traded_at: Timestamp,
    pub read_after_ms: i64,
    pub summary: Mark,
    pub not_mirrored: usize,
    pub results: Vec<ResultLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResultLine {
    pub client_id: i64,
    pub client: String,
    pub size: String,
    pub mark: Mark,
    /// Filled, or missed; without a sign.
    pub units: i64,
    /// The same as an Excel file has them: + bought, - sold.
    #[serde(skip)]
    pub(crate) signed_units: i64,
    /// Between the reading and the last fill.
    pub filled_after_ms: Option<i64>,
    pub words: Option<String>,
    #[serde(skip)]
    pub(super) outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Filled,
    Moving,
    Missed,
    LeftOpen,
    NoOrder,
    /// The master closed it before the client had it, so nothing is missing.
    NotNeeded,
    /// Cancelled, refused, unclear or not sent.
    Failed,
}

/// The whole path of one master trade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PathView {
    pub mode: Mode,
    pub step: StepLine,
    pub read_at: Timestamp,
    pub trades: Vec<TradeLine>,
    pub clients: Vec<ClientPath>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TradeLine {
    pub at: Timestamp,
    pub read_at: Timestamp,
    pub is_buy: bool,
    pub units: i64,
    pub price: String,
    /// "XTS" or "GETS" files; None when the broker's list of an XTS account gave the trade.
    pub kind: Option<String>,
    pub segment: &'static str,
    pub line: Option<i64>,
    pub number: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientPath {
    pub result: ResultLine,
    pub held: i64,
    pub target: i64,
    pub orders: Vec<OrderLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrderLine {
    pub id: i64,
    pub at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub is_buy: bool,
    /// Opens or adds to a position, rather than closing one.
    pub opens: bool,
    pub units: i64,
    pub limit: String,
    pub state: Mark,
    pub filled: i64,
    pub average: Option<String>,
    pub words: Option<String>,
}

fn rupees(money: Decimal) -> String {
    format!("{:.2}", money.round_dp(2))
}

fn milliseconds(from: Timestamp, to: Timestamp) -> i64 {
    to.as_millisecond().saturating_sub(from.as_millisecond()).max(0)
}

pub(super) fn order_mark(state: &str) -> Mark {
    match state {
        "filled" => Mark::new(Light::Ok, "Filled"),
        "waiting" | "sent" => Mark::new(Light::None, "On its way"),
        "part_filled" => Mark::new(Light::Warn, "Partly filled"),
        "cancelled" => Mark::new(Light::Warn, "Cancelled"),
        "refused" => Mark::new(Light::Bad, "Refused"),
        "not_sent" => Mark::new(Light::Bad, "Not sent"),
        _ => Mark::new(Light::Bad, "Unclear"),
    }
}

fn result_line(row: &ResultRow, orders: &[OrderRow], read_at: Timestamp) -> ResultLine {
    let filled: i64 = orders.iter().map(|order| order.filled).sum();
    let ended = orders.iter().filter(|order| order.filled != 0).filter_map(|order| order.ended_at).max();
    // The first that is true says it best: what a person has to look at comes first.
    let failed = orders.iter().find(|order| matches!(&*order.state, "unclear" | "refused" | "not_sent"));
    let moving = orders.iter().find(|order| order.ended_at.is_none());
    let (mark, outcome) = if row.missed.as_deref() == Some("left_open") {
        (Mark::new(Light::Bad, "Left open"), Outcome::LeftOpen)
    } else if let Some(failed) = failed {
        (order_mark(&failed.state), Outcome::Failed)
    } else if let Some(moving) = moving {
        (order_mark(&moving.state), Outcome::Moving)
    } else if row.missed.is_some() {
        (Mark::new(Light::Warn, "Missed"), Outcome::Missed)
    } else if filled != 0 {
        (order_mark("filled"), Outcome::Filled)
    } else if !orders.is_empty() {
        (Mark::new(Light::None, "Not needed"), Outcome::NotNeeded)
    } else {
        (Mark::new(Light::None, "No order"), Outcome::NoOrder)
    };
    let signed_units = if row.missed.is_some() { row.missed_units } else { filled };
    ResultLine {
        client_id: row.client_id,
        client: row.client.clone(),
        size: row.size.clone(),
        mark,
        units: signed_units.abs(),
        signed_units,
        filled_after_ms: ended.map(|ended| milliseconds(read_at, ended)),
        words: row.words.clone().or_else(|| failed.and_then(|failed| failed.words.clone())),
        outcome,
    }
}

fn step_line(row: &StepRow, results: Vec<ResultLine>) -> StepLine {
    let of = |outcome| results.iter().filter(|result| result.outcome == outcome).count();
    let filled = of(Outcome::Filled);
    let summary = match (of(Outcome::LeftOpen), of(Outcome::Failed), of(Outcome::Missed), of(Outcome::Moving)) {
        (left_open @ 1.., ..) => Mark::new(Light::Bad, format!("{left_open} left open")),
        (_, failed @ 1.., ..) => Mark::new(Light::Bad, format!("{failed} not done")),
        (_, _, missed @ 1.., _) => Mark::new(Light::Warn, format!("{missed} missed")),
        (_, _, _, moving @ 1..) => Mark::new(Light::None, format!("{moving} on the way")),
        _ if filled > 0 => Mark::new(Light::Ok, format!("{filled} filled")),
        _ => Mark::new(Light::None, "No orders"),
    };
    let (side, units) = match (row.bought, row.sold) {
        (bought, 0) => (StepSide::Buy, bought),
        (0, sold) => (StepSide::Sell, sold),
        (bought, sold) => (StepSide::Both, bought + sold),
    };
    StepLine {
        id: row.id,
        master: row.master.clone(),
        contract: row.contract.clone(),
        segment: row.segment,
        product: row.product.words(),
        side,
        units,
        price: price_words(row.price.round_dp(2)),
        before: row.before,
        after: row.after,
        traded_at: row.traded_at,
        read_after_ms: milliseconds(row.traded_at, row.read_at),
        summary,
        not_mirrored: of(Outcome::NoOrder) + of(Outcome::NotNeeded),
        results,
    }
}

fn trade_line(row: TradeRow) -> TradeLine {
    TradeLine {
        at: row.traded_at,
        read_at: row.read_at,
        is_buy: row.is_buy,
        units: row.units,
        price: price_words(row.price),
        kind: row.kind.map(|kind| kind.to_uppercase()),
        segment: row.segment,
        line: row.line,
        number: row.number,
    }
}

fn order_line(row: OrderRow) -> OrderLine {
    OrderLine {
        id: row.id,
        at: row.created_at,
        ended_at: row.ended_at,
        is_buy: row.units > 0,
        opens: row.opens,
        units: row.units.abs(),
        limit: price_words(row.limit),
        state: order_mark(&row.state),
        filled: row.filled.abs(),
        average: row.average.map(price_words),
        words: row.words,
    }
}

/// "TESTM1 sold 65 NIFTY 29 Dec 2026 26000 CE, mirrored to 4 clients".
fn latest(step: &StepLine) -> Latest {
    let did = match step.side {
        StepSide::Buy => "bought",
        StepSide::Sell => "sold",
        StepSide::Both => "bought and sold",
    };
    let filled = step.results.iter().filter(|result| result.outcome == Outcome::Filled).count();
    let mirrored = match filled {
        0 => "not mirrored".to_owned(),
        1 => "mirrored to 1 client".to_owned(),
        _ => format!("mirrored to {filled} clients"),
    };
    Latest { at: step.traded_at, words: format!("{} {did} {} {}, {mirrored}", step.master, step.units, step.contract) }
}

/// How a client stands against its master (rule 17), the worst first.
fn against(client: &MirrorClient, positions: &[&Position], left_open: i64) -> Mark {
    let waiting = |is_told: bool| {
        let waits = positions.iter().filter_map(|position| position.waits.as_ref());
        waits.filter(|waits| (waits.why != WaitsWhy::JoinedLater) == is_told).count()
    };
    let contracts = |number: usize| if number == 1 { "1 contract".to_owned() } else { format!("{number} contracts") };
    if left_open > 0 {
        Mark::new(Light::Bad, format!("{left_open} left open"))
    } else if !client.settings.is_on {
        Mark::new(Light::None, "Off")
    } else if client.master_id.is_none() {
        Mark::new(Light::None, "No master")
    } else if waiting(true) > 0 {
        Mark::new(Light::Warn, format!("Waits in {}", contracts(waiting(true))))
    } else if waiting(false) > 0 {
        Mark::new(Light::None, format!("Joins {} later", contracts(waiting(false))))
    } else {
        Mark::new(Light::Ok, "Same as the master")
    }
}

/// What a client made today: closed, open, and whether every price was there.
fn money(positions: &[&Position]) -> (Decimal, Decimal, bool) {
    let closed = positions.iter().map(|position| position.ledger.closed_today).sum();
    let mut open = Decimal::ZERO;
    let mut is_complete = true;
    for position in positions.iter().filter(|position| position.ledger.units != 0) {
        match position.last {
            Some(last) => open += position.ledger.open(last),
            None => is_complete = false,
        }
    }
    (closed, open, is_complete)
}

fn run_view(state: &State, latest: Option<Latest>) -> RunView {
    let run = &state.run;
    let stop =
        |stop: &RefusalStop| StopView { client_id: stop.client_id, since: stop.since, words: stop.words.clone() };
    RunView {
        mode: run.mode,
        run: run.run,
        since: run.since,
        by: run.by.clone(),
        words: run.words.clone(),
        killed: run.killed.clone(),
        stops: state.refusal_stops.iter().map(stop).collect(),
        on_their_way: state.on_their_way.len() + state.held_back.len(),
        latest,
    }
}

/// Steps with what every client got from them.
pub(super) async fn with_results(
    pool: &PgPool,
    asked: &Steps<'_>,
) -> Result<Vec<(StepRow, Vec<ResultLine>)>, sqlx::Error> {
    let rows = read::steps(pool, asked).await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let orders = read::orders(pool, &ids).await?;
    let mut results: HashMap<i64, Vec<ResultRow>> = HashMap::new();
    for result in read::results(pool, &ids).await? {
        results.entry(result.step_id).or_default().push(result);
    }
    let lines = rows.into_iter().map(|row| {
        let results = results.remove(&row.id).unwrap_or_default();
        let line = |result: &ResultRow| {
            let orders = orders.get(&(row.id, result.client_id)).map_or(&[][..], Vec::as_slice);
            result_line(result, orders, row.read_at)
        };
        let results = results.iter().map(line).collect();
        (row, results)
    });
    Ok(lines.collect())
}

impl Shared {
    async fn lines(&self, asked: &Steps<'_>) -> Result<Vec<StepLine>, sqlx::Error> {
        let steps = with_results(&self.commands.pool, asked).await?;
        Ok(steps.into_iter().map(|(row, results)| step_line(&row, results)).collect())
    }
}

impl Mirroring {
    /// What the header shows on every page.
    pub async fn now(&self, session: SessionId) -> Result<RunView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        let (mode, day) = self.mode_and_day().await;
        let newest = Steps { mode, day, only_problems: false, text: "", before: None, most: 1 };
        let steps = self.shared.lines(&newest).await.map_err(|e| self.commands().database_problem(&e))?;
        Ok(run_view(&*self.shared.state.lock().await, steps.first().map(latest)))
    }

    async fn mode_and_day(&self) -> (Mode, Date) {
        (self.door().await.mode, ist_day(self.commands().clock.now()))
    }

    pub async fn dashboard(&self, session: SessionId) -> Result<DashboardView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        self.read_dashboard().await.map_err(|e| self.commands().database_problem(&e))
    }

    async fn read_dashboard(&self) -> Result<DashboardView, sqlx::Error> {
        let shared = &*self.shared;
        let pool = &shared.commands.pool;
        let (mode, day) = self.mode_and_day().await;
        self.note_prices().await;
        let newest = Steps { mode, day, only_problems: false, text: "", before: None, most: LATEST };
        let steps = shared.lines(&newest).await?;
        let counts = read::counts(pool, mode, day).await?;
        let left_open = read::left_open(pool, mode).await?;
        let clients = shared.accounts.mirrored().await;
        let mut masters = HashMap::new();
        for master in shared.masters.all() {
            let saved = master.saved().await;
            masters.insert(saved.id, saved.name);
        }
        let state = shared.state.lock().await;
        let mut total = Decimal::ZERO;
        let results = clients.iter().map(|client| {
            let mine = state.positions.iter().filter(|(place, _)| place.client_id == client.id);
            let mine: Vec<&Position> = mine.map(|(_, position)| position).collect();
            let (closed, open, is_complete) = money(&mine);
            total += closed + open;
            ClientResult {
                id: client.id,
                name: client.name.clone(),
                account: account_words(&client.account),
                master: client.master_id.and_then(|id| masters.get(&id).cloned()),
                is_on: client.settings.is_on,
                size: size_words(client.settings.size),
                holds: mine.iter().filter(|position| position.is_held()).count(),
                against: against(client, &mine, left_open.get(&client.id).copied().unwrap_or(0)),
                closed: rupees(closed),
                open: rupees(open),
                total: rupees(closed + open),
                is_complete,
            }
        });
        let results = results.collect();
        let (run, since) = (state.run.run, state.run.since);
        let view = DashboardView {
            run: run_view(&state, steps.first().map(latest)),
            clients_on: clients.iter().filter(|client| client.settings.is_on && client.master_id.is_some()).count(),
            clients: results,
            total: rupees(total),
            positions: state.positions.values().filter(|position| position.is_held()).count(),
            missed_in_pause: 0,
            read_after_ms: steps.first().map(|step| step.read_after_ms),
            counts,
            steps,
        };
        drop(state);
        let missed_in_pause = if run == Run::Paused { read::missed_since(pool, mode, since).await? } else { 0 };
        Ok(DashboardView { missed_in_pause, ..view })
    }

    pub async fn orders(&self, session: SessionId, query: &OrdersQuery) -> Result<OrdersView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        self.read_orders(query).await.map_err(|e| self.commands().database_problem(&e))
    }

    async fn read_orders(&self, query: &OrdersQuery) -> Result<OrdersView, sqlx::Error> {
        let pool = &self.commands().pool;
        let (mode, today) = self.mode_and_day().await;
        let day = query.day.unwrap_or(today);
        let text: String = query.text.chars().take(LONGEST_TEXT).collect();
        let asked = Steps {
            mode,
            day,
            only_problems: query.only_problems,
            text: &text,
            before: query.before,
            most: A_PAGE + 1,
        };
        let mut steps = self.shared.lines(&asked).await?;
        let has_more = steps.len() > A_PAGE as usize;
        steps.truncate(A_PAGE as usize);
        let mut days = read::days(pool, mode, DAYS).await?;
        if !days.contains(&today) {
            days.insert(0, today);
        }
        let mut columns: BTreeMap<i64, Column> = BTreeMap::new();
        // Oldest first, so that a column has the newest name and size.
        for result in steps.iter().rev().flat_map(|step| &step.results) {
            let column = Column { id: result.client_id, name: result.client.clone(), size: result.size.clone() };
            columns.insert(result.client_id, column);
        }
        let counts = read::counts(pool, mode, day).await?;
        Ok(OrdersView { mode, day, days, counts, clients: columns.into_values().collect(), steps, has_more })
    }

    /// The whole path of one master trade: from where it was read to every fill (rule 19).
    pub async fn path(&self, session: SessionId, step_id: i64) -> Result<PathView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        let path = self.read_path(step_id).await.map_err(|e| self.commands().database_problem(&e))?;
        path.ok_or_else(|| {
            Problem::new(
                404,
                "mirroring.no_such_step",
                "This master trade is not in the list any more.",
                Uuid::new_v4(),
            )
        })
    }

    async fn read_path(&self, step_id: i64) -> Result<Option<PathView>, sqlx::Error> {
        let pool = &self.commands().pool;
        let Some(row) = read::one_step(pool, step_id).await? else { return Ok(None) };
        let mut orders = read::orders(pool, &[step_id]).await?;
        let results = read::results(pool, &[step_id]).await?;
        let clients: Vec<ClientPath> = results
            .iter()
            .map(|result| {
                let orders = orders.remove(&(step_id, result.client_id)).unwrap_or_default();
                ClientPath {
                    result: result_line(result, &orders, row.read_at),
                    held: result.held,
                    target: result.target,
                    orders: orders.into_iter().map(order_line).collect(),
                }
            })
            .collect();
        let step = step_line(&row, clients.iter().map(|client| client.result.clone()).collect());
        let trades = read::trades(pool, step_id).await?.into_iter().map(trade_line).collect();
        Ok(Some(PathView { mode: row.mode, step, read_at: row.read_at, trades, clients }))
    }
}
