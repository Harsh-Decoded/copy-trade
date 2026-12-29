//! The Excel downloads of orders, master trades, positions and actions (brief of part 9, rules 14 to 18). Whoever can
//! see the pages can download what they show; the record of actions says who downloaded what.

use std::collections::BTreeMap;
use std::path::Path;

use domain::ist::{day_bounds, ist, ist_day};
use domain::rights::Permission;
use domain::trading_days::TradingDays;
use jiff::Timestamp;
use jiff::civil::Date;
use rust_xlsxwriter::{Workbook, XlsxError};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::access::SessionId;
use crate::actions::{Action, ActionCode, read as actions_read};
use crate::command::{Commands, Fields};
use crate::excel::{self, sheets};
use crate::mirroring::Mirroring;
use crate::mirroring::records;
use crate::platform::config::Mode;
use crate::problem::Problem;

/// Rule 14.
const DAYS_MOST: i32 = 366;

/// What a person ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadDraft {
    pub orders: bool,
    pub trades: bool,
    /// Those of now, whatever the days are (rule 17).
    pub positions: bool,
    pub actions: bool,
    pub from: Date,
    pub to: Date,
    pub mode: Mode,
}

/// What the file would hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DownloadLook {
    /// The modes that have records at all.
    pub modes: Vec<Mode>,
    pub trading_days: usize,
    pub rows: i64,
    /// What has to be corrected first, field by field; then the numbers are zero.
    pub wrong: BTreeMap<String, String>,
    pub today: Date,
}

/// The lines of each sheet; None for one that is not wanted.
#[derive(Debug, Clone, Copy, Default)]
struct Lines {
    orders: Option<i64>,
    trades: Option<i64>,
    positions: Option<i64>,
    actions: Option<i64>,
}

impl Lines {
    fn sheets(&self) -> [(&'static str, Option<i64>); 4] {
        [
            ("Orders", self.orders),
            ("Master trades", self.trades),
            ("Positions", self.positions),
            ("Actions", self.actions),
        ]
    }

    fn all(&self) -> i64 {
        self.sheets().iter().filter_map(|(_, lines)| *lines).sum()
    }
}

#[derive(Debug, thiserror::Error)]
enum NotMade {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Excel(#[from] XlsxError),
}

#[derive(Debug, Clone)]
pub struct Downloads {
    pub(crate) commands: Commands,
    pub(crate) mirroring: Mirroring,
    pub(crate) days: TradingDays,
}

impl Downloads {
    /// Says what the file would hold, before anybody chooses where it goes.
    pub async fn look(&self, session: SessionId, draft: &DownloadDraft) -> Result<DownloadLook, Problem> {
        self.commands.access.allow(session, Permission::SeePages)?;
        let today = ist_day(self.commands.clock.now());
        let modes = self.modes().await?;
        if let Err(problem) = checked(draft, today, &modes) {
            let wrong = problem.extra.map(|extra| extra.fields).unwrap_or_default();
            return Ok(DownloadLook { modes, trading_days: 0, rows: 0, wrong, today });
        }
        let rows = self.lines(draft).await?.all();
        let trading_days = days(draft).filter(|day| self.days.is_trading_day(*day)).count();
        Ok(DownloadLook { modes, trading_days, rows, wrong: BTreeMap::new(), today })
    }

    /// The name that the file window suggests; the marked fields when something is wrong (rule 15).
    pub async fn name(&self, session: SessionId, draft: &DownloadDraft) -> Result<String, Problem> {
        self.commands.access.allow(session, Permission::SeePages)?;
        self.check(draft).await?;
        let days =
            if draft.from == draft.to { draft.from.to_string() } else { format!("{} to {}", draft.from, draft.to) };
        Ok(format!("{} records {days}.xlsx", draft.mode.words()))
    }

