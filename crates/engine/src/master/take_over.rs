//! Taking over what the broker counts for a master where no trade that was read explains it (rules 20 to 23 of part 7).
//! No order is sent, and it is no step for the clients.

use std::collections::BTreeSet;

use domain::contract_list::may_be_named;
use domain::corrections::{MasterDifference, MasterReading, NetPosition};
use domain::ist::ist_day;
use domain::master_file::{
    AccountCode, AdjustedBy, Adjustment, FileKind, NotRead, ReadLine, TradedContract, read_line,
};
use domain::mirroring::Segment;
use domain::rights::Permission;
use jiff::Timestamp;
use sqlx::{PgConnection, PgExecutor, PgPool, Row};
use uuid::Uuid;

use super::book::Counted;
use super::source::Source;
use super::state::{State, Status};
use super::store::{kind_code, named_lines};
use super::{Master, view};
use crate::access::{Person, SessionId};
use crate::actions::{self, Action, ActionCode};
use crate::platform::codes::{contract_columns, read_contract, read_segment, segment_code};
use crate::problem::Problem;

impl Master {
    /// What the app counts, for the comparison with the broker (rule 20).
    pub async fn counted(&self) -> Vec<NetPosition> {
        let state = self.shared.state.lock().await;
        net(&state, &state.book.counted(|kind| state.counts_from(kind)), &self.now())
    }

    /// The account whose trades are read, when every kind of file names the same one: only then can its count be compared
    /// with one account of the broker.
    pub(crate) async fn account_of_files(&self) -> Option<AccountCode> {
        let state = self.shared.state.lock().await;
        let mut accounts =
            state.sources.values().filter(|running| running.source.is_on).map(|running| &running.source.account);
        let first = accounts.next()?.clone();
        accounts.all(|other| other.as_str().eq_ignore_ascii_case(first.as_str())).then_some(first)
    }

    /// Adds to the count what the broker has and the app does not. `confirmed` is what the person saw (rule 23).
    pub async fn take_over(
        &self,
        session: SessionId,
        reading: &MasterReading,
        confirmed: &[MasterDifference],
    ) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::MasterTakenOver).await?;
        let mut state = self.shared.state.lock().await;
        let now = self.shared.clock.now();
        may_change(&state).map_err(refused)?;
        let waits = trade_that_waits(&state, &self.shared.pool, confirmed).await;
        if let Some(contract) = waits.map_err(|e| self.commands.database_problem(&e))? {
            return Err(refused(&format!(
                "A trade in {contract} was read whose expiry day the contract list does not say yet. It will count by \
                 itself once it does, so nothing was taken over."
            )));
        }
        let counted = state.book.counted(|kind| state.counts_from(kind));
        let last_read = counted.iter().map(|one| one.trade.read_at).max();
        let own = net(&state, &counted, &self.now());
        reading.may_take_over(confirmed, &own, last_read, now).map_err(|not_yet| refused(&not_yet.to_string()))?;

        let trace_id = Uuid::new_v4();
        let words: Vec<_> =
            confirmed.iter().map(|one| format!("{} from {} to {}", one.contract, one.counted, one.at_broker)).collect();
        let values = |units: fn(&MasterDifference) -> i64| {
            let rows = confirmed.iter().map(|one| (one.contract.to_string(), units(one).into()));
            Some(serde_json::Value::Object(rows.collect()))
        };
        let details = state.master.says(&words.join("; "));
        let action = Action::done(now, (&person).into(), ActionCode::MasterTakenOver, details, trace_id)
            .values(values(|one| one.counted), values(|one| one.at_broker));
        let kinds: Vec<_> = read_now(&state).map(kind_code).collect();
        let saved = async {
            let mut tx = self.shared.pool.begin().await?;
            for one in confirmed {
                save(&mut tx, state.master.id, one, &kinds, &person, now).await?;
            }
            actions::save(&mut tx, &action).await?;
            let taken_over = saved(&mut *tx, state.master.id).await?;
            tx.commit().await?;
            Ok(taken_over)
        };
        let taken_over = saved.await.map_err(|e| self.commands.database_problem(&e))?;
        state.book.use_taken_over(taken_over);
        tracing::info!(event = "master.taken_over", by = %person.user_id, trace_id = %trace_id.simple(), contracts = confirmed.len(), "Took over the broker's count of a master");
        self.changed();
        Ok(())
    }
}

fn refused(words: &str) -> Problem {
    Problem::new(409, "master.not_taken_over", words, Uuid::new_v4())
}

fn net(state: &State, counted: &[Counted<'_>], now: &view::Now<'_>) -> Vec<NetPosition> {
    let rows = view::held(state, counted, now).into_iter().filter(|row| row.now() != 0);
    rows.map(|row| NetPosition { units: row.now(), product: row.product, contract: row.contract }).collect()
}

fn read_now(state: &State) -> impl Iterator<Item = FileKind> {
    state.sources.values().filter(|running| running.source.is_on).map(|running| running.source.kind)
}

/// Every trade that is still going to be counted would count twice: once in the file and once in what was taken over.
fn may_change(state: &State) -> Result<(), &'static str> {
    if read_now(state).next().is_none() {
        return Err("No trade files of this master are read. Switch them on first.");
    }
    // The names of BSE without an expiry day are read once the list is there.
    if state.listed.is_empty() {
        return Err("The day's contract list is not loaded yet, so some trades may still wait for it.");
    }
    for running in state.sources.values().filter(|running| running.source.is_on) {
        let cannot_open = running.files.values().any(|file| matches!(file.status, Status::CannotOpen(_)));
        if running.last_read_at.is_none() || running.unreachable.is_some() || cannot_open {
            return Err("The trade files of this master cannot all be read now, so newer trades may be missing.");
        }
        if running.files.values().any(|file| file.again.is_some()) {
            return Err(
                "A trade file of this master was written again. Decide on the Master source page which count is \
                        right, then take over what still differs.",
            );
        }
    }
    Ok(())
}

/// A confirmed contract that a line of BSE may name which still waits for its expiry day: once the list says it, the
/// trade counts too.
async fn trade_that_waits(
    state: &State,
    pool: &PgPool,
    confirmed: &[MasterDifference],
) -> Result<Option<TradedContract>, sqlx::Error> {
    let confirmed: Vec<_> =
        confirmed.iter().map(|one| &one.contract).filter(|contract| contract.segment == Segment::BseFo).collect();
    if confirmed.is_empty() {
        return Ok(None);
    }
    for running in state.sources.values().filter(|running| running.source.is_on) {
        let source = &running.source;
        for (file, lines) in named_lines(pool, source.kind, source.count_no).await? {
            let layouts = source.layouts(file.segment);
            for line in lines {
                let read = read_line(&line.text, file.segment, &layouts, &source.account, file.day, &state.listed);
                let ReadLine::Not(NotRead::MonthlyContract(name)) = read else { continue };
                if let Some(contract) = confirmed.iter().find(|contract| may_be_named(contract, &name)) {
                    return Ok(Some((*contract).clone()));
                }
            }
        }
    }
    Ok(None)
}

/// What still counts of a master.
pub(super) async fn saved(conn: impl PgExecutor<'_>, master: i64) -> Result<Vec<Adjustment>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT segment::text AS segment, symbol, series, expiry, strike, option_type::text AS option_type, units, day \
         FROM master_take_over WHERE master_id = $1 AND ended_at IS NULL ORDER BY id",
    )
    .bind(master)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let segment = read_segment(row.try_get("segment")?)?;
            Ok(Adjustment {
                contract: read_contract(row, segment)?,
                product: segment.product_of_files(),
                units: row.try_get("units")?,
                day: row.try_get::<jiff_sqlx::Date, _>("day")?.to_jiff(),
                by: AdjustedBy::Person,
            })
        })
        .collect()
}

async fn save(
    conn: &mut PgConnection,
    master: i64,
    one: &MasterDifference,
    kinds: &[&str],
    person: &Person,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    let (series, strike, option_type) = contract_columns(&one.contract);
    sqlx::query(
        "INSERT INTO master_take_over (master_id, segment, symbol, series, expiry, strike, option_type, units, day, \
                                       kinds, taken_at, taken_by) \
         VALUES ($1, $2::market_segment, $3, $4, $5, $6, $7::option_type, $8, $9, $10::text[]::master_file_kind[], $11, $12)",
    )
    .bind(master)
    .bind(segment_code(one.contract.segment))
    .bind(&one.contract.symbol)
    .bind(series)
    .bind(one.contract.expiry().map(jiff_sqlx::Date::from))
    .bind(strike)
    .bind(option_type)
    .bind(one.at_broker - one.counted)
    .bind(jiff_sqlx::Date::from(ist_day(at)))
    .bind(kinds)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(person.user_id.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

/// Ends what was taken over when the files are read in another way: from an earlier day, for another account, with
/// other columns or segments, or a kind that was off. They can show now what was taken over, and it would count twice.
/// Gives how many contracts that were.
pub(super) async fn end(
    conn: &mut PgConnection,
    master: i64,
    changes: &[(Option<Source>, Source)],
    at: Timestamp,
) -> Result<usize, sqlx::Error> {
    let is_read_anew =
        changes.iter().any(|(before, after)| before.as_ref().is_none_or(|it| !after.counts_the_same_as(it)));
    let switched_on: Vec<_> = changes
        .iter()
        .filter(|(before, after)| after.is_on && before.as_ref().is_some_and(|before| !before.is_on))
        .map(|(_, after)| kind_code(after.kind))
        .collect();
    let ended: Vec<String> = sqlx::query_scalar(
        "UPDATE master_take_over SET ended_at = $2 WHERE master_id = $1 AND ended_at IS NULL \
             AND ($3 OR NOT $4::text[]::master_file_kind[] <@ kinds) \
         RETURNING concat_ws(' ', segment, symbol, expiry, strike, option_type)",
    )
    .bind(master)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(is_read_anew)
    .bind(&switched_on)
    .fetch_all(conn)
    .await?;
    Ok(ended.into_iter().collect::<BTreeSet<_>>().len())
}

/// What the record of the change says about it.
pub(super) fn ended_words(contracts: usize) -> String {
    match contracts {
        0 => String::new(),
        1 => "; what was taken over from the broker in 1 contract counts no more".to_owned(),
        more => format!("; what was taken over from the broker in {more} contracts counts no more"),
    }
}