    /// Writes the file together with its record.
    pub async fn save(&self, session: SessionId, draft: &DownloadDraft, path: &Path) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::SeePages, ActionCode::Downloaded).await?;
        let lines = self.check(draft).await?;
        let now = self.commands.clock.now();
        let made = match self.book(draft, now).await {
            Err(NotMade::Database(e)) => return Err(self.commands.database_problem(&e)),
            Err(NotMade::Excel(e)) => Err(e),
            Ok(book) => Ok(book),
        };
        let what: Vec<String> =
            lines.sheets().into_iter().filter(|(_, lines)| lines.is_some()).map(|(name, _)| name.to_owned()).collect();
        let details = format!("{}: {}, {} lines", self.period(draft), what.join(", "), lines.all());
        let action = Action::done(now, (&person).into(), ActionCode::Downloaded, details, Uuid::new_v4());
        let bytes = excel::bytes(made).await?;
        self.commands.save_file(&action, path, excel::write(bytes, path)).await
    }

    async fn modes(&self) -> Result<Vec<Mode>, Problem> {
        records::modes(&self.commands.pool).await.map_err(|e| self.commands.database_problem(&e))
    }

    async fn check(&self, draft: &DownloadDraft) -> Result<Lines, Problem> {
        let today = ist_day(self.commands.clock.now());
        checked(draft, today, &self.modes().await?)?;
        let lines = self.lines(draft).await?;
        for (name, count) in lines.sheets() {
            if count.is_some_and(|count| count > excel::LINES_MAX) {
                let words = format!("{name} would have more lines than an Excel sheet can hold. Choose fewer days.");
                return Err(crate::command::wrong_field("from", words));
            }
        }
        Ok(lines)
    }

    async fn lines(&self, draft: &DownloadDraft) -> Result<Lines, Problem> {
        let pool = &self.commands.pool;
        let counted = async {
            let (orders, trades) = records::line_counts(pool, draft.mode, draft.from, draft.to).await?;
            let positions = if draft.positions {
                let today = self.mirroring.day().await;
                let positions = records::positions(pool, draft.mode, today).await?;
                Some(positions.iter().filter(|position| position.is_open()).count() as i64)
            } else {
                None
            };
            let actions = match draft.actions {
                true => Some(actions_read::count_between(pool, day_span(draft)).await?),
                false => None,
            };
            let (orders, trades) = (draft.orders.then_some(orders), draft.trades.then_some(trades));
            Ok::<_, sqlx::Error>(Lines { orders, trades, positions, actions })
        };
        counted.await.map_err(|e| self.commands.database_problem(&e))
    }

    /// Such as "TEST, 21 Dec 2026 to 28 Dec 2026".
    fn period(&self, draft: &DownloadDraft) -> String {
        let words = |day: Date| day.strftime("%-d %b %Y").to_string();
        let days = if draft.from == draft.to {
            words(draft.from)
        } else {
            format!("{} to {}", words(draft.from), words(draft.to))
        };
        format!("{}, {days}", draft.mode.words())
    }

    /// Day by day, so that a long period never lies in the memory as a whole.
    async fn book(&self, draft: &DownloadDraft, now: Timestamp) -> Result<Workbook, NotMade> {
        let pool = &self.commands.pool;
        let mut book = Workbook::new();
        let made_at = now.to_zoned_datetime(ist()).strftime("%-d %b %Y, %H:%M:%S IST");
        let about = format!("{}. Downloaded {made_at}.", self.period(draft));
        if draft.orders {
            let mut table = sheets::orders_table(&mut book, &about)?;
            for day in days(draft) {
                for order in records::orders(pool, draft.mode, day).await? {
                    table.line(sheets::order_line(order))?;
                }
            }
            table.end()?;
        }
        if draft.trades {
            let mut table = sheets::trades_table(&mut book, &about)?;
            for day in days(draft) {
                for line in records::steps(pool, draft.mode, day).await?.into_iter().flat_map(sheets::trade_lines) {
                    table.line(line)?;
                }
            }
            table.end()?;
        }
        if draft.positions {
            let about = format!("{}, positions of {made_at}.", draft.mode.words());
            let has_live_prices = self.mirroring.save_prices().await?;
            let prices = if has_live_prices { "" } else { " The prices are the last ones that the app saw." };
            let today = self.mirroring.day().await;
            let positions = records::positions(pool, draft.mode, today).await?;
            let names = records::client_names(pool).await?;
            let mut table = sheets::positions_table(&mut book, &format!("{about}{prices}"))?;
            for position in positions.into_iter().filter(records::PositionRecord::is_open) {
                let name = names.get(&position.client_id).cloned().unwrap_or_else(|| "A deleted client".to_owned());
                table.line(sheets::position_line(name, position))?;
            }
            table.end()?;
        }
        if draft.actions {
            let about = format!("{about} Every action of these days, in TEST and LIVE.");
            let mut table = sheets::actions_table(&mut book, &about)?;
            for day in days(draft) {
                let mut actions = actions_read::newest(pool, day_bounds(day), i64::MAX).await?;
                actions.reverse();
                for action in actions {
                    table.line(sheets::action_line(action))?;
                }
            }
            table.end()?;
        }
        Ok(book)
    }
}

fn days(draft: &DownloadDraft) -> impl Iterator<Item = Date> {
    let last = draft.to;
    std::iter::successors(Some(draft.from), |day| day.tomorrow().ok()).take_while(move |day| *day <= last)
}

/// From the first moment of the first day to the last of the last one.
fn day_span(draft: &DownloadDraft) -> (Timestamp, Timestamp) {
    (day_bounds(draft.from).0, day_bounds(draft.to).1)
}

/// The fields of the window (rules 14 and 15).
fn checked(draft: &DownloadDraft, today: Date, modes: &[Mode]) -> Result<(), Problem> {
    let mut fields = Fields::default();
    if !(draft.orders || draft.trades || draft.positions || draft.actions) {
        fields.wrong("what", "Tick at least one.");
    }
    if draft.to > today {
        fields.wrong("to", "This day has not come yet.");
    }
    if draft.from > draft.to {
        fields.wrong("from", "The first day is after the last one.");
    } else if (draft.to - draft.from).get_days() >= DAYS_MOST {
        fields.wrong("from", format!("At most {DAYS_MOST} days in one file."));
    }
    if !modes.contains(&draft.mode) {
        fields.wrong("mode", format!("There are no {} records yet.", draft.mode.words()));
    }
    if fields.is_right() { Ok(()) } else { Err(fields.problem()) }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn draft(from: Date, to: Date) -> DownloadDraft {
        DownloadDraft { orders: true, trades: false, positions: false, actions: false, from, to, mode: Mode::Test }
    }

    #[test]
    fn rule_14_one_day_or_a_period_of_at_most_366_days() {
        let today = date(2026, 12, 28);
        let check = |from, to| {
            let problem = checked(&draft(from, to), today, &[Mode::Test]).err()?;
            Some(problem.extra?.fields.values().cloned().collect::<Vec<_>>().join(" "))
        };
        assert_eq!(check(today, today), None);
        assert_eq!(check(date(2025, 12, 28), today), None, "366 days with both ends");
        assert_eq!(check(date(2025, 12, 27), today).as_deref(), Some("At most 366 days in one file."));
        assert_eq!(check(today, date(2026, 12, 27)).as_deref(), Some("The first day is after the last one."));
        assert_eq!(check(today, date(2026, 12, 29)).as_deref(), Some("This day has not come yet."));
    }

    #[test]
    fn rule_15_a_mode_without_records_and_an_empty_choice_are_marked() {
        let day = date(2026, 12, 28);
        let nothing = DownloadDraft { orders: false, mode: Mode::Live, ..draft(day, day) };
        let fields = checked(&nothing, day, &[Mode::Test]).unwrap_err().extra.unwrap().fields;
        assert_eq!(fields["what"], "Tick at least one.");
        assert_eq!(fields["mode"], "There are no LIVE records yet.");
    }
}
